//! Update, remove and restore.

mod common;

use std::sync::Arc;

use common::{MUSTER, Scripted, catalog, fixture, gather, row, row_at, windows_with_muster};
use muster::actions::{self, Output, find_item, own, plan, restore};
use muster::checks::Options;
use muster::model::{How, Report, StatusWord, Verb};
use muster::platform::Dirs;
use muster::system::System;
use muster::system::fake::{FakeRun, FakeSystem};

const NPM: &str = r"C:\Program Files\nodejs\npm.cmd";
const LOG: &str = r"C:\Users\sam\AppData\Local\muster\log.jsonl";

fn windows() -> (Arc<FakeSystem>, Report) {
    gather(fixture("windows"))
}

/// The lines of the action log, parsed.
fn log_lines(sys: &FakeSystem, path: &str) -> Vec<serde_json::Value> {
    sys.text_of(path)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("each log line is JSON"))
        .collect()
}

#[test]
fn each_install_kind_gets_its_command() {
    let (_, report) = windows();
    // npm: update and remove through the npm that PATH leads to.
    let codex = row(&report, "Codex CLI");
    let update = codex.action(Verb::Update).expect("codex can be updated");
    assert_eq!(update.how, How::Run);
    assert_eq!(update.command, [NPM, "install", "-g", "@openai/codex@latest"]);
    assert_eq!(update.short_command().as_deref(), Some("npm install -g @openai/codex@latest"));
    let remove = codex.action(Verb::Remove).expect("codex can be removed");
    assert_eq!(remove.command, [NPM, "uninstall", "-g", "@openai/codex"]);

    // Its own updater: the item's own file with the catalog's arguments.
    let agy = row(&report, "Antigravity");
    assert_eq!(
        agy.action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![r"C:\Users\sam\AppData\Local\agy\bin\agy.exe".to_string(), "update".to_string()])
    );
    assert_eq!(
        row(&report, "yt-dlp").action(Verb::Update).and_then(|action| action.short_command()).as_deref(),
        Some("yt-dlp -U")
    );

    // No updater known: the link, and nothing to run.
    let helm = row(&report, "Helm");
    let hint = helm.action(Verb::Update).expect("helm has a hint");
    assert_eq!(hint.how, How::Hint);
    assert!(hint.command.is_empty());
    assert_eq!(
        hint.text.as_deref(),
        Some("muster has no update command for this install. See https://github.com/helm/helm/releases")
    );
    // A hand-copied program is moved aside, not deleted.
    assert_eq!(helm.action(Verb::Remove).map(|action| action.how), Some(How::MoveAside));

    // Its own managed folder: its own update command, and no removal.
    let pi = row(&report, "Pi");
    assert_eq!(
        pi.action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![r"C:\Users\sam\.pi\agent\bin\pi.cmd".to_string(), "update".to_string(), "--self".to_string()])
    );
    assert!(pi.action(Verb::Remove).is_none());
}

#[test]
fn muster_updates_itself_with_its_own_command() {
    let mut sys = windows_with_muster();
    // The muster that asks runs from the file. That is no reason to warn.
    sys.add_process(900, MUSTER, vec![MUSTER.to_string()]);
    let (sys, report) = gather(sys);
    let item = row(&report, "muster");
    assert_eq!(item.status.word, StatusWord::UpdateAvailable);
    let update = item.action(Verb::Update).expect("muster can update itself");
    assert_eq!(update.how, How::Run);
    assert_eq!(update.command, [MUSTER, "self-update"]);

    let catalog = catalog();
    let plan = plan(sys.as_ref(), &catalog, &Dirs::read(sys.as_ref()), item, Verb::Update).expect("a plan");
    assert!(plan.blocked.is_none(), "{:?}", plan.blocked);
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    assert!(plan.is_own() && plan.asks_nothing(), "the screen stays open for it");
    let text = actions::describe(&plan);
    assert!(text.contains("Command:  muster self-update"), "{text}");
    assert!(text.contains(&format!("checks it against SHA256SUMS and replaces {MUSTER}.")), "{text}");

    // Inside the screen the result says that the open window is the old one.
    let outcome = actions::carry_out(sys.clone(), catalog.clone(), &plan, Options::default(), Output::Kept)
        .expect("the update runs");
    assert!(outcome.message.contains("muster: 0.1.3 to 0.2.0. Now current."), "{}", outcome.message);
    assert!(
        outcome.message.contains("This window is still muster 0.1.3. Close it and open muster again."),
        "{}",
        outcome.message
    );
    assert!(!sys.ran().contains(&format!("{MUSTER} self-update")));
    assert!(sys.ran().contains(&format!("{MUSTER}.new --version")));
    sys.assert_clean();

    // On the command line there is no window to close.
    let (sys, _) = gather(windows_with_muster());
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog, "muster", Verb::Update, Options::default(), &mut prompter)
        .expect("the update runs");
    let text = prompter.text();
    assert!(text.contains("muster: 0.1.3 to 0.2.0. Now current."), "{text}");
    assert!(!text.contains("This window"), "{text}");
}

#[test]
fn a_muster_from_before_self_update_is_sent_to_the_install_line() {
    let mut sys = windows_with_muster();
    sys.add_simple_run(MUSTER, &["--version"], "muster 0.1.2\n");
    let (sys, report) = gather(sys);
    let item = row(&report, "muster");
    assert_eq!(item.installed.version.as_deref(), Some("0.1.2"));
    let plan = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), item, Verb::Update).expect("a plan");
    let blocked = plan.blocked.expect("the command would only fail, so it is not offered to run");
    assert_eq!(
        blocked,
        "This muster is 0.1.2, and 0.1.3 is the first that can update itself. Run the install line again: \
         https://github.com/ClawdBuilder/muster#install"
    );
    assert!(!sys.ran().iter().any(|line| line.ends_with("self-update")));
    assert!(own::updates_itself("0.1.3") && own::updates_itself("1.0.0") && own::updates_itself("nightly"));
    assert!(!own::updates_itself("0.1.2") && !own::updates_itself("0.1.3-rc.1"));
}

#[test]
fn a_system_wide_install_runs_winget_with_uac_or_hints_without_winget() {
    let winget = r"C:\Users\sam\AppData\Local\Microsoft\WindowsApps\winget.exe";
    let (sys, report) = windows();
    let gh = row(&report, "GitHub CLI");
    assert!(gh.paths.found.starts_with(r"C:\Program Files"), "{}", gh.paths.found);
    let update = gh.action(Verb::Update).expect("a winget update");
    assert_eq!(update.how, How::Run);
    assert_eq!(update.command, [winget, "upgrade", "--id", "GitHub.cli", "--exact"]);
    assert!(
        update.text.as_deref().is_some_and(|text| text.contains("administrator permission (UAC)")),
        "{:?}",
        update.text
    );
    assert!(gh.action(Verb::Remove).is_none());

    // Even when Program Files is read-only, the winget plan is not blocked:
    // Windows UAC elevates the installer after the user allows it, and winget
    // runs on the terminal (never silently).
    let mut machine = fixture("windows");
    machine.add_read_only(r"C:\Program Files\GitHub CLI");
    let (sys_ro, report_ro) = gather(machine);
    let gh_ro = row(&report_ro, "GitHub CLI");
    let planned = plan(sys_ro.as_ref(), &catalog(), &Dirs::read(sys_ro.as_ref()), gh_ro, Verb::Update).expect("a plan");
    assert_eq!(planned.blocked, None, "{:?}", planned.blocked);
    assert!(planned.is_winget());
    assert!(!planned.asks_nothing(), "winget runs on the terminal so UAC and progress stay visible");
    let shown = actions::describe(&planned);
    assert!(shown.contains("Command:  winget upgrade --id GitHub.cli --exact"), "{shown}");
    assert!(shown.contains("winget upgrades GitHub CLI (GitHub.cli)."), "{shown}");
    assert!(shown.contains("Windows will ask for administrator permission (UAC)"), "{shown}");

    // Without winget on PATH it falls back to a hint.
    let no_winget = fixture("windows");
    no_winget.remove_file(winget).expect("winget removed");
    let (sys_hint, report_hint) = gather(no_winget);
    let gh_hint = row(&report_hint, "GitHub CLI");
    let hint = gh_hint.action(Verb::Update).expect("a hint");
    assert_eq!(hint.how, How::Hint);
    assert!(hint.command.is_empty());
    assert_eq!(
        hint.text.as_deref(),
        Some("winget was not found on PATH. With winget, the command is: winget upgrade --id GitHub.cli --exact")
    );
    let blocked = plan(sys_hint.as_ref(), &catalog(), &Dirs::read(sys_hint.as_ref()), gh_hint, Verb::Update)
        .expect("a plan")
        .blocked;
    assert_eq!(blocked, hint.text);
    drop(sys);
}

#[test]
fn rows_that_are_not_muster_s_to_act_on_get_no_action() {
    let (sys, report) = windows();
    let dirs = Dirs::read(sys.as_ref());
    let catalog = catalog();
    let refusal = |path: &str, verb: Verb| {
        let item = row_at(&report, path);
        assert!(item.actions.is_empty(), "{path}");
        plan(sys.as_ref(), &catalog, &dirs, item, verb).expect_err("no action is offered")
    };
    // Likely, not confirmed.
    let likely = refusal(r"C:\Users\sam\.local\bin\kubectl.exe", Verb::Update);
    assert!(likely.contains("it is not identified"), "{likely}");
    // Managed by something else. npx leads into npm's own package, which
    // stays with the Node.js installer.
    let managed = refusal(r"C:\Program Files\nodejs\npx.cmd", Verb::Remove);
    assert_eq!(managed, "muster offers no remove for npx: it is managed by the Node.js installer.");
    // Unknown.
    let unknown = refusal(r"C:\Users\sam\.local\bin\birdtool.exe", Verb::Remove);
    assert!(unknown.contains("does not act on files it has not identified"), "{unknown}");
    // The user's own script.
    let script = refusal(r"C:\Users\sam\.local\bin\notes.cmd", Verb::Remove);
    assert!(script.contains("your own script"), "{script}");

    // Broken.
    let (sys, report) = gather(fixture("linux-wsl"));
    let codex = row(&report, "Codex CLI");
    let broken = plan(sys.as_ref(), &catalog, &Dirs::read(sys.as_ref()), codex, Verb::Update).expect_err("broken");
    assert!(broken.contains("resolves to the Windows copy"), "{broken}");
}

#[test]
fn an_update_shows_the_command_asks_runs_it_and_reads_the_item_again() {
    let (sys, _) = windows();
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "codex", Verb::Update, Options::default(), &mut prompter)
        .expect("the update runs");

    let text = prompter.text();
    assert!(text.contains("Update Codex CLI 0.166.0"), "{text}");
    assert!(text.contains("Command:  npm install -g @openai/codex@latest"), "{text}");
    assert!(text.contains(&format!("Program:  {NPM}")), "{text}");
    assert!(text.contains(r"npm replaces the package @openai/codex under C:\Users\sam\AppData\Roaming\npm."), "{text}");
    assert_eq!(prompter.asked, ["Run this command?"]);
    assert!(text.contains("Codex CLI: 0.166.0 to 0.173.0. Now current."), "{text}");

    // It asked npm where it installs before running, then ran exactly the shown command.
    let ran = sys.ran();
    let prefix = ran.iter().position(|line| line == &format!("{NPM} prefix -g")).expect("the prefix was checked");
    let install =
        ran.iter().position(|line| line == &format!("{NPM} install -g @openai/codex@latest")).expect("npm ran");
    assert!(prefix < install);

    let log = log_lines(&sys, LOG);
    assert_eq!(log.len(), 1);
    assert_eq!(log[0]["verb"], "update");
    assert_eq!(log[0]["exit"], 0);
    assert_eq!(log[0]["time"], "2026-12-03T10:00:00Z");
    assert_eq!(log[0]["command"][3], "@openai/codex@latest");
    assert_eq!(log[0]["before"]["version"], "0.166.0");
    assert_eq!(log[0]["before"]["status"], "update available");
    assert_eq!(log[0]["after"]["version"], "0.173.0");
    assert_eq!(log[0]["after"]["status"], "current");
    sys.assert_clean();
}

#[test]
fn declining_changes_nothing() {
    let (sys, _) = windows();
    let before = sys.ran().len();
    let mut prompter = Scripted::new(false);
    actions::act(sys.clone(), catalog(), "codex", Verb::Update, Options::default(), &mut prompter)
        .expect("declining is not an error");
    assert_eq!(prompter.said.last().map(String::as_str), Some("Nothing was changed."));
    let ran_after: Vec<String> = sys.ran()[before..].to_vec();
    assert!(!ran_after.iter().any(|line| line.contains("install")), "{ran_after:?}");
    assert_eq!(sys.text_of(LOG), None, "nothing is logged when nothing ran");
}

#[test]
fn a_failed_command_leaves_the_row_unchanged_and_is_logged() {
    let (sys, _) = windows();
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "droid", Verb::Update, Options::default(), &mut prompter)
        .expect("a failed command is reported, not a crash");
    let text = prompter.text();
    assert!(text.contains("The command ended with exit code 1."), "{text}");
    assert!(text.contains("Droid is still 0.233.0 (update available)."), "{text}");

    let (_, report) = gather_again(&sys);
    let droid = row(&report, "Droid");
    assert_eq!(droid.installed.version.as_deref(), Some("0.233.0"));
    assert_eq!(droid.status.word, StatusWord::UpdateAvailable);

    let log = log_lines(&sys, LOG);
    assert_eq!(log.len(), 1);
    assert_eq!(log[0]["exit"], 1);
    assert_eq!(log[0]["after"]["version"], "0.233.0");
}

#[test]
fn a_command_whose_output_muster_keeps_reports_its_last_lines_when_it_fails() {
    let (sys, report) = windows();
    let dirs = Dirs::read(sys.as_ref());
    let droid = plan(sys.as_ref(), &catalog(), &dirs, row(&report, "Droid"), Verb::Update).expect("a plan");
    assert!(droid.asks_nothing(), "npm asks nothing, so its output can be kept");
    let outcome = actions::carry_out(sys.clone(), catalog(), &droid, Options::default(), Output::Kept)
        .expect("a failed command is reported, not a crash");
    assert_eq!(
        outcome.message,
        "The command ended with exit code 1.\nIts last lines:\n  npm error code EPERM\nDroid is still 0.233.0 (update available)."
    );
    assert_eq!(log_lines(&sys, LOG)[0]["exit"], 1);

    // A command that works says nothing more than before.
    let codex = plan(sys.as_ref(), &catalog(), &dirs, row(&report, "Codex CLI"), Verb::Update).expect("a plan");
    let outcome =
        actions::carry_out(sys.clone(), catalog(), &codex, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(outcome.message, "Codex CLI: 0.166.0 to 0.173.0. Now current.");

    // A move by muster asks nothing. An item's own updater may ask, so it
    // keeps the terminal.
    let helm = plan(sys.as_ref(), &catalog(), &dirs, row(&report, "Helm"), Verb::Remove).expect("a plan");
    assert!(helm.asks_nothing());
    let agy = plan(sys.as_ref(), &catalog(), &dirs, row(&report, "Antigravity"), Verb::Update).expect("a plan");
    assert_eq!(agy.action.how, How::Run);
    assert!(!agy.asks_nothing());
}

#[test]
fn a_kept_command_that_never_ends_is_stopped_and_said_so() {
    let mut sys = fixture("windows");
    sys.add_run(FakeRun {
        program: NPM.to_string(),
        args: ["install", "-g", "@openai/codex@latest"].map(String::from).to_vec(),
        stdout: "idealTree: timing\n".to_string(),
        times_out: true,
        ..FakeRun::default()
    });
    let (sys, report) = gather(sys);
    let codex = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), row(&report, "Codex CLI"), Verb::Update)
        .expect("a plan");
    let outcome =
        actions::carry_out(sys.clone(), catalog(), &codex, Options::default(), Output::Kept).expect("reported");
    assert_eq!(
        outcome.message,
        "The command did not end within 30 minutes and was stopped.\nIts last lines:\n  idealTree: timing\nCodex CLI is still 0.166.0 (update available)."
    );
}

/// Reads the machine again after an action changed it.
fn gather_again(sys: &Arc<FakeSystem>) -> (Arc<FakeSystem>, Report) {
    let report = muster::checks::gather(sys.clone(), catalog(), Options::default());
    (sys.clone(), report)
}

#[test]
fn the_npm_prefix_check_stops_an_npm_that_does_not_own_the_folder() {
    let mut sys = fixture("windows");
    sys.add_simple_run(NPM, &["prefix", "-g"], "C:\\Program Files\\nodejs\n");
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    let plan = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), codex, Verb::Update).expect("a plan, blocked");
    let blocked = plan.blocked.clone().expect("the plan is blocked");
    assert!(blocked.contains(r"keeps its global packages in C:\Program Files\nodejs"), "{blocked}");
    assert!(blocked.contains(r"Codex CLI is in C:\Users\sam\AppData\Roaming\npm"), "{blocked}");

    // The command is shown, and nothing is run or asked.
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "codex", Verb::Update, Options::default(), &mut prompter)
        .expect("blocked is not an error");
    assert!(prompter.text().contains("Command:  npm install -g @openai/codex@latest"));
    assert!(prompter.asked.is_empty());
    assert!(!sys.ran().iter().any(|line| line.contains("install -g")));
    assert!(actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Terminal).is_err());
}

#[test]
fn npm_hiding_part_of_its_folder_does_not_stop_the_action() {
    use muster::actions::same_folder;
    use muster::platform::SystemKind::{Linux, Windows};
    let folder = r"C:\Users\sam\AppData\Local\Temp\8965a367\32db5864-3fae-45ed-a1b0-8e8d21ae9616\npm";
    assert!(same_folder(Windows, r"C:\Users\sam\AppData\Local\Temp\8965a367\***\npm", folder));
    assert!(same_folder(Windows, r"c:\users\sam\appdata\local\temp\***\***\npm\", folder));
    assert!(!same_folder(Windows, r"C:\Users\sam\AppData\Local\Temp\8965a367\***\other", folder));
    assert!(!same_folder(Windows, r"D:\***\npm", folder));
    assert!(same_folder(Linux, "/home/sam/***/lib", "/home/sam/0f8fad5b-d9cb-469f-a165-70867728950e/lib"));
    assert!(!same_folder(Linux, "/home/Sam/***/lib", "/home/sam/0f8fad5b-d9cb-469f-a165-70867728950e/lib"));
    assert!(same_folder(Linux, "/home/sam/.nvm/", "/home/sam/.nvm"));

    // The same through a plan: npm answers with a hidden part, and the update is not blocked.
    let prefix = r"C:\Users\sam\AppData\Roaming\npm";
    let mut sys = fixture("windows");
    sys.add_simple_run(NPM, &["prefix", "-g"], "C:\\Users\\***\\AppData\\Roaming\\npm\n");
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    assert_eq!(codex.install.prefix.as_deref(), Some(prefix));
    let plan = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), codex, Verb::Update).expect("a plan");
    assert_eq!(plan.blocked, None);
}

#[test]
fn a_folder_the_user_cannot_write_to_stops_the_action() {
    let mut sys = fixture("windows");
    sys.add_read_only(r"C:\Users\sam\AppData\Local\agy");
    let (sys, report) = gather(sys);
    let agy = row(&report, "Antigravity");
    let plan = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), agy, Verb::Update).expect("a plan, blocked");
    let blocked = plan.blocked.expect("blocked");
    assert!(blocked.starts_with(r"You cannot write to C:\Users\sam\AppData\Local\agy\bin."), "{blocked}");
    assert!(blocked.contains("muster does not ask for more rights"), "{blocked}");
}

#[test]
fn a_running_program_is_reported_first() {
    let (sys, report) = windows();
    let mut sys_with_stale = fixture("windows");
    // Make claude look behind so the update is offered.
    sys_with_stale.add_file(r"C:\Users\sam\.claude\settings.json", r#"{"autoUpdatesChannel": "latest"}"#);
    sys_with_stale.add_simple_run(r"C:\Users\sam\.local\bin\claude.exe", &["update"], "Updated.\n");
    let (sys_with_stale, stale) = gather(sys_with_stale);
    let claude = row(&stale, "Claude Code");
    let plan = plan(sys_with_stale.as_ref(), &catalog(), &Dirs::read(sys_with_stale.as_ref()), claude, Verb::Update)
        .expect("a plan");
    assert_eq!(plan.blocked, None);
    assert_eq!(
        plan.warnings,
        ["Claude Code is running (process 4242). On Windows a running program cannot be replaced. Close it first."]
    );
    assert!(actions::describe(&plan).contains("Warning:  Claude Code is running"));
    assert_eq!(plan.changes, ["Claude Code updates itself. muster only starts it."]);

    // On the "stable" channel the same row is current: nothing to update.
    let current = row(&report, "Claude Code");
    let nothing =
        actions::plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), current, Verb::Update).expect("a plan");
    assert_eq!(nothing.blocked.as_deref(), Some("Claude Code is current (2.1.331). There is nothing to update."));
}

#[test]
fn only_a_process_from_the_items_own_package_folder_counts_as_running() {
    let node = r"C:\Program Files\nodejs\node.exe";
    // Another project has a folder of the same name. That is not this item.
    let mut sys = fixture("windows");
    sys.add_process(700, node, vec!["node".into(), r"D:\work\node_modules\@openai\codex\bin\codex.js".into()]);
    sys.add_process(
        701,
        r"C:\Windows\System32\cmd.exe",
        vec!["cmd".into(), "/c".into(), "type node_modules\\@openai\\codex\\package.json".into()],
    );
    let (sys, report) = gather(sys);
    let dirs = Dirs::read(sys.as_ref());
    let codex = row(&report, "Codex CLI");
    assert_eq!(
        plan(sys.as_ref(), &catalog(), &dirs, codex, Verb::Update).expect("a plan").warnings,
        Vec::<String>::new()
    );

    // node running the package's own file is.
    let mut sys = fixture("windows");
    sys.add_process(
        702,
        node,
        vec!["node".into(), r"c:/users/sam/appdata/roaming/npm/node_modules/@openai/codex/bin/codex.js".into()],
    );
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    let warnings = plan(sys.as_ref(), &catalog(), &dirs, codex, Verb::Update).expect("a plan").warnings;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].starts_with("Codex CLI is running (process 702)."), "{warnings:?}");

    // On Linux the package folder is under lib.
    let mut sys = fixture("linux-wsl");
    let bin = "/home/sam/.nvm/versions/node/v26.1.0";
    sys.add_process(
        800,
        "/usr/bin/bash",
        vec!["bash".into(), "-c".into(), "grep version lib/node_modules/@deepseek-ai/dsh/package.json".into()],
    );
    sys.add_process(801, &format!("{bin}/bin/node"), vec!["node".into(), format!("{bin}/bin/dsh")]);
    // A command that only names the file is not the file running.
    sys.add_process(802, "/usr/bin/ls", vec!["ls".into(), "-l".into(), format!("{bin}/bin/dsh")]);
    let (sys, report) = gather(sys);
    let dsh = row(&report, "dsh");
    let warnings =
        plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), dsh, Verb::Update).expect("a plan").warnings;
    assert_eq!(warnings, ["dsh is running (process 801). Close it first."]);
}

#[test]
fn an_item_with_only_a_hint_is_shown_the_hint_and_nothing_runs() {
    let (sys, _) = windows();
    let ran_before = sys.ran().len();
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "helm", Verb::Update, Options::default(), &mut prompter)
        .expect("a hint is not an error");
    assert!(prompter.text().contains("See https://github.com/helm/helm/releases"));
    assert!(prompter.asked.is_empty());
    assert_eq!(sys.ran().len(), ran_before + sys.ran()[ran_before..].iter().filter(|line| line.contains("--")).count());
}

#[test]
fn removing_an_npm_package_names_the_settings_left_in_place() {
    let (sys, report) = windows();
    let codex = row(&report, "Codex CLI");
    let plan = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), codex, Verb::Remove).expect("a plan");
    assert_eq!(plan.action.command, [NPM, "uninstall", "-g", "@openai/codex"]);
    assert!(
        plan.changes.contains(&r"Settings are left in place: C:\Users\sam\.codex.".to_string()),
        "{:?}",
        plan.changes
    );

    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "droid", Verb::Remove, Options::default(), &mut prompter)
        .expect("the removal runs");
    assert!(
        prompter.text().contains(r"Droid is no longer at C:\Users\sam\AppData\Roaming\npm\droid.cmd."),
        "{}",
        prompter.text()
    );
    let (_, after) = gather_again(&sys);
    assert!(!after.items.iter().any(|item| item.name == "Droid"));
    let log = log_lines(&sys, LOG);
    assert_eq!((log[0]["verb"].as_str(), log[0]["after"].is_null()), (Some("remove"), true));
}

#[test]
fn a_hand_copied_program_is_moved_aside_and_can_be_put_back() {
    let (sys, _) = windows();
    let helm = r"C:\Users\sam\tools\helm.exe";
    let original = sys.text_of(helm).expect("helm is there");
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "helm", Verb::Remove, Options::default(), &mut prompter)
        .expect("the move runs");
    assert_eq!(prompter.asked, ["Move it?"]);
    let text = prompter.text();
    assert!(
        text.contains(
            r"muster moves C:\Users\sam\tools\helm.exe to C:\Users\sam\AppData\Local\muster\restore. It is not deleted."
        ),
        "{text}"
    );
    assert!(text.contains(r"Helm is no longer at C:\Users\sam\tools\helm.exe."), "{text}");

    assert_eq!(sys.text_of(helm), None, "the file is gone from its place");
    let dirs = Dirs::read(sys.as_ref());
    let moved = restore::list(sys.as_ref(), &dirs);
    assert_eq!(moved.len(), 1);
    let entry = &moved[0];
    assert_eq!(entry.id, "20261203-100000-helm");
    assert_eq!(entry.file, r"C:\Users\sam\AppData\Local\muster\restore\20261203-100000-helm\helm.exe");
    assert_eq!(entry.origin, helm);
    assert_eq!(
        (entry.name.as_str(), entry.catalog.as_deref(), entry.version.as_deref()),
        ("Helm", Some("helm"), Some("3.14.0"))
    );
    assert_eq!(sys.text_of(&entry.file), Some(original.clone()), "the file was moved, not changed");
    let note =
        sys.text_of(r"C:\Users\sam\AppData\Local\muster\restore\20261203-100000-helm\origin.toml").expect("the note");
    assert!(
        note.contains(r"path = 'C:\Users\sam\tools\helm.exe'")
            || note.contains(r#"path = "C:\\Users\\sam\\tools\\helm.exe""#),
        "{note}"
    );
    assert!(note.contains("moved = \"2026-12-03T10:00:00Z\""), "{note}");

    // Put it back.
    restore::put_back(sys.as_ref(), restore::find(&moved, "helm").expect("found by name")).expect("it goes back");
    assert_eq!(sys.text_of(helm), Some(original));
    assert!(restore::list(sys.as_ref(), &dirs).is_empty(), "the entry is gone from the restore folder");
    let (_, after) = gather_again(&sys);
    assert_eq!(row(&after, "Helm").installed.version.as_deref(), Some("3.14.0"));
    assert_eq!(log_lines(&sys, LOG)[0]["verb"], "remove");
}

const OLD_CLAUDE: &str = r"C:\Users\sam\.local\bin\claude.exe.old.1796263646097.11992";

#[test]
fn a_replaced_leftover_survives_a_stale_confirmation() {
    let mut machine = fixture("windows");
    machine.add_file(OLD_CLAUDE, "before");
    let (sys, report) = gather(machine);
    let plan =
        plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), row_at(&report, OLD_CLAUDE), Verb::Remove).unwrap();
    sys.write(OLD_CLAUDE, b"change").unwrap();
    let error = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).unwrap_err();
    assert!(error.contains("changed"), "{error}");
    assert_eq!(sys.text_of(OLD_CLAUDE).as_deref(), Some("change"));
}

#[test]
fn a_leftover_of_an_update_is_deleted_after_a_yes() {
    use muster::output::table::human_size;
    use muster::system::exists;
    let (sys, report) = windows();
    let dirs = Dirs::read(sys.as_ref());
    let leftover = row_at(&report, OLD_CLAUDE);
    let size = human_size(leftover.file.size);
    let offered = leftover.action(Verb::Remove).expect("a removal is offered");
    assert_eq!((offered.how, offered.text.as_deref()), (How::Delete, Some("delete this file; it cannot be put back")));
    // There is nothing to update in an old copy.
    let why = plan(sys.as_ref(), &catalog(), &dirs, leftover, Verb::Update).expect_err("no update");
    assert_eq!(
        why,
        "claude.exe.old.1796263646097.11992 is an old copy that an update left behind. There is nothing to update."
    );

    // A no leaves the file where it is.
    let mut no = Scripted::new(false);
    actions::act(sys.clone(), catalog(), OLD_CLAUDE, Verb::Remove, Options::default(), &mut no).expect("it asks");
    assert_eq!(no.asked, ["Delete it?"]);
    assert!(no.text().contains("Nothing was changed."), "{}", no.text());
    assert!(exists(sys.as_ref(), OLD_CLAUDE));

    let mut yes = Scripted::new(true);
    actions::act(sys.clone(), catalog(), OLD_CLAUDE, Verb::Remove, Options::default(), &mut yes).expect("it deletes");
    let text = yes.text();
    assert!(text.contains(&format!("  File:     {OLD_CLAUDE}")), "{text}");
    assert!(
        text.contains(&format!(
            "muster deletes this file ({size}). It is not moved to the restore folder, so it cannot be put back."
        )),
        "{text}"
    );
    assert!(
        text.contains(
            "It is an old copy that an update of Claude Code left behind. Claude Code itself is not touched."
        ),
        "{text}"
    );
    assert!(text.contains(&format!("claude.exe.old.1796263646097.11992 was deleted. {size} freed.")), "{text}");

    assert!(!exists(sys.as_ref(), OLD_CLAUDE), "the old copy is gone");
    assert!(exists(sys.as_ref(), r"C:\Users\sam\.local\bin\claude.exe"), "Claude Code itself is not touched");
    assert!(restore::list(sys.as_ref(), &dirs).is_empty(), "nothing went to the restore folder");
    let (_, after) = gather_again(&sys);
    assert!(!after.items.iter().any(|item| item.paths.found == OLD_CLAUDE));
    assert_eq!(row(&after, "Claude Code").installed.version.as_deref(), Some("2.1.331"));
    let log = log_lines(&sys, LOG);
    assert_eq!(log.len(), 1);
    assert_eq!((&log[0]["verb"], &log[0]["after"]), (&serde_json::json!("remove"), &serde_json::Value::Null));
}

#[test]
fn a_leftover_that_a_running_program_still_uses_waits_on_windows_only() {
    use muster::output::table::human_size;
    use muster::system::exists;
    let mut sys = fixture("windows");
    sys.add_process(5151, OLD_CLAUDE, vec![OLD_CLAUDE.to_string()]);
    let (sys, report) = gather(sys);
    let dirs = Dirs::read(sys.as_ref());
    let waits = plan(sys.as_ref(), &catalog(), &dirs, row_at(&report, OLD_CLAUDE), Verb::Remove).expect("a plan");
    assert_eq!(
        waits.blocked.as_deref(),
        Some(
            "A running program still uses this file (process 5151). Windows cannot delete it until that program is closed."
        )
    );
    let refused =
        actions::carry_out(sys.clone(), catalog(), &waits, Options::default(), Output::Kept).expect_err("blocked");
    assert!(refused.contains("still uses this file"), "{refused}");
    assert!(exists(sys.as_ref(), OLD_CLAUDE));

    // Linux deletes it: the running program keeps its copy until it ends.
    let old_agy = "/home/sam/.local/bin/agy.1796228513240919936.old";
    let mut sys = fixture("linux-wsl");
    sys.add_process(77, old_agy, vec![old_agy.to_string()]);
    let (sys, report) = gather(sys);
    let dirs = Dirs::read(sys.as_ref());
    let goes = plan(sys.as_ref(), &catalog(), &dirs, row_at(&report, old_agy), Verb::Remove).expect("a plan");
    assert_eq!(goes.blocked, None);
    assert_eq!(
        goes.warnings,
        ["A running program still uses this file (process 77). The disk space is freed when that program ends."]
    );
    let outcome =
        actions::carry_out(sys.clone(), catalog(), &goes, Options::default(), Output::Kept).expect("it is deleted");
    assert_eq!(outcome.message, format!("agy.1796228513240919936.old was deleted. {} freed.", human_size(281_662_176)));
    assert!(!exists(sys.as_ref(), old_agy));
    assert!(exists(sys.as_ref(), "/home/sam/.local/bin/agy"));
}

#[test]
fn only_a_plain_leftover_file_is_ever_deleted() {
    use muster::system::exists;
    // A deletion planned for a row that is not a leftover is refused.
    let (sys, report) = windows();
    let helm = row(&report, "Helm");
    let forged = actions::Plan {
        verb: Verb::Remove,
        item: helm.clone(),
        action: actions::offered_for_leftover(),
        changes: Vec::new(),
        warnings: Vec::new(),
        blocked: None,
        path_setup: None,
        fingerprint: None,
    };
    let refused =
        actions::carry_out(sys.clone(), catalog(), &forged, Options::default(), Output::Kept).expect_err("refused");
    assert_eq!(refused, r"C:\Users\sam\tools\helm.exe is not a leftover of an update, so muster does not delete it.");
    assert!(exists(sys.as_ref(), r"C:\Users\sam\tools\helm.exe"));

    // A link whose name fits the pattern is listed, and muster offers nothing for it.
    let link = "/home/sam/.local/bin/agy.5.old";
    let mut sys = fixture("linux-wsl");
    sys.add_file_with("/home/sam/keep/agy-kept", "\u{7f}ELF\u{0}\u{0}\u{0}", 4096, true);
    sys.add_link(link, "/home/sam/keep/agy-kept");
    let (sys, report) = gather(sys);
    let item = row_at(&report, link);
    assert_eq!(item.kind, muster::model::Kind::Leftover);
    assert!(item.actions.is_empty(), "{:?}", item.actions);
    let why = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), item, Verb::Remove).expect_err("no action");
    // The fixture is a WSL system: read on Windows, that is said first.
    let expected = if cfg!(windows) {
        "agy.5.old is inside WSL. Run muster there to remove it."
    } else {
        "muster offers no remove for agy.5.old: it is a link, not a plain file."
    };
    assert_eq!(why, expected);
}

#[test]
fn restore_refuses_to_overwrite() {
    let (sys, _) = windows();
    let helm = r"C:\Users\sam\tools\helm.exe";
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "helm", Verb::Remove, Options::default(), &mut prompter)
        .expect("the move runs");
    // Something new takes the old place.
    sys.write(helm, b"a newer helm").expect("write");
    let dirs = Dirs::read(sys.as_ref());
    let moved = restore::list(sys.as_ref(), &dirs);
    let refused = restore::put_back(sys.as_ref(), &moved[0]).expect_err("it must not overwrite");
    assert!(refused.contains("already exists") && refused.contains("does not overwrite"), "{refused}");
    assert_eq!(sys.text_of(helm).as_deref(), Some("a newer helm"));
    assert_eq!(restore::list(sys.as_ref(), &dirs).len(), 1, "the moved file is still kept");
}

#[test]
fn two_moves_in_the_same_second_get_two_folders() {
    let mut sys = fixture("windows");
    sys.add_file(r"C:\Users\sam\other\helm.exe", "\u{0}helm.sh/helm/v3\u{0}");
    let (sys, report) = gather(sys);
    let dirs = Dirs::read(sys.as_ref());
    let first = restore::move_aside(sys.as_ref(), &dirs, row(&report, "Helm")).expect("first");
    let mut second_item = row(&report, "Helm").clone();
    second_item.paths.found = r"C:\Users\sam\other\helm.exe".to_string();
    let second = restore::move_aside(sys.as_ref(), &dirs, &second_item).expect("second");
    assert_eq!((first.id.as_str(), second.id.as_str()), ("20261203-100000-helm", "20261203-100000-helm-2"));
    assert!(restore::find(&restore::list(sys.as_ref(), &dirs), "helm").is_err(), "two entries share the name");
}

#[test]
fn an_item_is_found_by_id_catalog_id_or_name() {
    let (_, report) = gather(fixture("linux-wsl"));
    assert_eq!(find_item(&report.items, "dsh").map(|item| item.name.as_str()), Ok("dsh"));
    assert_eq!(find_item(&report.items, "claude code").map(|item| item.name.as_str()), Ok("Claude Code"));
    let id = &row(&report, "opencode").id;
    assert_eq!(id, "linux:agent:opencode:/home/sam/.nvm/versions/node/v26.1.0/bin/opencode");
    assert_eq!(find_item(&report.items, id).map(|item| item.name.as_str()), Ok("opencode"));
    // "pi" is both the agent and the user's script of that name.
    let many = find_item(&report.items, "pi").expect_err("two rows");
    assert!(many.contains("names 2 rows") && many.contains("linux:script:pi:/home/sam/.local/bin/pi"), "{many}");
    assert!(find_item(&report.items, "nothing-here").expect_err("none").contains("No row is called"));
    // A path names its row, written the way the system allows.
    assert_eq!(
        find_item(&report.items, "/home/sam/.local/bin/pi").map(|item| item.kind),
        Ok(muster::model::Kind::Script)
    );
    assert_eq!(
        find_item(&report.items, "/home/sam/.local/bin/../bin/gh").map(|item| item.name.as_str()),
        Ok("GitHub CLI")
    );
    let (_, windows) = windows();
    assert_eq!(find_item(&windows.items, "c:/users/sam/tools/HELM.EXE").map(|item| item.name.as_str()), Ok("Helm"));
}

#[test]
fn a_command_that_cannot_be_started_is_an_error_and_is_logged() {
    let mut sys = fixture("linux-wsl");
    sys.add_run(FakeRun {
        program: "/home/sam/.nvm/versions/node/v26.1.0/bin/npm".into(),
        args: vec!["install".into(), "-g".into(), "@deepseek-ai/dsh@latest".into()],
        fails: Some("No such file or directory".into()),
        ..FakeRun::default()
    });
    let (sys, _) = gather(sys);
    let mut prompter = Scripted::new(true);
    let error = actions::act(sys.clone(), catalog(), "dsh", Verb::Update, Options::default(), &mut prompter)
        .expect_err("it fails");
    assert!(error.contains("could not be started"), "{error}");
    let log = log_lines(&sys, "/home/sam/.local/share/muster/log.jsonl");
    assert_eq!(log.len(), 1);
    assert!(log[0]["error"].as_str().is_some_and(|text| text.contains("could not be started")));
}

#[test]
fn fly_is_updated_through_its_target_and_the_plan_says_whose_version_it_takes() {
    let fly = "/home/sam/.local/bin/fly";
    let run = |args: &[&str], stdout: &str| FakeRun {
        program: fly.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        stdout: stdout.to_string(),
        ..FakeRun::default()
    };
    let mut sys = fixture("linux-wsl");
    sys.add_file("/home/sam/.flyrc", "targets:\n  ci:\n    api: https://ci.example.com\n");
    // The one server of ~/.flyrc names the version fly must match.
    sys.add_web(muster::system::fake::FakeWeb {
        url: "https://ci.example.com/api/v1/info".to_string(),
        body: r#"{"version":"7.14.3","worker_version":"2.5"}"#.to_string(),
        ..muster::system::fake::FakeWeb::default()
    });
    sys.add_run(FakeRun { then: vec![run(&["--version"], "7.14.3\n")], ..run(&["-t", "ci", "sync"], "done\n") });
    let (sys, _) = gather(sys);

    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "concourse-fly", Verb::Update, Options::default(), &mut prompter)
        .expect("the update runs");
    let text = prompter.text();
    assert!(text.contains("Command:  fly -t ci sync"), "{text}");
    assert!(text.contains("Concourse fly updates itself. muster only starts it."), "{text}");
    assert!(text.contains("fly takes the version of the Concourse server behind the target"), "{text}");
    assert!(text.contains("Concourse fly: 7.11.2 to 7.14.3."), "{text}");
    assert!(sys.ran().contains(&format!("{fly} -t ci sync")));
}

#[test]
fn the_linux_update_runs_through_the_npm_under_nvm() {
    let (sys, _) = gather(fixture("linux-wsl"));
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "dsh", Verb::Update, Options::default(), &mut prompter)
        .expect("the update runs");
    assert!(prompter.text().contains("dsh: 0.2.1-rc.5 to 0.2.2-rc.5. Now current."), "{}", prompter.text());
    assert!(
        sys.ran()
            .contains(&"/home/sam/.nvm/versions/node/v26.1.0/bin/npm install -g @deepseek-ai/dsh@latest".to_string())
    );

    // The failed one: opencode stays as it was.
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "opencode", Verb::Update, Options::default(), &mut prompter)
        .expect("reported");
    assert!(prompter.text().contains("opencode is still 2.5.0 (cannot tell)."), "{}", prompter.text());
}

const WINGET: &str = r"C:\Users\sam\AppData\Local\Microsoft\WindowsApps\winget.exe";

/// The arguments of `winget show` for GitHub CLI.
const GH_SHOW: [&str; 7] =
    ["show", "--id", "GitHub.cli", "--exact", "--versions", "--accept-source-agreements", "--disable-interactivity"];

#[test]
fn a_row_winget_updates_is_compared_with_what_winget_can_install() {
    // GitHub has released 2.107.0; winget's source still has 2.106.1, which
    // is installed. The row is current, and GitHub is not asked.
    let gh_exe = r"C:\Program Files\GitHub CLI\gh.exe";
    let mut machine = fixture("windows");
    machine.add_simple_run(gh_exe, &["--version"], "gh version 2.106.1 (2026-12-02)\n");
    machine.add_simple_run(WINGET, &GH_SHOW, "Version\n-------\n2.106.1\n2.106.0\n");
    let (sys, report) = gather(machine);
    let gh = row(&report, "GitHub CLI");
    assert_eq!(gh.status.word, StatusWord::Current, "{:?}", gh.status);
    assert_eq!((gh.latest.version.as_deref(), gh.latest.source.as_deref()), (Some("2.106.1"), Some("winget")));
    assert!(sys.ran().contains(&format!("{WINGET} {}", GH_SHOW.join(" "))), "{:?}", sys.ran());
    assert!(!sys.fetched().iter().any(|url| url.contains("cli/cli")), "{:?}", sys.fetched());
    let blocked = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), gh, Verb::Update).expect("a plan").blocked;
    assert_eq!(blocked.as_deref(), Some("GitHub CLI is current (2.106.1). There is nothing to update."));

    // Without winget on PATH the update is a hint, and GitHub's release is
    // the latest version.
    let mut machine = fixture("windows");
    machine.add_simple_run(gh_exe, &["--version"], "gh version 2.106.1 (2026-12-02)\n");
    machine.remove_file(WINGET).expect("winget removed");
    let (sys, report) = gather(machine);
    let gh = row(&report, "GitHub CLI");
    assert_eq!(
        (gh.latest.version.as_deref(), gh.latest.source.as_deref()),
        (Some("2.107.0"), Some("github.com/cli/cli"))
    );
    assert!(!sys.ran().iter().any(|line| line.contains(" show ")), "{:?}", sys.ran());

    // With --offline winget is not asked.
    let (sys, report) = common::gather_with(fixture("windows"), Options { offline: true });
    assert_eq!(row(&report, "GitHub CLI").status.word, StatusWord::NotChecked);
    assert!(!sys.ran().iter().any(|line| line.contains(" show ")), "{:?}", sys.ran());

    // When winget cannot list the package, muster cannot tell.
    let mut machine = fixture("windows");
    machine.add_run(FakeRun { exit: muster::managers::winget::NO_APPLICABLE_UPGRADE - 1, ..run_of(WINGET, &GH_SHOW) });
    let (_, report) = gather(machine);
    let gh = row(&report, "GitHub CLI");
    assert_eq!(gh.status.word, StatusWord::CannotTell);
    assert_eq!(
        gh.latest.reason.as_deref(),
        Some("`winget show --id GitHub.cli --exact --versions` ended with exit code -1978335190")
    );
}

#[test]
fn a_winget_upgrade_with_nothing_newer_says_so_in_words() {
    let mut machine = fixture("windows");
    machine.add_run(FakeRun {
        stdout: "No applicable upgrade found.\n".to_string(),
        exit: muster::managers::winget::NO_APPLICABLE_UPGRADE,
        ..run_of(WINGET, &["upgrade", "--id", "GitHub.cli", "--exact"])
    });
    let (sys, report) = gather(machine);
    let planned = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), row(&report, "GitHub CLI"), Verb::Update)
        .expect("a plan");
    assert!(planned.is_winget());
    for output in [Output::Terminal, Output::Kept] {
        let outcome =
            actions::carry_out(sys.clone(), catalog(), &planned, Options::default(), output).expect("reported");
        assert!(
            outcome.message.starts_with("winget has no newer version published for this package yet.\n"),
            "{}",
            outcome.message
        );
        assert!(!outcome.message.contains("-1978335189"), "{}", outcome.message);
        assert!(outcome.message.ends_with("GitHub CLI is still 2.92.0 (update available)."), "{}", outcome.message);
    }
    assert_eq!(log_lines(&sys, LOG)[0]["exit"], -1978335189);
}

/// A run of a program with these arguments that prints nothing.
fn run_of(program: &str, args: &[&str]) -> FakeRun {
    FakeRun {
        program: program.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        ..FakeRun::default()
    }
}

/// The Windows machine with Helm in this folder, which comes first on PATH,
/// in place of the hand copy in the tools folder.
fn windows_with_helm_in(folder: &str) -> FakeSystem {
    let mut sys = common::fixture("windows");
    let helm = format!(r"{folder}\helm.exe");
    sys.delete(r"C:\Users\sam\tools\helm.exe");
    sys.add_file(&helm, "\u{0}helm.sh/helm/v4\u{0}");
    sys.add_simple_run(&helm, &["version", "--short"], "v4.3.2+g8f1c4be\n");
    let path = sys.env("PATH").unwrap_or_default();
    sys.set_env("Path", &format!("{folder};{path}"));
    sys
}

#[test]
fn a_program_in_winget_s_folders_is_winget_s_and_goes_through_winget() {
    let package =
        r"C:\Users\sam\AppData\Local\Microsoft\WinGet\Packages\Helm.Helm_Microsoft.Winget.Source_8wekyb3d8bbwe";
    for folder in [r"C:\Users\sam\AppData\Local\Microsoft\WinGet\Links", package] {
        let (sys, report) = gather(windows_with_helm_in(folder));
        let helm = row(&report, "Helm");
        assert_eq!(helm.owner, muster::model::Owner::Manager { id: "winget".to_string(), name: "winget".to_string() });
        assert!(
            helm.evidence.iter().any(|fact| fact.fact == "owner" && fact.source == "inside a winget folder"),
            "{:?}",
            helm.evidence
        );
        let commands: Vec<(Verb, How, Vec<String>)> =
            helm.actions.iter().map(|action| (action.verb, action.how, action.command.clone())).collect();
        let command = |args: &[&str]| std::iter::once(WINGET).chain(args.iter().copied()).map(String::from).collect();
        assert_eq!(
            commands,
            [
                (Verb::Update, How::Run, command(&["upgrade", "--id", "Helm.Helm", "--exact"])),
                (Verb::Remove, How::Run, command(&["uninstall", "--id", "Helm.Helm", "--exact"])),
            ],
            "no move aside and no adoption: it is not a hand copy"
        );
        let dirs = Dirs::read(sys.as_ref());
        let remove = plan(sys.as_ref(), &catalog(), &dirs, helm, Verb::Remove).expect("a plan");
        assert!(remove.is_winget() && !remove.asks_nothing() && remove.blocked.is_none(), "{remove:?}");
        // It is current, so there is nothing to update.
        let update = plan(sys.as_ref(), &catalog(), &dirs, helm, Verb::Update).expect("a plan");
        assert_eq!(update.blocked.as_deref(), Some("Helm is current (4.3.2). There is nothing to update."));
    }

    // Without winget on PATH, the command is shown.
    let machine = windows_with_helm_in(r"C:\Users\sam\AppData\Local\Microsoft\WinGet\Links");
    machine.remove_file(WINGET).expect("winget removed");
    let (_, report) = gather(machine);
    let helm = row(&report, "Helm");
    assert_eq!(helm.actions.len(), 1, "{:?}", helm.actions);
    assert_eq!(helm.actions[0].how, How::Hint);
    assert_eq!(
        helm.actions[0].text.as_deref(),
        Some("winget was not found on PATH. With winget, the command is: winget upgrade --id Helm.Helm --exact")
    );
}

#[test]
fn a_program_in_another_manager_s_folder_is_that_manager_s_and_only_listed() {
    // chocolatey's folder is outside the home folder: it is not a
    // system-wide install for winget to update.
    let (sys, report) = gather(windows_with_helm_in(r"C:\ProgramData\chocolatey\bin"));
    let helm = row(&report, "Helm");
    assert_eq!(
        helm.owner,
        muster::model::Owner::Manager { id: "chocolatey".to_string(), name: "chocolatey".to_string() }
    );
    assert!(helm.actions.is_empty(), "{:?}", helm.actions);
    assert_eq!(helm.installed.version.as_deref(), Some("4.3.2"), "it is still read");
    let dirs = Dirs::read(sys.as_ref());
    for (verb, word) in [(Verb::Update, "update"), (Verb::Remove, "remove"), (Verb::Adopt, "adopt")] {
        assert_eq!(
            plan(sys.as_ref(), &catalog(), &dirs, helm, verb).map(|_| ()),
            Err(format!("muster offers no {word} for Helm: it is managed by chocolatey.")),
        );
    }

    // scoop's shims are inside the home folder: not a hand copy either.
    let (_, report) = gather(windows_with_helm_in(r"C:\Users\sam\scoop\shims"));
    let helm = row(&report, "Helm");
    assert_eq!(helm.owner, muster::model::Owner::Manager { id: "scoop".to_string(), name: "scoop".to_string() });
    assert!(helm.actions.is_empty(), "no move aside and no adoption: {:?}", helm.actions);
}

#[test]
fn a_linux_program_in_homebrew_s_folder_is_homebrew_s() {
    let gh = "/home/linuxbrew/.linuxbrew/bin/gh";
    let mut sys = FakeSystem::new(muster::platform::SystemKind::Linux);
    sys.set_env("HOME", "/home/sam").set_env("PATH", "/home/linuxbrew/.linuxbrew/bin");
    sys.add_file(gh, "\u{0}ELF github.com/cli/cli\u{0}");
    sys.add_simple_run(gh, &["--version"], "gh version 2.106.0 (2026-12-01)\n");
    sys.add_web(muster::system::fake::FakeWeb {
        url: "https://github.com/cli/cli/releases/latest".to_string(),
        location: Some("https://github.com/cli/cli/releases/tag/v2.106.0".to_string()),
        ..Default::default()
    });
    let (_, report) = gather(sys);
    let row = row(&report, "GitHub CLI");
    assert_eq!(row.owner, muster::model::Owner::Manager { id: "homebrew".to_string(), name: "Homebrew".to_string() });
    assert!(row.actions.is_empty(), "{:?}", row.actions);
    assert_eq!(row.status.word, StatusWord::Current);
}
