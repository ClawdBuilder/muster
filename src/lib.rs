//! muster: shows what is installed on a machine, what has an update, and lets
//! the user update or remove it.
//!
//! The parts, in the order data flows through them:
//!
//! * [`catalog`] loads the built-in catalog and the user's own entries.
//! * [`system`] is the only part that touches the machine.
//! * [`probe`] finds items on PATH and reads installed versions.
//! * [`latest`] reads latest versions from the places the catalog names.
//! * [`managers`] reads the records of mise, npm, uv and cargo, and claims
//!   the files they put on PATH.
//! * [`model`] holds the item, its status, its owner and its evidence.
//! * [`holds`] keeps the rows the user holds at their version.
//! * [`checks`] runs the slow readings on threads and gathers a full report.
//! * [`actions`] updates, removes, restores and adopts, always after
//!   confirmation.
//! * [`wsl`] adds the rows of the WSL system when run on Windows.
//! * [`output`] prints the table and the JSON.
//! * [`ui`] is the terminal screen.

pub mod actions;
pub mod catalog;
pub mod checks;
pub mod cli;
pub mod holds;
pub mod latest;
pub mod managers;
pub mod model;
pub mod output;
pub mod platform;
pub mod probe;
pub mod skills;
pub mod system;
pub mod ui;
pub mod wsl;
