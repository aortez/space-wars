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

/// Parses a Linux CPU list string (e.g. `0-31` or `0-3,8-11,16`) into the count
/// of logical CPUs allowed by affinity/cpuset.
pub(super) fn parse_cpu_list(text: &str) -> Option<usize> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut total = 0usize;
    for part in trimmed.split(',') {
        let token = part.trim();
        if token.is_empty() {
            return None;
        }
        if let Some((start_s, end_s)) = token.split_once('-') {
            let start: usize = start_s.trim().parse().ok()?;
            let end: usize = end_s.trim().parse().ok()?;
            if end < start {
                return None;
            }
            total = total.checked_add(end - start + 1)?;
        } else {
            let _: usize = token.parse().ok()?;
            total = total.checked_add(1)?;
        }
    }
    (total > 0).then_some(total)
}

fn parse_cpus_allowed_list(status_text: &str) -> Option<usize> {
    for line in status_text.lines() {
        if let Some(rest) = line.strip_prefix("Cpus_allowed_list:") {
            return parse_cpu_list(rest);
        }
    }
    None
}

/// Returns the process's CPU affinity/cpuset parallelism, ignoring transient
/// cgroup v2 `cpu.max` quotas so worker pools started under a throttled slice
/// can scale up immediately once quota is restored.
pub(super) fn cpuset_parallelism() -> Option<usize> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| parse_cpus_allowed_list(&s))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Extracts the unified cgroup v2 relative path (`0::/<rel>`) from `/proc/self/cgroup`.
fn parse_cgroup_v2_rel_path(cgroup_text: &str) -> Option<String> {
    for line in cgroup_text.lines() {
        if let Some(rest) = line.strip_prefix("0::") {
            let trimmed = rest.trim().trim_start_matches('/');
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Parses a cgroup v2 `cpu.max` line (`"<quota> <period>"` or `"max <period>"`)
/// into a worker-count cap (`ceil(quota / period)`, at least `1`), or `None`
/// when unconstrained (`max`).
fn parse_cpu_max_cap(text: &str) -> Option<usize> {
    let mut parts = text.split_whitespace();
    let quota_str = parts.next()?;
    if quota_str == "max" {
        return None;
    }
    let quota: u64 = quota_str.parse().ok()?;
    let period: u64 = parts.next()?.parse().ok()?;
    if period == 0 {
        return None;
    }
    let cores = quota.div_ceil(period).max(1);
    usize::try_from(cores).ok()
}

/// Collects every ancestor `cpu.max` file from `cgroup_root/<rel_path>` up to
/// `cgroup_root` so parent slice quotas (e.g. `spacewars-training.slice`) are
/// observed dynamically at runtime.
fn discover_cgroup_cpu_max_paths_in(
    cgroup_root: &std::path::Path,
    cgroup_text: &str,
) -> Vec<std::path::PathBuf> {
    let Some(rel) = parse_cgroup_v2_rel_path(cgroup_text) else {
        return Vec::new();
    };
    let mut dir = if rel.is_empty() {
        cgroup_root.to_path_buf()
    } else {
        cgroup_root.join(rel)
    };
    let mut paths = Vec::new();
    loop {
        let candidate = dir.join("cpu.max");
        if candidate.is_file() {
            paths.push(candidate);
        }
        if dir == cgroup_root {
            break;
        }
        let Some(parent) = dir.parent() else {
            break;
        };
        if !parent.starts_with(cgroup_root) {
            break;
        }
        dir = parent.to_path_buf();
    }
    paths
}

fn read_cgroup_cpu_cap(paths: &[std::path::PathBuf]) -> Option<usize> {
    let mut tightest: Option<usize> = None;
    for path in paths {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Some(cap) = parse_cpu_max_cap(&text)
        {
            tightest = Some(tightest.map_or(cap, |cur| cur.min(cap)));
        }
    }
    tightest
}

#[cfg(target_os = "linux")]
fn discover_cgroup_cpu_max_paths() -> Vec<std::path::PathBuf> {
    let Ok(text) = std::fs::read_to_string("/proc/self/cgroup") else {
        return Vec::new();
    };
    discover_cgroup_cpu_max_paths_in(std::path::Path::new("/sys/fs/cgroup"), &text)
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
    cgroup_cpu_max_paths: Vec<std::path::PathBuf>,
}
impl Sampler {
    pub(super) fn new() -> Self {
        #[cfg(target_os = "linux")]
        let (thermal_paths, cgroup_cpu_max_paths) =
            (discover_thermal_paths(), discover_cgroup_cpu_max_paths());
        #[cfg(not(target_os = "linux"))]
        let (thermal_paths, cgroup_cpu_max_paths) = (Vec::new(), Vec::new());
        Self {
            previous: read(),
            thermal_paths,
            cgroup_cpu_max_paths,
        }
    }

    #[cfg(test)]
    pub(super) fn new_without_cgroup() -> Self {
        let mut s = Self::new();
        s.cgroup_cpu_max_paths.clear();
        s
    }

    pub(super) fn sample(&mut self) -> (Option<f64>, SystemMetrics) {
        let cpu = self.update(read());
        let sys = read_system(&self.thermal_paths);
        (cpu, sys)
    }

    pub(super) fn sample_system(&self) -> SystemMetrics {
        read_system(&self.thermal_paths)
    }

    pub(super) fn cgroup_worker_cap(&self) -> Option<usize> {
        read_cgroup_cpu_cap(&self.cgroup_cpu_max_paths)
    }

    pub(super) fn reset_counters(&mut self) {
        self.previous = read();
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
            cgroup_cpu_max_paths: Vec::new(),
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

    #[test]
    fn cpuset_and_cgroup_v2_cpu_max_hierarchy_parse_and_track_dynamic_quota() {
        assert_eq!(parse_cpu_list("0-31\n"), Some(32));
        assert_eq!(parse_cpu_list("0-3,8-11,16"), Some(9));
        assert_eq!(parse_cpu_list("7"), Some(1));
        assert_eq!(parse_cpu_list(""), None);
        assert_eq!(parse_cpu_list("5-2"), None);
        assert_eq!(
            parse_cpus_allowed_list("Name:\tengine-agent\nCpus_allowed_list:\t0-31\n"),
            Some(32)
        );

        assert_eq!(parse_cpu_max_cap("max 100000\n"), None);
        assert_eq!(parse_cpu_max_cap("2400000 100000\n"), Some(24));
        assert_eq!(parse_cpu_max_cap("200000 100000\n"), Some(2));
        assert_eq!(parse_cpu_max_cap("5000 100000\n"), Some(1));
        assert_eq!(parse_cpu_max_cap("150000 100000\n"), Some(2));
        assert_eq!(parse_cpu_max_cap("200000 0\n"), None);

        // Simulate Framework's systemd cgroup v2 slice hierarchy:
        // /sys/fs/cgroup/spacewars.slice/spacewars-training.slice/spacewars-trainer.service
        let root = tempfile::tempdir().unwrap();
        let parent_slice = root.path().join("spacewars.slice");
        let training_slice = parent_slice.join("spacewars-training.slice");
        let service_dir = training_slice.join("spacewars-trainer.service");
        std::fs::create_dir_all(&service_dir).unwrap();
        std::fs::write(parent_slice.join("cpu.max"), "max 100000\n").unwrap();
        std::fs::write(training_slice.join("cpu.max"), "2400000 100000\n").unwrap();
        std::fs::write(service_dir.join("cpu.max"), "max 100000\n").unwrap();

        let proc_cgroup =
            "0::/spacewars.slice/spacewars-training.slice/spacewars-trainer.service\n";
        let paths = discover_cgroup_cpu_max_paths_in(root.path(), proc_cgroup);
        assert_eq!(paths.len(), 3);
        assert_eq!(read_cgroup_cpu_cap(&paths), Some(24));

        // Greenhouse throttles slice to 200%, then pauses to 5%, then restores 2400%.
        std::fs::write(training_slice.join("cpu.max"), "200000 100000\n").unwrap();
        assert_eq!(read_cgroup_cpu_cap(&paths), Some(2));
        std::fs::write(training_slice.join("cpu.max"), "5000 100000\n").unwrap();
        assert_eq!(read_cgroup_cpu_cap(&paths), Some(1));
        std::fs::write(training_slice.join("cpu.max"), "2400000 100000\n").unwrap();
        assert_eq!(read_cgroup_cpu_cap(&paths), Some(24));
        std::fs::write(training_slice.join("cpu.max"), "max 100000\n").unwrap();
        assert_eq!(read_cgroup_cpu_cap(&paths), None);
    }
}
