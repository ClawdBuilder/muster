//! The slow readings: installed versions that need a program to be run, and
//! latest versions from the web.
//!
//! Each reading runs on its own thread and reports over a channel, so the
//! list can be shown at once and filled in as answers arrive.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crate::catalog::Catalog;
use crate::latest;
use crate::model::{Evidence, Installed, InstalledState, Item, Latest, LatestState, Note, Report};
use crate::platform::Dirs;
use crate::probe::{self, Probe, version};
use crate::system::System;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Make no web requests. Every latest version is "not checked".
    pub offline: bool,
}

/// One reading that arrived.
#[derive(Clone, Debug)]
pub enum Event {
    Installed { id: String, installed: Installed, evidence: Vec<Evidence> },
    Latest { id: String, latest: Latest, evidence: Vec<Evidence> },
}

/// Starts every reading the probe asked for. The channel closes when all
/// have reported.
pub fn start(sys: Arc<dyn System>, catalog: Arc<Catalog>, probe: &Probe, options: Options) -> Receiver<Event> {
    let (sender, receiver) = mpsc::channel();
    for job in probe.version_jobs.iter().cloned() {
        let (sys, sender) = (Arc::clone(&sys), sender.clone());
        thread::spawn(move || {
            let (installed, evidence) = version::read_by_running(sys.as_ref(), &job);
            let _ = sender.send(Event::Installed { id: job.id, installed, evidence });
        });
    }
    for job in probe.latest_jobs.iter().cloned() {
        if options.offline {
            let _ = sender.send(Event::Latest { id: job.id, latest: latest::offline(), evidence: Vec::new() });
            continue;
        }
        let (sys, catalog, sender) = (Arc::clone(&sys), Arc::clone(&catalog), sender.clone());
        thread::spawn(move || {
            let dirs = Dirs::read(sys.as_ref());
            let (latest, evidence) = match catalog.entry(&job.entry) {
                Some(entry) => latest::check(sys.as_ref(), &dirs, &entry.latest),
                None => (Latest::cannot_tell("its catalog entry is gone"), Vec::new()),
            };
            let _ = sender.send(Event::Latest { id: job.id, latest, evidence });
        });
    }
    receiver
}

/// Puts a reading into its item and works out the item's status again.
/// Returns the item's position.
pub fn apply(items: &mut [Item], event: Event) -> Option<usize> {
    let (id, evidence) = match &event {
        Event::Installed { id, evidence, .. } | Event::Latest { id, evidence, .. } => (id.clone(), evidence.clone()),
    };
    let position = items.iter().position(|item| item.id == id)?;
    let item = &mut items[position];
    // Readings arrive in any order. The evidence keeps one order: what the
    // scan found, then the installed version, then the latest version.
    match event {
        Event::Installed { installed, .. } => {
            item.installed = installed;
            let at = item
                .evidence
                .iter()
                .position(|fact| fact.fact == "channel" || fact.fact == "latest version")
                .unwrap_or(item.evidence.len());
            item.evidence.splice(at..at, evidence);
        }
        Event::Latest { latest, .. } => {
            item.latest = latest;
            item.evidence.extend(evidence);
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
    let events = start(Arc::clone(&sys), Arc::clone(&catalog), &probe, options);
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
