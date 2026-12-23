//! Read-only skill inventory. A name chooses a candidate, never a verdict.
//! Network requests use only the built-in public catalog or explicit settings.

pub mod command;
mod compare;
pub mod coverage;
pub(crate) mod discover;
pub(crate) mod tree;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread;

use serde::{Deserialize, Serialize};

use crate::checks::Event;
use crate::model::{Installed, Item, Kind, Latest, Note, Owner, Paths, Status, StatusWord};
use crate::platform::Dirs;
use crate::probe::{Probe, classify::item_id};
use crate::system::System;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    pub description: String,
    pub agents: Vec<String>,
    /// Only populated after matching every file against a published tree.
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
}

impl Skill {
    pub fn label(item: &Item) -> &'static str {
        match item.status.word {
            StatusWord::UpdateAvailable => "update",
            StatusWord::Current => "current",
            StatusWord::CannotTell => "differs",
            StatusWord::NotChecked if item.latest.state == crate::model::LatestState::Pending => "checking",
            StatusWord::NotChecked => "not checked",
            StatusWord::NoVersion if matches!(item.owner, Owner::Manager { .. }) => "managed",
            _ => "no source",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Job {
    id: String,
    real: String,
    repo: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sources {
    sources: BTreeMap<String, String>,
}

fn valid(value: &str) -> bool {
    let parts: Vec<_> = value.split('/').collect();
    (2..=16).contains(&parts.len())
        && value.len() <= 300
        && parts.iter().all(|part| {
            !matches!(*part, "" | "." | "..") && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

fn sources(sys: &dyn System, dirs: &Dirs, notes: &mut Vec<Note>) -> BTreeMap<String, String> {
    let mut all: Sources = toml::from_str(include_str!("../../catalog/skills.toml")).expect("built-in skill sources");
    if let Some(settings) = &dirs.settings {
        let file = dirs.kind.join(settings, "skills.toml");
        match sys.read(&file, 65537) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(bytes) if bytes.len() <= 65536 => {
                let data = std::str::from_utf8(&bytes).ok().and_then(|s| toml::from_str::<Sources>(s).ok());
                if let Some(data) = data.filter(|s| s.sources.values().all(|v| valid(v) || v.is_empty())) {
                    all.sources.extend(data.sources);
                } else {
                    notes.push(Note::new("skills", "Invalid skills.toml. Skill checks skipped."));
                    return BTreeMap::new();
                }
            }
            _ => {
                notes.push(Note::new("skills", "Cannot read skills.toml (64 KiB limit). Skill checks skipped."));
                return BTreeMap::new();
            }
        }
    }
    all.sources
}

pub(crate) fn add(sys: &dyn System, dirs: &Dirs, probe: &mut Probe) {
    let found = discover::scan(sys, dirs);
    if found.is_empty() {
        return;
    }
    let sources = sources(sys, dirs, &mut probe.notes);
    for entry in found {
        let id = item_id(&probe.system, Kind::Skill, &entry.name, &entry.folder);
        let mut latest = Latest::none();
        let mut owner = Owner::Nobody;
        let mut status = Status::default();
        let folder = dirs.kind.file_name(&entry.folder);
        if let Some(manager) = entry.managed_by {
            status.reason = format!("Managed by {manager}. Check its owner for updates.");
            owner = Owner::Manager { id: "skill-provider".into(), name: manager };
        } else if let Some(candidate) = sources.get(&folder).or_else(|| sources.get(&entry.name)).filter(|s| valid(s)) {
            let mut parts = candidate.splitn(3, '/');
            let repo = format!("{}/{}", parts.next().unwrap(), parts.next().unwrap());
            let path = parts.next().unwrap_or_default().to_owned();
            probe.skill_jobs.push(Job { id: id.clone(), real: entry.real.clone(), repo, path });
            latest = Latest::pending();
            status = Status { word: StatusWord::NotChecked, reason: "Checking the whole skill folder…".into() };
        } else {
            status.reason = "No known source. Add a repository in skills.toml to check this skill.".into();
        }
        probe.items.push(Item {
            id,
            kind: Kind::Skill,
            name: entry.name,
            catalog: None,
            likely: vec![],
            system: probe.system.clone(),
            paths: Paths { found: entry.folder, real: entry.real, also: entry.aliases, shadowed_by: None },
            skill: Some(Skill { description: entry.description, agents: entry.agents, source: None, changes: vec![] }),
            owner,
            file: Default::default(),
            install: Default::default(),
            installed: Installed::none(),
            latest,
            status,
            evidence: vec![],
            actions: vec![],
            held: None,
        });
    }
}

/// One tree request per repository, shared across copies and agents. Keep
/// concurrency bounded even for a large user catalog.
pub(crate) fn start(sys: &Arc<dyn System>, jobs: &[Job], offline: bool, sender: &Sender<Event>) {
    let mut groups = BTreeMap::<String, Vec<Job>>::new();
    for job in jobs {
        if offline {
            let _ = sender.send(compare::unfinished(job, "Offline. No update check was made."));
        } else {
            groups.entry(job.repo.clone()).or_default().push(job.clone());
        }
    }
    let budget = Arc::new(compare::Budget::new());
    let mut groups: Vec<_> = groups.into_values().collect();
    let chunk_size = groups.len().div_ceil(4).max(1);
    for batch in groups.chunks_mut(chunk_size) {
        let batch: Vec<_> = batch.iter_mut().map(std::mem::take).collect();
        let sys = Arc::clone(sys);
        let sender = sender.clone();
        let budget = Arc::clone(&budget);
        thread::spawn(move || {
            for jobs in batch {
                if !compare::check(sys.as_ref(), jobs, &sender, &budget) {
                    break;
                }
            }
        });
    }
}
