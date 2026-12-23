//! Skill comparisons, independent copies and reversible migrations.
//! list --kind skills --json remains inventory format 1.
use super::coverage;
use crate::actions::{
    Prompter,
    sharing::{self, Plan},
};
use crate::system::System;
use std::io::Write;

#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Compare copies with this name or installation path. Add --wsl on Windows.
    Show {
        /// Skill name or full installation folder path.
        skill: String,
        #[arg(long)]
        json: bool,
    },
    /// Copy only into a missing local destination after confirmation.
    Share {
        /// Skill name or full installation folder path.
        source: String,
        #[arg(long)]
        to: String,
        /// Print the plan without prompting or changing files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Save this local source and a comma-separated set of preferred search folders.
    Prefer {
        /// Skill name or full installation folder path.
        source: String,
        #[arg(long, value_delimiter = ',', required = true)]
        to: Vec<String>,
        /// Print the plan without prompting or changing files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Consolidate identical copies into a single local master after review.
    Centralize {
        /// Skill name or full installation folder path.
        source: String,
        /// Universal uses ~/.agents/skills. Selective uses Muster's data folder. Independent leaves the current layout alone.
        #[arg(long, value_enum, default_value = "universal")]
        mode: sharing::Mode,
        /// Additional personal roots, separated by commas. The source stays available.
        #[arg(long, value_delimiter = ',')]
        to: Vec<String>,
        /// Print the plan without prompting or changing files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Review the local placement receipts, including interrupted operations.
    History,
    /// Restore the original layout or move an unchanged independent copy aside.
    Undo {
        /// Placement ID from muster skills history.
        id: String,
        /// Print the plan without prompting or changing files.
        #[arg(long)]
        dry_run: bool,
    },
    #[command(hide = true)]
    Snapshot { key: String },
}

pub fn run(
    cmd: &Command,
    sys: &dyn System,
    wsl: bool,
    out: &mut dyn Write,
    prompter: &mut dyn Prompter,
) -> Result<(), String> {
    // A local file name or a WSL peer may contain terminal escape sequences.
    // JSON already escapes controls. Preserve the line breaks in the format.
    let mut print = |mut text: String| {
        text.retain(|c| c == '\n' || !c.is_control());
        writeln!(out, "{text}").map_err(|e| e.to_string())
    };
    if wsl && !matches!(cmd, Command::Show { .. }) {
        return Err(
            "Only comparisons support --wsl. Open Muster inside the target environment for local actions.".into()
        );
    }
    let mut confirm = |plan: Plan, dry: bool| {
        print(plan.preview())?;
        if !dry && !plan.unchanged() {
            if prompter.confirm("Apply this change?") {
                print(sharing::apply(sys, &plan)?)?;
            } else {
                print("Cancelled. No changes made.".into())?;
            }
        }
        Ok(())
    };
    match cmd {
        Command::Show { skill, json } => {
            let report = coverage::inspect(sys, skill, wsl)?;
            print(if *json { serde_json::to_string_pretty(&report).map_err(|e| e.to_string())? } else { report.text() })
        }
        Command::Snapshot { key } => print(coverage::export(sys, key)?),
        Command::Share { source, to, dry_run } => confirm(sharing::share(sys, source, to)?, *dry_run),
        Command::Prefer { source, to, dry_run } => confirm(sharing::prefer(sys, source, to)?, *dry_run),
        Command::Centralize { source, mode, to, dry_run } => {
            confirm(sharing::centralize(sys, source, *mode, to)?, *dry_run)
        }
        Command::Undo { id, dry_run } => confirm(sharing::undo(sys, id)?, *dry_run),
        Command::History => {
            let history = sharing::history(sys, None)?;
            if history.is_empty() {
                return print("No local skill placements.".into());
            }
            for p in history {
                print(format!("{}   {}   {}", p.id, p.status, p.destination))?;
            }
            Ok(())
        }
    }
}
