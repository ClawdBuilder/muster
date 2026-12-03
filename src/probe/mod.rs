//! Finding items: scans PATH, sorts each file into a group and reads the
//! installed versions that a file holds.
//!
//! Nothing here runs a program. Versions that need a program to be run, and
//! every latest version, are returned as jobs for [`crate::checks`].

use crate::catalog::Catalog;
use crate::model::{Item, Note, SystemRef};
use crate::platform::Dirs;
use crate::system::System;

pub mod classify;
pub mod identify;
pub mod path_scan;
pub mod version;

pub use version::VersionJob;

/// A latest version to read.
#[derive(Clone, Debug)]
pub struct LatestJob {
    /// The item's id.
    pub id: String,
    /// The catalog entry whose `latest` says where to read.
    pub entry: String,
}

/// What a scan of the machine found, before the slow readings.
#[derive(Clone, Debug)]
pub struct Probe {
    pub system: SystemRef,
    pub items: Vec<Item>,
    pub notes: Vec<Note>,
    pub version_jobs: Vec<VersionJob>,
    pub latest_jobs: Vec<LatestJob>,
}

pub fn probe(sys: &dyn System, catalog: &Catalog, dirs: &Dirs) -> Probe {
    let scan = path_scan::scan(sys, catalog, dirs);
    classify::classify(sys, catalog, dirs, &scan)
}
