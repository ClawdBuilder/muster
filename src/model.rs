//! The item: one row of muster's list, with its status, owner and evidence.
//!
//! New kinds of rows, such as skills, are added as kinds. New facts are added
//! as new fields. Neither changes the fields here, so JSON format 1 holds.

use serde::{Deserialize, Serialize};

use crate::platform::SystemKind;

/// The number of the JSON output format.
pub const FORMAT: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Agent,
    Program,
    Skill,
    Script,
    Leftover,
    Unknown,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Agent, Kind::Program, Kind::Skill, Kind::Script, Kind::Leftover, Kind::Unknown];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Agent => "agent",
            Kind::Program => "program",
            Kind::Skill => "skill",
            Kind::Script => "script",
            Kind::Leftover => "leftover",
            Kind::Unknown => "unknown",
        }
    }

    /// The heading of this kind's group in the list.
    pub fn heading(self) -> &'static str {
        match self {
            Kind::Agent => "Agents",
            Kind::Program => "Programs",
            Kind::Skill => "Skills",
            Kind::Script => "Your scripts",
            Kind::Leftover => "Leftovers",
            Kind::Unknown => "Unknown programs",
        }
    }
}

/// The system an item is on. `wsl` names the WSL distribution when there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemRef {
    pub kind: SystemKind,
    #[serde(default)]
    pub wsl: Option<String>,
}

impl SystemRef {
    pub(crate) fn read(sys: &dyn crate::system::System) -> Self {
        let kind = sys.kind();
        let wsl = (kind == SystemKind::Linux).then(|| sys.env("WSL_DISTRO_NAME")).flatten().filter(|s| !s.is_empty());
        Self { kind, wsl }
    }

    /// `windows`, `linux` or `wsl: Ubuntu`.
    pub fn label(&self) -> String {
        match &self.wsl {
            Some(name) => format!("wsl: {name}"),
            None => self.kind.as_str().to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paths {
    /// The path found on PATH.
    pub found: String,
    /// The real file after following links.
    pub real: String,
    /// Other files of the same item: launchers beside it, or other names that
    /// lead to the same file.
    #[serde(default)]
    pub also: Vec<String>,
    /// An earlier file on PATH with the same name. That file runs, not this one.
    #[serde(default)]
    pub shadowed_by: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFacts {
    pub size: u64,
    /// Last change, as `2026-12-03T10:00:00Z`.
    #[serde(default)]
    pub modified: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallKind {
    /// A single file.
    File,
    /// An npm global package.
    Npm,
    /// The program's own managed folder.
    Folder,
    /// A git checkout.
    Git,
    /// A tool in mise's global config.
    Mise,
    /// A tool installed with `uv tool install`.
    UvTool,
    /// A crate installed with `cargo install`.
    Cargo,
    /// A candidate installed with SDKMAN, such as Java or Gradle.
    Sdkman,
    /// A Node.js version installed with nvm.
    Nvm,
    /// The Rust toolchain rustup installed.
    Rustup,
    #[default]
    Unknown,
}

impl InstallKind {
    pub fn label(self) -> &'static str {
        match self {
            InstallKind::File => "single file",
            InstallKind::Npm => "npm global package",
            InstallKind::Folder => "its own folder",
            InstallKind::Git => "git checkout",
            InstallKind::Mise => "mise tool",
            InstallKind::UvTool => "uv tool",
            InstallKind::Cargo => "cargo crate",
            InstallKind::Sdkman => "SDKMAN candidate",
            InstallKind::Nvm => "nvm Node.js",
            InstallKind::Rustup => "rustup toolchain",
            InstallKind::Unknown => "not known",
        }
    }

    /// The manager whose command updates and removes this install, when
    /// muster runs one.
    pub fn manager(self) -> Option<&'static str> {
        match self {
            InstallKind::Npm => Some("npm"),
            InstallKind::Mise => Some("mise"),
            InstallKind::UvTool => Some("uv"),
            InstallKind::Cargo => Some("cargo"),
            InstallKind::Sdkman => Some("sdkman"),
            InstallKind::Nvm => Some("nvm"),
            InstallKind::Rustup => Some("rustup"),
            InstallKind::File | InstallKind::Folder | InstallKind::Git | InstallKind::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Install {
    pub kind: InstallKind,
    /// The package as its manager names it: the npm package, the mise tool,
    /// the Python package of a uv tool, or the crate.
    #[serde(default)]
    pub package: Option<String>,
    /// The npm folder the package is installed under.
    #[serde(default)]
    pub prefix: Option<String>,
    /// The version the manager's config asks for, such as `latest` or `3`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested: Option<String>,
}

/// What manages an item. An item has exactly one owner.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Owner {
    /// It has its own updater.
    Itself,
    Npm,
    /// Another manager, named.
    Manager {
        id: String,
        name: String,
    },
    /// The user's own script.
    User,
    /// Copied by hand; nothing manages it.
    Nobody,
    #[default]
    Unknown,
}

impl Owner {
    pub fn label(&self) -> String {
        match self {
            Owner::Itself => "itself".to_string(),
            Owner::Npm => "npm".to_string(),
            Owner::Manager { name, .. } => name.clone(),
            Owner::User => "you".to_string(),
            Owner::Nobody => "nobody".to_string(),
            Owner::Unknown => "unknown".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstalledState {
    Read,
    /// Not read yet.
    Pending,
    CannotTell,
    /// The name leads to something that cannot run here.
    Broken,
    /// Nothing to read: a script, a leftover, an unidentified file.
    #[default]
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub state: InstalledState,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

impl Installed {
    pub fn read(version: impl Into<String>) -> Installed {
        Installed { state: InstalledState::Read, version: Some(version.into()), reason: None }
    }
    pub fn pending() -> Installed {
        Installed { state: InstalledState::Pending, version: None, reason: None }
    }
    pub fn cannot_tell(reason: impl Into<String>) -> Installed {
        Installed { state: InstalledState::CannotTell, version: None, reason: Some(reason.into()) }
    }
    pub fn broken(reason: impl Into<String>) -> Installed {
        Installed { state: InstalledState::Broken, version: None, reason: Some(reason.into()) }
    }
    pub fn none() -> Installed {
        Installed::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LatestState {
    Read,
    /// Not read yet.
    Pending,
    /// muster did not finish the check.
    NotChecked,
    /// The check ran and its answer does not decide it.
    CannotTell,
    /// Nobody publishes a latest version for this item.
    NoSource,
    /// Nothing to check: the row has no version.
    #[default]
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Latest {
    pub state: LatestState,
    #[serde(default)]
    pub version: Option<String>,
    /// The publisher's channel the version was read from.
    #[serde(default)]
    pub channel: Option<String>,
    /// Where it was read from.
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

impl Latest {
    pub fn none() -> Latest {
        Latest::default()
    }
    pub fn pending() -> Latest {
        Latest { state: LatestState::Pending, ..Latest::default() }
    }
    pub fn no_source() -> Latest {
        Latest { state: LatestState::NoSource, ..Latest::default() }
    }
    pub fn read(version: impl Into<String>) -> Latest {
        Latest { state: LatestState::Read, version: Some(version.into()), ..Latest::default() }
    }
    pub fn not_checked(reason: impl Into<String>) -> Latest {
        Latest { state: LatestState::NotChecked, reason: Some(reason.into()), ..Latest::default() }
    }
    pub fn cannot_tell(reason: impl Into<String>) -> Latest {
        Latest { state: LatestState::CannotTell, reason: Some(reason.into()), ..Latest::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StatusWord {
    #[serde(rename = "current")]
    Current,
    #[serde(rename = "update available")]
    UpdateAvailable,
    #[serde(rename = "not checked")]
    NotChecked,
    #[serde(rename = "cannot tell")]
    CannotTell,
    #[serde(rename = "broken")]
    Broken,
    #[default]
    #[serde(rename = "no version")]
    NoVersion,
}

impl StatusWord {
    pub const ALL: [StatusWord; 6] = [
        StatusWord::Current,
        StatusWord::UpdateAvailable,
        StatusWord::NotChecked,
        StatusWord::CannotTell,
        StatusWord::Broken,
        StatusWord::NoVersion,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            StatusWord::Current => "current",
            StatusWord::UpdateAvailable => "update available",
            StatusWord::NotChecked => "not checked",
            StatusWord::CannotTell => "cannot tell",
            StatusWord::Broken => "broken",
            StatusWord::NoVersion => "no version",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub word: StatusWord,
    /// The reason, in plain words. Empty when the word says it all.
    #[serde(default)]
    pub reason: String,
}

impl Status {
    fn new(word: StatusWord, reason: impl Into<String>) -> Status {
        Status { word, reason: reason.into() }
    }
}

/// One fact and how muster learned it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub fact: String,
    pub value: String,
    pub source: String,
}

impl Evidence {
    pub fn new(fact: impl Into<String>, value: impl Into<String>, source: impl Into<String>) -> Evidence {
        Evidence { fact: fact.into(), value: value.into(), source: source.into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verb {
    Update,
    Remove,
    /// Hand a program copied by hand to a manager: the manager installs the
    /// same tool, and the hand copy goes to the restore folder.
    Adopt,
    /// Reinstall eligible npm globals on the active nvm version.
    Migrate,
}

impl Verb {
    pub fn as_str(self) -> &'static str {
        match self {
            Verb::Update => "update",
            Verb::Remove => "remove",
            Verb::Adopt => "adopt",
            Verb::Migrate => "migrate",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// muster runs `command` after the user confirms.
    Run,
    /// muster moves the file to its restore folder after the user confirms.
    MoveAside,
    /// muster deletes the file after the user confirms. Only for a leftover
    /// of an update.
    Delete,
    /// muster only shows `text`; the user acts.
    Hint,
    /// muster runs `command`, which has a manager install the program,
    /// checks that the manager's copy starts, and only then moves the hand
    /// copy to its restore folder.
    Adopt,
}

/// What muster offers for a row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub verb: Verb,
    pub how: How,
    /// The program's full path, then its arguments. Empty unless `how` is `run`.
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub text: Option<String>,
    /// The command as the user would type it, when `command` runs it
    /// through a shell: `sdk install java 21.0.13.1+2-tem` in place of
    /// `bash -c "source ..." -- ...`. Left out of the JSON otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
}

impl Action {
    /// The command as the user would type it: the program's name, not its
    /// full path, then the arguments. A command run through a shell shows
    /// the command the shell runs.
    pub fn short_command(&self) -> Option<String> {
        if let Some(display) = &self.display {
            return Some(display.clone());
        }
        let (program, args) = self.command.split_first()?;
        let name = program.rsplit(['\\', '/']).next().unwrap_or(program);
        let lower = name.to_lowercase();
        let name = [".exe", ".cmd", ".bat"]
            .iter()
            .find_map(|ext| lower.strip_suffix(ext).map(|stem| &name[..stem.len()]))
            .unwrap_or(name);
        Some(join_command(std::iter::once(name).chain(args.iter().map(String::as_str))))
    }

    /// The command with the program's full path.
    pub fn full_command(&self) -> Option<String> {
        (!self.command.is_empty()).then(|| join_command(self.command.iter().map(String::as_str)))
    }
}

fn join_command<'a>(parts: impl Iterator<Item = &'a str>) -> String {
    parts
        .map(|part| if part.is_empty() || part.contains(' ') { format!("\"{part}\"") } else { part.to_string() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A row the user holds: muster still reads its versions, and does not offer
/// to update it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// Why, in the user's words.
    #[serde(default)]
    pub reason: Option<String>,
    /// The installed version when it was held.
    #[serde(default)]
    pub version: Option<String>,
    /// When it was held, as `2026-12-10T18:00:00Z`.
    #[serde(default)]
    pub since: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// System, kind, name and the path found on PATH, joined. Stable between runs.
    pub id: String,
    pub kind: Kind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<crate::skills::Skill>,
    /// The catalog entry that identified this item.
    #[serde(default)]
    pub catalog: Option<String>,
    /// The catalog entries whose name matches, when no other sign confirmed
    /// one of them.
    #[serde(default)]
    pub likely: Vec<String>,
    pub system: SystemRef,
    pub paths: Paths,
    #[serde(default)]
    pub file: FileFacts,
    #[serde(default)]
    pub install: Install,
    #[serde(default)]
    pub owner: Owner,
    #[serde(default)]
    pub installed: Installed,
    #[serde(default)]
    pub latest: Latest,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Set when the user holds the row. Left out of the JSON otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Hold>,
}

impl Item {
    pub fn action(&self, verb: Verb) -> Option<&Action> {
        self.actions.iter().find(|action| action.verb == verb)
    }

    /// True when the user holds the row.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// Works out the status from the installed and latest readings. Call it
    /// after either changes.
    pub fn refresh_status(&mut self) {
        // Skills compare entire folders, not program version strings.
        if self.skill.is_some() {
            return;
        }
        let mut status = status_of(&self.installed, &self.latest);
        match status.word {
            // The reason of a row without a version says what the row is. It
            // was set when the row was sorted into its group.
            StatusWord::NoVersion if !self.status.reason.is_empty() => {
                status.reason = self.status.reason.clone();
            }
            StatusWord::Current => {
                if let Some(channel) = &self.latest.channel {
                    status.reason = format!("channel: {channel}");
                }
            }
            StatusWord::CannotTell
                if self.latest.state == LatestState::NoSource && self.installed.state == InstalledState::Read =>
            {
                let own = self.action(Verb::Update).filter(|action| action.how == How::Run);
                if let Some(command) = own.and_then(Action::short_command) {
                    status.reason = format!("{}; update with `{command}`", status.reason);
                }
            }
            _ => {}
        }
        self.status = status;
    }
}

/// Removes the `v` some publishers put before a version.
pub fn tidy_version(version: &str) -> &str {
    let version = version.trim();
    match version.strip_prefix(['v', 'V']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
        _ => version,
    }
}

/// The whole comparison rule.
///
/// Versions are compared, not sorted: the latest version is the one the
/// publisher names on the user's channel. Equal gives `current`. Different
/// gives `update available`, unless both parse as versions and the installed
/// one is higher, which gives `cannot tell`.
pub fn status_of(installed: &Installed, latest: &Latest) -> Status {
    let reason = |text: &Option<String>, fallback: &str| text.clone().unwrap_or_else(|| fallback.to_string());
    let have = match installed.state {
        InstalledState::Broken => {
            return Status::new(StatusWord::Broken, reason(&installed.reason, "it cannot run here"));
        }
        InstalledState::None => return Status::new(StatusWord::NoVersion, ""),
        InstalledState::Pending => return Status::new(StatusWord::NotChecked, "reading the installed version"),
        InstalledState::CannotTell => {
            return Status::new(
                StatusWord::CannotTell,
                reason(&installed.reason, "the installed version could not be read"),
            );
        }
        InstalledState::Read => installed.version.as_deref().unwrap_or_default(),
    };
    let published = match latest.state {
        LatestState::Pending => return Status::new(StatusWord::NotChecked, "checking"),
        LatestState::NotChecked => {
            return Status::new(StatusWord::NotChecked, reason(&latest.reason, "the check did not finish"));
        }
        LatestState::CannotTell => {
            return Status::new(StatusWord::CannotTell, reason(&latest.reason, "the latest version could not be read"));
        }
        LatestState::NoSource | LatestState::None => {
            return Status::new(StatusWord::CannotTell, "no published latest version");
        }
        LatestState::Read => latest.version.as_deref().unwrap_or_default(),
    };
    let (have, published) = (tidy_version(have), tidy_version(published));
    if have == published {
        return Status::new(StatusWord::Current, "");
    }
    if let (Ok(have_parsed), Ok(published_parsed)) = (semver::Version::parse(have), semver::Version::parse(published))
        && have_parsed > published_parsed
    {
        return Status::new(
            StatusWord::CannotTell,
            format!("installed {have} is newer than the published {published}"),
        );
    }
    Status::new(StatusWord::UpdateAvailable, format!("{have} to {published}"))
}

/// A remark about the machine or the run that belongs to no single row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// A short fixed word for programs that read the JSON.
    pub code: String,
    pub text: String,
}

impl Note {
    pub fn new(code: &str, text: impl Into<String>) -> Note {
        Note { code: code.to_string(), text: text.into() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub items: usize,
    pub current: usize,
    pub update_available: usize,
    pub not_checked: usize,
    pub cannot_tell: usize,
    pub broken: usize,
    pub no_version: usize,
    /// True only when there is at least one row with a version and every such
    /// row that is not held is current.
    pub all_current: bool,
    /// How many rows the user holds. Each is also counted under its status.
    /// Left out of the JSON when no row is held.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub held: usize,
    /// The held rows of each status, in the order of [`StatusWord::ALL`].
    /// Only for [`Summary::line`].
    #[serde(skip)]
    held_by_word: [usize; 6],
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

/// The place of a status word in [`StatusWord::ALL`].
fn word_index(word: StatusWord) -> usize {
    StatusWord::ALL.iter().position(|known| *known == word).unwrap_or_default()
}

impl Summary {
    pub fn of(items: &[Item]) -> Summary {
        let mut summary = Summary { items: items.len(), ..Summary::default() };
        for item in items {
            let word = item.status.word;
            match word {
                StatusWord::Current => summary.current += 1,
                StatusWord::UpdateAvailable => summary.update_available += 1,
                StatusWord::NotChecked => summary.not_checked += 1,
                StatusWord::CannotTell => summary.cannot_tell += 1,
                StatusWord::Broken => summary.broken += 1,
                StatusWord::NoVersion => summary.no_version += 1,
            }
            if item.is_held() {
                summary.held += 1;
                summary.held_by_word[word_index(word)] += 1;
            }
        }
        // A held row counts as settled: the user chose to keep its version.
        let versioned = summary.items - summary.no_version;
        let held_current = summary.held_by_word[word_index(StatusWord::Current)];
        summary.all_current = versioned > 0 && summary.current - held_current == versioned - summary.held_versioned();
        summary
    }

    /// The held rows that have a version.
    fn held_versioned(&self) -> usize {
        self.held - self.held_by_word[word_index(StatusWord::NoVersion)]
    }

    pub fn count(&self, word: StatusWord) -> usize {
        match word {
            StatusWord::Current => self.current,
            StatusWord::UpdateAvailable => self.update_available,
            StatusWord::NotChecked => self.not_checked,
            StatusWord::CannotTell => self.cannot_tell,
            StatusWord::Broken => self.broken,
            StatusWord::NoVersion => self.no_version,
        }
    }

    /// The summary in one line. It says "all current" only when every row
    /// with a version is current.
    pub fn line(&self) -> String {
        let rows = |count: usize| if count == 1 { "1 row".to_string() } else { format!("{count} rows") };
        if self.items == 0 {
            return "No rows.".to_string();
        }
        if self.all_current {
            let versioned = self.items - self.no_version;
            let others = match self.no_version {
                0 => String::new(),
                1 => " 1 other row has no version.".to_string(),
                count => format!(" {count} other rows have no version."),
            };
            let all = match (versioned, self.held_versioned()) {
                (1, 0) => "The 1 row with a version is current.".to_string(),
                (1, _) => "The 1 row with a version is held.".to_string(),
                (_, 0) => format!("All {versioned} rows with a version are current."),
                (_, held) => format!("All {versioned} rows with a version are current or held ({held} held)."),
            };
            return format!("{all}{others}");
        }
        // A held row is counted as held and not under its status, so that an
        // update the user chose not to take does not read as one to do.
        let mut counts: Vec<String> = StatusWord::ALL
            .iter()
            .map(|word| (word, self.count(*word) - self.held_by_word[word_index(*word)]))
            .filter(|(_, count)| *count > 0)
            .map(|(word, count)| format!("{count} {}", word.as_str()))
            .collect();
        if self.held > 0 {
            counts.push(format!("{} held", self.held));
        }
        format!("{}: {}.", rows(self.items), counts.join(", "))
    }
}

/// Everything one run found. This is also the JSON output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub format: u32,
    pub system: SystemRef,
    pub items: Vec<Item>,
    pub notes: Vec<Note>,
    pub summary: Summary,
}

impl Report {
    pub fn new(system: SystemRef, items: Vec<Item>, notes: Vec<Note>) -> Report {
        let summary = Summary::of(&items);
        Report { format: FORMAT, system, items, notes, summary }
    }

    pub fn refresh_summary(&mut self) {
        self.summary = Summary::of(&self.items);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(installed: &str, latest: &str) -> StatusWord {
        status_of(&Installed::read(installed), &Latest::read(latest)).word
    }

    #[test]
    fn compares_versions_without_sorting_them() {
        assert_eq!(word("2.1.334", "2.1.334"), StatusWord::Current);
        assert_eq!(word("0.23.6", "v0.23.6"), StatusWord::Current);
        assert_eq!(word("0.166.0", "0.173.0"), StatusWord::UpdateAvailable);
        assert_eq!(word("0.173.0", "0.166.0"), StatusWord::CannotTell);
        // Not versions in the strict sense: only equal or different can be said.
        assert_eq!(word("3.9.0.2", "3.9.0.1"), StatusWord::UpdateAvailable);
        assert_eq!(word("2026.11.03", "2026.11.03"), StatusWord::Current);
    }

    #[test]
    fn a_missing_reading_is_never_current() {
        let read = Installed::read("1.0.0");
        assert_eq!(status_of(&read, &Latest::not_checked("offline")).word, StatusWord::NotChecked);
        assert_eq!(status_of(&read, &Latest::no_source()).word, StatusWord::CannotTell);
        assert_eq!(status_of(&read, &Latest::pending()).word, StatusWord::NotChecked);
        assert_eq!(status_of(&Installed::broken("x"), &Latest::read("1.0.0")).word, StatusWord::Broken);
        assert_eq!(status_of(&Installed::none(), &Latest::none()).word, StatusWord::NoVersion);
        assert_eq!(status_of(&Installed::cannot_tell("x"), &Latest::read("1.0.0")).word, StatusWord::CannotTell);
    }

    #[test]
    fn shows_commands_the_way_they_are_typed() {
        let action = Action {
            verb: Verb::Update,
            how: How::Run,
            command: vec![
                r"C:\Program Files\nodejs\npm.cmd".into(),
                "install".into(),
                "-g".into(),
                "@openai/codex@latest".into(),
            ],
            text: None,
            display: None,
        };
        assert_eq!(action.short_command().as_deref(), Some("npm install -g @openai/codex@latest"));
        assert_eq!(
            action.full_command().as_deref(),
            Some(r#""C:\Program Files\nodejs\npm.cmd" install -g @openai/codex@latest"#)
        );
    }

    #[test]
    fn a_command_run_through_a_shell_shows_the_command_it_runs() {
        let action = Action {
            verb: Verb::Update,
            how: How::Run,
            command: vec![
                "/usr/bin/bash".into(),
                "-c".into(),
                r#"source "$1/bin/sdkman-init.sh" && sdk install "$2" "$3""#.into(),
                "--".into(),
                "/home/sam/.sdkman".into(),
                "java".into(),
                "21.0.13.1+2-tem".into(),
            ],
            text: None,
            display: Some("sdk install java 21.0.13.1+2-tem".into()),
        };
        assert_eq!(action.short_command().as_deref(), Some("sdk install java 21.0.13.1+2-tem"));
        assert!(action.full_command().is_some_and(|full| full.starts_with("/usr/bin/bash -c ")));
        let json = serde_json::to_value(&action).expect("JSON");
        assert_eq!(json["display"], "sdk install java 21.0.13.1+2-tem");
        let plain = Action { display: None, ..action };
        assert!(serde_json::to_value(&plain).expect("JSON").get("display").is_none(), "left out when not set");
    }
}
