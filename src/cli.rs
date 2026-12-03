//! The command line: its definitions, and the commands that print.

use std::io::{self, IsTerminal, Write};
use std::sync::Arc;

use clap::{Parser, Subcommand, ValueEnum};

use crate::actions::{self, Prompter, restore};
use crate::catalog::Catalog;
use crate::checks::{self, Options};
use crate::model::{Kind, Verb};
use crate::output::{json, table};
use crate::platform::Dirs;
use crate::system::System;
use crate::wsl;

#[derive(Debug, Parser)]
#[command(
    name = "muster",
    version,
    about = "Shows what is installed, what has an update, and lets you update or remove it.",
    long_about = "Shows what is installed on this machine, what has an update, and lets you update or remove it.\n\n\
                  With no command, muster opens its screen. When the output is not a terminal it prints the list.\n\
                  muster reads what already exists. It runs only programs it has identified, and it asks before every action."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Make no web requests. Every latest version is "not checked".
    #[arg(long, global = true)]
    pub offline: bool,

    /// On Windows, add the rows of the WSL system. They are read-only from Windows.
    #[arg(long, global = true)]
    pub wsl: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Print the list.
    List {
        /// Print JSON (format 1) and nothing else.
        #[arg(long)]
        json: bool,
        /// Show only one kind of row.
        #[arg(long, value_enum)]
        kind: Option<KindArg>,
        /// Print a marker line before the JSON. Used when Windows reads WSL.
        #[arg(long, hide = true)]
        marker: bool,
    },
    /// Update one item: shows the command, asks, runs it, reads the item again.
    Update {
        /// A row's id or path, or its catalog id or name when that names one row (for example: codex).
        id: String,
    },
    /// Remove one item: shows what will happen, asks, then does it.
    Remove {
        /// A row's id or path, or its catalog id or name when that names one row.
        id: String,
    },
    /// List the programs muster moved aside, or put one back.
    Restore {
        /// The entry to put back, as shown by `muster restore`.
        entry: Option<String>,
    },
    /// Show where the catalog files are and check them.
    Catalog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum KindArg {
    Agents,
    Programs,
    Scripts,
    Leftovers,
    Unknown,
}

impl KindArg {
    fn kind(self) -> Kind {
        match self {
            KindArg::Agents => Kind::Agent,
            KindArg::Programs => Kind::Program,
            KindArg::Scripts => Kind::Script,
            KindArg::Leftovers => Kind::Leftover,
            KindArg::Unknown => Kind::Unknown,
        }
    }
}

/// Asks on the terminal. When there is no terminal to ask on, the answer is no.
pub struct TerminalPrompter;

impl Prompter for TerminalPrompter {
    fn say(&mut self, text: &str) {
        println!("{text}");
    }

    fn confirm(&mut self, question: &str) -> bool {
        if !io::stdin().is_terminal() {
            println!("muster asks before every action, and there is no terminal to ask on.");
            return false;
        }
        print!("{question} [y/N] ");
        let _ = io::stdout().flush();
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer).is_err() {
            return false;
        }
        matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
    }
}

/// Runs a command that prints. Returns the exit code: 0 unless muster itself
/// failed. Finding updates is not a failure.
pub fn run(
    cli: &Cli,
    sys: Arc<dyn System>,
    out: &mut dyn Write,
    prompter: &mut dyn Prompter,
    colour: bool,
) -> Result<u8, String> {
    let dirs = Dirs::read(sys.as_ref());
    let catalog = Arc::new(Catalog::load(sys.as_ref(), &dirs));
    let options = Options { offline: cli.offline };
    let written = |result: io::Result<()>| match result {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            Err(format!("the output could not be written: {error}"))
        }
        _ => Ok(()),
    };
    match &cli.command {
        None => list(cli, sys, catalog, out, false, None, false, colour).and_then(written).map(|()| 0),
        Some(Command::List { json, kind, marker }) => {
            list(cli, sys, catalog, out, *json, *kind, *marker, colour).and_then(written).map(|()| 0)
        }
        Some(Command::Update { id }) => actions::act(sys, catalog, id, Verb::Update, options, prompter).map(|()| 0),
        Some(Command::Remove { id }) => actions::act(sys, catalog, id, Verb::Remove, options, prompter).map(|()| 0),
        Some(Command::Restore { entry }) => {
            restore_command(sys.as_ref(), &dirs, entry.as_deref(), prompter).map(|()| 0)
        }
        Some(Command::Catalog) => {
            let (text, passed) = catalog_report(&catalog, &dirs);
            written(out.write_all(text.as_bytes()))?;
            Ok(if passed { 0 } else { 1 })
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn list(
    cli: &Cli,
    sys: Arc<dyn System>,
    catalog: Arc<Catalog>,
    out: &mut dyn Write,
    as_json: bool,
    kind: Option<KindArg>,
    marker: bool,
    colour: bool,
) -> Result<io::Result<()>, String> {
    let mut report = checks::gather(Arc::clone(&sys), catalog, Options { offline: cli.offline });
    if cli.wsl {
        let rows = wsl::read(sys.as_ref(), cli.offline);
        report.items.extend(rows.items);
        report.notes.extend(rows.notes);
        report.refresh_summary();
    }
    let kinds: Vec<Kind> = kind.iter().map(|kind| kind.kind()).collect();
    // The summary counts the rows that are shown.
    if !kinds.is_empty() {
        report.items.retain(|item| kinds.contains(&item.kind));
        report.refresh_summary();
    }
    let text = if as_json {
        json::render(&report, marker)
    } else {
        let expand_managed = kinds.contains(&Kind::Program);
        table::render(&report, &table::TableOptions { colour, kinds, expand_managed })
    };
    Ok(out.write_all(text.as_bytes()))
}

fn restore_command(
    sys: &dyn System,
    dirs: &Dirs,
    wanted: Option<&str>,
    prompter: &mut dyn Prompter,
) -> Result<(), String> {
    let entries = restore::list(sys, dirs);
    let Some(wanted) = wanted else {
        if entries.is_empty() {
            prompter.say("Nothing has been moved aside.");
            return Ok(());
        }
        prompter.say("Moved aside. Put one back with: muster restore <entry>");
        prompter.say("");
        for entry in &entries {
            let version = entry.version.as_deref().map(|version| format!(" {version}")).unwrap_or_default();
            prompter.say(&format!("  {}", entry.id));
            prompter.say(&format!("      {}{version}, moved {} from {}", entry.name, entry.moved, entry.origin));
        }
        return Ok(());
    };
    let entry = restore::find(&entries, wanted)?;
    prompter.say(&format!("Restore {}", entry.name));
    prompter.say("");
    prompter.say(&format!("  From:  {}", entry.file));
    prompter.say(&format!("  To:    {}", entry.origin));
    prompter.say("");
    if !prompter.confirm("Put it back?") {
        prompter.say("Nothing was changed.");
        return Ok(());
    }
    restore::put_back(sys, entry)?;
    prompter.say(&format!("{} is back at {}.", entry.name, entry.origin));
    Ok(())
}

/// The text of `muster catalog` and whether every file passed.
pub fn catalog_report(catalog: &Catalog, dirs: &Dirs) -> (String, bool) {
    let mut text = String::from("Built-in catalog (compiled into muster)\n");
    let counts = |file: &crate::catalog::FileReport| {
        let mut parts = Vec::new();
        for (count, noun) in [(file.agents, "agents"), (file.programs, "programs"), (file.managers, "managers")] {
            if count > 0 {
                parts.push(format!("{count} {noun}"));
            }
        }
        if !file.replaced.is_empty() {
            parts.push(format!("replaces: {}", file.replaced.join(", ")));
        }
        if parts.is_empty() { "no entries".to_string() } else { parts.join(", ") }
    };
    let line = |file: &crate::catalog::FileReport| match &file.problem {
        Some(problem) => format!("  {}\n      SKIPPED: {problem}\n", file.name),
        None => format!("  {}: {}\n", file.name, counts(file)),
    };
    for file in catalog.files.iter().filter(|file| file.built_in) {
        text.push_str(&line(file));
    }
    match dirs.user_catalog() {
        Some(folder) => text.push_str(&format!("\nYour catalog files (*.toml in {folder})\n")),
        None => text.push_str("\nYour catalog files (muster does not know its settings folder on this system)\n"),
    }
    let own: Vec<_> = catalog.files.iter().filter(|file| !file.built_in).collect();
    if own.is_empty() {
        text.push_str("  none\n");
    }
    for file in own {
        text.push_str(&line(file));
    }
    let skipped = catalog.problems().len();
    text.push_str(&match skipped {
        0 => format!(
            "\nAll catalog files passed their checks: {} entries, {} managers.\n",
            catalog.entries.len(),
            catalog.managers.len()
        ),
        1 => "\n1 catalog file was skipped. Its entries are not used.\n".to_string(),
        count => format!("\n{count} catalog files were skipped. Their entries are not used.\n"),
    });
    (text, skipped == 0)
}
