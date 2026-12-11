//! The Rust toolchain that rustup installed: `rustc`, `cargo` and the other
//! commands rustup puts in cargo's `bin` folder.
//!
//! Each of those commands is a copy of, or a link to, rustup itself, which
//! starts the same command of the default toolchain. They are one row,
//! "Rust". Its installed version is read from the default toolchain's
//! channel manifest, so nothing is run while scanning. A crate that
//! `cargo install` put in the same folder stays cargo's: cargo claims first.
//!
//! The latest version is the one Rust publishes on the toolchain's channel
//! (stable, beta or nightly). A toolchain pinned to a version has none.

use super::{LatestSource, ManagerClaim, cargo};
use crate::latest::{self, LIMIT};
use crate::model::{Action, Evidence, How, Install, InstallKind, Installed, Latest, Owner, Verb};
use crate::platform::{Dirs, SystemKind};
use crate::probe::LatestJobKind;
use crate::probe::path_scan::Found;
use crate::probe::version::looks_like_version;
use crate::system::{FileKind, System};

pub const ID: &str = "rustup";
/// The commands rustup puts in cargo's `bin` folder.
const PROXIES: [&str; 14] = [
    "rustup",
    "rustc",
    "cargo",
    "rustdoc",
    "rustfmt",
    "cargo-fmt",
    "cargo-clippy",
    "clippy-driver",
    "cargo-miri",
    "rls",
    "rust-analyzer",
    "rust-gdb",
    "rust-gdbgui",
    "rust-lldb",
];
const SETTINGS_CAP: usize = 64 * 1024;
/// The most of a channel manifest that is read. It is about 1 MB.
const MANIFEST_CAP: usize = 4 * 1024 * 1024;
const CHANNELS: [&str; 3] = ["stable", "beta", "nightly"];

/// rustup's folder: `RUSTUP_HOME`, else `~/.rustup`.
pub fn home_folder(sys: &dyn System, dirs: &Dirs) -> Option<String> {
    match sys.env("RUSTUP_HOME").filter(|value| !value.trim().is_empty()) {
        Some(folder) => Some(sys.kind().clean(&folder)),
        None => dirs.expand("~/.rustup"),
    }
}

/// The channel a toolchain follows: `stable` of `stable-x86_64-unknown-linux-gnu`.
/// None for a toolchain pinned to a version or a date, such as
/// `1.100.1-x86_64-pc-windows-gnu` or `nightly-2026-12-01-...`.
pub fn channel_of(toolchain: &str) -> Option<&'static str> {
    CHANNELS.into_iter().find(|channel| match toolchain.strip_prefix(channel) {
        Some("") => true,
        Some(rest) => rest.strip_prefix('-').is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit())),
        None => false,
    })
}

/// The version a pinned toolchain names: `1.100.1` of
/// `1.100.1-x86_64-unknown-linux-gnu`.
fn pinned_version(toolchain: &str) -> Option<&str> {
    let version = toolchain.split('-').next()?;
    (version.starts_with(|c: char| c.is_ascii_digit()) && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .then_some(version)
}

/// The Rust version a channel manifest names: the first word of `version`
/// in `[pkg.rust]`, `1.100.1` of `1.100.1 (20ddd0171 2026-11-25)`. A nightly
/// keeps its date, as `1.102.0-nightly+2026-12-09`, because every nightly of
/// six weeks has the same number.
pub fn rust_version(manifest: &str) -> Option<String> {
    let lines = manifest.lines().map(str::trim).skip_while(|line| *line != "[pkg.rust]").skip(1);
    let value = lines
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("version")?.trim_start().strip_prefix('=')?.trim().strip_prefix('"'))?
        .trim_end_matches('"');
    let number = value.split_whitespace().next()?;
    let date = value
        .rsplit(' ')
        .next()
        .map(|last| last.trim_end_matches(')'))
        .filter(|date| date.len() == 10 && date.chars().all(|c| c.is_ascii_digit() || c == '-'));
    let version = match date {
        Some(date) if number.ends_with("-nightly") => format!("{number}+{date}"),
        _ => number.to_string(),
    };
    looks_like_version(&version).then_some(version)
}

/// True for a toolchain name that is safe to show and to put in a path.
fn is_toolchain(name: &str) -> bool {
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// What muster read in rustup's folder.
pub struct Inventory {
    home: String,
    /// cargo's `bin` folder, where rustup puts its commands.
    bin: String,
    /// rustup itself, in that folder.
    rustup: String,
    toolchain: String,
    channel: Option<&'static str>,
    installed: Installed,
    evidence: Vec<Evidence>,
}

impl Inventory {
    /// Reads the default toolchain and its version. None when rustup's
    /// settings or rustup itself are not there.
    pub fn load(sys: &dyn System, dirs: &Dirs) -> Option<Inventory> {
        let kind = sys.kind();
        let home = home_folder(sys, dirs)?;
        let bin = kind.join(&cargo::home_folder(sys, dirs)?, "bin");
        let rustup = kind.join(
            &bin,
            match kind {
                SystemKind::Windows => "rustup.exe",
                SystemKind::Linux => "rustup",
            },
        );
        if !sys.info(&rustup).is_ok_and(|info| info.kind != FileKind::Folder) {
            return None;
        }
        let settings = kind.join(&home, "settings.toml");
        let content = sys.read(&settings, SETTINGS_CAP).ok()?;
        let table: toml::Table = toml::from_str(&String::from_utf8_lossy(&content)).ok()?;
        let toolchain = table.get("default_toolchain")?.as_str()?.to_string();
        if !is_toolchain(&toolchain) {
            return None;
        }
        let channel = channel_of(&toolchain);
        let mut evidence = vec![
            Evidence::new("identified", "Rust toolchain", format!("{rustup} is rustup")),
            Evidence::new("owner", "rustup", format!("rustup's settings in {home}")),
            Evidence::new("toolchain", toolchain.clone(), format!("`default_toolchain` in {settings}")),
        ];
        // An older rustup names the toolchain without its platform.
        let toolchains = kind.join(&home, "toolchains");
        let folder = Some(kind.join(&toolchains, &toolchain)).filter(|folder| sys.info(folder).is_ok()).or_else(|| {
            let names = sys.list(&toolchains).ok()?;
            let mut matching = names.iter().filter(|name| name.starts_with(&format!("{toolchain}-")));
            match (matching.next(), matching.next()) {
                (Some(only), None) => Some(kind.join(&toolchains, only)),
                _ => None,
            }
        });
        let manifest = folder.map(|folder| kind.join(&folder, "lib/rustlib/multirust-channel-manifest.toml"));
        let read = manifest.as_ref().and_then(|manifest| {
            let content = sys.read(manifest, MANIFEST_CAP).ok()?;
            Some((rust_version(&String::from_utf8_lossy(&content))?, manifest.clone()))
        });
        let installed = match (read, pinned_version(&toolchain)) {
            (Some((version, manifest)), _) => {
                evidence.push(Evidence::new("installed version", version.clone(), format!("read from {manifest}")));
                Installed::read(version)
            }
            (None, Some(version)) => {
                evidence.push(Evidence::new(
                    "installed version",
                    version,
                    format!("the toolchain's name in {settings}"),
                ));
                Installed::read(version)
            }
            (None, None) => Installed::cannot_tell(format!(
                "the channel manifest of {toolchain} could not be read in {}",
                kind.join(&toolchains, &toolchain)
            )),
        };
        Some(Inventory { home, bin, rustup, toolchain, channel, installed, evidence })
    }

    /// Claims a command rustup put in cargo's `bin` folder. A link counts
    /// only when it leads to rustup.
    pub fn claim<'a>(&self, sys: &dyn System, found: &Found) -> Option<ManagerClaim<'a>> {
        let kind = sys.kind();
        if !kind.same(&found.folder, &self.bin) || !PROXIES.iter().any(|name| found.name.eq_ignore_ascii_case(name)) {
            return None;
        }
        if found.is_link {
            let real = found.real.as_ref().ok()?;
            let stem = kind.command_of(&kind.file_name(real)).map(|(command, _)| command)?;
            if !stem.eq_ignore_ascii_case("rustup") {
                return None;
            }
        }
        let (latest, update) = match self.channel {
            Some(channel) => (
                LatestSource::Job(LatestJobKind::Rustup { channel: channel.to_string() }),
                Action {
                    verb: Verb::Update,
                    how: How::Run,
                    command: vec![self.rustup.clone(), "update".to_string(), channel.to_string()],
                    text: None,
                    display: None,
                },
            ),
            None => (
                LatestSource::None,
                hint(
                    Verb::Update,
                    format!(
                        "The default toolchain is pinned ({}), so there is no newer version on its channel. To \
                         follow stable releases, the command is: rustup default stable",
                        self.toolchain
                    ),
                ),
            ),
        };
        let remove = hint(
            Verb::Remove,
            "muster does not remove Rust: that removes rustup, cargo and every crate cargo installed. If you want \
             to, run: rustup self uninstall"
                .to_string(),
        );
        Some(ManagerClaim {
            group: format!("{ID}:{}", self.toolchain),
            main: "rustup".to_string(),
            display_name: Some("Rust".to_string()),
            entry: None,
            owner: owner(),
            install: Install {
                kind: InstallKind::Rustup,
                package: Some(self.channel.map_or_else(|| self.toolchain.clone(), str::to_string)),
                prefix: Some(self.home.clone()),
                requested: self.channel.map(str::to_string),
            },
            installed: self.installed.clone(),
            evidence: self.evidence.clone(),
            latest,
            actions: vec![update, remove],
            passive: None,
        })
    }
}

pub fn owner() -> Owner {
    Owner::Manager { id: ID.to_string(), name: "rustup".to_string() }
}

fn hint(verb: Verb, text: String) -> Action {
    Action { verb, how: How::Hint, command: Vec::new(), text: Some(text), display: None }
}

/// Reads the Rust version published on a channel.
pub fn check_latest(sys: &dyn System, channel: &str) -> (Latest, Vec<Evidence>) {
    if !CHANNELS.contains(&channel) {
        return (Latest::cannot_tell(format!("{channel} is not a Rust channel")), Vec::new());
    }
    let url = format!("https://static.rust-lang.org/dist/channel-rust-{channel}.toml");
    let answer = match sys.web_get(&url, LIMIT, true) {
        Ok(answer) => answer,
        Err(error) => return (latest::not_reached(&url, error), Vec::new()),
    };
    if let Some(refused) = latest::refused(&url, &answer) {
        return (refused, Vec::new());
    }
    let (mut latest, evidence) = match rust_version(&answer.body) {
        Some(version) => {
            let evidence = vec![Evidence::new("latest version", version.clone(), format!("from {url}"))];
            (Latest::read(version), evidence)
        }
        None => (Latest::cannot_tell(format!("the {channel} manifest names no Rust version")), Vec::new()),
    };
    latest.source = Some("static.rust-lang.org".to_string());
    latest.channel = Some(channel.to_string());
    (latest, evidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"manifest-version = "2"
date = "2026-11-27"

[pkg.cargo]
version = "0.101.0 (3acc79c0c 2026-11-05)"
git_commit_hash = "20ddd01716a87c0fcf06ae4752d85a4abc15bcdf"

[pkg.cargo.target.x86_64-unknown-linux-gnu]
available = true

[pkg.rust]
version = "1.100.1 (20ddd0171 2026-11-25)"
git_commit_hash = "20ddd01716a87c0fcf06ae4752d85a4abc15bcdf"

[pkg.rust.target.x86_64-unknown-linux-gnu]
available = true
"#;

    #[test]
    fn reads_the_rust_version_of_a_channel_manifest() {
        assert_eq!(rust_version(MANIFEST).as_deref(), Some("1.100.1"));
        let nightly = MANIFEST.replace("1.100.1 (20ddd0171 2026-11-25)", "1.102.0-nightly (8f2b1c0d4 2026-12-09)");
        assert_eq!(rust_version(&nightly).as_deref(), Some("1.102.0-nightly+2026-12-09"));
        let beta = MANIFEST.replace("1.100.1 (20ddd0171 2026-11-25)", "1.101.0-beta.3 (5a1c2d3e4 2026-12-02)");
        assert_eq!(rust_version(&beta).as_deref(), Some("1.101.0-beta.3"));
        // cargo's version comes first and is not Rust's.
        assert_eq!(rust_version(&MANIFEST.replace("[pkg.rust]\n", "[pkg.rustc]\n")), None);
        // A [pkg.rust] section with no version of its own.
        assert_eq!(rust_version("[pkg.rust]\n[pkg.rust.target.x]\nversion = \"9.9.9\"\n"), None);
        assert_eq!(rust_version(""), None);
    }

    #[test]
    fn reads_the_channel_of_a_toolchain() {
        assert_eq!(channel_of("stable-x86_64-unknown-linux-gnu"), Some("stable"));
        assert_eq!(channel_of("stable-x86_64-pc-windows-gnu"), Some("stable"));
        assert_eq!(channel_of("beta-x86_64-unknown-linux-gnu"), Some("beta"));
        assert_eq!(channel_of("nightly-aarch64-apple-darwin"), Some("nightly"));
        assert_eq!(channel_of("stable"), Some("stable"));
        assert_eq!(channel_of("nightly-2026-12-01-x86_64-unknown-linux-gnu"), None, "a dated nightly is pinned");
        assert_eq!(channel_of("1.100.1-x86_64-unknown-linux-gnu"), None);
        assert_eq!(channel_of("stablex"), None);
        assert_eq!(pinned_version("1.100.1-x86_64-unknown-linux-gnu"), Some("1.100.1"));
        assert_eq!(pinned_version("stable-x86_64-unknown-linux-gnu"), None);
        assert!(is_toolchain("stable-x86_64-pc-windows-gnu"));
        assert!(!is_toolchain("../stable") && !is_toolchain("stable x"));
    }
}
