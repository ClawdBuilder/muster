//! Adopt: a program copied by hand is handed to mise. mise installs it, its
//! copy must start, and only then is the hand copy moved aside.

mod common;

use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use common::{Scripted, catalog, fixture, gather, row};
use muster::actions::{self, Output, Plan, adopt, restore};
use muster::catalog::Catalog;
use muster::checks::{self, Options};
use muster::cli::{self, Cli};
use muster::model::{How, InstallKind, Item, Owner, Report, Verb};
use muster::platform::{Dirs, SystemKind};
use muster::system::fake::{FakeRun, FakeSystem, FakeWeb, FakeWrite};
use muster::system::{FileKind, System};
use muster::ui::theme::{Depth, Ground, Theme};
use muster::ui::{Overlay, Request, Screen, Session, view};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const MISE: &str = "/home/sam/.local/bin/mise";
const SHIMS: &str = "/home/sam/.local/share/mise/shims";
const INSTALLS: &str = "/home/sam/.local/share/mise/installs";
const GH: &str = "/home/sam/.local/bin/gh";
const GH_SHIM: &str = "/home/sam/.local/share/mise/shims/gh";
const RESTORE: &str = "/home/sam/.local/share/muster/restore";
const LOG: &str = "/home/sam/.local/share/muster/log.jsonl";
/// mise's shims first, then the folder of the hand copies.
const ON_PATH: &str = "/home/sam/.local/share/mise/shims:/home/sam/.local/bin";

fn run(program: &str, args: &[&str]) -> FakeRun {
    FakeRun {
        program: program.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        ..FakeRun::default()
    }
}

fn answer(program: &str, args: &[&str], stdout: &str) -> FakeRun {
    FakeRun { stdout: stdout.to_string(), ..run(program, args) }
}

fn newest(sys: &mut FakeSystem, repo: &str, tag: &str) {
    sys.add_web(FakeWeb {
        url: format!("https://github.com/{repo}/releases/latest"),
        location: Some(format!("https://github.com/{repo}/releases/tag/{tag}")),
        ..FakeWeb::default()
    });
}

/// What `mise ls --global --json` prints for one tool.
fn listed(tool: &str, version: &str, requested: &str) -> String {
    format!(
        r#"{{"{tool}": [{{"version": "{version}", "requested_version": "{requested}", "install_path": "{INSTALLS}/{tool}/{version}", "installed": true, "active": true}}]}}"#
    )
}

/// A Linux machine with a hand copy of gh 2.92.0 in ~/.local/bin, the
/// newest gh 2.106.0, and mise with no tools yet when `with_mise`.
fn machine(path: &str, with_mise: bool) -> FakeSystem {
    let mut sys = FakeSystem::new(SystemKind::Linux);
    sys.set_env("HOME", "/home/sam").set_env("PATH", path);
    sys.add_folder(SHIMS);
    sys.add_file(GH, "\u{0}ELF github.com/cli/cli\u{0}");
    sys.add_simple_run(GH, &["--version"], "gh version 2.92.0 (2026-04-28)\n");
    newest(&mut sys, "cli/cli", "v2.106.0");
    if with_mise {
        sys.add_file(MISE, "\u{0}ELF see https://mise.jdx.dev for help\u{0}");
        sys.add_simple_run(MISE, &["--version"], "2026.12.6 linux-x64 (2026-12-01)\n");
        newest(&mut sys, "jdx/mise", "v2026.12.6");
        sys.add_simple_run(MISE, &["ls", "--global", "--json"], "{}");
    }
    sys
}

/// The Linux fixture read as if muster ran on that Linux itself rather than
/// across from Windows, so the answers do not depend on the host.
fn plain_linux() -> FakeSystem {
    let mut sys = fixture("linux-wsl");
    sys.set_env("WSL_DISTRO_NAME", "");
    sys
}

/// `mise use --global <tool>@<spec>` that works: it writes the shim, and
/// from then on mise lists the tool and calls it current.
fn mise_use_works(sys: &mut FakeSystem, tool: &str, spec: &str, version: &str, shim_says: &str) {
    sys.add_run(FakeRun {
        stdout: format!("mise {tool}@{version} installed\n"),
        writes: vec![FakeWrite { path: format!("{SHIMS}/{tool}"), text: "#!mise shim".to_string() }],
        then: vec![
            answer(MISE, &["ls", "--global", "--json"], &listed(tool, version, spec)),
            answer(MISE, &["outdated", "--global", "--json"], "{}"),
        ],
        ..run(MISE, &["use", "--global", &format!("{tool}@{spec}")])
    });
    sys.add_simple_run(&format!("{SHIMS}/{tool}"), &["--version"], shim_says);
}

fn plan_of(sys: &FakeSystem, item: &Item, version: Option<&str>) -> Result<Plan, String> {
    adopt::plan(sys, &catalog(), &Dirs::read(sys), item, version)
}

fn carry(sys: &Arc<FakeSystem>, plan: &Plan) -> Result<actions::Outcome, String> {
    actions::carry_out(sys.clone(), catalog(), plan, Options::default(), Output::Kept)
}

fn gh(report: &Report) -> &Item {
    row(report, "GitHub CLI")
}

#[test]
fn a_hand_copy_is_offered_to_mise_with_the_exact_command() {
    let (sys, report) = gather(machine(ON_PATH, true));
    let gh = gh(&report);
    assert_eq!(gh.owner, Owner::Nobody);
    let action = gh.action(Verb::Adopt).expect("an adoption");
    assert_eq!(action.how, How::Adopt);
    assert_eq!(action.command, [MISE, "use", "--global", "gh@latest"]);
    assert_eq!(action.short_command().as_deref(), Some("mise use --global gh@latest"));
    assert_eq!(
        action.text.as_deref(),
        Some("install gh with mise and move /home/sam/.local/bin/gh to muster's restore folder")
    );

    let plan = plan_of(&sys, gh, None).expect("a plan");
    assert!(plan.blocked.is_none(), "{:?}", plan.blocked);
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    assert!(plan.asks_nothing(), "the screen stays open for it");
    let text = actions::describe(&plan);
    for part in [
        "Adopt GitHub CLI 2.92.0",
        "  Command:  mise use --global gh@latest",
        &format!("  Program:  {MISE}"),
        &format!("  File:     {GH}"),
        "mise installs gh@latest and adds it to its global config.",
        &format!("muster starts the new shim in {SHIMS} with `--version` to check that it runs."),
        &format!("Only then does muster move {GH} to {RESTORE}. It is not deleted."),
        "If mise fails, or its copy does not start, the hand copy is not touched.",
    ] {
        assert!(text.contains(part), "{part:?} is not in:\n{text}");
    }
    assert!(sys.ran().iter().all(|line| !line.contains(" use ")), "nothing was changed: {:?}", sys.ran());
}

#[test]
fn adopting_installs_with_mise_checks_the_shim_and_then_moves_the_hand_copy() {
    let mut machine = machine(ON_PATH, true);
    mise_use_works(&mut machine, "gh", "latest", "2.106.0", "gh version 2.106.0 (2026-12-01)\n");
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    let outcome = carry(&sys, &plan).expect("adopted");
    sys.assert_clean();

    // The steps, in order: mise, then the new shim by its full path.
    let ran = sys.ran();
    let at = |line: &str| ran.iter().position(|done| done == line).unwrap_or_else(|| panic!("{line}: {ran:?}"));
    assert!(at(&format!("{MISE} use --global gh@latest")) < at(&format!("{GH_SHIM} --version")));

    // The hand copy is in the restore folder; the row is mise's now.
    assert!(sys.info(GH).is_err(), "the hand copy was moved");
    let moved = restore::list(sys.as_ref(), &Dirs::read(sys.as_ref()));
    assert_eq!(moved.len(), 1);
    assert_eq!((moved[0].id.as_str(), moved[0].origin.as_str()), ("20261203-100000-gh", GH));
    assert_eq!(moved[0].link, None);
    let after = outcome.after.as_ref().expect("mise's row");
    assert_eq!(after.paths.found, GH_SHIM);
    assert_eq!(after.install.kind, InstallKind::Mise);
    assert_eq!(after.catalog.as_deref(), Some("gh"));
    assert_eq!(after.installed.version.as_deref(), Some("2.106.0"));
    assert_eq!(
        outcome.message,
        format!(
            "GitHub CLI is now managed by mise: 2.106.0 at {GH_SHIM} (current).\n\
             Moved the hand copy to {RESTORE}/20261203-100000-gh/gh.\n\
             To undo: `muster restore 20261203-100000-gh`, then `mise unuse --global gh`.\n\
             If your current shell still remembers the old path, run: hash -r"
        )
    );

    // The log has the adoption and the row after it.
    let log = sys.text_of(LOG).expect("a log");
    let entry: serde_json::Value = serde_json::from_str(log.lines().last().expect("a line")).expect("JSON");
    assert_eq!(entry["verb"], "adopt");
    assert_eq!(entry["exit"], 0);
    assert_eq!(entry["after"]["version"], "2.106.0");

    // `muster restore` brings the hand copy back.
    restore::put_back(sys.as_ref(), &moved[0]).expect("put back");
    assert!(sys.info(GH).is_ok_and(|info| info.kind == FileKind::File));
}

#[test]
fn a_link_into_the_home_folder_is_moved_as_a_link() {
    let mut machine = machine(ON_PATH, true);
    let real = "/home/sam/.local/mongosh/bin/mongosh";
    let link = "/home/sam/.local/bin/mongosh";
    machine.add_file(real, "\u{0}ELF @mongosh/cli-repl\u{0}");
    machine.add_link(link, "../mongosh/bin/mongosh");
    machine.add_simple_run(link, &["--version"], "2.5.0\n");
    newest(&mut machine, "mongodb-js/mongosh", "v2.5.9");
    mise_use_works(&mut machine, "mongosh", "latest", "2.5.9", "2.5.9\n");
    let (sys, report) = gather(machine);
    let mongosh = row(&report, "MongoDB Shell");
    assert_eq!(mongosh.paths.real, real);
    let plan = plan_of(&sys, mongosh, None).expect("a plan");
    assert!(plan.blocked.is_none(), "{:?}", plan.blocked);
    let text = actions::describe(&plan);
    assert!(
        text.contains(&format!(
            "{link} is a link to {real}. The link is moved; the file it leads to stays where it is."
        )),
        "{text}"
    );

    let outcome = carry(&sys, &plan).expect("adopted");
    assert!(sys.info(link).is_err());
    assert!(sys.info(real).is_ok_and(|info| info.kind == FileKind::File), "the program's folder is left alone");
    let moved = restore::list(sys.as_ref(), &Dirs::read(sys.as_ref()));
    assert_eq!(moved[0].link.as_deref(), Some("../mongosh/bin/mongosh"));
    assert!(sys.info(&moved[0].file).is_ok_and(|info| info.kind == FileKind::Link), "moved as a link");
    assert_eq!(outcome.after.map(|after| after.paths.found), Some(format!("{SHIMS}/mongosh")));

    // Put back, the link leads to the program again.
    restore::put_back(sys.as_ref(), &moved[0]).expect("put back");
    assert_eq!(muster::system::resolve(sys.as_ref(), link).map(|(path, _)| path), Ok(real.to_string()));
}

#[test]
fn a_link_out_of_the_home_folder_is_not_moved() {
    let mut sys = machine(ON_PATH, false);
    sys.add_file("/opt/tools/pandoc", "x");
    sys.add_link("/home/sam/.local/bin/pandoc-link", "/opt/tools/pandoc");
    sys.add_link("/home/sam/.local/bin/gone", "/home/sam/nowhere");
    let dirs = Dirs::read(&sys);
    let item = |path: &str| {
        let mut item = muster::model::Item {
            id: format!("linux:program:x:{path}"),
            kind: muster::model::Kind::Program,
            name: "x".into(),
            catalog: None,
            likely: Vec::new(),
            system: muster::model::SystemRef { kind: SystemKind::Linux, wsl: None },
            paths: Default::default(),
            file: Default::default(),
            install: Default::default(),
            owner: Owner::Nobody,
            installed: Default::default(),
            latest: Default::default(),
            status: Default::default(),
            evidence: Vec::new(),
            actions: Vec::new(),
            held: None,
        };
        item.paths.found = path.to_string();
        item
    };
    let outside = restore::move_aside(&sys, &dirs, &item("/home/sam/.local/bin/pandoc-link")).unwrap_err();
    assert_eq!(
        outside,
        "/home/sam/.local/bin/pandoc-link is a link to /opt/tools/pandoc, outside your home folder, so muster does not move it."
    );
    let broken = restore::move_aside(&sys, &dirs, &item("/home/sam/.local/bin/gone")).unwrap_err();
    assert!(broken.starts_with("/home/sam/.local/bin/gone is a broken link"), "{broken}");
    assert!(sys.info("/home/sam/.local/bin/pandoc-link").is_ok() && sys.info("/home/sam/.local/bin/gone").is_ok());
}

#[test]
fn without_mise_the_adoption_is_a_hint() {
    let (sys, report) = gather(machine("/home/sam/.local/bin", false));
    let action = gh(&report).action(Verb::Adopt).expect("a hint");
    assert_eq!(action.how, How::Hint);
    let hint = "Install mise to manage GitHub CLI automatically (https://mise.jdx.dev), add its shims folder to PATH, \
                then run: muster adopt gh";
    assert_eq!(action.text.as_deref(), Some(hint));
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    assert_eq!(plan.blocked.as_deref(), Some(hint));

    let mut prompter = Scripted::new(true);
    adopt::act(sys.clone(), catalog(), "gh", None, Options::default(), &mut prompter).expect("shown");
    assert!(prompter.asked.is_empty() && prompter.text().contains(hint));
}

#[test]
fn without_the_shims_on_path_the_adoption_is_refused() {
    let (sys, report) = gather(machine("/home/sam/.local/bin", true));
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    assert_eq!(
        plan.blocked.as_deref(),
        Some(
            "mise's shims folder (/home/sam/.local/share/mise/shims) is not on PATH, so once the hand copy is moved \
             aside `gh` would not be found. Add this line to your shell's startup file (such as ~/.bashrc), then \
             open a new terminal: export PATH=\"$HOME/.local/share/mise/shims:$PATH\""
        )
    );
    assert_eq!(carry(&sys, &plan).map(|_| ()), Err(plan.blocked.clone().unwrap_or_default()));
    assert!(sys.info(GH).is_ok());
    assert!(!sys.ran().iter().any(|line| line.contains(" use ")));
}

#[test]
fn crossing_a_major_version_is_warned_about_and_can_be_avoided() {
    let mut machine = machine(ON_PATH, true);
    machine.add_file("/home/sam/.local/bin/helm", "\u{0}ELF helm.sh/helm/v3\u{0}");
    machine.add_simple_run("/home/sam/.local/bin/helm", &["version", "--short"], "v3.14.0+g3fc9f4b\n");
    newest(&mut machine, "helm/helm", "v4.3.2");
    let (sys, report) = gather(machine);
    let helm = row(&report, "Helm");
    let plan = plan_of(&sys, helm, None).expect("a plan");
    assert_eq!(
        plan.warnings,
        ["This crosses a major version (3.14.0 to 4.3.2). To stay on 3.x instead, run: muster adopt helm --version 3"]
    );
    assert!(actions::describe(&plan).contains("  Warning:  This crosses a major version (3.14.0 to 4.3.2)."));

    let pinned = plan_of(&sys, helm, Some("3")).expect("a plan");
    assert_eq!(pinned.action.command, [MISE, "use", "--global", "helm@3"]);
    assert!(pinned.warnings.is_empty(), "{:?}", pinned.warnings);
    assert!(pinned.changes[0].starts_with("mise installs helm@3 "), "{:?}", pinned.changes);

    let refused = plan_of(&sys, helm, Some("-rf")).map(|_| ());
    assert_eq!(
        refused,
        Err("\"-rf\" is not a version mise can be asked for. Give a version such as 3, 3.14 or 3.14.0, or latest."
            .to_string())
    );
}

#[test]
fn a_published_version_older_than_the_hand_copy_is_warned_about() {
    let mut machine = machine(ON_PATH, true);
    machine.add_simple_run(GH, &["--version"], "gh version 2.200.0 (2026-12-01)\n");
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    assert_eq!(
        plan.warnings,
        ["The published version (2.106.0) is older than the hand copy (2.200.0). mise would install 2.106.0."]
    );
}

#[test]
fn when_mise_fails_the_hand_copy_is_not_touched() {
    let mut machine = machine(ON_PATH, true);
    machine.add_run(FakeRun {
        stderr: "mise ERROR HTTP status client error (403 Forbidden) for url (https://api.github.com/repos/cli/cli)\n\
                 mise ERROR API rate limit exceeded\n"
            .to_string(),
        exit: 1,
        ..run(MISE, &["use", "--global", "gh@latest"])
    });
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    let error = carry(&sys, &plan).map(|_| ()).unwrap_err();
    for part in [
        "`mise use --global gh@latest` ended with exit code 1.",
        "Its last lines:",
        "  mise ERROR API rate limit exceeded",
        "GitHub API rate limit reached; set GITHUB_TOKEN (e.g. export GITHUB_TOKEN=$(gh auth token)). Then try again.",
        "/home/sam/.local/bin/gh was not touched.",
    ] {
        assert!(error.contains(part), "{part:?} is not in:\n{error}");
    }
    assert!(sys.info(GH).is_ok_and(|info| info.kind == FileKind::File));
    assert!(!sys.ran().iter().any(|line| line.starts_with(GH_SHIM)), "the shim is not tried");
    assert!(restore::list(sys.as_ref(), &Dirs::read(sys.as_ref())).is_empty());
    let log = sys.text_of(LOG).expect("a log");
    assert!(log.contains("\"verb\":\"adopt\"") && log.contains("\"error\""), "{log}");
}

#[test]
fn on_the_terminal_a_failure_gives_the_token_tip_in_general() {
    let mut machine = machine(ON_PATH, true);
    machine.add_run(FakeRun { exit: 1, ..run(MISE, &["use", "--global", "gh@latest"]) });
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    let error = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Terminal)
        .map(|_| ())
        .unwrap_err();
    assert!(error.contains("If it reported a GitHub rate limit (403), set GITHUB_TOKEN"), "{error}");
    assert!(error.ends_with("/home/sam/.local/bin/gh was not touched."), "{error}");
}

#[test]
fn when_mise_s_copy_does_not_start_the_hand_copy_is_not_touched() {
    // The shim is there and fails.
    let mut machine = machine(ON_PATH, true);
    mise_use_works(&mut machine, "gh", "latest", "2.106.0", "");
    machine.add_run(FakeRun { exit: 127, ..run(GH_SHIM, &["--version"]) });
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    let error = carry(&sys, &plan).map(|_| ()).unwrap_err();
    assert_eq!(
        error,
        format!(
            "mise installed gh, but its copy did not start: `{GH_SHIM} --version` ended with exit code 127. \
             {GH} was not touched. To undo mise's part, run: mise unuse --global gh"
        )
    );
    assert!(sys.info(GH).is_ok());

    // No shim at all.
    let mut bare = self::machine(ON_PATH, true);
    bare.add_run(run(MISE, &["use", "--global", "gh@latest"]));
    let (sys, report) = gather(bare);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    let error = carry(&sys, &plan).map(|_| ()).unwrap_err();
    assert_eq!(
        error,
        format!(
            "mise installed gh, but its shim for `gh` is not in {SHIMS}. {GH} was not touched. To undo mise's \
             part, run: mise unuse --global gh"
        )
    );
    assert!(sys.info(GH).is_ok());
}

#[test]
fn rows_without_a_verified_mise_tool_are_not_adopted() {
    let (sys, report) = gather(plain_linux());
    let dirs = Dirs::read(sys.as_ref());
    let why =
        |name: &str| adopt::plan(sys.as_ref(), &catalog(), &dirs, row(&report, name), None).map(|_| ()).unwrap_err();
    assert_eq!(
        why("Concourse fly"),
        "muster offers no adopt for Concourse fly: it updates itself, so it needs no manager."
    );
    assert_eq!(why("uv"), "muster offers no adopt for uv: it updates itself, so it needs no manager.");
    assert_eq!(why("dsh"), "muster offers no adopt for dsh: npm already manages it.");
    assert_eq!(why("mytool"), "muster offers no adopt for mytool: muster does not act on files it has not identified.");
    // Self-updaters and npm packages carry no adoption at all.
    for name in ["Concourse fly", "uv", "Antigravity", "Claude Code", "dsh", "prettier"] {
        assert!(row(&report, name).action(Verb::Adopt).is_none(), "{name}");
    }
}

#[test]
fn muster_does_not_guess_a_mise_tool_from_the_file_name() {
    // An entry of the user's own that names no mise tool and has no update
    // command of its own: nothing says which mise tool it would be.
    const OWN: &str = r#"format = 1
[[program]]
id = "lintkit"
name = "lintkit"
commands = ["lintkit"]
homepage = "https://example.com/lintkit"

  [[program.install]]
  kind = "file"
  contains = "lintkit/"
  version_args = ["--version"]

  [program.latest]
  source = "github"
  repo = "example/lintkit"
"#;
    let mut own = Catalog::built_in();
    own.add_file("own.toml", OWN, false);
    assert!(own.problems().is_empty(), "{:?}", own.problems());
    let own = Arc::new(own);
    let mut machine = machine(ON_PATH, true);
    machine.add_file("/home/sam/.local/bin/lintkit", "\u{0}ELF lintkit/\u{0}");
    machine.add_simple_run("/home/sam/.local/bin/lintkit", &["--version"], "lintkit 1.4.0\n");
    newest(&mut machine, "example/lintkit", "v1.4.0");
    let sys = Arc::new(machine);
    let report = checks::gather(sys.clone(), own.clone(), Options::default());
    let lintkit = row(&report, "lintkit");
    assert!(lintkit.action(Verb::Adopt).is_none());
    let dirs = Dirs::read(sys.as_ref());
    let error = adopt::plan(sys.as_ref(), &own, &dirs, lintkit, None).map(|_| ()).unwrap_err();
    assert_eq!(
        error,
        "muster offers no adopt for lintkit: the catalog names no mise tool for it, and muster does not guess one \
         from the file name."
    );
    sys.assert_clean();
}

#[test]
fn a_held_row_is_not_adopted() {
    let mut machine = machine(ON_PATH, true);
    machine.add_file(
        "/home/sam/.config/muster/holds.toml",
        "format = 1\n\n[[hold]]\nid = \"linux:program:gh:/home/sam/.local/bin/gh\"\nname = \"GitHub CLI\"\n",
    );
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    assert_eq!(
        plan.blocked.as_deref(),
        Some("GitHub CLI is held. Unhold it first with `muster unhold gh` or press h.")
    );
}

#[test]
fn the_command_line_shows_asks_and_takes_a_version() {
    let mut machine = machine(ON_PATH, true);
    mise_use_works(&mut machine, "gh", "2", "2.106.0", "gh version 2.106.0\n");
    let sys = Arc::new(machine);
    let mut out = Vec::new();

    // No: nothing is run.
    let mut prompter = Scripted::new(false);
    let cli = Cli::parse_from(["muster", "adopt", "gh", "--version", "2"]);
    cli::run(&cli, sys.clone(), &mut out, &mut prompter, false).expect("asked");
    assert_eq!(prompter.asked, ["Adopt it?"]);
    assert!(prompter.text().contains("Command:  mise use --global gh@2"), "{}", prompter.text());
    assert!(prompter.text().ends_with("Nothing was changed."));
    assert!(!sys.ran().iter().any(|line| line.contains(" use ")));

    // Yes: it runs, with mise's output on the terminal.
    let mut prompter = Scripted::new(true);
    cli::run(&cli, sys.clone(), &mut out, &mut prompter, false).expect("adopted");
    assert!(sys.ran().contains(&format!("{MISE} use --global gh@2")));
    assert!(prompter.text().contains("GitHub CLI is now managed by mise: 2.106.0"), "{}", prompter.text());
    sys.assert_clean();
}

// The screen

fn press(screen: &mut Screen, code: KeyCode) -> Option<Request> {
    screen.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn screen_text(screen: &mut Screen, width: u16, height: u16) -> String {
    let theme = Theme { depth: Depth::None, ground: Ground::Dark };
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a terminal in memory");
    terminal.draw(|frame| view::draw(frame, screen, &theme)).expect("drawn");
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_adopts_inside_the_screen_and_the_row_becomes_mise_s() {
    let mut machine = machine(ON_PATH, true);
    mise_use_works(&mut machine, "gh", "latest", "2.106.0", "gh version 2.106.0\n");
    let sys = Arc::new(machine);
    let mut session = Session::new(sys.clone(), false, false);
    let mut screen = Screen::new(false, false);
    let inbox = session.load();
    while let Ok(msg) = inbox.recv_timeout(Duration::from_secs(60)) {
        session.absorb(&mut screen, msg);
    }
    press(&mut screen, KeyCode::Char('/'));
    for letter in "github".chars() {
        press(&mut screen, KeyCode::Char(letter));
    }
    press(&mut screen, KeyCode::Enter);
    let seen = screen_text(&mut screen, 130, 46);
    assert!(seen.contains("Adopt      /home/sam/.local/bin/mise use --global gh@latest  (a)"), "{seen}");
    assert!(seen.contains("a adopt") && seen.contains("h hold"), "{seen}");

    let Some(Request::Plan(Verb::Adopt)) = press(&mut screen, KeyCode::Char('a')) else {
        panic!("a plans an adoption")
    };
    session.open_plan(&mut screen, Verb::Adopt);
    let Overlay::Confirm(plan) = screen.overlay.clone() else { panic!("a confirmation: {:?}", screen.overlay) };
    assert!(screen_text(&mut screen, 130, 46).contains("Adopt it?"));
    assert!(plan.asks_nothing());

    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else { panic!("y runs it") };
    let done = session.start(&mut screen, &plan);
    let Overlay::Running { title, what, .. } = &screen.overlay else { panic!("running") };
    assert_eq!((title.as_str(), what.as_str()), ("Adopt GitHub CLI", "mise use --global gh@latest"));
    let result = done.recv_timeout(Duration::from_secs(60)).expect("a result");
    let text = session.finish(&mut screen, result);
    screen.done(&text, Duration::from_secs(3));
    assert!(text.starts_with("GitHub CLI is now managed by mise: 2.106.0"), "{text}");

    // The row is mise's now, and it is the selected one.
    let selected = screen.selected().expect("a row").clone();
    assert_eq!((selected.paths.found.as_str(), selected.install.kind), (GH_SHIM, InstallKind::Mise));
    assert!(screen.items.iter().all(|item| item.paths.found != GH));
    sys.assert_clean();
}

#[test]
fn a_on_a_row_that_cannot_be_adopted_says_why() {
    let sys = Arc::new(plain_linux());
    let mut session = Session::new(sys.clone(), false, false);
    let mut screen = Screen::new(false, false);
    let inbox = session.load();
    while let Ok(msg) = inbox.recv_timeout(Duration::from_secs(60)) {
        session.absorb(&mut screen, msg);
    }
    press(&mut screen, KeyCode::Char('/'));
    for letter in "concourse".chars() {
        press(&mut screen, KeyCode::Char(letter));
    }
    press(&mut screen, KeyCode::Enter);
    session.open_plan(&mut screen, Verb::Adopt);
    let Overlay::Notice { title, text } = &screen.overlay else { panic!("a notice") };
    assert_eq!(title, "Adopt Concourse fly");
    assert!(text.contains("it updates itself, so it needs no manager"), "{text}");
}
