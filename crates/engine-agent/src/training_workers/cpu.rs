//! Linux aggregate CPU counters and lightweight host health metrics. Guest
//! time is already included in user/nice; idle and I/O wait are excluded from
//! busy time, like DirtSim's sampler.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemMetrics {
    /// 1-minute load average (`/proc/loadavg` on Linux).
    pub load_1m: Option<f64>,
    /// Used RAM in MiB (`MemTotal - MemAvailable` from `/proc/meminfo`).
    pub mem_used_mib: Option<u64>,
    /// Total RAM in MiB (`MemTotal` from `/proc/meminfo`).
    pub mem_total_mib: Option<u64>,
    /// CPU package temperature in °C when a sysfs sensor is present.
    pub temp_celsius: Option<f32>,
}

#[derive(Clone, Copy)]
struct Counters {
    busy: u64,
    total: u64,
}

fn parse(text: &str) -> Option<Counters> {
    let mut fields = text.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let values = fields
        .take(8)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if values.len() != 8 {
        return None;
    }
    let total = values
        .iter()
        .try_fold(0_u64, |sum, v| sum.checked_add(*v))?;
    let busy = total.checked_sub(values[3])?.checked_sub(values[4])?;
    Some(Counters { busy, total })
}

fn parse_loadavg(text: &str) -> Option<f64> {
    let load: f64 = text.split_whitespace().next()?.parse().ok()?;
    (load.is_finite() && load >= 0.0).then_some(load)
}

fn parse_meminfo(text: &str) -> Option<(u64, u64)> {
    let mut total_kib = None;
    let mut avail_kib = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(val) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match key {
            "MemTotal:" => total_kib = Some(val),
            "MemAvailable:" => avail_kib = Some(val),
            _ => {}
        }
        if total_kib.is_some() && avail_kib.is_some() {
            break;
        }
    }
    let total = total_kib?;
    let avail = avail_kib?.min(total);
    let used_mib = (total - avail) / 1024;
    let total_mib = total / 1024;
    (total_mib > 0).then_some((used_mib, total_mib))
}

fn parse_millidegrees(text: &str) -> Option<f32> {
    let milli: i64 = text.trim().parse().ok()?;
    let celsius = milli as f32 / 1000.0;
    (celsius.is_finite() && (-20.0..=150.0).contains(&celsius)).then_some(celsius)
}

fn read() -> Option<Counters> {
    #[cfg(target_os = "linux")]
    {
        parse(&std::fs::read_to_string("/proc/stat").ok()?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn hwmon_temp_index(name: &str) -> Option<u32> {
    name.strip_prefix("temp")?
        .strip_suffix("_input")?
        .parse()
        .ok()
}

/// Discovers candidate thermal sensor files ranked from dedicated CPU package
/// `hwmon` sensors down to CPU-specific `thermal_zone`s and generic `acpitz`.
fn discover_thermal_paths_in(
    hwmon_root: &std::path::Path,
    thermal_root: &std::path::Path,
) -> Vec<std::path::PathBuf> {
    let mut ranked = Vec::new();
    if let Ok(entries) = std::fs::read_dir(hwmon_root) {
        let mut dirs: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            let Ok(name) = std::fs::read_to_string(dir.join("name")) else {
                continue;
            };
            if !matches!(
                name.trim(),
                "k10temp" | "coretemp" | "zenpower" | "cpu_thermal" | "soc_thermal"
            ) {
                continue;
            }
            let Ok(files) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut inputs: Vec<(u32, std::path::PathBuf)> = files
                .flatten()
                .filter_map(|e| {
                    let path = e.path();
                    if !path.is_file() {
                        return None;
                    }
                    let idx = hwmon_temp_index(e.file_name().to_str()?)?;
                    Some((idx, path))
                })
                .collect();
            inputs.sort_by_key(|(idx, _)| *idx);
            ranked.extend(inputs.into_iter().map(|(_, p)| p));
        }
    }
    let mut cpu_zones = Vec::new();
    let mut generic_zones = Vec::new();
    if let Ok(entries) = std::fs::read_dir(thermal_root) {
        let mut zones: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
        zones.sort();
        for dir in zones {
            let Ok(kind) = std::fs::read_to_string(dir.join("type")) else {
                continue;
            };
            let temp = dir.join("temp");
            if !temp.is_file() {
                continue;
            }
            match kind.trim() {
                "x86_pkg_temp" | "cpu-thermal" | "soc-thermal" => cpu_zones.push(temp),
                "acpitz" => generic_zones.push(temp),
                _ => {}
            }
        }
    }
    ranked.extend(cpu_zones);
    ranked.extend(generic_zones);
    ranked
}

fn read_temp_celsius(candidates: &[std::path::PathBuf]) -> Option<f32> {
    candidates.iter().find_map(|p| {
        std::fs::read_to_string(p)
            .ok()
            .and_then(|s| parse_millidegrees(&s))
    })
}

#[cfg(target_os = "linux")]
fn discover_thermal_paths() -> Vec<std::path::PathBuf> {
    discover_thermal_paths_in(
        std::path::Path::new("/sys/class/hwmon"),
        std::path::Path::new("/sys/class/thermal"),
    )
}

fn read_system(thermal: &[std::path::PathBuf]) -> SystemMetrics {
    #[cfg(target_os = "linux")]
    {
        let load_1m = std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| parse_loadavg(&s));
        let (mem_used_mib, mem_total_mib) = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| parse_meminfo(&s))
            .map_or((None, None), |(u, t)| (Some(u), Some(t)));
        let temp_celsius = read_temp_celsius(thermal);
        SystemMetrics {
            load_1m,
            mem_used_mib,
            mem_total_mib,
            temp_celsius,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = thermal;
        SystemMetrics::default()
    }
}

pub(super) struct Sampler {
    previous: Option<Counters>,
    thermal_paths: Vec<std::path::PathBuf>,
}
impl Sampler {
    pub(super) fn new() -> Self {
        #[cfg(target_os = "linux")]
        let thermal_paths = discover_thermal_paths();
        #[cfg(not(target_os = "linux"))]
        let thermal_paths = Vec::new();
        Self {
            previous: read(),
            thermal_paths,
        }
    }
    pub(super) fn sample(&mut self) -> (Option<f64>, SystemMetrics) {
        let cpu = self.update(read());
        let sys = read_system(&self.thermal_paths);
        (cpu, sys)
    }
    pub(super) fn sample_system(&self) -> SystemMetrics {
        read_system(&self.thermal_paths)
    }
    fn update(&mut self, current: Option<Counters>) -> Option<f64> {
        let previous = std::mem::replace(&mut self.previous, current)?;
        let current = current?;
        let total = current.total.checked_sub(previous.total)?;
        let busy = current.busy.checked_sub(previous.busy)?;
        (total > 0 && busy <= total).then(|| 100.0 * busy as f64 / total as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counters_ignore_guest_and_iowait_and_recover_after_missing_samples() {
        let a = parse("cpu 10 0 10 60 20 0 0 0 999 999\ncpu0 0").unwrap();
        let b = parse("cpu 30 0 20 120 30 0 0 0 999 999").unwrap();
        let mut sampler = Sampler {
            previous: None,
            thermal_paths: Vec::new(),
        };
        assert_eq!(sampler.update(Some(a)), None);
        assert_eq!(sampler.update(Some(b)), Some(30.0));
        assert_eq!(sampler.update(Some(b)), None);
        assert_eq!(sampler.update(Some(a)), None); // counter rollback
        assert_eq!(sampler.update(None), None);
        assert_eq!(sampler.update(Some(a)), None);
        assert_eq!(sampler.update(Some(b)), Some(30.0));
        assert!(parse("cpu nope").is_none());
        assert!(parse("cpu0 1 1 1 1 1 1 1 1").is_none());
        assert!(parse("cpu 18446744073709551615 1 1 1 1 1 1 1").is_none());
    }

    #[test]
    fn system_metric_parsers_handle_proc_and_sysfs_inputs() {
        assert_eq!(
            parse_loadavg("12.06 11.75 11.70 14/442 81259\n"),
            Some(12.06)
        );
        assert_eq!(parse_loadavg("bad"), None);
        assert_eq!(
            parse_meminfo(
                "MemTotal:       32769004 kB\nMemFree:        16902936 kB\nMemAvailable:   31016496 kB\n"
            ),
            Some((1711, 32000))
        );
        assert_eq!(parse_meminfo("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), None);
        assert_eq!(parse_millidegrees("77000\n"), Some(77.0));
        assert_eq!(parse_millidegrees("999000\n"), None);
        assert_eq!(parse_millidegrees("nope"), None);
    }

    #[test]
    fn thermal_discovery_ranks_cpu_sensors_ahead_of_acpitz_and_skips_invalid_inputs() {
        let root = tempfile::tempdir().unwrap();
        let hwmon = root.path().join("hwmon");
        let thermal = root.path().join("thermal");
        std::fs::create_dir_all(thermal.join("thermal_zone0")).unwrap();
        std::fs::create_dir_all(thermal.join("thermal_zone1")).unwrap();
        std::fs::write(thermal.join("thermal_zone0/type"), "acpitz\n").unwrap();
        std::fs::write(thermal.join("thermal_zone0/temp"), "23000\n").unwrap();
        std::fs::write(thermal.join("thermal_zone1/type"), "x86_pkg_temp\n").unwrap();
        std::fs::write(thermal.join("thermal_zone1/temp"), "78000\n").unwrap();

        let paths = discover_thermal_paths_in(&hwmon, &thermal);
        assert_eq!(read_temp_celsius(&paths), Some(78.0));

        // Invalid first hwmon input falls through to the next valid hwmon input.
        std::fs::create_dir_all(hwmon.join("hwmon0")).unwrap();
        std::fs::write(hwmon.join("hwmon0/name"), "k10temp\n").unwrap();
        std::fs::write(hwmon.join("hwmon0/temp1_input"), "not-a-number\n").unwrap();
        std::fs::write(hwmon.join("hwmon0/temp2_input"), "79000\n").unwrap();
        let paths = discover_thermal_paths_in(&hwmon, &thermal);
        assert_eq!(read_temp_celsius(&paths), Some(79.0));

        // If all hwmon inputs become invalid, falls through to x86_pkg_temp.
        std::fs::write(hwmon.join("hwmon0/temp2_input"), "999000\n").unwrap();
        assert_eq!(read_temp_celsius(&paths), Some(78.0));
    }
}
