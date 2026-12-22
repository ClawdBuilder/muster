//! Adopt: a program copied by hand is handed to a manager (mise, or winget on
//! Windows). The manager installs it, its copy must start, and only then is
//! the hand copy moved aside.

mod common;

use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use common::{Scripted, WINDOWS_MISE, WINDOWS_SHIMS, WINGET, catalog, fixture, gather, row, windows_with_mise};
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
            skill: None,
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
    adopt::act_to(sys.clone(), catalog(), "gh", None, None, Options::default(), &mut prompter).expect("shown");
    assert!(prompter.asked.is_empty() && prompter.text().contains(hint));
}

/// A Linux machine whose PATH does not have mise's shims, with this shell.
fn without_shims(shell: &str) -> FakeSystem {
    let mut sys = machine("/home/sam/.local/bin", true);
    sys.set_env("SHELL", shell);
    sys
}

const BASHRC: &str = "/home/sam/.bashrc";
/// The line that puts mise's shims on PATH in bash and zsh.
const SHIMS_LINE: &str = "export PATH=\"$HOME/.local/share/mise/shims:$PATH\"";

#[test]
fn without_the_shims_on_path_adopting_adds_them_to_the_shells_startup_file() {
    let mut machine = without_shims("/bin/bash");
    machine.add_file(BASHRC, "alias ll='ls -l'\n");
    mise_use_works(&mut machine, "gh", "latest", "2.106.0", "gh version 2.106.0 (2026-12-01)\n");
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    assert!(plan.blocked.is_none(), "{:?}", plan.blocked);
    assert_eq!(plan.path_setup.as_deref(), Some("~/.bashrc"));
    let said = format!("muster adds mise's shims folder to ~/.bashrc ({SHIMS_LINE}).");
    assert!(plan.changes.contains(&said), "{:?}", plan.changes);
    assert_eq!(sys.text_of(BASHRC).as_deref(), Some("alias ll='ls -l'\n"), "nothing is written before the yes");

    let outcome = carry(&sys, &plan).expect("adopted");
    sys.assert_clean();
    assert_eq!(
        sys.text_of(BASHRC),
        Some(format!("alias ll='ls -l'\n\n# Added by muster for mise shims\n{SHIMS_LINE}\n"))
    );
    assert!(sys.info(GH).is_err(), "the hand copy was moved");
    // muster's own PATH has the shims at once, so the new row is mise's.
    assert!(sys.env("PATH").unwrap_or_default().starts_with(SHIMS), "{:?}", sys.env("PATH"));
    let after = outcome.after.as_ref().expect("mise's row at once");
    assert_eq!((after.paths.found.as_str(), after.install.kind), (GH_SHIM, InstallKind::Mise));
    assert!(
        outcome.message.contains("Added mise shims to ~/.bashrc. Run `source ~/.bashrc` or open a new terminal."),
        "{}",
        outcome.message
    );
}

#[test]
fn zsh_and_fish_get_their_own_startup_files() {
    let fish_line = "fish_add_path $HOME/.local/share/mise/shims";
    for (shell, file, line, said) in [
        ("/usr/bin/zsh", "/home/sam/.zshrc", SHIMS_LINE, "Run `source ~/.zshrc` or open a new terminal."),
        ("/usr/bin/fish", "/home/sam/.config/fish/config.fish", fish_line, "Open a new terminal."),
    ] {
        let mut machine = without_shims(shell);
        mise_use_works(&mut machine, "gh", "latest", "2.106.0", "gh version 2.106.0 (2026-12-01)\n");
        let (sys, report) = gather(machine);
        let plan = plan_of(&sys, gh(&report), None).expect("a plan");
        let shown = file.replace("/home/sam", "~");
        assert_eq!(plan.path_setup.as_deref(), Some(shown.as_str()), "{shell}");
        let outcome = carry(&sys, &plan).expect("adopted");
        sys.assert_clean();
        assert_eq!(sys.text_of(file), Some(format!("# Added by muster for mise shims\n{line}\n")), "{shell}");
        assert!(outcome.message.contains(&format!("Added mise shims to {shown}. {said}")), "{}", outcome.message);
        assert!(outcome.after.is_some_and(|after| after.install.kind == InstallKind::Mise), "{shell}");
    }
}

#[test]
fn a_dangling_startup_link_is_not_permission_to_create_it() {
    let mut sys = without_shims("/bin/bash");
    sys.add_link(BASHRC, "/missing/profile");
    let dirs = Dirs::read(&sys);
    assert!(muster::managers::mise::ensure_shims_on_path(&sys, &dirs, SHIMS).is_err());
    assert_eq!(sys.info(BASHRC).unwrap().kind, FileKind::Link);
    assert!(!sys.env("PATH").unwrap().contains(SHIMS));
}

#[test]
fn a_startup_file_that_already_has_the_shims_is_left_as_it_is() {
    let mut machine = without_shims("/bin/bash");
    let before = format!("# mise\n{SHIMS_LINE}\n");
    machine.add_file(BASHRC, &before);
    mise_use_works(&mut machine, "gh", "latest", "2.106.0", "gh version 2.106.0 (2026-12-01)\n");
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    let outcome = carry(&sys, &plan).expect("adopted");
    assert_eq!(sys.text_of(BASHRC), Some(before), "nothing is added twice");
    assert!(
        outcome
            .message
            .contains("mise shims are already in ~/.bashrc (run `source ~/.bashrc` or open a new terminal)."),
        "{}",
        outcome.message
    );
    assert!(outcome.after.is_some_and(|after| after.install.kind == InstallKind::Mise));
}

#[test]
fn the_startup_file_is_not_touched_when_mise_or_its_shim_fails() {
    // mise fails: nothing else happens.
    let mut machine = without_shims("/bin/bash");
    machine.add_run(FakeRun {
        exit: 1,
        stderr: "mise ERROR no such tool\n".to_string(),
        ..run(MISE, &["use", "--global", "gh@latest"])
    });
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    let error = carry(&sys, &plan).expect_err("mise failed");
    assert!(error.ends_with(&format!("{GH} was not touched.")), "{error}");
    assert_eq!(sys.text_of(BASHRC), None);
    assert!(!sys.env("PATH").unwrap_or_default().contains(SHIMS));
    assert!(sys.info(GH).is_ok());

    // The new shim does not start: nothing else happens either.
    let mut machine = without_shims("/bin/bash");
    mise_use_works(&mut machine, "gh", "latest", "2.106.0", "");
    machine.add_run(FakeRun { exit: 127, ..run(GH_SHIM, &["--version"]) });
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    let error = carry(&sys, &plan).expect_err("the shim did not start");
    assert!(error.contains("its copy did not start"), "{error}");
    assert_eq!(sys.text_of(BASHRC), None);
    assert!(!sys.env("PATH").unwrap_or_default().contains(SHIMS));
    assert!(sys.info(GH).is_ok());
}

#[test]
fn without_a_startup_file_muster_can_write_the_adoption_is_refused() {
    let mut machine = without_shims("/bin/bash");
    machine.add_read_only("/home/sam");
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, gh(&report), None).expect("a plan");
    assert_eq!(plan.path_setup, None);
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
fn on_windows_adopting_with_mise_adds_the_shims_to_the_user_path() {
    let mut machine = windows_with_mise(false);
    let shim = format!(r"{WINDOWS_SHIMS}\helm.exe");
    let install = r"C:\\Users\\sam\\AppData\\Local\\mise\\installs\\helm\\4.3.2";
    let listed = format!(
        r#"{{"helm": [{{"version": "4.3.2", "requested_version": "latest", "install_path": "{install}", "installed": true, "active": true}}]}}"#
    );
    machine.add_run(FakeRun {
        stdout: "mise helm@4.3.2 installed\n".to_string(),
        writes: vec![FakeWrite { path: shim.clone(), text: "mise shim".to_string() }],
        then: vec![
            answer(WINDOWS_MISE, &["ls", "--global", "--json"], &listed),
            answer(WINDOWS_MISE, &["outdated", "--global", "--json"], "{}"),
        ],
        ..run(WINDOWS_MISE, &["use", "--global", "helm@latest"])
    });
    machine.add_simple_run(&shim, &["version", "--short"], "v4.3.2+g1\n");
    let (sys, report) = gather(machine);
    let dirs = Dirs::read(sys.as_ref());
    let plan = adopt::plan_with(sys.as_ref(), &catalog(), &dirs, helm_of(&report), None, Some("mise")).expect("a plan");
    assert!(plan.blocked.is_none(), "{:?}", plan.blocked);
    assert_eq!(plan.path_setup.as_deref(), Some("your Windows user PATH"));
    assert!(plan.changes.iter().any(|change| change == "muster adds mise's shims folder to your Windows user PATH."));
    assert!(sys.user_path().is_empty(), "nothing is changed before the yes");

    let outcome = carry(&sys, &plan).expect("adopted");
    sys.assert_clean();
    assert_eq!(sys.user_path(), [WINDOWS_SHIMS]);
    let after = outcome.after.as_ref().expect("mise's row at once");
    assert_eq!(after.install.kind, InstallKind::Mise);
    assert!(SystemKind::Windows.same(&after.paths.found, &shim), "{}", after.paths.found);
    assert!(
        outcome.message.contains("Added mise shims to your Windows user PATH. Open a new terminal for other shells."),
        "{}",
        outcome.message
    );
    // A second time, the user Path already has it.
    assert_eq!(
        muster::managers::mise::ensure_shims_on_path(sys.as_ref(), &dirs, WINDOWS_SHIMS).as_deref(),
        Ok("mise shims are already in your Windows user PATH.")
    );
    assert_eq!(sys.user_path(), [WINDOWS_SHIMS]);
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
    let preview = screen_text(&mut screen, 130, 46);
    assert!(preview.contains("a adopt") && !preview.contains("mise use"), "{preview}");
    press(&mut screen, KeyCode::Enter);
    let seen = screen_text(&mut screen, 130, 46);
    press(&mut screen, KeyCode::Enter);
    assert!(seen.contains("a  Adopt    mise use --global gh@latest"), "{seen}");
    assert!(!seen.contains("muster has no update command"), "the adoption stands alone: {seen}");
    assert!(!seen.contains("/home/sam/.local/bin/mise use"), "the record names the program, not its path: {seen}");
    assert!(seen.contains("a adopt") && seen.contains("h hold"), "{seen}");

    session.open_plan(&mut screen, Verb::Update);
    let hint = screen_text(&mut screen, 90, 24);
    assert!(hint.contains("Adopt it with mise") && hint.contains("a review adoption"), "{hint}");
    let Some(Request::Plan(Verb::Adopt)) = press(&mut screen, KeyCode::Char('a')) else {
        panic!("a plans an adoption")
    };
    session.open_plan(&mut screen, Verb::Adopt);
    let Overlay::Confirm(plan) = screen.overlay.clone() else { panic!("a confirmation: {:?}", screen.overlay) };
    let seen = screen_text(&mut screen, 130, 46);
    assert!(seen.contains(" Adopt GitHub CLI  2.92.0 ") && seen.contains("Adopt?  y yes  n no"), "{seen}");
    assert!(!seen.contains("PATH      "), "the shims are on PATH already: {seen}");
    assert!(plan.asks_nothing());

    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else { panic!("y runs it") };
    let done = session.start(&mut screen, &plan);
    let Overlay::Running { title, what, .. } = &screen.overlay else { panic!("running") };
    assert_eq!((title.as_str(), what.as_str()), ("Adopt GitHub CLI", "mise use --global gh@latest"));
    let result = done.recv_timeout(Duration::from_secs(60)).expect("a result");
    session.complete(&mut screen, &plan, result, Duration::from_secs(3));
    let compact = screen_text(&mut screen, 60, 12);
    for expected in ["Successfully adopted", "2.106.0", "Managed by", "mise", "Saved for recovery", "r recovery"] {
        assert!(compact.contains(expected), "{expected}: {compact}");
    }
    assert!(!compact.contains("muster restore") && !compact.contains("/home/sam/"), "{compact}");
    press(&mut screen, KeyCode::Char('r'));
    let recovery = screen_text(&mut screen, 110, 24);
    assert!(recovery.contains("muster restore ") && recovery.contains("mise unuse --global gh"), "{recovery}");
    press(&mut screen, KeyCode::Esc);
    press(&mut screen, KeyCode::Char('d'));
    let details = screen_text(&mut screen, 110, 32);
    assert!(details.contains(GH_SHIM) && details.contains("hash -r"), "{details}");

    // The row is mise's now, and it is the selected one.
    let selected = screen.selected().expect("a row").clone();
    assert_eq!((selected.paths.found.as_str(), selected.install.kind), (GH_SHIM, InstallKind::Mise));
    assert!(screen.items.iter().all(|item| item.paths.found != GH));
    sys.assert_clean();
}

#[test]
fn the_screen_says_where_the_shims_go_and_the_new_row_is_mise_s_at_once() {
    let mut machine = without_shims("/bin/bash");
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
    session.open_plan(&mut screen, Verb::Adopt);
    let seen = screen_text(&mut screen, 130, 46);
    for part in [
        " Adopt GitHub CLI  2.92.0 ",
        "Command   mise use --global gh@latest",
        "PATH      Adds mise shims to ~/.bashrc",
        "Moves     ~/.local/bin/gh → restore folder (after verify)",
        "Undo      muster restore, then mise unuse --global gh",
        "Adopt?  y yes  n no",
    ] {
        assert!(seen.contains(part), "{part:?} is not in:\n{seen}");
    }
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else { panic!("y runs it") };
    let done = session.start(&mut screen, &plan);
    let result = done.recv_timeout(Duration::from_secs(60)).expect("a result");
    let text = session.finish(&mut screen, result);
    assert!(text.contains("Added mise shims to ~/.bashrc."), "{text}");
    let selected = screen.selected().expect("a row").clone();
    assert_eq!((selected.paths.found.as_str(), selected.install.kind), (GH_SHIM, InstallKind::Mise));
    assert!(sys.text_of(BASHRC).is_some_and(|text| text.contains(SHIMS_LINE)));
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

// winget on Windows

/// The hand copy of Helm 3.14.0 on the Windows machine. Helm 4.3.2 is the
/// newest.
const HELM: &str = r"C:\Users\sam\tools\helm.exe";
const LINKS: &str = r"C:\Users\sam\AppData\Local\Microsoft\WinGet\Links";
const LINKED_HELM: &str = r"C:\Users\sam\AppData\Local\Microsoft\WinGet\Links\helm.exe";
const PACKAGES: &str = r"C:\Users\sam\AppData\Local\Microsoft\WinGet\Packages";
const WINDOWS_RESTORE: &str = r"C:\Users\sam\AppData\Local\muster\restore";
const WINDOWS_LOG: &str = r"C:\Users\sam\AppData\Local\muster\log.jsonl";
const HELM_ID: &str = "Helm.Helm";

fn winget_install(id: &str) -> FakeRun {
    run(WINGET, &["install", "--id", id, "--exact"])
}

/// The Windows machine with this folder first on PATH.
fn windows_with_first(folder: &str) -> FakeSystem {
    let mut sys = fixture("windows");
    let path = sys.env("PATH").unwrap_or_default();
    sys.set_env("Path", &format!("{folder};{path}"));
    sys
}

fn adopts(item: &Item) -> Vec<&muster::model::Action> {
    item.actions.iter().filter(|action| action.verb == Verb::Adopt).collect()
}

fn helm(report: &Report) -> &Item {
    row(report, "Helm")
}

#[test]
fn on_windows_winget_is_offered_with_the_exact_command_and_runs_on_the_terminal() {
    let (sys, report) = gather(fixture("windows"));
    let helm = helm(&report);
    assert_eq!(helm.owner, Owner::Nobody);
    let offered = adopts(helm);
    assert_eq!(offered.len(), 1, "no mise on this machine: {offered:?}");
    assert_eq!(offered[0].how, How::Adopt);
    assert_eq!(offered[0].command, [WINGET, "install", "--id", HELM_ID, "--exact"]);
    assert_eq!(
        offered[0].text.as_deref(),
        Some(r"install Helm.Helm with winget and move C:\Users\sam\tools\helm.exe to muster's restore folder")
    );

    let plan = plan_of(&sys, helm, None).expect("a plan");
    assert!(plan.blocked.is_none(), "{:?}", plan.blocked);
    assert!(!plan.asks_nothing(), "winget runs on the terminal, where UAC and its progress are seen");
    let text = actions::describe(&plan);
    for part in [
        "Adopt Helm 3.14.0",
        "  Command:  winget install --id Helm.Helm --exact",
        &format!("  Program:  {WINGET}"),
        &format!("  File:     {HELM}"),
        "winget installs Helm.Helm (Windows may ask for administrator permission (UAC)).",
        "muster checks that winget's new copy starts.",
        &format!("Only then does muster move {HELM} to {WINDOWS_RESTORE}. It is not deleted."),
        "`muster restore` puts it back.",
        "If winget fails, or its copy does not start, the hand copy is not touched.",
    ] {
        assert!(text.contains(part), "{part:?} is not in:\n{text}");
    }
    assert!(!text.contains("shims"), "winget has no shims folder: {text}");
    assert!(!text.contains("To use mise instead"), "mise is not on PATH here: {text}");
    // winget asks for exact versions only, so the way to stay on 3.x is mise.
    assert_eq!(
        plan.warnings,
        ["This crosses a major version (3.14.0 to 4.3.2). To stay on 3.x instead, run: muster adopt helm --to mise \
          --version 3"]
    );

    let pinned = plan_of(&sys, helm, Some("3.14.0")).expect("a plan");
    assert_eq!(pinned.action.command, [WINGET, "install", "--id", HELM_ID, "--exact", "--version", "3.14.0"]);
    assert_eq!(
        pinned.changes[0],
        "winget installs Helm.Helm at version 3.14.0 (Windows may ask for administrator permission (UAC))."
    );
    assert!(pinned.warnings.is_empty(), "{:?}", pinned.warnings);
    assert_eq!(
        plan_of(&sys, helm, Some("-rf")).map(|_| ()),
        Err("\"-rf\" is not a version winget can be asked for. Give an exact version such as 3.14.0, or latest."
            .to_string())
    );
    assert!(!sys.ran().iter().any(|line| line.contains(" install ")), "nothing was changed: {:?}", sys.ran());
}

#[test]
fn an_alias_back_to_the_original_is_not_a_winget_replacement() {
    let mut machine = windows_with_first(LINKS);
    machine.add_run(FakeRun {
        links: vec![muster::system::fake::FakeLink { path: LINKED_HELM.into(), target: HELM.into() }],
        ..winget_install(HELM_ID)
    });
    machine.add_simple_run(LINKED_HELM, &["version", "--short"], "v3.14.0\n");
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, helm(&report), None).unwrap();
    let result = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Terminal);
    assert!(result.is_err());
    assert!(sys.info(HELM).is_ok());
    assert!(!sys.ran().iter().any(|line| line.starts_with(LINKED_HELM)));
    assert!(restore::list(sys.as_ref(), &Dirs::read(sys.as_ref())).is_empty());
}

#[test]
fn an_unrelated_program_linked_from_the_winget_location_is_never_called() {
    let mut machine = fixture("windows");
    let unrelated = r"C:\Users\sam\custom\winget.exe";
    machine.add_file(unrelated, "a different program");
    machine.add_link(WINGET, unrelated);
    let (sys, report) = gather(machine);
    assert!(!sys.ran().iter().any(|line| line.starts_with(WINGET)));
    assert!(!helm(&report).actions.iter().any(|action| action.command.first().is_some_and(|cmd| cmd == WINGET)));
}

#[test]
fn a_portable_winget_install_is_checked_by_its_link_and_then_the_hand_copy_is_moved() {
    let mut machine = windows_with_first(LINKS);
    machine.add_run(FakeRun {
        stdout: "Successfully installed\n".to_string(),
        writes: vec![FakeWrite { path: LINKED_HELM.to_string(), text: "\u{0}helm.sh/helm/v4\u{0}".to_string() }],
        ..winget_install(HELM_ID)
    });
    machine.add_simple_run(LINKED_HELM, &["version", "--short"], "v4.3.2+g8f1c4be\n");
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, helm(&report), None).expect("a plan");
    let outcome =
        actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Terminal).expect("adopted");
    sys.assert_clean();

    // winget first, then its copy by its full path.
    let ran = sys.ran();
    let at = |line: &str| ran.iter().position(|done| done == line).unwrap_or_else(|| panic!("{line}: {ran:?}"));
    assert!(at(&format!("{WINGET} install --id Helm.Helm --exact")) < at(&format!("{LINKED_HELM} version --short")));

    assert!(sys.info(HELM).is_err(), "the hand copy was moved");
    let moved = restore::list(sys.as_ref(), &Dirs::read(sys.as_ref()));
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].origin, HELM);

    // The row is winget's now: it updates and removes through winget, and
    // is no hand copy to adopt or move aside.
    let after = outcome.after.as_ref().expect("winget's row");
    assert_eq!(after.paths.found, LINKED_HELM);
    assert_eq!(after.owner, Owner::Manager { id: "winget".to_string(), name: "winget".to_string() });
    assert_eq!(after.installed.version.as_deref(), Some("4.3.2"));
    assert_eq!(
        after.action(Verb::Update).map(|action| &action.command[..]),
        Some(&[WINGET, "upgrade", "--id", HELM_ID, "--exact"].map(String::from)[..])
    );
    assert_eq!(
        after.action(Verb::Remove).map(|action| &action.command[..]),
        Some(&[WINGET, "uninstall", "--id", HELM_ID, "--exact"].map(String::from)[..])
    );
    assert!(after.actions.iter().all(|action| action.how == How::Run), "{:?}", after.actions);
    assert_eq!(
        outcome.message,
        format!(
            "Helm is now managed by winget: 4.3.2 at {LINKED_HELM} (current).\n\
             Moved the hand copy to {}.\n\
             To undo: `muster restore {}`, then `winget uninstall --id Helm.Helm --exact`.",
            moved[0].file, moved[0].id
        )
    );
    assert!(moved[0].file.starts_with(WINDOWS_RESTORE), "{}", moved[0].file);

    let log = sys.text_of(WINDOWS_LOG).expect("a log");
    let entry: serde_json::Value = serde_json::from_str(log.lines().last().expect("a line")).expect("JSON");
    assert_eq!((entry["verb"].as_str(), entry["exit"].as_i64()), (Some("adopt"), Some(0)));
    assert_eq!(entry["after"]["version"], "4.3.2");

    // Removing it goes through winget, on the terminal.
    let dirs = Dirs::read(sys.as_ref());
    let remove = actions::plan(sys.as_ref(), &catalog(), &dirs, after, Verb::Remove).expect("a plan");
    assert!(remove.blocked.is_none() && remove.is_winget() && !remove.asks_nothing(), "{remove:?}");
    let text = actions::describe(&remove);
    assert!(text.contains("  Command:  winget uninstall --id Helm.Helm --exact"), "{text}");
    assert!(text.contains("winget uninstalls Helm (Helm.Helm)."), "{text}");
    assert_eq!(
        adopt::plan(sys.as_ref(), &catalog(), &dirs, after, None).map(|_| ()),
        Err("muster offers no adopt for Helm: it is managed by winget.".to_string())
    );
}

#[test]
fn a_winget_package_folder_is_searched_by_its_id_and_a_new_terminal_is_suggested() {
    let package = format!(r"{PACKAGES}\Helm.Helm_Microsoft.Winget.Source_8wekyb3d8bbwe\windows-amd64\helm.exe");
    let mut machine = fixture("windows");
    // Another package with a helm of its own comes first by name. It is not
    // Helm.Helm's, so it is never started.
    machine.add_file(&format!(r"{PACKAGES}\Acme.HelmTools_8wekyb3d8bbwe\helm.exe"), "\u{0}helm.sh/helm/v4\u{0}");
    machine.add_run(FakeRun {
        writes: vec![FakeWrite { path: package.clone(), text: "\u{0}helm.sh/helm/v4\u{0}".to_string() }],
        ..winget_install(HELM_ID)
    });
    machine.add_simple_run(&package, &["version", "--short"], "v4.3.2+g8f1c4be\n");
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, helm(&report), None).expect("a plan");
    let outcome = carry(&sys, &plan).expect("adopted");
    sys.assert_clean();
    assert!(sys.ran().contains(&format!("{package} version --short")), "{:?}", sys.ran());
    assert!(outcome.after.is_none(), "the package folder is not on this PATH");
    let moved = restore::list(sys.as_ref(), &Dirs::read(sys.as_ref()));
    assert_eq!(
        outcome.message,
        format!(
            "Helm was installed by winget at {package}. Open a new terminal so the updated PATH takes effect.\n\
             Moved the hand copy to {}.\n\
             To undo: `muster restore {}`, then `winget uninstall --id Helm.Helm --exact`.",
            moved[0].file, moved[0].id
        )
    );
}

/// A hand copy of pandoc 3.6 in the tools folder, pandoc 3.8 the newest, and
/// a `winget install` that puts pandoc into Program Files, as its MSI does.
fn pandoc_machine(program_files_on_path: bool) -> FakeSystem {
    const HAND: &str = r"C:\Users\sam\tools\pandoc.exe";
    const INSTALLED: &str = r"C:\Program Files\Pandoc\pandoc.exe";
    let mut machine =
        if program_files_on_path { windows_with_first(r"C:\Program Files\Pandoc") } else { fixture("windows") };
    machine.add_file(HAND, "\u{0}https://pandoc.org\u{0}");
    machine.add_simple_run(HAND, &["--version"], "pandoc 3.6\n");
    newest(&mut machine, "jgm/pandoc", "3.8");
    // Another program's pandoc.exe comes first by name, and the catalog does
    // not confirm it: it is never started.
    machine.add_file(r"C:\Program Files\Acme\pandoc.exe", "\u{0}something else\u{0}");
    machine.add_run(FakeRun {
        writes: vec![FakeWrite { path: INSTALLED.to_string(), text: "\u{0}https://pandoc.org\u{0}".to_string() }],
        ..winget_install("JohnMacFarlane.Pandoc")
    });
    machine.add_simple_run(INSTALLED, &["--version"], "pandoc 3.8\n");
    // The new copy in Program Files is updated with winget, so its latest
    // version is read from winget.
    machine.add_simple_run(
        WINGET,
        &[
            "show",
            "--id",
            "JohnMacFarlane.Pandoc",
            "--exact",
            "--versions",
            "--accept-source-agreements",
            "--disable-interactivity",
        ],
        "Version\n-------\n3.8\n3.6\n",
    );
    machine
}

#[test]
fn a_system_wide_winget_install_is_found_in_program_files() {
    const INSTALLED: &str = r"C:\Program Files\Pandoc\pandoc.exe";
    // Program Files\Pandoc is not on this terminal's PATH yet.
    let (sys, report) = gather(pandoc_machine(false));
    let pandoc = row(&report, "pandoc");
    assert_eq!(adopts(pandoc)[0].command, [WINGET, "install", "--id", "JohnMacFarlane.Pandoc", "--exact"]);
    let plan = plan_of(&sys, pandoc, None).expect("a plan");
    let outcome = carry(&sys, &plan).expect("adopted");
    sys.assert_clean();
    assert!(sys.ran().contains(&format!("{INSTALLED} --version")), "{:?}", sys.ran());
    assert!(!sys.ran().iter().any(|line| line.contains(r"\Acme\")), "{:?}", sys.ran());
    assert!(outcome.message.starts_with(&format!(
        "pandoc was installed by winget at {INSTALLED}. Open a new terminal so the updated PATH takes effect.\n"
    )));

    // With the folder on PATH, the new row is read at once.
    let (sys, report) = gather(pandoc_machine(true));
    let plan = plan_of(&sys, row(&report, "pandoc"), None).expect("a plan");
    let outcome = carry(&sys, &plan).expect("adopted");
    sys.assert_clean();
    assert!(outcome.message.starts_with(&format!("pandoc is now managed by winget: 3.8 at {INSTALLED} (current).\n")));
    let after = outcome.after.expect("the row");
    assert_eq!(after.owner, Owner::Manager { id: "system".to_string(), name: "a system-wide install".to_string() });
    assert!(sys.info(r"C:\Users\sam\tools\pandoc.exe").is_err(), "the hand copy was moved");
}

#[test]
fn when_winget_fails_the_hand_copy_is_not_touched_and_no_github_tip_is_given() {
    let mut machine = fixture("windows");
    machine.add_run(FakeRun {
        stderr: "No package found matching input criteria. HTTP 403 rate limit\n".to_string(),
        exit: 1,
        ..winget_install(HELM_ID)
    });
    let (sys, report) = gather(machine);
    let plan = plan_of(&sys, helm(&report), None).expect("a plan");
    for output in [Output::Kept, Output::Terminal] {
        let error =
            actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), output).map(|_| ()).unwrap_err();
        assert!(error.starts_with("`winget install --id Helm.Helm --exact` ended with exit code 1."), "{error}");
        assert!(error.ends_with(&format!("{HELM} was not touched.")), "{error}");
        assert!(!error.contains("GITHUB_TOKEN") && !error.contains("GitHub API"), "the tip is mise's: {error}");
    }
    assert!(sys.info(HELM).is_ok_and(|info| info.kind == FileKind::File));
    assert!(restore::list(sys.as_ref(), &Dirs::read(sys.as_ref())).is_empty());
    let log = sys.text_of(WINDOWS_LOG).expect("a log");
    assert!(log.contains("\"verb\":\"adopt\"") && log.contains("\"error\""), "{log}");
}

#[test]
fn when_winget_s_copy_is_missing_or_does_not_start_the_hand_copy_is_not_touched() {
    // winget says it installed, and nothing is where winget puts programs.
    let mut bare = fixture("windows");
    bare.add_run(winget_install(HELM_ID));
    let (sys, report) = gather(bare);
    let plan = plan_of(&sys, helm(&report), None).expect("a plan");
    assert_eq!(
        carry(&sys, &plan).map(|_| ()),
        Err(format!(
            "winget installed Helm.Helm, but muster did not find its copy of `helm`. {HELM} was not touched. To \
             undo winget's part, run: winget uninstall --id Helm.Helm --exact"
        ))
    );
    assert!(sys.info(HELM).is_ok());

    // Its link is there and fails.
    let mut failing = fixture("windows");
    failing.add_run(FakeRun {
        writes: vec![FakeWrite { path: LINKED_HELM.to_string(), text: "\u{0}helm.sh/helm/v4\u{0}".to_string() }],
        ..winget_install(HELM_ID)
    });
    failing.add_run(FakeRun { exit: 127, ..run(LINKED_HELM, &["version", "--short"]) });
    let (sys, report) = gather(failing);
    let plan = plan_of(&sys, helm(&report), None).expect("a plan");
    assert_eq!(
        carry(&sys, &plan).map(|_| ()),
        Err(format!(
            "winget installed Helm.Helm, but its copy did not start: `{LINKED_HELM} version --short` ended with \
             exit code 127. {HELM} was not touched. To undo winget's part, run: winget uninstall --id Helm.Helm \
             --exact"
        ))
    );
    assert!(sys.info(HELM).is_ok_and(|info| info.kind == FileKind::File));
    assert!(restore::list(sys.as_ref(), &Dirs::read(sys.as_ref())).is_empty());
}

#[test]
fn with_winget_and_mise_both_are_offered_winget_first() {
    let (sys, report) = gather(windows_with_mise(true));
    let helm = helm(&report);
    let offered = adopts(helm);
    assert_eq!(offered.len(), 2, "{offered:?}");
    assert_eq!(offered[0].command, [WINGET, "install", "--id", HELM_ID, "--exact"]);
    assert_eq!(offered[1].command, [WINDOWS_MISE, "use", "--global", "helm@latest"]);

    // Without a choice, winget, with a quiet word about mise.
    let chosen = plan_of(&sys, helm, None).expect("a plan");
    assert_eq!(chosen.action.command[0], WINGET);
    assert_eq!(
        chosen.changes.last().map(String::as_str),
        Some("To use mise instead (user-scope, no UAC), run: muster adopt helm --to mise")
    );

    let dirs = Dirs::read(sys.as_ref());
    let to = |manager: &str| adopt::plan_with(sys.as_ref(), &catalog(), &dirs, helm, None, Some(manager));
    let winget = to("winget").expect("a plan");
    assert_eq!(winget.action.command[0], WINGET);
    assert!(!winget.changes.iter().any(|change| change.contains("--to mise")), "{:?}", winget.changes);
    assert!(!winget.asks_nothing());
    let mise = to("mise").expect("a plan");
    assert!(mise.blocked.is_none(), "{:?}", mise.blocked);
    assert_eq!(mise.action.command, [WINDOWS_MISE, "use", "--global", "helm@latest"]);
    assert!(mise.asks_nothing(), "mise asks nothing; the screen stays open");
    assert!(
        actions::describe(&mise)
            .contains(&format!("muster starts the new shim in {WINDOWS_SHIMS} with `version --short`")),
        "{}",
        actions::describe(&mise)
    );
    assert_eq!(
        mise.warnings,
        ["This crosses a major version (3.14.0 to 4.3.2). To stay on 3.x instead, run: muster adopt helm --version 3"]
    );
    assert_eq!(to("MISE").map(|plan| plan.action.command[0].clone()), Ok(WINDOWS_MISE.to_string()));
    assert_eq!(
        to("brew").map(|_| ()),
        Err("muster does not hand programs to \"brew\". Name winget (Windows) or mise.".to_string())
    );

    // Without mise's shims on PATH, mise's plan puts them on the user Path;
    // winget needs no such folder.
    let (sys, report) = gather(windows_with_mise(false));
    let dirs = Dirs::read(sys.as_ref());
    let mise = adopt::plan_with(sys.as_ref(), &catalog(), &dirs, helm_of(&report), None, Some("mise")).expect("a plan");
    assert!(mise.blocked.is_none(), "{:?}", mise.blocked);
    assert_eq!(mise.path_setup.as_deref(), Some("your Windows user PATH"));
    let winget = plan_of(&sys, helm_of(&report), None).expect("a plan");
    assert!(winget.blocked.is_none() && winget.path_setup.is_none());
}

fn helm_of(report: &Report) -> &Item {
    row(report, "Helm")
}

#[test]
fn without_winget_or_mise_windows_gets_one_hint_that_names_both() {
    let machine = fixture("windows");
    machine.remove_file(WINGET).expect("winget removed");
    let (sys, report) = gather(machine);
    let offered = adopts(helm(&report));
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].how, How::Hint);
    let hint = "Install winget (App Installer, https://learn.microsoft.com/windows/package-manager/winget/) or mise \
                (https://mise.jdx.dev) to manage Helm automatically (for mise, add its shims folder to PATH), then \
                run: muster adopt helm";
    assert_eq!(offered[0].text.as_deref(), Some(hint));
    assert_eq!(plan_of(&sys, helm(&report), None).expect("a plan").blocked.as_deref(), Some(hint));
}

#[test]
fn the_command_line_hands_a_program_to_the_manager_named_with_to() {
    let sys = Arc::new(fixture("windows"));
    let mut out = Vec::new();

    // winget, by name: shown and asked; no means nothing runs.
    let mut prompter = Scripted::new(false);
    let cli = Cli::parse_from(["muster", "adopt", "helm", "--to", "winget"]);
    cli::run(&cli, sys.clone(), &mut out, &mut prompter, false).expect("asked");
    assert_eq!(prompter.asked, ["Adopt it?"]);
    assert!(prompter.text().contains("Command:  winget install --id Helm.Helm --exact"), "{}", prompter.text());
    assert!(prompter.text().ends_with("Nothing was changed."));

    // mise, by name, is not on this machine: what to do is shown, nothing asked.
    let mut prompter = Scripted::new(true);
    let cli = Cli::parse_from(["muster", "adopt", "helm", "--to", "mise"]);
    cli::run(&cli, sys.clone(), &mut out, &mut prompter, false).expect("shown");
    assert!(prompter.asked.is_empty());
    assert!(
        prompter.text().contains(
            "mise was not found on PATH. Install mise (https://mise.jdx.dev), add its shims folder to PATH, then \
             run: muster adopt helm --to mise"
        ),
        "{}",
        prompter.text()
    );
    assert!(!sys.ran().iter().any(|line| line.contains(" install ") || line.contains(" use ")), "{:?}", sys.ran());
    sys.assert_clean();
}

#[test]
fn the_command_line_refuses_winget_on_linux_and_takes_mise_there() {
    let mut machine = machine(ON_PATH, true);
    mise_use_works(&mut machine, "gh", "latest", "2.106.0", "gh version 2.106.0\n");
    let sys = Arc::new(machine);
    let mut out = Vec::new();
    let mut prompter = Scripted::new(true);
    let winget = Cli::parse_from(["muster", "adopt", "gh", "--to", "winget"]);
    assert_eq!(
        cli::run(&winget, sys.clone(), &mut out, &mut prompter, false),
        Err("winget is only available on Windows.".to_string())
    );
    assert!(prompter.asked.is_empty());

    let mise = Cli::parse_from(["muster", "adopt", "gh", "--to", "mise"]);
    cli::run(&mise, sys.clone(), &mut out, &mut prompter, false).expect("adopted");
    assert!(sys.ran().contains(&format!("{MISE} use --global gh@latest")));
    assert!(prompter.text().contains("GitHub CLI is now managed by mise: 2.106.0"), "{}", prompter.text());
    sys.assert_clean();
}

#[test]
fn the_screen_shows_every_manager_that_can_adopt_and_a_offers_the_choice() {
    let sys = Arc::new(windows_with_mise(true));
    let mut session = Session::new(sys.clone(), false, false);
    let mut screen = Screen::new(false, false);
    let inbox = session.load();
    while let Ok(msg) = inbox.recv_timeout(Duration::from_secs(60)) {
        session.absorb(&mut screen, msg);
    }
    press(&mut screen, KeyCode::Char('/'));
    for letter in "helm".chars() {
        press(&mut screen, KeyCode::Char(letter));
    }
    press(&mut screen, KeyCode::Enter);
    let preview = screen_text(&mut screen, 150, 60);
    assert!(preview.contains("choose a manager") && !preview.contains("winget install"), "{preview}");
    press(&mut screen, KeyCode::Enter);
    let seen = screen_text(&mut screen, 150, 60);
    press(&mut screen, KeyCode::Enter);
    assert!(seen.contains("a  Adopt    winget install --id Helm.Helm --exact"), "{seen}");
    assert!(seen.matches("  a  Adopt").count() == 1, "the key opens the chooser once: {seen}");
    assert!(!seen.contains(WINGET), "the full path waits for the confirmation: {seen}");
    assert!(seen.matches("  a  ").count() == 1, "the key opens the chooser once: {seen}");

    session.open_plan(&mut screen, Verb::Adopt);
    let Overlay::Choose { title, choices } = &screen.overlay else { panic!("a chooser: {:?}", screen.overlay) };
    assert_eq!(title, "Adopt Helm");
    assert_eq!(choices.len(), 2);
    let seen = screen_text(&mut screen, 130, 46);
    for part in [
        "1  winget — official Windows manager (UAC prompt)",
        "winget install --id Helm.Helm --exact",
        "2  mise — user-scope, no UAC, version pinning",
        "mise use --global helm@latest",
        "Press 1–2 to choose, esc to cancel.",
    ] {
        assert!(seen.contains(part), "{part:?} is not in:\n{seen}");
    }
    sys.assert_clean();
}
