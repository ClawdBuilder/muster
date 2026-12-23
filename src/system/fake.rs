//! A made-up machine for tests.
//!
//! It answers from recorded facts: a folder tree, a table of program runs and
//! a table of web answers. A run or a web request that was not recorded is an
//! error and is remembered, so a test cannot touch the real machine or the
//! network without failing.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;

use super::{FileInfo, FileKind, ProcessInfo, RunOutput, RunRequest, System, WebAnswer, WebError};
use crate::platform::SystemKind;

/// The change time given to files that do not state one: 2026-09-21.
pub const DEFAULT_MODIFIED: i64 = 1_790_000_000;

#[derive(Clone, Debug)]
enum What {
    File { content: Vec<u8>, size: u64, modified: i64, executable: bool },
    Folder,
    Link { target: String },
}

#[derive(Clone, Debug)]
struct Node {
    path: String,
    what: What,
}

/// One recorded program run.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FakeRun {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    /// The exit code. 0 when not given.
    #[serde(default)]
    pub exit: i32,
    /// The program cannot be started, with this message.
    #[serde(default)]
    pub fails: Option<String>,
    #[serde(default)]
    pub times_out: bool,
    /// Files the run leaves behind, to stand in for what an updater does.
    #[serde(default)]
    pub writes: Vec<FakeWrite>,
    #[serde(default)]
    pub removes: Vec<String>,
    /// Links the run leaves behind, in place of whatever was there: what a
    /// manager does when it switches its current version.
    #[serde(default)]
    pub links: Vec<FakeLink>,
    /// Answers that hold from this run on, in place of the recorded ones:
    /// what an updater changes about later runs.
    #[serde(default)]
    pub then: Vec<FakeRun>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FakeWrite {
    pub path: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FakeLink {
    pub path: String,
    pub target: String,
}

/// One recorded web answer.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FakeWeb {
    pub url: String,
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub location: Option<String>,
    /// "offline", "timeout", or any other text for another failure.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SystemFile {
    kind: SystemKind,
    #[serde(default)]
    now: Option<i64>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    read_only: Vec<String>,
    #[serde(default)]
    entry: Vec<EntryLine>,
    #[serde(default)]
    process: Vec<ProcessLine>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryLine {
    path: String,
    #[serde(default)]
    link: Option<String>,
    #[serde(default)]
    folder: bool,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    modified: Option<i64>,
    #[serde(default)]
    executable: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessLine {
    pid: u32,
    exe: String,
    #[serde(default)]
    command_line: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunsFile {
    #[serde(default)]
    run: Vec<FakeRun>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WebFile {
    #[serde(default)]
    web: Vec<FakeWeb>,
}

#[derive(Default)]
struct State {
    nodes: BTreeMap<String, Node>,
    folder_ids: BTreeMap<String, usize>,
    next_id: usize,
    fail_publication: Option<String>,
    ran: Vec<String>,
    fetched: Vec<String>,
    unanswered: Vec<String>,
    /// Answers that earlier runs put in place of the recorded ones.
    later: Vec<FakeRun>,
    /// Folders put in front of PATH by `prepend_path`, the first first.
    path_front: Vec<String>,
    /// The user's own Path on Windows, as `add_user_path` left it.
    user_path: Vec<String>,
}

pub struct FakeSystem {
    pub current_exe: Option<String>,
    kind: SystemKind,
    env: BTreeMap<String, String>,
    runs: Vec<FakeRun>,
    web: Vec<FakeWeb>,
    processes: Vec<ProcessInfo>,
    read_only: Vec<String>,
    now: i64,
    state: Mutex<State>,
}

fn not_found(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("nothing at {path}"))
}

impl FakeSystem {
    pub fn new(kind: SystemKind) -> FakeSystem {
        FakeSystem {
            current_exe: None,
            kind,
            env: BTreeMap::new(),
            runs: Vec::new(),
            web: Vec::new(),
            processes: Vec::new(),
            read_only: Vec::new(),
            now: 1_796_292_000,
            state: Mutex::new(State::default()),
        }
    }

    /// Loads a fixture folder: `system.toml`, and when present `fs/`,
    /// `runs.toml` and `web.toml`. Panics with the reason on a bad fixture.
    pub fn from_fixture(folder: &Path) -> FakeSystem {
        let read = |name: &str| -> Option<String> {
            let path = folder.join(name);
            path.exists()
                .then(|| std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display())))
        };
        let parse_error =
            |name: &str, error: toml::de::Error| -> ! { panic!("{}: {error}", folder.join(name).display()) };

        let text = read("system.toml").unwrap_or_else(|| panic!("{} has no system.toml", folder.display()));
        let system: SystemFile = toml::from_str(&text).unwrap_or_else(|error| parse_error("system.toml", error));
        let mut fake = FakeSystem::new(system.kind);
        if let Some(now) = system.now {
            fake.now = now;
        }
        for (name, value) in &system.env {
            fake.set_env(name, value);
        }
        fake.read_only = system.read_only;

        let tree = folder.join("fs");
        if tree.is_dir() {
            fake.load_tree(&tree, &tree);
        }
        for entry in system.entry {
            if let Some(target) = &entry.link {
                fake.add_link(&entry.path, target);
            } else if entry.folder {
                fake.add_folder(&entry.path);
            } else {
                let key = fake.kind.key(&entry.path);
                let existing = fake.state().nodes.get(&key).and_then(|node| match &node.what {
                    What::File { content, .. } => Some(content.clone()),
                    _ => None,
                });
                let content = entry.text.map(String::into_bytes).or(existing).unwrap_or_default();
                let size = entry.size.unwrap_or(content.len() as u64);
                fake.put(
                    &entry.path,
                    What::File {
                        content,
                        size,
                        modified: entry.modified.unwrap_or(DEFAULT_MODIFIED),
                        executable: entry.executable.unwrap_or(true),
                    },
                );
            }
        }
        for process in system.process {
            fake.add_process(process.pid, &process.exe, process.command_line);
        }
        if let Some(text) = read("runs.toml") {
            let runs: RunsFile = toml::from_str(&text).unwrap_or_else(|error| parse_error("runs.toml", error));
            fake.runs = runs.run;
        }
        if let Some(text) = read("web.toml") {
            let web: WebFile = toml::from_str(&text).unwrap_or_else(|error| parse_error("web.toml", error));
            fake.web = web.web;
        }
        fake
    }

    /// Copies the files below `folder` into the made-up machine. On Windows
    /// the first folder name is the drive letter.
    fn load_tree(&mut self, root: &Path, folder: &Path) {
        let entries = std::fs::read_dir(folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
        for entry in entries {
            let path = entry.unwrap_or_else(|error| panic!("{}: {error}", folder.display())).path();
            if path.is_dir() {
                self.load_tree(root, &path);
                continue;
            }
            let parts: Vec<String> = path
                .strip_prefix(root)
                .expect("the file is below the root")
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            let fake_path = match self.kind {
                SystemKind::Linux => format!("/{}", parts.join("/")),
                SystemKind::Windows => format!(r"{}:\{}", parts[0], parts[1..].join(r"\")),
            };
            if parts.last().is_some_and(|name| name == ".keep") {
                let parent = self.kind.parent(&fake_path).expect("a kept folder has a parent");
                self.add_folder(&parent);
                continue;
            }
            let content = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let size = content.len() as u64;
            self.put(&fake_path, What::File { content, size, modified: DEFAULT_MODIFIED, executable: true });
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn put(&mut self, path: &str, what: What) {
        let path = self.kind.clean(path);
        let key = self.kind.key(&path);
        self.state().nodes.insert(key, Node { path, what });
    }

    pub fn set_env(&mut self, name: &str, value: &str) -> &mut Self {
        self.env.insert(self.kind.name_key(name), value.to_string());
        self
    }

    pub fn add_file(&mut self, path: &str, content: &str) -> &mut Self {
        self.add_file_with(path, content, content.len() as u64, true)
    }

    pub fn add_file_with(&mut self, path: &str, content: &str, size: u64, executable: bool) -> &mut Self {
        self.put(
            path,
            What::File { content: content.as_bytes().to_vec(), size, modified: DEFAULT_MODIFIED, executable },
        );
        self
    }

    /// Adds a file with any bytes in it, such as a made-up program.
    pub fn add_binary(&mut self, path: &str, content: &[u8]) -> &mut Self {
        let size = content.len() as u64;
        self.put(path, What::File { content: content.to_vec(), size, modified: DEFAULT_MODIFIED, executable: true });
        self
    }

    pub fn add_folder(&mut self, path: &str) -> &mut Self {
        self.put(path, What::Folder);
        self
    }

    pub fn add_link(&mut self, path: &str, target: &str) -> &mut Self {
        self.put(path, What::Link { target: target.to_string() });
        self
    }

    /// Simulate one filesystem failure at a particular no-replace rename.
    pub fn fail_next_publication(&self, destination: &str) {
        self.state().fail_publication = Some(self.kind.key(destination));
    }

    /// Removes a path and everything below it.
    pub fn delete(&mut self, path: &str) -> &mut Self {
        let kind = self.kind;
        self.state().nodes.retain(|_, node| !kind.is_under(&node.path, path));
        self.state().folder_ids.retain(|key, _| !kind.is_under(key, path));
        self
    }

    pub fn add_run(&mut self, run: FakeRun) -> &mut Self {
        self.runs.insert(0, run);
        self
    }

    /// Records a run that prints `stdout` and ends with code 0.
    pub fn add_simple_run(&mut self, program: &str, args: &[&str], stdout: &str) -> &mut Self {
        self.add_run(FakeRun {
            program: program.to_string(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            stdout: stdout.to_string(),
            ..FakeRun::default()
        })
    }

    pub fn add_web(&mut self, web: FakeWeb) -> &mut Self {
        self.web.insert(0, web);
        self
    }

    /// Makes every recorded web address fail as if the machine were offline.
    pub fn go_offline(&mut self) -> &mut Self {
        for web in &mut self.web {
            web.error = Some("offline".to_string());
        }
        self
    }

    pub fn add_process(&mut self, pid: u32, exe: &str, command_line: Vec<String>) -> &mut Self {
        self.processes.push(ProcessInfo { pid, exe: Some(exe.to_string()), command_line });
        self
    }

    pub fn add_read_only(&mut self, folder: &str) -> &mut Self {
        self.read_only.push(folder.to_string());
        self
    }

    /// The command lines that were run, in order.
    pub fn ran(&self) -> Vec<String> {
        self.state().ran.clone()
    }

    /// The web addresses that were requested, in order.
    pub fn fetched(&self) -> Vec<String> {
        self.state().fetched.clone()
    }

    /// Requests the fixture had no answer for.
    pub fn unanswered(&self) -> Vec<String> {
        self.state().unanswered.clone()
    }

    /// Panics when something was asked that the fixture does not answer.
    pub fn assert_clean(&self) {
        let unanswered = self.unanswered();
        assert!(unanswered.is_empty(), "the fixture has no answer for: {unanswered:#?}");
    }

    /// The folders `add_user_path` put in the user's own Path, the first first.
    pub fn user_path(&self) -> Vec<String> {
        self.state().user_path.clone()
    }

    /// The content of a file as text, for checks in tests.
    pub fn text_of(&self, path: &str) -> Option<String> {
        self.read(path, usize::MAX).ok().map(|content| String::from_utf8_lossy(&content).into_owned())
    }

    fn follow(&self, state: &State, path: &str) -> Option<Node> {
        let mut current = self.through_links(state, path);
        for _ in 0..16 {
            let node = state.nodes.get(&self.kind.key(&current))?;
            match &node.what {
                What::Link { target } => {
                    let folder = self.kind.parent(&current)?;
                    current = self.through_links(state, &self.kind.join(&folder, target));
                }
                _ => return Some(node.clone()),
            }
        }
        None
    }

    /// The path with every link among its folders followed, as a real
    /// system does: `~/.sdkman/candidates/java/current/bin/java` when
    /// `current` is a link. The last part is left as it is.
    fn through_links(&self, state: &State, path: &str) -> String {
        let path = self.kind.clean(path);
        match self.kind.parent(&path) {
            Some(parent) => self.kind.join(&self.real_folder(state, &parent, 0), &self.kind.file_name(&path)),
            None => path,
        }
    }

    /// A folder with every link in it followed, the folder itself too.
    fn real_folder(&self, state: &State, folder: &str, depth: usize) -> String {
        let kind = self.kind;
        let Some(parent) = kind.parent(folder).filter(|_| depth < 16) else { return folder.to_string() };
        let here = kind.join(&self.real_folder(state, &parent, depth + 1), &kind.file_name(folder));
        match state.nodes.get(&kind.key(&here)).map(|node| &node.what) {
            Some(What::Link { target }) => {
                let parent = kind.parent(&here).unwrap_or_default();
                self.real_folder(state, &kind.join(&parent, target), depth + 1)
            }
            _ => here,
        }
    }

    /// The key that every path below `folder` starts with.
    fn prefix_of(&self, folder: &str) -> String {
        let key = self.kind.key(folder);
        if key.ends_with(self.kind.sep()) { key } else { format!("{key}{}", self.kind.sep()) }
    }

    fn has_children(&self, state: &State, folder: &str) -> bool {
        let prefix = self.prefix_of(folder);
        state.nodes.range(prefix.clone()..).next().is_some_and(|(key, _)| key.starts_with(&prefix))
    }

    fn is_folder(&self, state: &State, path: &str) -> bool {
        match state.nodes.get(&self.kind.key(path)) {
            Some(node) => matches!(node.what, What::Folder),
            None => self.has_children(state, path),
        }
    }

    fn command_line(program: &str, args: &[String]) -> String {
        std::iter::once(program.to_string()).chain(args.iter().cloned()).collect::<Vec<_>>().join(" ")
    }

    fn find_run(&self, program: &str, args: &[String]) -> Result<FakeRun, io::Error> {
        let line = Self::command_line(program, args);
        let mut state = self.state();
        let fits = |run: &&FakeRun| self.kind.same(&run.program, program) && run.args == args;
        let found = state.later.iter().find(fits).or_else(|| self.runs.iter().find(fits)).cloned();
        state.ran.push(line.clone());
        match found {
            Some(run) => {
                if let Some(message) = &run.fails {
                    return Err(io::Error::other(message.clone()));
                }
                state.later.splice(0..0, run.then.iter().cloned());
                for write in &run.writes {
                    let path = self.kind.clean(&write.path);
                    let what = What::File {
                        content: write.text.as_bytes().to_vec(),
                        size: write.text.len() as u64,
                        modified: self.now,
                        executable: true,
                    };
                    state.nodes.insert(self.kind.key(&path), Node { path, what });
                }
                for path in &run.removes {
                    state.nodes.remove(&self.kind.key(path));
                }
                for link in &run.links {
                    let path = self.kind.clean(&link.path);
                    let what = What::Link { target: link.target.clone() };
                    state.nodes.insert(self.kind.key(&path), Node { path, what });
                }
                Ok(run)
            }
            None => {
                state.unanswered.push(format!("run: {line}"));
                Err(io::Error::other(format!("the fixture has no answer for the run: {line}")))
            }
        }
    }
}

impl System for FakeSystem {
    fn current_exe(&self) -> io::Result<String> {
        self.current_exe.clone().ok_or_else(|| not_found("muster"))
    }

    fn kind(&self) -> SystemKind {
        self.kind
    }

    fn env(&self, name: &str) -> Option<String> {
        let key = self.kind.name_key(name);
        let value = self.env.get(&key).cloned();
        if key != self.kind.name_key("PATH") {
            return value;
        }
        let front = self.state().path_front.clone();
        if front.is_empty() {
            return value;
        }
        let sep = self.kind.list_sep().to_string();
        Some(front.into_iter().chain(value).collect::<Vec<_>>().join(&sep))
    }

    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        let state = self.state();
        let folder = self.real_folder(&state, &self.kind.clean(folder), 0);
        if !self.is_folder(&state, &folder) {
            return Err(not_found(&folder));
        }
        let mut names: Vec<String> = Vec::new();
        let prefix = self.prefix_of(&folder);
        for (_, node) in state.nodes.range(prefix.clone()..).take_while(|(key, _)| key.starts_with(&prefix)) {
            let rest = node.path[folder.len()..].trim_start_matches(self.kind.sep());
            let name = rest.split(self.kind.sep()).next().unwrap_or(rest).to_string();
            if !names.iter().any(|known| self.kind.name_key(known) == self.kind.name_key(&name)) {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    fn info(&self, path: &str) -> io::Result<FileInfo> {
        let state = self.state();
        let path = self.through_links(&state, path);
        let folder = FileInfo { kind: FileKind::Folder, size: 0, modified: None, executable: true, link_target: None };
        match state.nodes.get(&self.kind.key(&path)) {
            Some(node) => Ok(match &node.what {
                What::File { size, modified, executable, .. } => FileInfo {
                    kind: FileKind::File,
                    size: *size,
                    modified: Some(*modified),
                    executable: *executable || self.kind == SystemKind::Windows,
                    link_target: None,
                },
                What::Folder => folder,
                What::Link { target } => FileInfo {
                    kind: FileKind::Link,
                    size: target.len() as u64,
                    modified: Some(DEFAULT_MODIFIED),
                    executable: true,
                    link_target: Some(target.clone()),
                },
            }),
            None if self.has_children(&state, &path) => Ok(folder),
            None => Err(not_found(&path)),
        }
    }

    fn read(&self, path: &str, limit: usize) -> io::Result<Vec<u8>> {
        let state = self.state();
        match self.follow(&state, path).map(|node| node.what) {
            Some(What::File { content, .. }) => Ok(content[..content.len().min(limit)].to_vec()),
            Some(_) => Err(io::Error::other(format!("{path} is not a file"))),
            None => Err(not_found(path)),
        }
    }

    fn read_range(&self, path: &str, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let content = self.read(path, usize::MAX)?;
        let start = (offset as usize).min(content.len());
        let end = start.saturating_add(len).min(content.len());
        Ok(content[start..end].to_vec())
    }

    fn run(&self, request: &RunRequest) -> io::Result<RunOutput> {
        let run = self.find_run(request.program, request.args)?;
        let cap = |text: &str| text.as_bytes()[..text.len().min(request.output_cap)].to_vec();
        Ok(RunOutput {
            code: if run.times_out { None } else { Some(run.exit) },
            stdout: cap(&run.stdout),
            stderr: cap(&run.stderr),
            timed_out: run.times_out,
        })
    }

    fn run_tail(&self, request: &RunRequest) -> io::Result<RunOutput> {
        let mut output = self.run(&RunRequest { output_cap: usize::MAX, ..request.clone() })?;
        for bytes in [&mut output.stdout, &mut output.stderr] {
            bytes.drain(..bytes.len().saturating_sub(request.output_cap));
        }
        Ok(output)
    }

    fn run_attached(&self, program: &str, args: &[String]) -> io::Result<Option<i32>> {
        Ok(Some(self.find_run(program, args)?.exit))
    }

    fn web_get(&self, url: &str, _time_limit: Duration, follow: bool) -> Result<WebAnswer, WebError> {
        let mut url = url.to_string();
        for _ in 0..6 {
            self.state().fetched.push(url.clone());
            let Some(web) = self.web.iter().find(|web| web.url == url) else {
                self.state().unanswered.push(format!("web: {url}"));
                return Err(WebError::Other(format!("the fixture has no answer for {url}")));
            };
            match web.error.as_deref() {
                Some("offline") => return Err(WebError::Offline("the machine is offline".to_string())),
                Some("timeout") => return Err(WebError::TimedOut),
                Some(other) => return Err(WebError::Other(other.to_string())),
                None => {}
            }
            let status = web.status.unwrap_or(if web.location.is_some() { 302 } else { 200 });
            match (&web.location, follow) {
                (Some(next), true) => url = next.clone(),
                _ => return Ok(WebAnswer { status, body: web.body.clone(), location: web.location.clone() }),
            }
        }
        Err(WebError::Other("too many redirects".to_string()))
    }

    fn processes(&self) -> Vec<ProcessInfo> {
        self.processes.clone()
    }

    fn now(&self) -> i64 {
        self.now
    }

    fn create_folder(&self, path: &str) -> io::Result<()> {
        let path = self.kind.clean(path);
        let mut state = self.state();
        state.nodes.entry(self.kind.key(&path)).or_insert(Node { path, what: What::Folder });
        Ok(())
    }

    fn create_private_folder(&self, path: &str) -> io::Result<()> {
        if self.info(path).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if !self.can_write(path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.create_folder(path)
    }

    fn link_folder(&self, target: &str, link: &str) -> io::Result<()> {
        if self.info(link).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if !self.can_write(link) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let path = self.kind.clean(link);
        self.state().nodes.insert(self.kind.key(&path), Node { path, what: What::Link { target: target.to_string() } });
        Ok(())
    }

    fn directory_entry_id(&self, path: &str, link: bool) -> io::Result<String> {
        let kind = if link { FileKind::Link } else { FileKind::Folder };
        if self.info(path)?.kind != kind || !self.can_write(path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut state = self.state();
        state.next_id += 1;
        let next = state.next_id;
        Ok(state.folder_ids.entry(self.kind.key(path)).or_insert(next).to_string())
    }

    fn publish_folder(&self, from: &str, to: &str) -> io::Result<()> {
        if self.info(to).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.directory_entry_id(from, self.info(from)?.kind == FileKind::Link)?;
        let mut state = self.state();
        if state.fail_publication.as_ref() == Some(&self.kind.key(to)) {
            state.fail_publication = None;
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // Fixtures often describe a directory solely by its children.
        state.nodes.entry(self.kind.key(from)).or_insert_with(|| Node { path: from.to_owned(), what: What::Folder });
        if let Some(parent) = self.kind.parent(from) {
            state.nodes.entry(self.kind.key(&parent)).or_insert(Node { path: parent, what: What::Folder });
        }
        let keys: Vec<_> = state.nodes.keys().filter(|k| self.kind.is_under(k, from)).cloned().collect();
        for key in keys {
            let mut node = state.nodes.remove(&key).unwrap();
            node.path = format!("{to}{}", &node.path[from.len()..]);
            let new_key = self.kind.key(&node.path);
            if let Some(id) = state.folder_ids.remove(&key) {
                state.folder_ids.insert(new_key.clone(), id);
            }
            state.nodes.insert(new_key, node);
        }
        Ok(())
    }

    fn move_file(&self, from: &str, to: &str) -> io::Result<()> {
        let mut state = self.state();
        let to = self.kind.clean(to);
        let parent = self.kind.parent(&to).ok_or_else(|| not_found(&to))?;
        if !self.is_folder(&state, &parent) {
            return Err(not_found(&parent));
        }
        let mut node = state.nodes.remove(&self.kind.key(from)).ok_or_else(|| not_found(from))?;
        node.path = to.clone();
        state.nodes.insert(self.kind.key(&to), node);
        Ok(())
    }

    fn write(&self, path: &str, content: &[u8]) -> io::Result<()> {
        let mut state = self.state();
        let path = self.kind.clean(path);
        let parent = self.kind.parent(&path).ok_or_else(|| not_found(&path))?;
        if !self.is_folder(&state, &parent) {
            return Err(not_found(&parent));
        }
        let what =
            What::File { content: content.to_vec(), size: content.len() as u64, modified: self.now, executable: false };
        state.nodes.insert(self.kind.key(&path), Node { path, what });
        Ok(())
    }

    fn write_new(&self, path: &str, content: &[u8]) -> io::Result<()> {
        if self.info(path).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.write(path, content)
    }

    fn append(&self, path: &str, content: &[u8]) -> io::Result<()> {
        let mut all = self.read(path, usize::MAX).unwrap_or_default();
        all.extend_from_slice(content);
        self.write(path, &all)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let mut state = self.state();
        match state.nodes.get(&self.kind.key(path)).map(|node| matches!(node.what, What::Folder)) {
            Some(false) => {
                state.nodes.remove(&self.kind.key(path));
                Ok(())
            }
            Some(true) => Err(io::Error::other(format!("{path} is a folder"))),
            None => Err(not_found(path)),
        }
    }

    fn remove_empty_folder(&self, path: &str) -> io::Result<()> {
        let mut state = self.state();
        if self.has_children(&state, path) {
            return Err(io::Error::other(format!("{path} is not empty")));
        }
        state.nodes.remove(&self.kind.key(path)).map(|_| ()).ok_or_else(|| not_found(path))
    }

    fn download(
        &self,
        url: &str,
        path: &str,
        time_limit: Duration,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<u64, WebError> {
        let answer = self.web_get(url, time_limit, true)?;
        if !(200..300).contains(&answer.status) {
            return Err(WebError::Other(format!("the server answered with status {}", answer.status)));
        }
        let size = answer.body.len() as u64;
        self.write(path, answer.body.as_bytes()).map_err(|error| WebError::Other(error.to_string()))?;
        progress(size, Some(size));
        Ok(size)
    }

    fn make_executable(&self, path: &str) -> io::Result<()> {
        let mut state = self.state();
        match state.nodes.get_mut(&self.kind.key(path)) {
            Some(Node { what: What::File { executable, .. }, .. }) => {
                *executable = true;
                Ok(())
            }
            _ => Err(not_found(path)),
        }
    }

    fn can_write(&self, folder: &str) -> bool {
        !self.read_only.iter().any(|locked| self.kind.is_under(folder, locked))
    }

    fn prepend_path(&self, folder: &str) {
        let kind = self.kind;
        let mut state = self.state();
        if !state.path_front.iter().any(|known| kind.same(known, folder)) {
            state.path_front.insert(0, folder.to_string());
        }
    }

    fn add_user_path(&self, folder: &str) -> io::Result<bool> {
        if self.kind != SystemKind::Windows {
            return Ok(false);
        }
        let mut state = self.state();
        if state.user_path.iter().any(|known| self.kind.same(known, folder)) {
            return Ok(false);
        }
        state.user_path.insert(0, folder.to_string());
        Ok(true)
    }
}
