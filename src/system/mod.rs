//! The boundary to the machine.
//!
//! Every other part asks for files, programs, web answers and processes
//! through the [`System`] trait. The real one is in [`real`]; tests use
//! [`fake`], which answers from recorded facts and fails on anything else.

use std::io;
use std::time::Duration;

use crate::platform::SystemKind;

pub mod console;
pub mod fake;
pub mod real;

/// What a path is, without following a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    File,
    Folder,
    Link,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInfo {
    pub kind: FileKind,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: Option<i64>,
    /// The executable permission on Linux. Always true on Windows, where the
    /// file name decides.
    pub executable: bool,
    /// Where a link points, as written in the link.
    pub link_target: Option<String>,
}

/// A program and its arguments. Only interactive actions receive input.
#[derive(Clone, Debug)]
pub struct RunRequest<'a> {
    pub program: &'a str,
    pub args: &'a [String],
    pub time_limit: Duration,
    /// How many bytes of each output stream to keep.
    pub output_cap: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunOutput {
    /// None when the program was stopped or ended without a code.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebAnswer {
    pub status: u16,
    pub body: String,
    /// The address a redirect points to, when redirects are not followed.
    pub location: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebError {
    /// The address could not be reached at all.
    Offline(String),
    TimedOut,
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub exe: Option<String>,
    pub command_line: Vec<String>,
}

pub trait System: Send + Sync {
    fn kind(&self) -> SystemKind;
    fn current_exe(&self) -> io::Result<String>;
    fn env(&self, name: &str) -> Option<String>;

    /// The names in a folder.
    fn list(&self, folder: &str) -> io::Result<Vec<String>>;
    /// Details of a path. A link is reported as a link, not followed.
    fn info(&self, path: &str) -> io::Result<FileInfo>;
    /// The start of a file, at most `limit` bytes.
    fn read(&self, path: &str, limit: usize) -> io::Result<Vec<u8>>;
    /// Part of a file. Shorter than `len` at the end of the file.
    fn read_range(&self, path: &str, offset: u64, len: usize) -> io::Result<Vec<u8>>;
    /// Fingerprint the entire file without holding a large executable in memory.
    fn fingerprint(&self, path: &str) -> io::Result<[u8; 32]> {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        let mut offset = 0;
        loop {
            let block = self.read_range(path, offset, 1024 * 1024)?;
            if block.is_empty() {
                return Ok(digest.finalize().into());
            }
            offset += block.len() as u64;
            digest.update(block);
        }
    }

    /// Runs a program and keeps its output. The program gets no input and is
    /// stopped at the time limit.
    fn run(&self, request: &RunRequest) -> io::Result<RunOutput>;
    /// For actions keep the last bytes of each stream, where failures are reported.
    fn run_tail(&self, request: &RunRequest) -> io::Result<RunOutput>;
    /// Run an action in the screen's popup. Simulated systems replay their
    /// recorded output without starting a process on the host.
    fn run_live(&self, request: &RunRequest, console: &console::Console) -> io::Result<RunOutput> {
        let mut output = self.run_tail(request)?;
        console.pipe(&output.stdout);
        console.pipe(&output.stderr);
        if console.interactive() {
            output.stdout = console.with_screen(|screen| screen.contents().into_bytes());
            output.stderr.clear();
        }
        Ok(output)
    }
    /// Runs a program attached to the terminal, so the user sees its output
    /// and can answer its questions. Returns its exit code.
    fn run_attached(&self, program: &str, args: &[String]) -> io::Result<Option<i32>>;

    /// One web GET. With `follow` false a redirect is returned, not followed.
    fn web_get(&self, url: &str, time_limit: Duration, follow: bool) -> Result<WebAnswer, WebError>;

    fn processes(&self) -> Vec<ProcessInfo>;
    /// Seconds since 1970.
    fn now(&self) -> i64;

    // Changes. Only `actions` uses these.
    fn create_folder(&self, path: &str) -> io::Result<()>;
    /// Exclusively create one directory, private to the user on Linux.
    fn create_private_folder(&self, path: &str) -> io::Result<()>;
    /// Same-volume rename with no replacement, including empty directories.
    fn publish_folder(&self, from: &str, to: &str) -> io::Result<()>;
    /// Stable across renames. Refuse another Unix user's directory.
    fn folder_id(&self, path: &str) -> io::Result<String> {
        self.directory_entry_id(path, false)
    }
    /// Identify the directory entry itself, never the target of a requested link.
    fn directory_entry_id(&self, path: &str, link: bool) -> io::Result<String>;
    /// Create a new directory link without replacing any existing entry.
    fn link_folder(&self, target: &str, link: &str) -> io::Result<()>;
    fn move_file(&self, from: &str, to: &str) -> io::Result<()>;
    fn write(&self, path: &str, content: &[u8]) -> io::Result<()>;
    /// Exclusively creates a new file. Even a dangling link counts as existing.
    fn write_new(&self, path: &str, content: &[u8]) -> io::Result<()>;
    fn append(&self, path: &str, content: &[u8]) -> io::Result<()>;
    fn remove_file(&self, path: &str) -> io::Result<()>;
    fn remove_empty_folder(&self, path: &str) -> io::Result<()>;
    /// Fetches a web address into a file, following redirects. `progress` is
    /// told the bytes written so far, and the size of the file when the
    /// server gives it. Returns the size of the file.
    fn download(
        &self,
        url: &str,
        path: &str,
        time_limit: Duration,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<u64, WebError>;
    /// Lets a file be run. Nothing to do on Windows, where the name decides.
    fn make_executable(&self, path: &str) -> io::Result<()>;
    /// Whether the user can create files in this folder.
    fn can_write(&self, folder: &str) -> bool;

    /// Puts a folder at the front of PATH for every later `env("PATH")` of
    /// this process, and for the programs it starts. The process's own
    /// environment is not changed.
    fn prepend_path(&self, folder: &str);
    /// Puts a folder at the front of the user's own `Path` on Windows, for
    /// new terminals. Returns true when it was added, false when it was
    /// there already. On Linux nothing is done and the answer is false: a
    /// shell's startup file is changed with `append` instead.
    fn add_user_path(&self, folder: &str) -> io::Result<bool>;
}

/// Why a link could not be followed to a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenLink {
    /// The last path that was reached.
    pub at: String,
    pub reason: String,
}

/// Follows links from `path` to the real file or folder and returns its path
/// and details.
pub fn resolve(sys: &dyn System, path: &str) -> Result<(String, FileInfo), BrokenLink> {
    let kind = sys.kind();
    let (mut parent, parts) = kind.components(path);
    let mut pending: Vec<_> = parts.rev().map(str::to_owned).collect();
    let mut followed = 0;
    loop {
        // Resolve the parent before appending the next component. In
        // particular, link/.. is the parent of the target, not of the link.
        let current = match pending.pop() {
            Some(part) if parent.is_empty() => part,
            Some(part) => kind.join(&parent, &part),
            None => parent.clone(),
        };
        let info = sys.info(&current).map_err(|error| BrokenLink {
            at: pending.iter().rev().fold(current.clone(), |path, part| kind.join(&path, part)),
            reason: if error.kind() == io::ErrorKind::NotFound {
                "the link's target is missing".to_string()
            } else {
                format!("could not be read: {error}")
            },
        })?;
        if info.kind == FileKind::Link {
            followed += 1;
            if followed > 16 {
                return Err(BrokenLink { at: current, reason: "the links form a loop".to_string() });
            }
            let Some(target) = &info.link_target else {
                return Err(BrokenLink { at: current, reason: "the link could not be read".to_string() });
            };
            let (root, components) = kind.components(target);
            if !root.is_empty() {
                parent = root;
            }
            pending.extend(components.rev().map(str::to_owned));
        } else if pending.is_empty() {
            return Ok((current, info));
        } else {
            parent = current;
        }
    }
}

/// True when something exists at `path`.
pub fn exists(sys: &dyn System, path: &str) -> bool {
    sys.info(path).is_ok()
}
