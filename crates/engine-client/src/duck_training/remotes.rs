//! Persisted remote training host bookmarks (`training-remotes.toml`) combined
//! with live Avahi mDNS discovery (`_spacewars-trainer._tcp`).

use engine_agent::remote::{
    DiscoveredTrainer, MdnsBrowser, normalize_remote_addr, valid_host_label,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const FILE_NAME: &str = "training-remotes.toml";
const MAX_BYTES: usize = 16 * 1024;
const MAX_SAVED: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedRemote {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RemotesFile {
    saved: Vec<SavedRemote>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TrainingTarget {
    pub label: String,
    /// `None` represents local in-process training (`This machine`).
    pub address: Option<String>,
    pub discovered: bool,
}

impl TrainingTarget {
    pub fn local() -> Self {
        Self {
            label: "This machine".into(),
            address: None,
            discovered: false,
        }
    }
}

pub(super) struct RemoteRegistry {
    path: PathBuf,
    saved: Vec<SavedRemote>,
    browser: Option<MdnsBrowser>,
}

impl RemoteRegistry {
    pub fn load(training_root: &Path, browse_lan: bool) -> Self {
        let path = training_root.join(FILE_NAME);
        let saved = read_saved(&path);
        let browser = browse_lan.then(MdnsBrowser::start);
        Self {
            path,
            saved,
            browser,
        }
    }

    pub fn remember(&mut self, name: &str, raw_addr: &str) -> Result<SavedRemote, String> {
        let address = normalize_remote_addr(raw_addr)?;
        let label = sanitize_label(name, &address);
        if let Some(idx) = self.saved.iter().position(|r| r.address == address) {
            if !label.is_empty() && self.saved[idx].name != label {
                self.saved[idx].name = label;
                let _ = write_saved(&self.path, &self.saved);
            }
            return Ok(self.saved[idx].clone());
        }
        let entry = SavedRemote {
            name: label,
            address,
        };
        self.saved.insert(0, entry.clone());
        self.saved.truncate(MAX_SAVED);
        let _ = write_saved(&self.path, &self.saved);
        Ok(entry)
    }

    pub fn targets(&self) -> Vec<TrainingTarget> {
        let discovered: Vec<DiscoveredTrainer> = self
            .browser
            .as_ref()
            .map(MdnsBrowser::snapshot)
            .unwrap_or_default();
        self.merge_targets(&discovered)
    }

    fn merge_targets(&self, discovered: &[DiscoveredTrainer]) -> Vec<TrainingTarget> {
        let mut out = vec![TrainingTarget::local()];
        for item in discovered {
            let addr = item.socket_addr();
            if out.iter().any(|t| t.address.as_deref() == Some(&addr)) {
                continue;
            }
            out.push(TrainingTarget {
                label: item.name.clone(),
                address: Some(addr),
                discovered: true,
            });
        }
        for saved in &self.saved {
            let already_listed = out.iter().any(|t| {
                t.address.as_deref() == Some(saved.address.as_str())
                    || (t.discovered && t.label.eq_ignore_ascii_case(&saved.name))
            });
            if already_listed {
                continue;
            }
            out.push(TrainingTarget {
                label: saved.name.clone(),
                address: Some(saved.address.clone()),
                discovered: false,
            });
        }
        out
    }
}

fn sanitize_label(name: &str, address: &str) -> String {
    let trimmed = name.trim();
    if valid_host_label(trimmed) {
        return trimmed.to_string();
    }
    let host_part = address
        .strip_prefix('[')
        .and_then(|s| s.split(']').next())
        .or_else(|| address.rsplit_once(':').map(|(h, _)| h))
        .unwrap_or(address);
    let short = host_part.split('.').next().unwrap_or(host_part).trim();
    if valid_host_label(short) {
        short.to_string()
    } else {
        address.to_string()
    }
}

fn read_saved(path: &Path) -> Vec<SavedRemote> {
    let Ok(file) = fs::File::open(path) else {
        return Vec::new();
    };
    let mut text = String::new();
    if file
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .is_err()
        || text.len() > MAX_BYTES
    {
        return Vec::new();
    }
    let Ok(parsed) = toml::from_str::<RemotesFile>(&text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in parsed.saved {
        if let Ok(address) = normalize_remote_addr(&entry.address)
            && !out.iter().any(|e: &SavedRemote| e.address == address)
        {
            out.push(SavedRemote {
                name: sanitize_label(&entry.name, &address),
                address,
            });
            if out.len() >= MAX_SAVED {
                break;
            }
        }
    }
    out
}

fn write_saved(path: &Path, saved: &[SavedRemote]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = toml::to_string_pretty(&RemotesFile {
        saved: saved.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    temp.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_reloads_and_deduplicates_remote_targets() {
        let dir = tempfile::tempdir().unwrap();
        let mut reg = RemoteRegistry::load(dir.path(), false);
        let saved = reg.remember("framework", "framework.local").unwrap();
        assert_eq!(saved.name, "framework");
        assert_eq!(saved.address, "framework.local:7878");

        // Reloading from disk preserves saved bookmarks.
        let reloaded = RemoteRegistry::load(dir.path(), false);
        let list = reloaded.targets();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].address, None);
        assert_eq!(list[1].label, "framework");
        assert_eq!(list[1].address.as_deref(), Some("framework.local:7878"));

        // Merging a discovered LAN entry with the same host label suppresses duplicate saved row.
        let merged = reloaded.merge_targets(&[DiscoveredTrainer {
            name: "framework".into(),
            host: "framework.local".into(),
            address: "192.168.1.42".into(),
            port: 7878,
        }]);
        assert_eq!(merged.len(), 2);
        assert!(merged[1].discovered);
        assert_eq!(merged[1].address.as_deref(), Some("192.168.1.42:7878"));
    }
}
