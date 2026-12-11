//! Node.js versions installed with nvm: nvm on Linux, nvm-windows on
//! Windows.
//!
//! nvm keeps each Node.js version in a folder named after it:
//! `~/.nvm/versions/node/v26.1.0` on Linux, `%APPDATA%\nvm\v26.1.0` on
//! Windows. The installed version is read from that name, so nothing is run
//! while scanning. Only Node.js's own commands are claimed (`node`, `npm`,
//! `npx` and `corepack`): a global npm package in the same `bin` folder stays
//! npm's.
//!
//! The version line to keep to is read from nvm's default alias
//! (`alias/default`): `lts/*`, a named LTS line such as `lts/jod`, `node` for the
//! newest release, or a major version such as `22`. When the alias names an
//! exact version, or there is none, the installed major version is kept.
//!
//! On Linux `nvm` is a shell function that `nvm.sh` defines. muster runs it
//! through bash with a script that never changes: nvm's folder and the
//! versions are passed to bash as arguments, never written into the script.

use super::{LatestSource, ManagerClaim, find_bash, is_safe_token, on_path};
use crate::latest::{self, LIMIT};
use crate::model::{Action, Evidence, How, Install, InstallKind, Installed, Item, Latest, Owner, Verb};
use crate::platform::{Dirs, SystemKind};
use crate::probe::LatestJobKind;
use crate::probe::path_scan::{Found, Scan};
use crate::probe::version::looks_like_version;
use crate::system::{FileKind, System, exists, resolve};

pub const ID: &str = "nvm";
/// Node.js's release list: one line for each release, the newest first.
pub const INDEX: &str = "https://nodejs.org/dist/index.tab";
/// The commands that come with Node.js itself.
const OWN: [&str; 4] = ["node", "npm", "npx", "corepack"];
/// The most of `alias/default` that is read.
const ALIAS_CAP: usize = 4096;

const LTS: &str =
    r#"export NVM_DIR="$1" && source "$NVM_DIR/nvm.sh" --no-use && nvm install --lts --reinstall-packages-from="$2""#;
const LTS_NAMED: &str = r#"export NVM_DIR="$1" && source "$NVM_DIR/nvm.sh" --no-use && nvm install --lts="$2" --reinstall-packages-from="$3""#;
const INSTALL: &str =
    r#"export NVM_DIR="$1" && source "$NVM_DIR/nvm.sh" --no-use && nvm install "$2" --reinstall-packages-from="$3""#;
const INSTALL_DEFAULT: &str = r#"export NVM_DIR="$1" && source "$NVM_DIR/nvm.sh" --no-use && nvm install "$2" --reinstall-packages-from="$3" && nvm alias default "$2""#;
/// nvm does not uninstall the version in use, and the one on muster's PATH
/// is in use until `nvm deactivate` takes it off the script's PATH.
const UNINSTALL: &str = r#"export NVM_DIR="$1" && source "$NVM_DIR/nvm.sh" --no-use && { nvm deactivate >/dev/null 2>&1 || true; } && nvm uninstall "$2""#;

/// The releases a Node.js install keeps to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Channel {
    /// The newest LTS release, whatever its line: `lts/*`.
    LtsAny,
    /// One LTS line, by its name in lower case: `lts/jod`.
    LtsName(String),
    /// The newest release: `node`.
    LatestStable,
    /// The newest release of one major version: `22`.
    Major(u64),
}

impl Channel {
    pub fn label(&self) -> String {
        match self {
            Channel::LtsAny => "lts/*".to_string(),
            Channel::LtsName(name) => format!("lts/{name}"),
            Channel::LatestStable => "node".to_string(),
            Channel::Major(major) => format!("v{major}"),
        }
    }

    /// The channel nvm's default alias names. None for an exact version or
    /// anything else.
    pub fn from_alias(alias: &str) -> Option<Channel> {
        let alias = alias.trim();
        match alias {
            "lts/*" | "--lts" => return Some(Channel::LtsAny),
            "node" | "stable" => return Some(Channel::LatestStable),
            _ => {}
        }
        if let Some(name) = alias.strip_prefix("lts/") {
            let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            return plain.then(|| Channel::LtsName(name.to_lowercase()));
        }
        let digits = alias.strip_prefix(['v', 'V']).unwrap_or(alias);
        (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
            .then(|| digits.parse().ok().map(Channel::Major))
            .flatten()
    }
}

/// The first number of a version: 26 of 26.1.0.
fn major_of(version: &str) -> Option<u64> {
    version.trim_start_matches(['v', 'V']).split('.').next()?.parse().ok()
}

/// What a latest-version check of a Node.js install needs, and what the
/// update that follows it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub channel: Channel,
    /// The installed version, without its `v`.
    pub installed: String,
    /// nvm's folder.
    pub root: String,
    pub system: SystemKind,
    /// What runs nvm: bash, when `nvm.sh` is there, on Linux; `nvm.exe` on
    /// Windows.
    pub program: Option<String>,
    /// The update installs the exact version the check names. True when no
    /// alias names a channel, and always on Windows.
    pub exact: bool,
    /// The default alias names the installed version itself, so an update
    /// moves it to the new version.
    pub moves_default: bool,
}

/// What muster read in nvm's folder.
pub struct Inventory {
    root: String,
    system: SystemKind,
    /// What `alias/default` holds, on Linux.
    alias: Option<String>,
    alias_file: String,
    program: Option<String>,
}

/// nvm's folder: `NVM_DIR` or `~/.nvm` on Linux, `NVM_HOME` or `%APPDATA%\nvm`
/// on Windows.
pub fn root_folder(sys: &dyn System, dirs: &Dirs) -> Option<String> {
    let (variable, default) = match sys.kind() {
        SystemKind::Linux => ("NVM_DIR", "~/.nvm"),
        SystemKind::Windows => ("NVM_HOME", "{appdata}/nvm"),
    };
    match sys.env(variable).filter(|value| !value.trim().is_empty()) {
        Some(folder) => Some(sys.kind().clean(&folder)),
        None => dirs.expand(default),
    }
}

impl Inventory {
    /// Reads nvm's default alias. None when nvm's folder does not exist.
    pub fn load(sys: &dyn System, dirs: &Dirs, scan: &Scan) -> Option<Inventory> {
        let kind = sys.kind();
        let root = root_folder(sys, dirs)?;
        if !sys.info(&root).is_ok_and(|info| info.kind != FileKind::File) {
            return None;
        }
        let alias_file = kind.join(&root, "alias/default");
        let (alias, program) = match kind {
            SystemKind::Linux => {
                let alias = sys
                    .read(&alias_file, ALIAS_CAP)
                    .ok()
                    .map(|content| String::from_utf8_lossy(&content).trim().to_string())
                    .filter(|alias| !alias.is_empty());
                let program = exists(sys, &kind.join(&root, "nvm.sh")).then(|| find_bash(sys, scan)).flatten();
                (alias, program)
            }
            SystemKind::Windows => (None, on_path(sys, scan, "nvm")),
        };
        Some(Inventory { root, system: kind, alias, alias_file, program })
    }

    /// The folder of the Node.js version a file belongs to, and its version:
    /// `<root>/versions/node/v26.1.0/bin` on Linux. On Windows the file is in
    /// `<root>\v26.1.0`, or reached through the link nvm switches.
    fn version_folder(&self, sys: &dyn System, found: &Found) -> Option<(String, String)> {
        let kind = sys.kind();
        let parse = |folder: &str| -> Option<(String, String)> {
            let name = kind.file_name(folder);
            let version = name.strip_prefix('v')?;
            (looks_like_version(version) && version.starts_with(|c: char| c.is_ascii_digit()))
                .then(|| (folder.to_string(), version.to_string()))
        };
        match kind {
            SystemKind::Linux => {
                if kind.file_name(&found.folder) != "bin" {
                    return None;
                }
                let folder = kind.parent(&found.folder)?;
                let versions = kind.join(&self.root, "versions/node");
                kind.same(&kind.parent(&folder)?, &versions).then(|| parse(&folder)).flatten()
            }
            SystemKind::Windows => {
                let linked = resolve(sys, &found.folder).ok().map(|(real, _)| real);
                let real_folder = found.real.as_ref().ok().and_then(|real| kind.parent(real));
                [Some(found.folder.clone()), linked, real_folder]
                    .into_iter()
                    .flatten()
                    .filter(|folder| kind.parent(folder).is_some_and(|parent| kind.same(&parent, &self.root)))
                    .find_map(|folder| parse(&folder))
            }
        }
    }

    /// The other Node.js versions nvm keeps, beside this one.
    fn others(&self, sys: &dyn System, folder: &str) -> Vec<String> {
        let kind = sys.kind();
        let Some(parent) = kind.parent(folder) else { return Vec::new() };
        let mine = kind.file_name(folder);
        sys.list(&parent)
            .unwrap_or_default()
            .into_iter()
            .filter(|name| {
                name.starts_with('v') && major_of(name).is_some() && kind.name_key(name) != kind.name_key(&mine)
            })
            .filter(|name| sys.info(&kind.join(&parent, name)).is_ok_and(|info| info.kind != FileKind::File))
            .collect()
    }

    /// Claims `node`, `npm`, `npx` and `corepack` of a Node.js version nvm
    /// keeps.
    pub fn claim<'a>(&self, sys: &dyn System, found: &Found) -> Option<ManagerClaim<'a>> {
        let kind = sys.kind();
        if !OWN.iter().any(|own| found.name.eq_ignore_ascii_case(own)) {
            return None;
        }
        let (folder, version) = self.version_folder(sys, found)?;
        let installed_major = major_of(&version)?;
        let mut evidence = vec![
            Evidence::new("identified", "Node.js", format!("from folder {folder}")),
            Evidence::new("owner", "nvm", format!("inside {}", self.root)),
            Evidence::new("installed version", version.clone(), format!("from folder {folder}")),
        ];
        let from_alias = self.alias.as_deref().and_then(Channel::from_alias);
        let (channel, exact) = match from_alias {
            // A major version the alias names is kept only when it is the
            // installed one: the node on PATH may be another version.
            Some(Channel::Major(major)) if major != installed_major => (Channel::Major(installed_major), true),
            Some(channel) => (channel, false),
            None => (Channel::Major(installed_major), true),
        };
        let alias_file = &self.alias_file;
        evidence.push(match (&self.alias, exact) {
            (Some(alias), false) => {
                Evidence::new("channel", channel.label(), format!("default alias {alias:?} in {alias_file}"))
            }
            (Some(alias), true) => Evidence::new(
                "channel",
                channel.label(),
                format!("the installed major version; the default alias {alias:?} names no channel"),
            ),
            (None, _) => Evidence::new("channel", channel.label(), "the installed major version"),
        });
        let moves_default = self.alias.as_deref().is_some_and(|alias| alias.trim_start_matches('v') == version);
        let job = Job {
            channel: channel.clone(),
            installed: version.clone(),
            root: self.root.clone(),
            system: self.system,
            program: self.program.clone(),
            exact,
            moves_default,
        };
        let actions = vec![provisional_update(&job), remove_action(&job, &self.others(sys, &folder))];
        Some(ManagerClaim {
            group: format!("{ID}:{}", kind.key(&folder)),
            main: "node".to_string(),
            display_name: Some("Node.js".to_string()),
            entry: None,
            owner: owner(),
            install: Install {
                kind: InstallKind::Nvm,
                package: Some("node".to_string()),
                prefix: Some(self.root.clone()),
                requested: Some(channel.label()),
            },
            installed: Installed::read(version),
            evidence,
            latest: LatestSource::Job(LatestJobKind::Nvm(job)),
            actions,
            passive: None,
        })
    }
}

pub fn owner() -> Owner {
    Owner::Manager { id: ID.to_string(), name: "nvm".to_string() }
}

fn hint(verb: Verb, text: String) -> Action {
    Action { verb, how: How::Hint, command: Vec::new(), text: Some(text), display: None }
}

/// A command through bash: the script, then its arguments.
fn through_bash(verb: Verb, bash: &str, script: &str, args: &[&str], display: String) -> Action {
    let mut command = vec![bash.to_string(), "-c".to_string(), script.to_string(), "--".to_string()];
    command.extend(args.iter().map(|arg| arg.to_string()));
    Action { verb, how: How::Run, command, text: None, display: Some(display) }
}

/// Why nvm cannot be run, in words.
fn not_runnable(job: &Job) -> String {
    match job.system {
        SystemKind::Linux => format!("nvm needs bash and {}/nvm.sh, and one of them was not found.", job.root),
        SystemKind::Windows => "nvm was not found on PATH.".to_string(),
    }
}

/// The update before the latest version is known. It installs the newest
/// release of the channel the default alias names; an exact version waits
/// for the check.
pub fn provisional_update(job: &Job) -> Action {
    let from = format!("v{}", job.installed);
    if job.exact {
        let line = job.channel.label();
        let typed = match job.system {
            SystemKind::Linux => format!("nvm install <version> --reinstall-packages-from={from}"),
            SystemKind::Windows => "nvm install <version>".to_string(),
        };
        return hint(
            Verb::Update,
            format!(
                "muster updates Node.js to the newest {line} release, and names it once the latest version is \
                 checked. Then the command is: {typed}"
            ),
        );
    }
    let major;
    let (script, args, typed): (&str, Vec<&str>, String) = match &job.channel {
        Channel::LtsAny => (LTS, vec![&job.root, &from], format!("nvm install --lts --reinstall-packages-from={from}")),
        Channel::LtsName(name) => (
            LTS_NAMED,
            vec![&job.root, name, &from],
            format!("nvm install --lts={name} --reinstall-packages-from={from}"),
        ),
        Channel::LatestStable => {
            (INSTALL, vec![&job.root, "node", &from], format!("nvm install node --reinstall-packages-from={from}"))
        }
        Channel::Major(number) => {
            major = number.to_string();
            (INSTALL, vec![&job.root, &major, &from], format!("nvm install {major} --reinstall-packages-from={from}"))
        }
    };
    match &job.program {
        Some(bash) if args[1..].iter().all(|arg| is_safe_token(arg)) => {
            through_bash(Verb::Update, bash, script, &args, typed)
        }
        _ => hint(Verb::Update, format!("{} With nvm, the command is: {typed}", not_runnable(job))),
    }
}

/// The update to the exact version the latest-version check named. None
/// when the update does not need it, or the version is not safe to pass on.
pub fn update_to(job: &Job, version: &str) -> Option<Action> {
    if !job.exact || !is_safe_token(version) || !version.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if version == job.installed {
        let line = job.channel.label();
        return Some(hint(
            Verb::Update,
            format!("Node.js {version} is the newest {line} release. There is nothing to update."),
        ));
    }
    let target = format!("v{version}");
    let from = format!("v{}", job.installed);
    Some(match (job.system, &job.program) {
        (SystemKind::Linux, Some(bash)) if job.moves_default => through_bash(
            Verb::Update,
            bash,
            INSTALL_DEFAULT,
            &[&job.root, &target, &from],
            format!("nvm install {target} --reinstall-packages-from={from} && nvm alias default {target}"),
        ),
        (SystemKind::Linux, Some(bash)) => through_bash(
            Verb::Update,
            bash,
            INSTALL,
            &[&job.root, &target, &from],
            format!("nvm install {target} --reinstall-packages-from={from}"),
        ),
        (SystemKind::Windows, Some(nvm)) => Action {
            verb: Verb::Update,
            how: How::Run,
            command: vec![nvm.clone(), "install".to_string(), version.to_string()],
            text: Some("Windows may ask for administrator permission (UAC) when nvm switches versions.".to_string()),
            display: None,
        },
        (SystemKind::Linux, None) => hint(
            Verb::Update,
            format!(
                "{} With nvm, the command is: nvm install {target} --reinstall-packages-from={from}",
                not_runnable(job)
            ),
        ),
        (SystemKind::Windows, None) => hint(
            Verb::Update,
            format!("{} With nvm, the commands are: nvm install {version}, then nvm use {version}", not_runnable(job)),
        ),
    })
}

/// The removal of one Node.js version. Only offered when nvm keeps another
/// version to switch to, and the default alias does not name this one.
fn remove_action(job: &Job, others: &[String]) -> Action {
    let version = &job.installed;
    let typed = format!("nvm uninstall {}{version}", if job.system == SystemKind::Linux { "v" } else { "" });
    if others.is_empty() {
        return hint(
            Verb::Remove,
            format!(
                "Node.js {version} is the only version nvm keeps, and removing it leaves no node on PATH. Install \
                 another version first; then the command is: {typed}"
            ),
        );
    }
    if job.moves_default {
        return hint(
            Verb::Remove,
            format!(
                "Node.js {version} is nvm's default version. Choose another first (nvm alias default {}); then the \
                 command is: {typed}",
                others[others.len() - 1]
            ),
        );
    }
    match (job.system, &job.program) {
        (SystemKind::Linux, Some(bash)) => {
            through_bash(Verb::Remove, bash, UNINSTALL, &[&job.root, &format!("v{version}")], typed)
        }
        (SystemKind::Windows, Some(nvm)) => Action {
            verb: Verb::Remove,
            how: How::Run,
            command: vec![nvm.clone(), "uninstall".to_string(), version.clone()],
            text: None,
            display: None,
        },
        _ => hint(Verb::Remove, format!("{} With nvm, the command is: {typed}", not_runnable(job))),
    }
}

/// One release of `index.tab`: its version without the `v`, and its LTS
/// name, or None.
fn releases(index: &str) -> Vec<(&str, Option<&str>)> {
    let mut lines = index.lines();
    let Some(header) = lines.next() else { return Vec::new() };
    let columns: Vec<&str> = header.split('\t').map(str::trim).collect();
    let (Some(at_version), Some(at_lts)) =
        (columns.iter().position(|name| *name == "version"), columns.iter().position(|name| *name == "lts"))
    else {
        return Vec::new();
    };
    lines
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
            let version = fields.get(at_version)?.strip_prefix('v')?;
            let lts = fields.get(at_lts).copied().filter(|lts| !lts.is_empty() && *lts != "-");
            Some((version, lts))
        })
        .collect()
}

/// The numbers of a release version, for comparing: None for a pre-release
/// (`-rc.1`, `-nightly...`).
fn numbers(version: &str) -> Option<Vec<u64>> {
    if version.contains('-') {
        return None;
    }
    version.split('.').map(|part| part.parse().ok()).collect()
}

/// The newest release on a channel.
fn newest<'a>(index: &'a str, channel: &Channel) -> Option<&'a str> {
    releases(index)
        .into_iter()
        .filter(|(version, lts)| match channel {
            Channel::LtsAny => lts.is_some(),
            Channel::LtsName(name) => lts.is_some_and(|lts| lts.eq_ignore_ascii_case(name)),
            Channel::LatestStable => true,
            Channel::Major(major) => major_of(version) == Some(*major),
        })
        .filter_map(|(version, _)| Some((numbers(version)?, version)))
        .max()
        .map(|(_, version)| version)
}

/// Reads the newest Node.js release on the install's channel, and the update
/// to it when the update needs the exact version.
pub fn check_latest(sys: &dyn System, job: &Job) -> (Latest, Vec<Evidence>, Option<Action>) {
    let answer = match sys.web_get(INDEX, LIMIT, true) {
        Ok(answer) => answer,
        Err(error) => return (latest::not_reached(INDEX, error), Vec::new(), None),
    };
    if let Some(refused) = latest::refused(INDEX, &answer) {
        return (refused, Vec::new(), None);
    }
    let label = job.channel.label();
    let (mut latest, evidence, update) = match newest(&answer.body, &job.channel) {
        Some(version) => {
            let evidence = vec![Evidence::new("latest version", version, format!("from {INDEX}"))];
            (Latest::read(version), evidence, update_to(job, version))
        }
        None => (Latest::cannot_tell(format!("nodejs.org lists no Node.js release on {label}")), Vec::new(), None),
    };
    latest.source = Some("nodejs.org".to_string());
    latest.channel = Some(label);
    (latest, evidence, update)
}

/// After an update on Linux: puts the new version's `bin` folder at the
/// front of PATH, so that muster reads the row from it. Returns where the
/// row's command is now. Shells that are open keep the old version.
pub fn after_update(sys: &dyn System, item: &Item) -> Option<String> {
    let kind = sys.kind();
    if kind != SystemKind::Linux || item.install.kind != InstallKind::Nvm {
        return None;
    }
    let version = item.latest.version.as_deref().filter(|version| is_safe_token(version))?;
    let root = item.install.prefix.as_deref()?;
    let bin = kind.join(root, &format!("versions/node/v{version}/bin"));
    if !sys.info(&bin).is_ok_and(|info| info.kind != FileKind::File) {
        return None;
    }
    sys.prepend_path(&bin);
    Some(kind.join(&bin, &kind.file_name(&item.paths.found)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX_TAB: &str = "version\tdate\tfiles\tnpm\tv8\tuv\tzlib\topenssl\tmodules\tlts\tsecurity\n\
        v27.0.0-rc.1\t2026-12-09\tlinux-x64\t12.2.3\t15.6\t1.52.1\t1.4\t4.1.1\t153\t-\t-\n\
        v26.15.0\t2026-12-07\tlinux-x64\t11.21.3\t14.6\t1.52.1\t1.4\t3.5.10\t147\tLithium\ttrue\n\
        v26.9.0\t2026-09-16\tlinux-x64\t11.19.1\t14.6\t1.52.1\t1.4\t3.5.8\t147\t-\t-\n\
        v25.9.0\t2026-03-31\tlinux-x64\t11.12.1\t14.1\t1.51.0\t1.3.1\t3.5.5\t141\t-\t-\n\
        v24.12.0\t2026-11-11\tlinux-x64\t11.6.2\t13.6\t1.51.0\t1.3.1\t3.5.4\t137\tKrypton\t-\n\
        v24.9.0\t2026-06-02\tlinux-x64\t11.6.0\t13.6\t1.51.0\t1.3.1\t3.5.4\t137\tKrypton\t-\n\
        v22.21.1\t2026-10-28\tlinux-x64\t10.9.4\t12.4\t1.51.0\t1.3.1\t3.5.4\t127\tJod\t-\n\
        v22.9.0\t2025-09-17\tlinux-x64\t10.8.3\t12.4\t1.48.0\t1.3.0\t3.0.13\t127\t-\t-\n";

    fn job(channel: Channel, exact: bool, system: SystemKind, program: Option<&str>) -> Job {
        Job {
            channel,
            installed: "26.1.0".to_string(),
            root: "/home/sam/.nvm".to_string(),
            system,
            program: program.map(str::to_string),
            exact,
            moves_default: false,
        }
    }

    #[test]
    fn reads_the_channel_of_the_default_alias() {
        assert_eq!(Channel::from_alias("lts/*\n"), Some(Channel::LtsAny));
        assert_eq!(Channel::from_alias("--lts"), Some(Channel::LtsAny));
        assert_eq!(Channel::from_alias("lts/Jod"), Some(Channel::LtsName("jod".into())));
        assert_eq!(Channel::from_alias("node"), Some(Channel::LatestStable));
        assert_eq!(Channel::from_alias("stable"), Some(Channel::LatestStable));
        assert_eq!(Channel::from_alias("22"), Some(Channel::Major(22)));
        assert_eq!(Channel::from_alias("v22"), Some(Channel::Major(22)));
        for exact in ["v26.13.0", "26.1", "", "lts/", "lts/a b", "system"] {
            assert_eq!(Channel::from_alias(exact), None, "{exact:?}");
        }
        let labels: Vec<String> =
            [Channel::LtsAny, Channel::LtsName("jod".into()), Channel::LatestStable, Channel::Major(22)]
                .iter()
                .map(Channel::label)
                .collect();
        assert_eq!(labels, ["lts/*", "lts/jod", "node", "v22"]);
    }

    #[test]
    fn the_newest_release_follows_the_channel_and_skips_pre_releases() {
        assert_eq!(newest(INDEX_TAB, &Channel::LtsAny), Some("26.15.0"));
        assert_eq!(newest(INDEX_TAB, &Channel::LtsName("jod".into())), Some("22.21.1"));
        assert_eq!(newest(INDEX_TAB, &Channel::LtsName("krypton".into())), Some("24.12.0"));
        assert_eq!(newest(INDEX_TAB, &Channel::LtsName("argon".into())), None);
        assert_eq!(newest(INDEX_TAB, &Channel::LatestStable), Some("26.15.0"), "27.0.0-rc.1 is a pre-release");
        assert_eq!(newest(INDEX_TAB, &Channel::Major(25)), Some("25.9.0"));
        assert_eq!(newest(INDEX_TAB, &Channel::Major(22)), Some("22.21.1"), "numbers compare as numbers");
        assert_eq!(newest(INDEX_TAB, &Channel::Major(20)), None);
        assert_eq!(newest("", &Channel::LtsAny), None);
        assert_eq!(newest("no header here\nv1.0.0\n", &Channel::LtsAny), None);
    }

    #[test]
    fn nvm_runs_through_bash_with_its_values_as_arguments() {
        let bash = Some("/usr/bin/bash");
        let lts = provisional_update(&job(Channel::LtsAny, false, SystemKind::Linux, bash));
        assert_eq!(lts.command, ["/usr/bin/bash", "-c", LTS, "--", "/home/sam/.nvm", "v26.1.0"].map(str::to_string));
        assert_eq!(lts.short_command().as_deref(), Some("nvm install --lts --reinstall-packages-from=v26.1.0"));
        let named = provisional_update(&job(Channel::LtsName("jod".into()), false, SystemKind::Linux, bash));
        assert_eq!(&named.command[2..], [LTS_NAMED, "--", "/home/sam/.nvm", "jod", "v26.1.0"]);
        let major = provisional_update(&job(Channel::Major(26), false, SystemKind::Linux, bash));
        assert_eq!(major.short_command().as_deref(), Some("nvm install 26 --reinstall-packages-from=v26.1.0"));
        let node = provisional_update(&job(Channel::LatestStable, false, SystemKind::Linux, bash));
        assert_eq!(&node.command[4..], ["/home/sam/.nvm", "node", "v26.1.0"]);
        for script in [LTS, LTS_NAMED, INSTALL, INSTALL_DEFAULT, UNINSTALL] {
            assert!(!script.contains("26") && !script.contains("/home"), "{script}");
        }

        // An exact version waits for the check, then goes to that version.
        let mut pinned = job(Channel::Major(26), true, SystemKind::Linux, bash);
        assert_eq!(provisional_update(&pinned).how, How::Hint);
        let update = update_to(&pinned, "26.15.0").expect("an update");
        assert_eq!(&update.command[2..], [INSTALL, "--", "/home/sam/.nvm", "v26.15.0", "v26.1.0"]);
        pinned.moves_default = true;
        let update = update_to(&pinned, "26.15.0").expect("an update");
        assert_eq!(
            update.short_command().as_deref(),
            Some("nvm install v26.15.0 --reinstall-packages-from=v26.1.0 && nvm alias default v26.15.0")
        );
        assert_eq!(update_to(&pinned, "26; rm -rf ~"), None);
        let current = update_to(&pinned, "26.1.0").expect("a hint");
        assert_eq!(
            current.text.as_deref(),
            Some("Node.js 26.1.0 is the newest v26 release. There is nothing to update.")
        );
        assert_eq!(update_to(&job(Channel::LtsAny, false, SystemKind::Linux, bash), "26.15.0"), None, "not needed");

        // Without nvm.sh the command is only shown.
        let shown = provisional_update(&job(Channel::LtsAny, false, SystemKind::Linux, None));
        assert_eq!(shown.how, How::Hint);
        assert!(
            shown
                .text
                .as_deref()
                .is_some_and(|text| text.ends_with("nvm install --lts --reinstall-packages-from=v26.1.0"))
        );
    }

    #[test]
    fn nvm_windows_installs_the_exact_version() {
        let nvm = r"C:\Users\sam\AppData\Local\nvm\nvm.exe";
        let windows = job(Channel::Major(26), true, SystemKind::Windows, Some(nvm));
        let update = update_to(&windows, "26.15.0").expect("an update");
        assert_eq!(update.command, [nvm, "install", "26.15.0"]);
        assert_eq!(update.short_command().as_deref(), Some("nvm install 26.15.0"));
        let remove = remove_action(&windows, &["v24.12.0".to_string()]);
        assert_eq!(remove.command, [nvm, "uninstall", "26.1.0"]);
    }

    #[test]
    fn the_only_or_default_version_is_not_removed() {
        let bash = Some("/usr/bin/bash");
        let only = remove_action(&job(Channel::LtsAny, false, SystemKind::Linux, bash), &[]);
        assert_eq!(only.how, How::Hint);
        let mut default = job(Channel::Major(26), true, SystemKind::Linux, bash);
        default.moves_default = true;
        let hinted = remove_action(&default, &["v24.12.0".to_string()]);
        assert!(hinted.text.as_deref().is_some_and(|text| text.contains("nvm alias default v24.12.0")), "{hinted:?}");
        let removed = remove_action(&job(Channel::LtsAny, false, SystemKind::Linux, bash), &["v24.12.0".to_string()]);
        assert_eq!(&removed.command[2..], [UNINSTALL, "--", "/home/sam/.nvm", "v26.1.0"]);
        assert_eq!(removed.short_command().as_deref(), Some("nvm uninstall v26.1.0"));
    }
}
