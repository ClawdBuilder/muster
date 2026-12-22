//! The slow readings: installed versions that need a program to be run, and
//! latest versions from the web or from a manager (mise, winget).
//!
//! Each reading runs on its own thread and reports over a channel, so the
//! list can be shown at once and filled in as answers arrive. The latest
//! versions of mise's tools come from one call on one thread.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crate::catalog::{Catalog, LatestSpec, Source};
use crate::latest;
use crate::managers::{cargo, mise, nvm, rustup, sdkman, uv_tool, winget};
use crate::model::{Action, Evidence, Installed, InstalledState, Item, Latest, LatestState, Note, Report, Verb};
use crate::platform::Dirs;
use crate::probe::{self, LatestJobKind, Probe, version};
use crate::system::System;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Make no web requests. Every latest version is "not checked".
    pub offline: bool,
}

/// One reading that arrived.
#[derive(Clone, Debug)]
pub enum Event {
    Skill {
        id: String,
        status: crate::model::Status,
        source: Option<String>,
        changes: Vec<String>,
    },
    Installed {
        id: String,
        installed: Installed,
        evidence: Vec<Evidence>,
    },
    /// `update` is the update to the version that was read, for a row
    /// whose update needs that exact version (Java under SDKMAN, a Node.js
    /// that nvm pins). It takes the place of the row's update.
    Latest {
        id: String,
        latest: Latest,
        evidence: Vec<Evidence>,
        update: Option<Action>,
    },
}

/// Starts every reading the probe asked for. The channel closes when all
/// have reported.
pub fn start(sys: Arc<dyn System>, catalog: Arc<Catalog>, probe: &Probe, options: Options) -> Receiver<Event> {
    let (sender, receiver) = mpsc::channel();
    crate::skills::start(&sys, &probe.skill_jobs, options.offline, &sender);
    for job in probe.version_jobs.iter().cloned() {
        let (sys, sender) = (Arc::clone(&sys), sender.clone());
        thread::spawn(move || {
            let (installed, evidence) = version::read_by_running(sys.as_ref(), &job);
            let _ = sender.send(Event::Installed { id: job.id, installed, evidence });
        });
    }
    for job in probe.latest_jobs.iter().cloned() {
        if options.offline {
            let _ = sender.send(Event::Latest {
                id: job.id,
                latest: latest::offline(),
                evidence: Vec::new(),
                update: None,
            });
            continue;
        }
        let (sys, catalog, sender) = (Arc::clone(&sys), Arc::clone(&catalog), sender.clone());
        thread::spawn(move || {
            let (latest, evidence, update) = check_latest(sys.as_ref(), &catalog, &job.kind);
            let _ = sender.send(Event::Latest { id: job.id, latest, evidence, update });
        });
    }
    // mise answers for all its tools at once.
    if let Some(batch) = probe.mise_job.clone() {
        if options.offline {
            for tool in batch.tools {
                let latest = latest::offline();
                let _ = sender.send(Event::Latest { id: tool.id, latest, evidence: Vec::new(), update: None });
            }
        } else {
            thread::spawn(move || {
                for (id, latest, evidence) in mise::check_latest(sys.as_ref(), &batch) {
                    let _ = sender.send(Event::Latest { id, latest, evidence, update: None });
                }
            });
        }
    }
    receiver
}

/// Reads one latest version from where the job says, and the update to it
/// when the row's update needs the exact version.
fn check_latest(sys: &dyn System, catalog: &Catalog, job: &LatestJobKind) -> (Latest, Vec<Evidence>, Option<Action>) {
    let (latest, evidence) = match job {
        LatestJobKind::Catalog { entry } => match catalog.entry(entry) {
            Some(entry) => latest::check(sys, &Dirs::read(sys), &entry.latest),
            None => (Latest::cannot_tell("its catalog entry is gone"), Vec::new()),
        },
        LatestJobKind::Npm { package, registry, tag } => {
            let spec = LatestSpec {
                source: Source::Npm,
                package: Some(package.clone()),
                registry: registry.clone(),
                tag: tag.clone(),
                ..LatestSpec::default()
            };
            latest::check(sys, &Dirs::read(sys), &spec)
        }
        LatestJobKind::PyPi { package } => uv_tool::check_latest(sys, package),
        LatestJobKind::CratesIo { crate_name } => cargo::check_latest(sys, crate_name),
        LatestJobKind::Sdkman(job) => return sdkman::check_latest(sys, job),
        LatestJobKind::Nvm(job) => return nvm::check_latest(sys, job),
        LatestJobKind::Rustup { channel } => rustup::check_latest(sys, channel),
        LatestJobKind::Winget { program, id } => winget::check_latest(sys, program, id),
    };
    (latest, evidence, None)
}

/// Puts a reading into its item and works out the item's status again.
/// Returns the item's position.
pub fn apply(items: &mut [Item], event: Event) -> Option<usize> {
    let (id, evidence) = match &event {
        Event::Installed { id, evidence, .. } | Event::Latest { id, evidence, .. } => (id.clone(), evidence.clone()),
        Event::Skill { id, .. } => (id.clone(), Vec::new()),
    };
    let position = items.iter().position(|item| item.id == id)?;
    let item = &mut items[position];
    // Readings arrive in any order. The evidence keeps one order: what the
    // scan found, then the installed version, then the latest version.
    match event {
        Event::Skill { status, source, changes, .. } => {
            let details = item.skill.as_mut()?;
            details.source = source;
            details.changes = changes;
            item.status = status;
            item.latest = Latest::none();
        }
        Event::Installed { installed, .. } => {
            item.installed = installed;
            let at = item
                .evidence
                .iter()
                .position(|fact| fact.fact == "channel" || fact.fact == "latest version")
                .unwrap_or(item.evidence.len());
            item.evidence.splice(at..at, evidence);
        }
        Event::Latest { latest, update, .. } => {
            item.latest = latest;
            item.evidence.extend(evidence);
            if let Some(update) = update {
                match item.actions.iter_mut().find(|action| action.verb == Verb::Update) {
                    Some(action) => *action = update,
                    None => item.actions.insert(0, update),
                }
            }
        }
    }
    item.refresh_status();
    Some(position)
}

/// Marks readings that never arrived, so no row is left "pending".
pub fn close(items: &mut [Item]) {
    for item in items {
        if item.installed.state == InstalledState::Pending {
            item.installed = Installed::cannot_tell("the program did not answer in time");
        }
        if item.latest.state == LatestState::Pending {
            item.latest = Latest::not_checked("timed out");
            if item.skill.is_some() {
                item.status.reason = "The skill check timed out.".into();
            }
        }
        item.refresh_status();
    }
}

/// Notes about catalog files that were skipped.
pub fn catalog_notes(catalog: &Catalog) -> Vec<Note> {
    catalog
        .problems()
        .into_iter()
        .map(|(file, problem)| Note::new("catalog", format!("The catalog file {file} was skipped: {problem}.")))
        .collect()
}

/// Everything: the scan, then every reading, waited for.
pub fn gather(sys: Arc<dyn System>, catalog: Arc<Catalog>, options: Options) -> Report {
    let dirs = Dirs::read(sys.as_ref());
    let probe = probe::probe(sys.as_ref(), &catalog, &dirs);
    gather_probe(sys, catalog, options, probe)
}

pub(crate) fn gather_probe(sys: Arc<dyn System>, catalog: Arc<Catalog>, options: Options, probe: Probe) -> Report {
    let events = start(sys, Arc::clone(&catalog), &probe, options);
    let Probe { system, mut items, mut notes, .. } = probe;
    // Each reading has its own limit. This one only guards against a thread
    // that never reports.
    let deadline = Instant::now() + latest::LIMIT + version::MAX_RUN_LIMIT + Duration::from_secs(5);
    while let Ok(event) = events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        apply(&mut items, event);
    }
    close(&mut items);
    notes.extend(catalog_notes(&catalog));
    Report::new(system, items, notes)
}
