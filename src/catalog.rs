//! The catalog: what muster knows about agents, programs and managers.
//!
//! The built-in catalog is compiled into the program. The user's own entries
//! are `*.toml` files in muster's settings folder; an entry with the same
//! `id` replaces the built-in one. A catalog decides what muster may run, so
//! it never arrives over the network.

use regex_lite::Regex;
use serde::Deserialize;

use crate::platform::{Dirs, SystemKind};
use crate::system::System;

/// The catalog format this muster reads.
pub const CATALOG_FORMAT: i64 = 1;

const BUILT_IN: [(&str, &str); 3] = [
    ("agents.toml", include_str!("../catalog/agents.toml")),
    ("programs.toml", include_str!("../catalog/programs.toml")),
    ("managers.toml", include_str!("../catalog/managers.toml")),
];

/// The most muster reads of one catalog file.
const FILE_CAP: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntryKind {
    #[default]
    Agent,
    Program,
}

/// How an entry can be installed. One per known way and system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpecKind {
    /// A single file.
    File,
    /// An npm global package.
    Npm,
    /// The program's own managed folder.
    Folder,
    /// A git checkout.
    Git,
}

/// A value that an update command needs and that the program's own settings
/// file holds. muster fills it in only when the file holds exactly one.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueSpec {
    /// What the value is called: "target". In `update` it is written in curly
    /// brackets.
    pub name: String,
    /// The settings file that holds the values.
    pub file: String,
    /// A pattern whose first group is one value. Each match is one value.
    pub pattern: String,
}

impl ValueSpec {
    /// The place in an `update` argument that the value goes to.
    pub fn hole(&self) -> String {
        format!("{{{}}}", self.name)
    }

    pub fn regex(&self) -> Option<Regex> {
        Regex::new(&format!("(?m){}", self.pattern)).ok()
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallSpec {
    pub kind: SpecKind,
    /// The system this way of installing applies to. Both when not given.
    #[serde(default)]
    pub system: Option<SystemKind>,
    /// The npm package name.
    #[serde(default)]
    pub package: Option<String>,
    /// Sign: the place the program's own installer puts it.
    #[serde(default)]
    pub path: Option<String>,
    /// Sign: the file is a link into a folder with this pattern.
    /// `{version}` in the pattern gives the installed version.
    #[serde(default)]
    pub link_into: Option<String>,
    /// Sign: this text is found inside the file.
    #[serde(default)]
    pub contains: Option<String>,
    /// A file that holds the installed version and nothing else.
    #[serde(default)]
    pub version_file: Option<String>,
    /// The arguments that make the program print its version.
    #[serde(default)]
    pub version_args: Option<Vec<String>>,
    /// A pattern whose first group is the version in that output.
    #[serde(default)]
    pub version_pattern: Option<String>,
    /// How many seconds the program gets to print its version, for a program
    /// that is slow to start. 5 when not given.
    #[serde(default)]
    pub version_seconds: Option<u64>,
    /// The arguments of the program's own update command.
    #[serde(default)]
    pub update: Option<Vec<String>>,
    /// A value the update command needs, which the program's own settings
    /// hold: a target, a profile.
    #[serde(default)]
    pub update_value: Option<ValueSpec>,
    /// A line shown with the update, for a program whose update does not
    /// simply fetch the newest release.
    #[serde(default)]
    pub update_note: Option<String>,
    /// Names of files an updater leaves beside the program.
    #[serde(default)]
    pub leftovers: Vec<String>,
    /// Other commands the install puts in the same folder.
    #[serde(default)]
    pub bundled: Vec<String>,
}

impl InstallSpec {
    pub fn applies_to(&self, kind: SystemKind) -> bool {
        self.system.is_none_or(|system| system == kind)
    }
}

/// The longest time an entry may give a program to print its version.
pub const MAX_VERSION_SECONDS: u64 = 30;

/// Used when an install gives arguments and no pattern: the first thing that
/// looks like a version.
pub const DEFAULT_VERSION_PATTERN: &str = r"(\d+\.\d+(?:\.\d+)*(?:[-+][0-9A-Za-z.-]+)?)";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// A tag of an npm package.
    Npm,
    /// A web address that returns only the version.
    Text,
    /// The newest release of a GitHub repository.
    Github,
    /// Nobody publishes a latest version.
    #[default]
    None,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatestSpec {
    pub source: Source,
    #[serde(default)]
    pub package: Option<String>,
    /// Another npm registry, for a private package.
    #[serde(default)]
    pub registry: Option<String>,
    /// The npm tag. "latest" when not given.
    #[serde(default)]
    pub tag: Option<String>,
    /// For `text`. `{channel}` is replaced by the user's channel.
    #[serde(default)]
    pub url: Option<String>,
    /// For `github`: `owner/name`.
    #[serde(default)]
    pub repo: Option<String>,
    /// Text before the version in a release tag, other than `v`.
    #[serde(default)]
    pub tag_prefix: Option<String>,
    /// A JSON settings file that holds the user's channel.
    #[serde(default)]
    pub channel_file: Option<String>,
    #[serde(default)]
    pub channel_key: Option<String>,
    #[serde(default)]
    pub channel_default: Option<String>,
    /// For Concourse `fly`: the `~/.flyrc` that names its targets. With one
    /// server in it, the latest version is the one that server runs, read
    /// from `<api>/api/v1/info`; else the `github` release is read.
    #[serde(default)]
    pub concourse_flyrc: Option<String>,
}

impl LatestSpec {
    pub fn npm_tag(&self) -> &str {
        self.tag.as_deref().unwrap_or("latest")
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub kind: EntryKind,
    /// The command names this entry answers to.
    pub commands: Vec<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    /// The program's id in winget. Used to run `winget upgrade --id <id> --exact`
    /// for a system-wide Windows install or a copy in winget's own folders
    /// (Windows asks for UAC permission for the installer when it needs it),
    /// `winget uninstall` for such a copy, and `winget install` to adopt a
    /// copy made by hand.
    #[serde(default)]
    pub winget: Option<String>,
    /// Folders with the program's settings. Never touched; named when the
    /// program is removed.
    #[serde(default)]
    pub settings: Vec<String>,
    /// The tool's name in mise, such as `gh` or `aqua:cli/cli`. A mise shim
    /// of this tool is shown with the entry's name.
    #[serde(default)]
    pub mise: Option<String>,
    /// The distribution named by a uv tool receipt for this command.
    #[serde(default)]
    pub uv_tool: Option<String>,
    #[serde(default, rename = "install")]
    pub installs: Vec<InstallSpec>,
    pub latest: LatestSpec,
}

impl Entry {
    /// True when the entry names this mise tool, by its full name or by the
    /// last part of it.
    pub fn is_mise_tool(&self, tool: &str) -> bool {
        self.mise.as_deref().is_some_and(|name| name == tool || name == crate::managers::mise::short_name(tool))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerSystem {
    #[serde(default)]
    pub windows: Vec<String>,
    #[serde(default)]
    pub linux: Vec<String>,
}

impl PerSystem {
    pub fn of(&self, kind: SystemKind) -> &[String] {
        match kind {
            SystemKind::Windows => &self.windows,
            SystemKind::Linux => &self.linux,
        }
    }
}

/// Something else that installs programs. Files in its folders are listed as
/// managed by it and are never acted on.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manager {
    pub id: String,
    pub name: String,
    /// PATH folders that belong to this manager.
    #[serde(default)]
    pub folders: PerSystem,
    /// Folders a link leads into when this manager made the link.
    #[serde(default)]
    pub link_into: PerSystem,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileShape {
    #[allow(dead_code)]
    format: i64,
    #[serde(default)]
    agent: Vec<Entry>,
    #[serde(default)]
    program: Vec<Entry>,
    #[serde(default)]
    manager: Vec<Manager>,
    /// Folders owned by the operating system: counted, not listed.
    #[serde(default)]
    system_folders: PerSystem,
}

/// What became of one catalog file.
#[derive(Clone, Debug)]
pub struct FileReport {
    /// The file name for a built-in file, the full path for a user's file.
    pub name: String,
    pub built_in: bool,
    /// Why the file was skipped. None when it was read.
    pub problem: Option<String>,
    pub agents: usize,
    pub programs: usize,
    pub managers: usize,
    /// Ids in this file that replaced earlier entries.
    pub replaced: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub managers: Vec<Manager>,
    pub system_folders: PerSystem,
    pub files: Vec<FileReport>,
}

impl Catalog {
    /// The catalog compiled into the program.
    pub fn built_in() -> Catalog {
        let mut catalog = Catalog::default();
        for (name, text) in BUILT_IN {
            catalog.add_file(name, text, true);
        }
        catalog
    }

    /// The built-in catalog and the user's own files.
    pub fn load(sys: &dyn System, dirs: &Dirs) -> Catalog {
        let mut catalog = Catalog::built_in();
        let Some(folder) = dirs.user_catalog() else {
            return catalog;
        };
        let Ok(mut names) = sys.list(&folder) else {
            return catalog;
        };
        names.sort();
        for name in names.iter().filter(|name| name.to_lowercase().ends_with(".toml")) {
            let path = dirs.kind.join(&folder, name);
            match sys.read(&path, FILE_CAP + 1) {
                Ok(content) if content.len() > FILE_CAP => catalog.skip(&path, "the file is larger than 1 MB"),
                Ok(content) => match String::from_utf8(content) {
                    Ok(text) => catalog.add_file(&path, &text, false),
                    Err(_) => catalog.skip(&path, "the file is not UTF-8 text"),
                },
                Err(error) => catalog.skip(&path, &format!("it could not be read: {error}")),
            }
        }
        catalog
    }

    fn skip(&mut self, name: &str, problem: &str) {
        self.files.push(FileReport {
            name: name.to_string(),
            built_in: false,
            problem: Some(problem.to_string()),
            agents: 0,
            programs: 0,
            managers: 0,
            replaced: Vec::new(),
        });
    }

    /// Adds one file. A file that fails a check is skipped as a whole and the
    /// reason is kept in `files`.
    pub fn add_file(&mut self, name: &str, text: &str, built_in: bool) {
        let mut report = FileReport {
            name: name.to_string(),
            built_in,
            problem: None,
            agents: 0,
            programs: 0,
            managers: 0,
            replaced: Vec::new(),
        };
        match parse_file(text) {
            Err(problem) => report.problem = Some(problem),
            Ok(file) => {
                report.agents = file.agent.len();
                report.programs = file.program.len();
                report.managers = file.manager.len();
                let agents = file.agent.into_iter().map(|entry| Entry { kind: EntryKind::Agent, ..entry });
                let programs = file.program.into_iter().map(|entry| Entry { kind: EntryKind::Program, ..entry });
                for entry in agents.chain(programs) {
                    match self.entries.iter_mut().find(|known| known.id == entry.id) {
                        Some(known) => {
                            report.replaced.push(entry.id.clone());
                            *known = entry;
                        }
                        None => self.entries.push(entry),
                    }
                }
                for manager in file.manager {
                    match self.managers.iter_mut().find(|known| known.id == manager.id) {
                        Some(known) => {
                            report.replaced.push(manager.id.clone());
                            *known = manager;
                        }
                        None => self.managers.push(manager),
                    }
                }
                self.system_folders.windows.extend(file.system_folders.windows);
                self.system_folders.linux.extend(file.system_folders.linux);
            }
        }
        self.files.push(report);
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// The entries that answer to a command name.
    pub fn entries_named(&self, kind: SystemKind, command: &str) -> Vec<&Entry> {
        let wanted = kind.name_key(command);
        self.entries.iter().filter(|entry| entry.commands.iter().any(|name| kind.name_key(name) == wanted)).collect()
    }

    /// Files that were skipped, with the reason.
    pub fn problems(&self) -> Vec<(&str, &str)> {
        self.files
            .iter()
            .filter_map(|file| file.problem.as_deref().map(|problem| (file.name.as_str(), problem)))
            .collect()
    }
}

/// Reads and checks one catalog file. The error says what is wrong.
fn parse_file(text: &str) -> Result<FileShape, String> {
    let raw: toml::Table =
        text.parse().map_err(|error: toml::de::Error| format!("not valid TOML: {}", error.message()))?;
    match raw.get("format") {
        None => return Err("it has no `format` number at the top".to_string()),
        Some(toml::Value::Integer(CATALOG_FORMAT)) => {}
        Some(toml::Value::Integer(other)) if *other > CATALOG_FORMAT => {
            return Err(format!(
                "it has format {other}, and this muster reads format {CATALOG_FORMAT}. A newer muster is needed"
            ));
        }
        Some(other) => return Err(format!("its format is {other}; this muster reads format {CATALOG_FORMAT}")),
    }
    // Say this one plainly: an entry gives arguments, never a line for a shell.
    for group in ["agent", "program"] {
        let entries = raw.get(group).and_then(toml::Value::as_array).into_iter().flatten();
        for entry in entries {
            let id = entry.get("id").and_then(toml::Value::as_str).unwrap_or("?");
            let installs = entry.get("install").and_then(toml::Value::as_array).into_iter().flatten();
            for install in installs {
                for field in ["update", "version_args"] {
                    if install.get(field).is_some_and(toml::Value::is_str) {
                        return Err(format!(
                            "{id}: `{field}` must be a list of arguments, such as [\"--version\"], not a shell line"
                        ));
                    }
                }
            }
        }
    }
    let file: FileShape = toml::from_str(text).map_err(|error| error.message().to_string())?;
    let mut problems = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for entry in file.agent.iter().chain(&file.program) {
        if seen.contains(&entry.id.as_str()) {
            problems.push(format!("the id {} is used twice", entry.id));
        }
        seen.push(&entry.id);
        check_entry(entry, &mut problems);
    }
    let mut seen: Vec<&str> = Vec::new();
    for manager in &file.manager {
        if seen.contains(&manager.id.as_str()) {
            problems.push(format!("the manager id {} is used twice", manager.id));
        }
        seen.push(&manager.id);
        if !is_id(&manager.id) {
            problems.push(format!("the manager id {:?} is not a plain lower-case name", manager.id));
        }
        if manager.name.trim().is_empty() {
            problems.push(format!("{}: the name is empty", manager.id));
        }
    }
    if problems.is_empty() { Ok(file) } else { Err(problems.join("; ")) }
}

fn is_id(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

fn is_plain(text: &str, extra: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

fn is_https(url: &str) -> bool {
    url.starts_with("https://") && url.len() > "https://".len() && !url.contains(char::is_whitespace)
}

fn check_entry(entry: &Entry, problems: &mut Vec<String>) {
    let id = &entry.id;
    let mut problem = |text: String| problems.push(format!("{id}: {text}"));
    if !is_id(id) {
        problem("the id must be a plain lower-case name".to_string());
    }
    if entry.name.trim().is_empty() {
        problem("the name is empty".to_string());
    }
    if entry.commands.is_empty() {
        problem("it names no commands".to_string());
    }
    for command in &entry.commands {
        if !is_plain(command, "._+-") {
            problem(format!("the command {command:?} must be a plain name, not a path or a command line"));
        }
    }
    if let Some(url) = &entry.homepage
        && !is_https(url)
    {
        problem(format!("the homepage {url:?} must be an https address"));
    }
    if let Some(winget) = &entry.winget
        && !is_plain(winget, "._+-")
    {
        problem(format!("the winget id {winget:?} must be a plain id, such as GitHub.cli"));
    }
    if let Some(tool) = &entry.mise
        && !is_mise_tool(tool)
    {
        problem(format!("the mise tool {tool:?} must be a plain tool name, such as gh or aqua:cli/cli"));
    }
    if let Some(package) = &entry.uv_tool
        && !is_plain(package, "._-")
    {
        problem(format!("the uv tool package {package:?} must be a plain package name"));
    }
    if entry.installs.is_empty() && entry.uv_tool.is_none() {
        problem("it has no `install`, so nothing could identify it".to_string());
    }
    for (index, install) in entry.installs.iter().enumerate() {
        let place = format!("install {}", index + 1);
        let has_sign = match install.kind {
            SpecKind::Npm => install.package.is_some(),
            SpecKind::File => install.path.is_some() || install.link_into.is_some() || install.contains.is_some(),
            SpecKind::Folder | SpecKind::Git => install.path.is_some(),
        };
        if !has_sign {
            problem(match install.kind {
                SpecKind::Npm => format!("{place} needs `package`; without it nothing could identify the program"),
                SpecKind::File => {
                    format!("{place} needs a sign that identifies the program: `path`, `link_into` or `contains`")
                }
                SpecKind::Folder | SpecKind::Git => {
                    format!("{place} needs `path`; without it nothing could identify the program")
                }
            });
        }
        if let Some(package) = &install.package
            && !is_package(package)
        {
            problem(format!("{place}: {package:?} is not an npm package name"));
        }
        if install.contains.as_ref().is_some_and(|text| text.len() < 6) {
            problem(format!("{place}: `contains` must be at least 6 characters, or it would match by chance"));
        }
        for (field, args) in [("update", &install.update), ("version_args", &install.version_args)] {
            for arg in args.iter().flatten() {
                if arg.chars().any(char::is_control) {
                    problem(format!("{place}: an argument of `{field}` has a control character"));
                }
            }
        }
        if install.version_seconds.is_some_and(|seconds| !(1..=MAX_VERSION_SECONDS).contains(&seconds)) {
            problem(format!("{place}: `version_seconds` must be from 1 to {MAX_VERSION_SECONDS}"));
        }
        if install.update.as_ref().is_some_and(Vec::is_empty) {
            problem(format!("{place}: `update` is an empty list"));
        }
        if let Some(value) = &install.update_value {
            let hole = value.hole();
            if value.name.is_empty() || !value.name.chars().all(|c| c.is_ascii_lowercase()) {
                problem(format!("{place}: the name of `update_value` must be one lower-case word, such as \"target\""));
            } else if !install.update.iter().flatten().any(|arg| arg.contains(&hole)) {
                problem(format!(
                    "{place}: `update_value` is named {:?}, and no argument of `update` has {hole}",
                    value.name
                ));
            }
            if value.file.trim().is_empty() {
                problem(format!("{place}: `update_value` needs the `file` that holds the value"));
            }
            match Regex::new(&value.pattern) {
                Ok(regex) if regex.captures_len() < 2 => {
                    problem(format!(
                        "{place}: the pattern of `update_value` needs a group in brackets around the value"
                    ));
                }
                Ok(_) => {}
                Err(error) => {
                    problem(format!("{place}: the pattern of `update_value` is not a valid pattern: {error}"));
                }
            }
        }
        if install.update_note.as_ref().is_some_and(|note| note.trim().is_empty() || note.chars().any(char::is_control))
        {
            problem(format!("{place}: `update_note` must be one line of text"));
        }
        if let Some(pattern) = &install.version_pattern {
            match Regex::new(pattern) {
                Ok(regex) if regex.captures_len() < 2 => {
                    problem(format!("{place}: `version_pattern` needs a group in brackets around the version"));
                }
                Ok(_) => {}
                Err(error) => problem(format!("{place}: `version_pattern` is not a valid pattern: {error}")),
            }
        }
        for name in install.leftovers.iter().chain(&install.bundled) {
            if name.contains(['/', '\\']) || name.is_empty() {
                problem(format!("{place}: {name:?} must be a file name, not a path"));
            }
        }
    }
    let latest = &entry.latest;
    match latest.source {
        Source::Npm => match &latest.package {
            Some(package) if is_package(package) => {}
            Some(package) => problem(format!("latest: {package:?} is not an npm package name")),
            None => problem("latest: the npm source needs `package`".to_string()),
        },
        Source::Text => {
            if latest.url.is_none() {
                problem("latest: the text source needs `url`".to_string());
            }
        }
        Source::Github => match &latest.repo {
            Some(repo) if repo.split('/').count() == 2 && repo.split('/').all(|part| is_plain(part, "._-")) => {}
            Some(repo) => problem(format!("latest: {repo:?} must be written as owner/name")),
            None => problem("latest: the github source needs `repo`".to_string()),
        },
        Source::None => {}
    }
    for (field, url) in [("url", &latest.url), ("registry", &latest.registry)] {
        if let Some(url) = url
            && !is_https(url)
        {
            problem(format!("latest: `{field}` must be an https address, and {url:?} is not"));
        }
    }
    if let Some(tag) = &latest.tag
        && !is_plain(tag, "._-")
    {
        problem(format!("latest: {tag:?} is not an npm tag"));
    }
    if latest.channel_file.is_some() != latest.channel_key.is_some() {
        problem("latest: `channel_file` and `channel_key` go together".to_string());
    }
    if let Some(file) = &latest.concourse_flyrc {
        let absolute = file.starts_with('/')
            || file.as_bytes().get(1..3).is_some_and(|rest| rest == b":\\" || rest == b":/")
                && file.as_bytes()[0].is_ascii_alphabetic();
        if file.trim().is_empty() || file.chars().any(char::is_control) || !(file.starts_with("~/") || absolute) {
            problem(format!(
                "latest: `concourse_flyrc` must be a path that starts with ~/ or is absolute, and {file:?} is not"
            ));
        }
    }
    for channel in latest.channel_default.iter() {
        if !is_plain(channel, "._-") {
            problem(format!("latest: {channel:?} is not a channel name"));
        }
    }
}

/// True for a mise tool name that is safe to pass to mise as one argument:
/// letters, digits and `._+-/:@`, not read as an option.
pub fn is_mise_tool(name: &str) -> bool {
    is_plain(name, "._+-/:@") && !name.starts_with('-')
}

/// True for a valid npm package name, plain or scoped.
pub fn is_package(name: &str) -> bool {
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '_'])
            && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-' | '~'))
    };
    match name.strip_prefix('@') {
        Some(scoped) => {
            let mut parts = scoped.split('/');
            matches!((parts.next(), parts.next(), parts.next()), (Some(scope), Some(package), None) if plain(scope) && plain(package))
        }
        None => plain(name),
    }
}
