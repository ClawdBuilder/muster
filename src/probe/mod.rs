//! Finding items: scans PATH, sorts each file into a group and reads the
//! installed versions that a file holds.
//!
//! The only program run here is mise, once, for the list of its global tools,
//! and only when the catalog identifies its file. Versions that need a
//! program to be run, and every latest version, are returned as jobs for
//! [`crate::checks`].

use crate::catalog::Catalog;
use crate::managers::mise::LatestBatch;
use crate::model::{Item, Note, SystemRef};
use crate::platform::Dirs;
use crate::system::System;

pub mod classify;
pub mod gobuild;
pub mod identify;
pub mod path_scan;
pub mod version;

pub use version::VersionJob;

/// A latest version to read.
#[derive(Clone, Debug)]
pub struct LatestJob {
    /// The item's id.
    pub id: String,
    pub kind: LatestJobKind,
}

/// Where a latest version is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LatestJobKind {
    /// The place the catalog entry's `latest` names.
    Catalog { entry: String },
    /// The `latest` tag of an npm package that no catalog entry names.
    Npm { package: String, registry: Option<String>, tag: Option<String> },
    /// The newest release of a package on PyPI.
    PyPi { package: String },
    /// The newest release of a crate on crates.io.
    CratesIo { crate_name: String },
    /// The newest version of an SDKMAN candidate; for Java, on the installed
    /// major version and vendor.
    Sdkman(crate::managers::sdkman::Job),
    /// The newest Node.js release on the channel nvm's default alias names.
    Nvm(crate::managers::nvm::Job),
    /// The Rust version published on a rustup channel.
    Rustup { channel: String },
    /// The newest version winget's source lists for a package, for a row
    /// whose update is `winget upgrade`: that is what the update can install,
    /// and the publisher's releases can be ahead of it.
    Winget { program: String, id: String },
}

/// What a scan of the machine found, before the slow readings.
#[derive(Clone, Debug)]
pub struct Probe {
    pub system: SystemRef,
    pub items: Vec<Item>,
    pub notes: Vec<Note>,
    pub version_jobs: Vec<VersionJob>,
    pub latest_jobs: Vec<LatestJob>,
    /// The latest versions of mise's tools, read in one call.
    pub mise_job: Option<LatestBatch>,
    pub(crate) skill_jobs: Vec<crate::skills::Job>,
}

impl Probe {
    /// A skills-only query should never run a program found on PATH.
    pub(crate) fn skills(sys: &dyn System, dirs: &Dirs) -> Self {
        let mut probe = Self {
            system: SystemRef::read(sys),
            items: vec![],
            notes: vec![],
            version_jobs: vec![],
            latest_jobs: vec![],
            mise_job: None,
            skill_jobs: vec![],
        };
        crate::skills::add(sys, dirs, &mut probe);
        probe
    }

    /// How many readings are still to come: one for each job, and one for
    /// each tool of the mise call.
    pub fn readings(&self) -> usize {
        self.version_jobs.len()
            + self.latest_jobs.len()
            + self.skill_jobs.len()
            + self.mise_job.as_ref().map_or(0, |job| job.tools.len())
    }
}

/// Collect the full inventory for the interactive view and unfiltered lists.
pub fn probe(sys: &dyn System, catalog: &Catalog, dirs: &Dirs) -> Probe {
    let mut probe = programs(sys, catalog, dirs);
    crate::skills::add(sys, dirs, &mut probe);
    probe
}

/// A program-only query never reads skills or contacts their repositories.
pub(crate) fn programs(sys: &dyn System, catalog: &Catalog, dirs: &Dirs) -> Probe {
    let scan = path_scan::scan(sys, catalog, dirs);
    let mut probe = classify::classify(sys, catalog, dirs, &scan);
    crate::holds::mark(sys, dirs, &mut probe.items, &mut probe.notes);
    probe
}
