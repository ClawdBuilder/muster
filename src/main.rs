//! Program entry: parse the arguments, build the real system layer, run the
//! command. With no command, open the screen when there is a terminal and
//! print the list otherwise.

use std::io::{self, IsTerminal};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;

use muster::cli::{self, Cli, TerminalPrompter};
use muster::system::System;
use muster::system::real::RealSystem;

/// Whether to colour plain output: only on a terminal, and never when
/// NO_COLOR is set.
fn colour_wanted() -> bool {
    let allowed = std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty());
    let terminal = io::stdout().is_terminal();
    #[cfg(windows)]
    let terminal = terminal && crossterm::ansi_support::supports_ansi();
    allowed && terminal
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let sys: Arc<dyn System> = Arc::new(RealSystem::new());
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        muster::actions::own::clear_replaced(sys.as_ref(), &exe.to_string_lossy());
    }
    let on_terminal = io::stdout().is_terminal() && io::stdin().is_terminal();
    let result = if cli.command.is_none() && on_terminal {
        muster::ui::run(sys, cli.offline, cli.wsl).map(|()| 0)
    } else {
        let mut out = io::stdout().lock();
        cli::run(&cli, sys, &mut out, &mut TerminalPrompter, colour_wanted())
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("muster: {message}");
            ExitCode::from(1)
        }
    }
}
