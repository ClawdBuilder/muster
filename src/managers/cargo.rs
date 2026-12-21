//! Crates installed with `cargo install`.
//!
//! cargo records each crate it installed, with its version, its source and
//! the commands it put in cargo's `bin` folder, in `.crates2.json`. The
//! commands rustup puts in the same folder (`cargo`, `rustc` and the rest)
//! are not in that record and stay with rustup. Nothing is run.

use super::{LatestSource, ManagerClaim, manager_actions};
use crate::latest::{self, LIMIT};
use crate::model::{Evidence, Install, InstallKind, Installed, Latest, Owner};
use crate::platform::Dirs;
use crate::probe::LatestJobKind;
use crate::probe::path_scan::Found;
use crate::probe::version::looks_like_version;
use crate::system::System;

/// The most muster reads of `.crates2.json`.
const FILE_CAP: usize = 4 * 1024 * 1024;

/// The sources cargo writes for a crate from crates.io.
const CRATES_IO: [&str; 2] =
    ["registry+https://github.com/rust-lang/crates.io-index", "sparse+https://index.crates.io/"];

/// cargo's home folder: `CARGO_HOME`, else `~/.cargo`.
pub fn home_folder(sys: &dyn System, dirs: &Dirs) -> Option<String> {
    match sys.env("CARGO_HOME").filter(|value| !value.trim().is_empty()) {
        Some(folder) => Some(sys.kind().clean(&folder)),
        None => dirs.expand("~/.cargo"),
    }
}

/// The root cargo installed into: `CARGO_INSTALL_ROOT`, else `install.root`
/// in cargo's own config, else cargo's home folder.
pub fn install_root(sys: &dyn System, dirs: &Dirs) -> Option<String> {
    let kind = sys.kind();
    let home = home_folder(sys, dirs)?;
    let normalize = |raw: &str| -> Option<String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let cleaned = dirs.expand(raw).unwrap_or_else(|| kind.clean(raw));
        if kind.is_absolute(&cleaned) {
            Some(cleaned)
        } else {
            let base = kind.parent(&home).unwrap_or_else(|| home.clone());
            Some(kind.join(&base, &cleaned))
        }
    };
    if let Some(root) = sys.env("CARGO_INSTALL_ROOT").filter(|value| !value.trim().is_empty()) {
        return Some(normalize(&root).unwrap_or(home));
    }
    for name in ["config", "config.toml"] {
        let path = kind.join(&home, name);
        let Ok(content) = sys.read(&path, 64 * 1024) else { continue };
        let Ok(table) = toml::from_str::<toml::Table>(&String::from_utf8_lossy(&content)) else { continue };
        if let Some(root) = table.get("install").and_then(|value| value.get("root")).and_then(toml::Value::as_str)
            && let Some(root) = normalize(root)
        {
            return Some(root);
        }
        break;
    }
    Some(home)
}

/// True for a crate name that is safe to pass as one argument and to put in
/// an address.
fn is_crate(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// One crate of `.crates2.json`.
#[derive(Clone, Debug)]
struct Crate {
    name: String,
    version: String,
    source: String,
    /// Its commands, without `.exe`.
    bins: Vec<String>,
}

impl Crate {
    fn is_from_crates_io(&self) -> bool {
        CRATES_IO.contains(&self.source.as_str())
    }
}

/// Reads one key of `.crates2.json`: `ripgrep 14.1.1 (registry+https://...)`.
fn parse_key(key: &str) -> Option<(String, String, String)> {
    let (name, rest) = key.split_once(' ')?;
    let (version, source) = rest.split_once(' ')?;
    let source = source.strip_prefix('(')?.strip_suffix(')')?;
    Some((name.to_string(), version.to_string(), source.to_string()))
}

/// What muster read about `cargo install`.
pub struct Inventory {
    root: String,
    record: String,
    bin: String,
    crates: Vec<Crate>,
    /// The cargo that PATH leads to.
    cargo: Option<String>,
}

impl Inventory {
    /// Reads `.crates2.json` in cargo's install root.
    pub fn load(sys: &dyn System, dirs: &Dirs, cargo: Option<String>) -> Option<Inventory> {
        let kind = sys.kind();
        let root = install_root(sys, dirs)?;
        let bin = kind.join(&root, "bin");
        let record = kind.join(&root, ".crates2.json");
        let content = sys.read(&record, FILE_CAP).ok()?;
        let json: serde_json::Value = serde_json::from_slice(&content).ok()?;
        let crates = json
            .get("installs")
            .and_then(serde_json::Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(key, install)| {
                let (name, version, source) = parse_key(key)?;
                let bins = install
                    .get("bins")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_str)
                    .filter_map(|bin| kind.command_of(bin).map(|(command, _)| command))
                    .collect();
                Some(Crate { name, version, source, bins })
            })
            .collect();
        Some(Inventory { root, record, bin, crates, cargo })
    }

    /// Claims a command in cargo's `bin` folder that `.crates2.json` lists.
    pub fn claim<'a>(&self, sys: &dyn System, found: &Found) -> Option<ManagerClaim<'a>> {
        let kind = sys.kind();
        if !kind.same(&found.folder, &self.bin) {
            return None;
        }
        let key = kind.name_key(&found.name);
        let krate = self.crates.iter().find(|krate| krate.bins.iter().any(|bin| kind.name_key(bin) == key))?;
        let (name, record) = (&krate.name, &self.record);
        let mut evidence = vec![
            Evidence::new("identified", format!("crate {name}"), format!("read from {record}")),
            Evidence::new("owner", "cargo", "`cargo install` installed it"),
            Evidence::new("source", krate.source.clone(), format!("read from {record}")),
        ];
        let installed = if looks_like_version(&krate.version) {
            evidence.push(Evidence::new("installed version", krate.version.clone(), format!("read from {record}")));
            Installed::read(krate.version.clone())
        } else {
            Installed::cannot_tell(format!("{record} does not hold a version for {name}"))
        };
        let safe = is_crate(name);
        let from_crates_io = safe && krate.is_from_crates_io();
        let root = self.root.as_str();
        let name_text = name.as_str();
        let update_args = ["install", "--root", root, name_text];
        let remove_args = ["uninstall", "--root", root, name_text];
        let actions = if safe {
            manager_actions(self.cargo.as_deref(), "cargo", from_crates_io.then_some(&update_args[..]), &remove_args)
        } else {
            Vec::new()
        };
        let latest = if from_crates_io {
            LatestSource::Job(LatestJobKind::CratesIo { crate_name: name.clone() })
        } else {
            LatestSource::None
        };
        let own = krate.bins.iter().find(|bin| kind.name_key(bin) == kind.name_key(name));
        Some(ManagerClaim {
            group: format!("cargo:{name}"),
            main: own.or(krate.bins.first()).cloned().unwrap_or_else(|| name.clone()),
            display_name: None,
            entry: None,
            owner: Owner::Manager { id: "cargo".to_string(), name: "cargo".to_string() },
            install: Install {
                kind: InstallKind::Cargo,
                package: Some(name.clone()),
                prefix: Some(self.root.clone()),
                requested: None,
            },
            installed,
            evidence,
            latest,
            actions,
            passive: None,
        })
    }
}

/// The path of a crate in the crates.io index.
pub fn index_path(name: &str) -> String {
    let name = name.to_lowercase();
    match name.len() {
        1 => format!("1/{name}"),
        2 => format!("2/{name}"),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    }
}

/// The newest release in an index file: the highest version that is not
/// yanked and not a pre-release, which is what `cargo install` picks.
fn newest(index: &str) -> Option<semver::Version> {
    index
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|release| !release.get("yanked").and_then(serde_json::Value::as_bool).unwrap_or(false))
        .filter_map(|release| semver::Version::parse(release.get("vers")?.as_str()?).ok())
        .filter(|version| version.pre.is_empty())
        .max()
}

/// Reads the newest release of a crate from the crates.io index.
pub fn check_latest(sys: &dyn System, crate_name: &str) -> (Latest, Vec<Evidence>) {
    let url = format!("https://index.crates.io/{}", index_path(crate_name));
    let answer = match sys.web_get(&url, LIMIT, true) {
        Ok(answer) => answer,
        Err(error) => return (latest::not_reached(&url, error), Vec::new()),
    };
    if let Some(refused) = latest::refused(&url, &answer) {
        return (refused, Vec::new());
    }
    let (mut latest, evidence) = match newest(&answer.body) {
        Some(version) => {
            let version = version.to_string();
            let evidence = Evidence::new("latest version", version.clone(), format!("from {url}"));
            (Latest::read(version), vec![evidence])
        }
        None => (Latest::cannot_tell(format!("crates.io lists no release of {crate_name}")), Vec::new()),
    };
    latest.source = Some("crates.io".to_string());
    (latest, evidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_key_of_an_install() {
        assert_eq!(
            parse_key("ripgrep 14.1.1 (registry+https://github.com/rust-lang/crates.io-index)"),
            Some((
                "ripgrep".to_string(),
                "14.1.1".to_string(),
                "registry+https://github.com/rust-lang/crates.io-index".to_string()
            ))
        );
        assert_eq!(parse_key("ripgrep 14.1.1"), None);
    }

    #[test]
    fn the_newest_release_skips_yanked_and_pre_releases() {
        let index = [
            r#"{"name":"x","vers":"1.2.0","yanked":false}"#,
            r#"{"name":"x","vers":"1.10.0","yanked":false}"#,
            r#"{"name":"x","vers":"1.11.0","yanked":true}"#,
            r#"{"name":"x","vers":"2.0.0-rc.1","yanked":false}"#,
            "not json",
        ]
        .join("\n");
        assert_eq!(newest(&index).map(|version| version.to_string()).as_deref(), Some("1.10.0"));
        assert_eq!(newest(""), None);
    }
}
