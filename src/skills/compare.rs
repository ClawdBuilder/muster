//! Compare Git blob IDs locally. Requests contain only catalog paths.
//! A different file is not proof of an update: it may be a local edit.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use serde::Deserialize;
use sha1::{Digest, Sha1};

use super::Job;
use crate::checks::Event;
use crate::model::{Status, StatusWord};
use crate::system::{FileKind, System};

type Snapshot = BTreeMap<String, String>;
const MAX_FILES: usize = 512;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const INCOMPLETE: &str = "Could not read a complete GitHub tree. Try again later.";

fn blob(bytes: &[u8]) -> String {
    let mut hash = Sha1::new();
    hash.update(format!("blob {}\0", bytes.len()));
    hash.update(bytes);
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Keep the original digest too. Normalize CRLF only for text files.
fn local(sys: &dyn System, root: &str) -> Option<Local> {
    let kind = sys.kind();
    let mut result = BTreeMap::new();
    let mut stack = vec![(root.to_owned(), String::new())];
    let mut entries = 0;
    let mut remaining = MAX_BYTES;
    while let Some((folder, prefix)) = stack.pop() {
        if sys.info(&folder).ok()?.kind != FileKind::Folder {
            return None;
        }
        for name in sys.list(&folder).ok()? {
            entries += 1;
            if entries > MAX_FILES
                || matches!(name.as_str(), "" | "." | "..")
                || name.contains(['/', '\\', ':'])
                || name.chars().any(char::is_control)
            {
                return None;
            }
            let absolute = kind.join(&folder, &name);
            let relative = format!("{prefix}{name}");
            let info = sys.info(&absolute).ok()?;
            match info.kind {
                FileKind::Folder if relative.matches('/').count() < 12 => {
                    stack.push((absolute, format!("{relative}/")));
                }
                FileKind::File if info.size <= remaining as u64 => {
                    let bytes = sys.read(&absolute, info.size as usize + 1).ok()?;
                    if bytes.len() as u64 != info.size {
                        return None;
                    }
                    remaining -= bytes.len();
                    let lf = if !bytes.contains(&0) && bytes.windows(2).any(|p| p == b"\r\n") {
                        std::str::from_utf8(&bytes).ok().map(|s| blob(s.replace("\r\n", "\n").as_bytes()))
                    } else {
                        None
                    };
                    result.insert(relative, (blob(&bytes), lf));
                }
                // Never follow a nested link or treat an omitted file as a match.
                _ => return None,
            }
        }
    }
    result.contains_key("SKILL.md").then_some(result)
}

type Local = BTreeMap<String, (String, Option<String>)>;

fn differences(here: &Local, there: &Snapshot) -> Vec<String> {
    here.keys()
        .chain(there.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|path| {
            !matches!((here.get(*path), there.get(*path)),
            (Some((raw, lf)), Some(sha)) if raw == sha || lf.as_ref() == Some(sha))
        })
        .cloned()
        .collect()
}

#[derive(Deserialize)]
struct Tree {
    truncated: bool,
    tree: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    path: String,
    mode: String,
    sha: String,
}

fn oid(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Tree {
    fn folder(&self, folder: &str) -> Option<Snapshot> {
        if self.truncated {
            return None;
        }
        let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        let mut files = BTreeMap::new();
        for node in &self.tree {
            let Some(path) = node.path.strip_prefix(&prefix) else { continue };
            if node.mode == "040000" {
                continue;
            }
            if !matches!(node.mode.as_str(), "100644" | "100755")
                || !oid(&node.sha)
                || path.chars().any(char::is_control)
                || path.contains('\\')
                || path.split('/').any(|p| matches!(p, "" | "." | ".."))
                || files.len() >= MAX_FILES
                || files.insert(path.to_owned(), node.sha.clone()).is_some()
            {
                return None;
            }
        }
        files.contains_key("SKILL.md").then_some(files)
    }
}

pub(super) struct Budget {
    remaining: AtomicUsize,
    end: Instant,
}

impl Budget {
    pub fn new() -> Self {
        Self { remaining: AtomicUsize::new(28), end: Instant::now() + Duration::from_secs(19) }
    }

    fn get<T: serde::de::DeserializeOwned>(&self, sys: &dyn System, repo: &str, endpoint: &str) -> Option<T> {
        let limit = self.end.checked_duration_since(Instant::now())?.min(crate::latest::LIMIT);
        self.remaining.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1)).ok()?;
        let url = format!("https://api.github.com/repos/{repo}/{endpoint}");
        let answer = sys.web_get(&url, limit, false).ok()?;
        if answer.status != 200 {
            return None;
        }
        serde_json::from_str(&answer.body).ok()
    }
}

pub(super) fn unfinished(job: &Job, why: &str) -> Event {
    Event::Skill {
        id: job.id.clone(),
        status: Status { word: StatusWord::NotChecked, reason: why.into() },
        source: None,
        changes: vec![],
    }
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
}

#[derive(Default)]
struct History {
    commits: Option<Vec<Commit>>,
    snapshots: Vec<Snapshot>,
}

fn result(job: &Job, word: StatusWord, why: &str, changes: Vec<String>) -> Event {
    let source = match word {
        StatusWord::UpdateAvailable | StatusWord::Current => {
            Some(format!("{}/{}", job.repo, job.path).trim_end_matches('/').into())
        }
        _ => None,
    };
    Event::Skill { id: job.id.clone(), status: Status { word, reason: why.into() }, source, changes }
}

/// Check previous changes to this folder only. Reuse history across agents.
/// A bounded search can prove a match, but cannot prove a user edited a file.
fn compare(sys: &dyn System, job: &Job, head: &Snapshot, past: &mut History, budget: &Budget) -> Event {
    let Some(here) = local(sys, &job.real) else {
        return unfinished(job, "The folder contains a link, is too large or could not be read completely.");
    };
    let changes = differences(&here, head);
    if changes.is_empty() {
        return result(job, StatusWord::Current, "All files match the published skill.", changes);
    }
    let update = || {
        result(job, StatusWord::UpdateAvailable, "This folder matches an earlier published version.", changes.clone())
    };
    if past.snapshots.iter().any(|tree| differences(&here, tree).is_empty()) {
        return update();
    }
    let commits = past.commits.get_or_insert_with(|| {
        let endpoint = if job.path.is_empty() {
            "commits?per_page=5".into()
        } else {
            format!("commits?path={}&per_page=5", job.path)
        };
        budget.get(sys, &job.repo, &endpoint).unwrap_or_default()
    });
    if commits.is_empty() {
        return unfinished(job, "Could not check the history of this skill.");
    }
    for commit in commits.iter().skip(1 + past.snapshots.len()).take(4) {
        if !oid(&commit.sha) {
            return unfinished(job, INCOMPLETE);
        }
        let url = format!("git/trees/{}?recursive=1", commit.sha);
        let Some(older) = budget.get::<Tree>(sys, &job.repo, &url).and_then(|t| t.folder(&job.path)) else {
            return unfinished(job, INCOMPLETE);
        };
        let matches = differences(&here, &older).is_empty();
        past.snapshots.push(older);
        if matches {
            return update();
        }
    }
    result(
        job,
        StatusWord::CannotTell,
        "No exact match in recent history. This may be an edited copy, a different source or an older version.",
        changes,
    )
}

pub(super) fn check(sys: &dyn System, jobs: Vec<Job>, sender: &Sender<Event>, budget: &Budget) -> bool {
    let tree = budget.get::<Tree>(sys, &jobs[0].repo, "git/trees/HEAD?recursive=1");
    let mut history = BTreeMap::new();
    for job in jobs {
        let event = match tree.as_ref().and_then(|tree| tree.folder(&job.path)) {
            None => unfinished(&job, INCOMPLETE),
            Some(head) => compare(sys, &job, &head, history.entry(job.path.clone()).or_default(), budget),
        };
        if sender.send(event).is_err() {
            return false;
        }
    }
    true
}
