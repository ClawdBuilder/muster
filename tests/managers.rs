//! The managers muster acts through: mise, npm, `uv tool`, `cargo install`,
//! SDKMAN, nvm and rustup. Each made-up machine here holds only what its
//! manager writes.

mod common;

use std::time::Duration;

use common::{BASH, SDKMAN, catalog, fixture, gather, gather_with, linux_with_sdkman, row, row_at, sdkman_platform};
use muster::actions::{self, Output, Plan, plan};
use muster::catalog::Catalog;
use muster::checks::Options;
use muster::managers::cargo::index_path;
use muster::managers::{mise, nvm, winget};
use muster::model::{How, InstallKind, Item, Kind, LatestState, Owner, Report, StatusWord, Verb};
use muster::output::table::{self, is_managed};
use muster::platform::{Dirs, SystemKind};
use muster::probe::path_scan;
use muster::system::System;
use muster::system::fake::{FakeLink, FakeRun, FakeSystem, FakeWeb, FakeWrite};
use muster::ui::{Overlay, Screen, Session};

const MISE: &str = "/home/sam/.local/bin/mise";
const SHIMS: &str = "/home/sam/.local/share/mise/shims";
const INSTALLS: &str = "/home/sam/.local/share/mise/installs";
/// mise's shims first, then the folder mise itself is in.
const MISE_PATH: &str = "/home/sam/.local/share/mise/shims:/home/sam/.local/bin";

fn installed(item: &Item) -> &str {
    item.installed.version.as_deref().unwrap_or("(none)")
}

fn mise_owner() -> Owner {
    Owner::Manager { id: "mise".into(), name: "mise".into() }
}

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

fn web(url: &str, body: &str) -> FakeWeb {
    FakeWeb { url: url.to_string(), body: body.to_string(), ..FakeWeb::default() }
}

fn plan_of(sys: &FakeSystem, item: &Item, verb: Verb) -> Plan {
    plan(sys, &catalog(), &Dirs::read(sys), item, verb).expect("a plan")
}

fn rows_of(report: &Report, kind: InstallKind) -> Vec<&Item> {
    report.items.iter().filter(|item| item.install.kind == kind).collect()
}

// mise

/// What `mise ls --global --json` prints for these tools, each as (name,
/// version, requested).
fn listed(tools: &[(&str, &str, &str)]) -> String {
    let entries: Vec<String> = tools
        .iter()
        .map(|(tool, version, requested)| {
            format!(
                r#""{tool}": [{{"version": "{version}", "requested_version": "{requested}", "install_path": "{INSTALLS}/{tool}/{version}", "source": {{"type": "mise.toml", "path": "/home/sam/.config/mise/config.toml"}}, "installed": true, "active": true}}]"#
            )
        })
        .collect();
    format!("{{{}}}", entries.join(", "))
}

/// The tools of the made-up mise. helm keeps to major version 3 and jq to
/// 1.7.
const TOOLS: [(&str, &str, &str); 4] =
    [("gh", "2.92.0", "latest"), ("helm", "3.19.0", "3"), ("jq", "1.7.1", "1.7"), ("uv", "0.13.5", "latest")];

/// gh and jq have newer versions within what their config asks for. helm
/// and uv are not listed: they are at the newest their config allows.
const OUTDATED: &str = r#"{
  "gh": {"name": "gh", "requested": "latest", "current": "2.92.0", "latest": "2.106.0", "release_url": "https://github.com/cli/cli/releases/tag/v2.106.0"},
  "jq": {"name": "jq", "requested": "1.7", "current": "1.7.1", "latest": "1.7.2", "release_url": "https://github.com/jqlang/jq/releases/tag/jq-1.7.2"}
}"#;

fn linux(path: &str) -> FakeSystem {
    let mut sys = FakeSystem::new(SystemKind::Linux);
    sys.set_env("HOME", "/home/sam").set_env("PATH", path);
    sys
}

/// A Linux machine with mise, its four tools and a shim for each command.
/// Every shim is a link to the one mise program.
fn with_mise(path: &str) -> FakeSystem {
    let mut sys = linux(path);
    sys.add_file(MISE, "\u{0}ELF see https://mise.jdx.dev for help\u{0}");
    sys.add_simple_run(MISE, &["--version"], "2026.12.6 linux-x64 (2026-12-01)\n");
    sys.add_web(FakeWeb {
        url: "https://github.com/jdx/mise/releases/latest".to_string(),
        location: Some("https://github.com/jdx/mise/releases/tag/v2026.12.6".to_string()),
        ..FakeWeb::default()
    });
    for file in ["gh/2.92.0/bin/gh", "helm/3.19.0/helm", "jq/1.7.1/bin/jq", "uv/0.13.5/uv", "uv/0.13.5/uvx"] {
        sys.add_file(&format!("{INSTALLS}/{file}"), "\u{0}ELF");
    }
    sys.add_file_with(&format!("{INSTALLS}/helm/3.19.0/LICENSE"), "Apache License", 14, false);
    for shim in ["gh", "helm", "jq", "uv", "uvx"] {
        sys.add_link(&format!("{SHIMS}/{shim}"), MISE);
    }
    sys.add_simple_run(MISE, &["ls", "--global", "--json"], &listed(&TOOLS));
    sys.add_simple_run(MISE, &["outdated", "--global", "--json"], OUTDATED);
    sys
}

#[test]
fn mise_shims_that_all_lead_to_mise_stay_separate_rows() {
    let mut sys = with_mise(MISE_PATH);
    // A link beside a program is still another name for it.
    sys.add_link("/home/sam/.local/bin/mise-en-place", "mise");
    let dirs = Dirs::read(&sys);
    let scan = path_scan::scan(&sys, &catalog(), &dirs);
    let names: Vec<&str> = scan.found.iter().map(|found| found.name.as_str()).collect();
    assert_eq!(names, ["gh", "helm", "jq", "uv", "uvx", "mise"]);
    for found in &scan.found {
        assert_eq!(found.real.as_deref().ok(), Some(MISE), "{} leads to mise", found.name);
    }
    let mise = scan.found.iter().find(|found| found.name == "mise").expect("mise");
    assert_eq!(mise.also, ["/home/sam/.local/bin/mise-en-place"], "only the link beside it is merged");

    let (_, report) = gather(sys);
    let mise = row(&report, "mise");
    assert_eq!(mise.paths.also, ["/home/sam/.local/bin/mise-en-place"]);
    for shim in ["gh", "helm", "jq", "uv", "uvx"] {
        let item = row_at(&report, &format!("{SHIMS}/{shim}"));
        assert_eq!(item.owner, mise_owner(), "{shim}");
        assert!(item.paths.also.is_empty(), "{shim}");
    }
}

#[test]
fn mise_tools_get_their_version_from_mise_and_a_friendly_name_from_the_catalog() {
    let (sys, report) = gather(with_mise(MISE_PATH));

    // A catalog program: its name, and mise as its owner.
    let gh = row(&report, "GitHub CLI");
    assert_eq!(gh.paths.found, format!("{SHIMS}/gh"));
    assert_eq!((gh.kind, gh.catalog.as_deref()), (Kind::Program, Some("gh")));
    assert_eq!(gh.owner, mise_owner());
    assert_eq!(gh.install.kind, InstallKind::Mise);
    assert_eq!(gh.install.package.as_deref(), Some("gh"));
    assert_eq!(gh.install.requested.as_deref(), Some("latest"));
    assert_eq!(installed(gh), "2.92.0");
    assert_eq!((gh.status.word, gh.status.reason.as_str()), (StatusWord::UpdateAvailable, "2.92.0 to 2.106.0"));
    assert_eq!(gh.latest.source.as_deref(), Some("mise"));
    assert_eq!(gh.latest.channel, None, "\"latest\" is not shown as a channel");
    assert!(gh.evidence.iter().any(|fact| fact.fact == "catalog" && fact.source == "the catalog names this mise tool"));
    assert_eq!(row(&report, "Helm").catalog.as_deref(), Some("helm"));

    // A tool no catalog entry knows works the same.
    let jq = row(&report, "jq");
    assert_eq!((jq.kind, jq.catalog.as_deref(), &jq.owner), (Kind::Program, None, &mise_owner()));
    assert_eq!((installed(jq), jq.status.word), ("1.7.1", StatusWord::UpdateAvailable));
    assert_eq!(jq.latest.version.as_deref(), Some("1.7.2"));
    assert_eq!(jq.latest.channel.as_deref(), Some("1.7"), "the version the config keeps to");
    assert!(!is_managed(jq), "it is listed with the programs");

    // A tool mise does not call outdated is at the newest its config allows.
    let helm = row(&report, "Helm");
    assert_eq!((helm.status.word, helm.status.reason.as_str()), (StatusWord::Current, "channel: 3"));
    assert_eq!(helm.latest.version.as_deref(), Some("3.19.0"));

    // A tool with two commands: the one named like it is the row, the other
    // comes with it. A catalog entry with the command's name gives the name.
    let uv = row(&report, "uv");
    assert_eq!((uv.catalog.as_deref(), uv.status.word), (Some("uv"), StatusWord::Current));
    let uvx = row(&report, "uvx");
    assert_eq!(uvx.status.reason, "comes with uv");
    assert_eq!(uvx.owner, mise_owner());
    assert!(uvx.actions.is_empty() && is_managed(uvx));

    // mise itself, identified by the catalog, updates itself.
    let mise = row(&report, "mise");
    assert_eq!((mise.catalog.as_deref(), &mise.owner), (Some("mise"), &Owner::Itself));
    assert_eq!((installed(mise), mise.status.word), ("2026.12.6", StatusWord::Current));
    assert_eq!(
        mise.action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![MISE.to_string(), "self-update".to_string()])
    );

    // mise is asked once for its tools and once for their latest versions,
    // and nothing else is run.
    let ran = sys.ran();
    for line in ["ls --global --json", "outdated --global --json", "--version"] {
        assert_eq!(ran.iter().filter(|done| **done == format!("{MISE} {line}")).count(), 1, "{line}: {ran:?}");
    }
    assert_eq!(ran.len(), 3, "{ran:?}");
    assert!(report.notes.iter().all(|note| !note.code.starts_with("mise")), "{:?}", report.notes);
}

#[test]
fn mise_rows_are_shown_with_the_programs_in_the_table() {
    let (_, report) = gather(with_mise(MISE_PATH));
    let text = table::render(&report, &table::TableOptions::default());
    let programs = text.split("Managed by something else").next().expect("the list");
    for name in ["GitHub CLI", "Helm", "jq", "uv"] {
        assert!(
            programs.lines().any(|line| line.trim_start().starts_with(name) && line.contains("mise")),
            "{name}:\n{text}"
        );
    }
    let managed = text.split("Managed by something else").nth(1).expect("the managed group");
    assert!(managed.contains("mise") && managed.contains(SHIMS), "uvx is counted there:\n{text}");
}

#[test]
fn offline_no_mise_tool_is_checked() {
    let (sys, report) = gather_with(with_mise(MISE_PATH), Options { offline: true });
    let tools = rows_of(&report, InstallKind::Mise);
    assert_eq!(tools.len(), 4);
    for item in tools {
        assert_eq!(item.status.word, StatusWord::NotChecked, "{}", item.name);
        assert_eq!(item.latest.reason.as_deref(), Some("offline: checks were turned off"));
    }
    assert!(!sys.ran().iter().any(|line| line.contains("outdated")), "{:?}", sys.ran());
}

#[test]
fn a_failed_outdated_call_never_makes_a_tool_current() {
    let failures = [
        (
            FakeRun {
                exit: 1,
                stderr: "mise ERROR HTTP status client error (403 Forbidden) for url (https://api.github.com/repos/jqlang/jq/releases)\nmise ERROR API rate limit exceeded\n".to_string(),
                ..run(MISE, &["outdated", "--global", "--json"])
            },
            "`mise outdated --global --json` ended with exit code 1; GitHub API rate limit reached; set GITHUB_TOKEN (e.g. export GITHUB_TOKEN=$(gh auth token)).",
        ),
        (
            FakeRun { exit: 2, stderr: "mise ERROR no network\n".to_string(), ..run(MISE, &["outdated", "--global", "--json"]) },
            "`mise outdated --global --json` ended with exit code 2",
        ),
        (
            FakeRun { times_out: true, ..run(MISE, &["outdated", "--global", "--json"]) },
            "`mise outdated --global --json` did not answer within 30 seconds",
        ),
        (
            answer(MISE, &["outdated", "--global", "--json"], "jq 1.7.1 1.7.2\n"),
            "the answer of `mise outdated --global --json` is not the JSON muster expects",
        ),
    ];
    for (failure, reason) in failures {
        let mut sys = with_mise(MISE_PATH);
        sys.add_run(failure);
        let (_, report) = gather(sys);
        let tools = rows_of(&report, InstallKind::Mise);
        assert_eq!(tools.len(), 4);
        for item in tools {
            assert_eq!(item.status.word, StatusWord::NotChecked, "{}", item.name);
            assert_eq!(item.status.reason, reason, "{}", item.name);
        }
    }
}

#[test]
fn a_mise_tool_is_upgraded_within_its_config() {
    let mut sys = with_mise(MISE_PATH);
    let mut upgraded = listed(&TOOLS);
    upgraded = upgraded.replace("1.7.1", "1.7.2");
    sys.add_run(FakeRun {
        stdout: "mise jq@1.7.2 installed\n".to_string(),
        writes: vec![FakeWrite { path: format!("{INSTALLS}/jq/1.7.2/bin/jq"), text: "\u{0}ELF".to_string() }],
        then: vec![
            answer(MISE, &["ls", "--global", "--json"], &upgraded),
            answer(MISE, &["outdated", "--global", "--json"], "{}"),
        ],
        ..run(MISE, &["upgrade", "--global", "jq"])
    });
    let (sys, report) = gather(sys);
    let jq = row(&report, "jq");
    let update = jq.action(Verb::Update).expect("mise upgrades it");
    assert_eq!(update.command, [MISE, "upgrade", "--global", "jq"]);
    assert_eq!(update.short_command().as_deref(), Some("mise upgrade --global jq"));

    let plan = plan_of(&sys, jq, Verb::Update);
    assert!(plan.blocked.is_none(), "{:?}", plan.blocked);
    assert!(plan.asks_nothing(), "it runs inside the screen");
    assert_eq!(plan.changes, ["mise upgrades jq to the newest version its global config allows (1.7)."]);

    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(outcome.message, "jq: 1.7.1 to 1.7.2. Now current.");
    sys.assert_clean();

    // A current tool has nothing to update.
    let helm = row(&report, "Helm");
    let blocked = plan_of(&sys, helm, Verb::Update).blocked.expect("nothing to do");
    assert!(blocked.contains("is current (3.19.0)"), "{blocked}");
}

#[test]
fn removing_a_mise_tool_takes_it_out_of_the_config_and_deletes_its_files() {
    let unuse = |exit: i32| FakeRun {
        exit,
        removes: if exit == 0 { vec![format!("{SHIMS}/jq")] } else { Vec::new() },
        then: if exit == 0 {
            let rest: Vec<_> = TOOLS.iter().copied().filter(|tool| tool.0 != "jq").collect();
            vec![answer(MISE, &["ls", "--global", "--json"], &listed(&rest))]
        } else {
            Vec::new()
        },
        ..run(MISE, &["unuse", "--global", "--no-prune", "jq"])
    };

    let mut sys = with_mise(MISE_PATH);
    sys.add_run(unuse(0));
    sys.add_simple_run(MISE, &["uninstall", "--all", "jq"], "mise jq@1.7.1 uninstalled\n");
    let (sys, report) = gather(sys);
    let jq = row(&report, "jq");
    let plan = plan_of(&sys, jq, Verb::Remove);
    assert_eq!(plan.action.command, [MISE, "unuse", "--global", "--no-prune", "jq"]);
    assert_eq!(
        plan.follow_up(),
        Some(vec![MISE.to_string(), "uninstall".to_string(), "--all".to_string(), "jq".to_string()])
    );
    assert_eq!(
        plan.changes,
        [
            "mise takes jq out of its global config.",
            "Then muster runs `mise uninstall --all jq`, which deletes the installed files and the shim.",
        ]
    );
    assert!(plan.asks_nothing());
    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(outcome.message, format!("Ran `mise uninstall --all jq` after it.\njq is no longer at {SHIMS}/jq."));
    let ran = sys.ran();
    let at = |line: &str| ran.iter().position(|done| done == line).unwrap_or_else(|| panic!("{line}: {ran:?}"));
    assert!(at(&format!("{MISE} unuse --global --no-prune jq")) < at(&format!("{MISE} uninstall --all jq")));
    sys.assert_clean();

    // When the files are gone already, that is said and nothing else fails.
    let mut sys = with_mise(MISE_PATH);
    sys.add_run(unuse(0));
    sys.add_run(FakeRun {
        exit: 1,
        stderr: "mise ERROR jq is not installed\n".to_string(),
        ..run(MISE, &["uninstall", "--all", "jq"])
    });
    let (sys, report) = gather(sys);
    let plan = plan_of(&sys, row(&report, "jq"), Verb::Remove);
    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).expect("it runs");
    assert!(
        outcome.message.starts_with(
            "`mise uninstall --all jq` ended with exit code 1. The installed files may have been deleted already."
        ),
        "{}",
        outcome.message
    );

    // When `mise unuse` fails, mise uninstall is not run.
    let mut sys = with_mise(MISE_PATH);
    sys.add_run(unuse(1));
    let (sys, report) = gather(sys);
    let plan = plan_of(&sys, row(&report, "jq"), Verb::Remove);
    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).expect("it runs");
    assert!(outcome.message.starts_with("The command ended with exit code 1."), "{}", outcome.message);
    assert!(!sys.ran().iter().any(|line| line.contains("uninstall")), "{:?}", sys.ran());
}

#[test]
fn a_note_says_when_mise_s_shims_are_not_on_path() {
    let (_, report) = gather(with_mise("/home/sam/.local/bin"));
    let note = report.notes.iter().find(|note| note.code == "mise-shims-not-on-path").expect("the note");
    assert_eq!(
        note.text,
        format!(
            "mise has 4 global tools, and its shims folder {SHIMS} is not on PATH, so their commands do not start \
             here. Add the folder in your shell's startup file: export PATH=\"{SHIMS}:$PATH\""
        )
    );
    // With `mise activate`, a tool's own folder is on PATH: its file is the
    // tool's row and no note is needed.
    let sys = with_mise(&format!("{INSTALLS}/jq/1.7.1/bin:/home/sam/.local/bin"));
    let (_, report) = gather(sys);
    assert!(report.notes.iter().all(|note| note.code != "mise-shims-not-on-path"), "{:?}", report.notes);
    let jq = row_at(&report, &format!("{INSTALLS}/jq/1.7.1/bin/jq"));
    assert_eq!((&jq.owner, jq.install.kind, installed(jq)), (&mise_owner(), InstallKind::Mise, "1.7.1"));
}

#[test]
fn a_mise_the_catalog_does_not_identify_is_never_run() {
    let mut sys = with_mise(MISE_PATH);
    sys.add_file(MISE, "\u{0}ELF some other program\u{0}");
    let (sys, report) = gather(sys);
    assert_eq!(sys.ran(), Vec::<String>::new());
    for shim in ["gh", "helm", "jq", "uv", "uvx"] {
        let item = row_at(&report, &format!("{SHIMS}/{shim}"));
        assert_eq!((&item.owner, item.status.reason.as_str()), (&mise_owner(), "managed by mise"), "{shim}");
        assert!(item.actions.is_empty() && is_managed(item), "{shim}");
    }
    assert_eq!(row_at(&report, MISE).likely, ["mise"]);
}

#[test]
fn a_failed_mise_list_leaves_the_shims_passive_with_a_note() {
    let mut sys = with_mise(MISE_PATH);
    sys.add_run(FakeRun {
        exit: 1,
        stderr: "mise ERROR config is invalid\n".to_string(),
        ..run(MISE, &["ls", "--global", "--json"])
    });
    let (_, report) = gather(sys);
    let note = report.notes.iter().find(|note| note.code == "mise-list-failed").expect("a note");
    assert_eq!(
        note.text,
        "muster could not read mise's global tools: `mise ls --global --json` ended with exit code 1. Its shims are \
         listed as managed by mise."
    );
    assert!(rows_of(&report, InstallKind::Mise).is_empty());
    assert_eq!(row_at(&report, &format!("{SHIMS}/jq")).status.reason, "managed by mise");
}

#[test]
fn mise_data_dir_moves_the_shims() {
    let data = "/home/sam/tools/mise";
    let mut sys = linux(&format!("{data}/shims:/home/sam/.local/bin"));
    sys.set_env("MISE_DATA_DIR", data);
    sys.add_file(MISE, "mise.jdx.dev");
    sys.add_simple_run(MISE, &["--version"], "2026.12.6 linux-x64 (2026-12-01)\n");
    sys.add_web(FakeWeb {
        url: "https://github.com/jdx/mise/releases/latest".to_string(),
        location: Some("https://github.com/jdx/mise/releases/tag/v2026.12.6".to_string()),
        ..FakeWeb::default()
    });
    sys.add_file(&format!("{data}/installs/jq/1.8.2/bin/jq"), "\u{0}ELF");
    sys.add_file(&format!("{data}/installs/yq/4.48.1/bin/yq"), "\u{0}ELF");
    sys.add_link(&format!("{data}/shims/jq"), MISE);
    sys.add_link(&format!("{data}/shims/yq"), MISE);
    let list =
        listed(&[("jq", "1.8.2", "latest"), ("yq", "4.48.1", "latest")]).replace(INSTALLS, &format!("{data}/installs"));
    sys.add_simple_run(MISE, &["ls", "--global", "--json"], &list);
    sys.add_simple_run(MISE, &["outdated", "--global", "--json"], "{}");
    let (_, report) = gather(sys);
    for name in ["jq", "yq"] {
        let item = row(&report, name);
        assert_eq!((&item.owner, item.status.word), (&mise_owner(), StatusWord::Current), "{name}");
        assert!(item.paths.also.is_empty(), "{name}");
    }
}

#[test]
fn mise_on_windows_reads_its_cmd_shims() {
    let local = r"C:\Users\sam\AppData\Local";
    let program = r"C:\Users\sam\.local\bin\mise.exe";
    let mut sys = FakeSystem::new(SystemKind::Windows);
    sys.set_env("USERPROFILE", r"C:\Users\sam")
        .set_env("APPDATA", r"C:\Users\sam\AppData\Roaming")
        .set_env("LOCALAPPDATA", local)
        .set_env("Path", &format!(r"{local}\mise\shims;C:\Users\sam\.local\bin"));
    sys.add_file(program, "MZ mise.jdx.dev");
    sys.add_simple_run(program, &["--version"], "2026.12.6 windows-x64 (2026-12-01)\n");
    sys.add_web(FakeWeb {
        url: "https://github.com/jdx/mise/releases/latest".to_string(),
        location: Some("https://github.com/jdx/mise/releases/tag/v2026.12.6".to_string()),
        ..FakeWeb::default()
    });
    sys.add_file(&format!(r"{local}\mise\shims\jq.cmd"), "@echo off\r\nmise x -- jq %*\r\n");
    sys.add_file(&format!(r"{local}\mise\installs\jq\1.8.2\jq.exe"), "MZ");
    let install = format!(r"{local}\mise\installs\jq\1.8.2").replace('\\', r"\\");
    let list = format!(
        r#"{{"jq": [{{"version": "1.8.2", "requested_version": "latest", "install_path": "{install}", "installed": true, "active": true}}]}}"#
    );
    sys.add_simple_run(program, &["ls", "--global", "--json"], &list);
    sys.add_simple_run(program, &["outdated", "--global", "--json"], "{}");
    let (_, report) = gather(sys);
    let jq = row(&report, "jq");
    assert_eq!(jq.paths.found, format!(r"{local}\mise\shims\jq.cmd"));
    assert_eq!((&jq.owner, installed(jq), jq.status.word), (&mise_owner(), "1.8.2", StatusWord::Current));
    let update = jq.action(Verb::Update).expect("mise upgrades it");
    assert_eq!(update.short_command().as_deref(), Some("mise upgrade --global jq"));
}

#[test]
fn the_screen_names_the_manager_that_runs() {
    let mut sys = with_mise(MISE_PATH);
    sys.add_run(FakeRun {
        removes: vec![format!("{SHIMS}/jq")],
        ..run(MISE, &["unuse", "--global", "--no-prune", "jq"])
    });
    sys.add_simple_run(MISE, &["uninstall", "--all", "jq"], "");
    let (sys, report) = gather(sys);
    let plan = plan_of(&sys, row(&report, "jq"), Verb::Remove);
    let mut session = Session::new(sys.clone(), false, false);
    session.catalog = catalog();
    let mut screen = Screen::new(false, false);
    let done = session.start(&mut screen, &plan);
    let Overlay::Running { title, what, note, .. } = &screen.overlay else { panic!("the running panel") };
    assert_eq!(title, "Remove jq");
    assert_eq!(what, "mise unuse --global --no-prune jq");
    assert_eq!(note, "A download can take a few minutes. Then `mise uninstall --all jq`.");
    done.recv_timeout(Duration::from_secs(60)).expect("a result").expect("it ran");
}

// npm

const NODE: &str = "/home/sam/.nvm/versions/node/v26.1.0";

#[test]
fn an_npm_global_package_with_no_catalog_entry_is_claimed_on_linux() {
    let mut sys = fixture("linux-wsl");
    sys.add_file(
        &format!("{NODE}/lib/node_modules/@biomejs/biome/package.json"),
        r#"{"name": "@biomejs/biome", "version": "2.3.1"}"#,
    );
    sys.add_file(&format!("{NODE}/lib/node_modules/@biomejs/biome/bin/biome"), "#!/usr/bin/env node\n");
    sys.add_link(&format!("{NODE}/bin/biome"), "../lib/node_modules/@biomejs/biome/bin/biome");
    sys.add_web(web(
        "https://registry.npmjs.org/-/package/@biomejs%2fbiome/dist-tags",
        r#"{"latest": "2.3.5", "nightly": "2.4.0-nightly.1"}"#,
    ));
    // corepack, and the commands it starts, stay with nvm.
    sys.add_file(
        &format!("{NODE}/lib/node_modules/corepack/package.json"),
        r#"{"name": "corepack", "version": "0.34.0"}"#,
    );
    sys.add_file(&format!("{NODE}/lib/node_modules/corepack/dist/corepack.js"), "#!/usr/bin/env node\n");
    sys.add_file(&format!("{NODE}/lib/node_modules/corepack/dist/pnpm.js"), "#!/usr/bin/env node\n");
    sys.add_link(&format!("{NODE}/bin/corepack"), "../lib/node_modules/corepack/dist/corepack.js");
    sys.add_link(&format!("{NODE}/bin/pnpm"), "../lib/node_modules/corepack/dist/pnpm.js");
    let (sys, report) = gather(sys);

    let biome = row(&report, "biome");
    assert_eq!((biome.kind, &biome.owner, biome.install.kind), (Kind::Program, &Owner::Npm, InstallKind::Npm));
    assert_eq!(biome.install.package.as_deref(), Some("@biomejs/biome"));
    assert_eq!(biome.install.prefix.as_deref(), Some(NODE));
    assert_eq!(biome.status.reason, "2.3.1 to 2.3.5");
    let npm = format!("{NODE}/bin/npm");
    assert_eq!(
        biome.action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![npm.clone(), "install".into(), "-g".into(), "@biomejs/biome@latest".into()])
    );
    assert_eq!(
        biome.action(Verb::Remove).map(|action| action.command.clone()),
        Some(vec![npm, "uninstall".into(), "-g".into(), "@biomejs/biome".into()])
    );

    for name in ["npm", "corepack", "pnpm"] {
        let item = row_at(&report, &format!("{NODE}/bin/{name}"));
        assert_eq!(item.owner, Owner::Manager { id: "nvm".into(), name: "nvm".into() }, "{name}");
        assert!(item.actions.is_empty() && is_managed(item), "{name}");
    }
    assert!(!sys.ran().iter().any(|line| line.contains("biome")), "its version is read from package.json");
}

#[test]
fn a_package_published_to_its_own_registry_is_checked_there() {
    let mut sys = fixture("linux-wsl");
    sys.add_file(
        &format!("{NODE}/lib/node_modules/@corp/lint/package.json"),
        r#"{"name": "@corp/lint", "version": "1.0.0", "publishConfig": {"registry": "https://npm.corp.example"}}"#,
    );
    sys.add_file(&format!("{NODE}/lib/node_modules/@corp/lint/cli.js"), "#!/usr/bin/env node\n");
    sys.add_link(&format!("{NODE}/bin/corp-lint"), "../lib/node_modules/@corp/lint/cli.js");
    sys.add_web(web("https://npm.corp.example/-/package/@corp%2flint/dist-tags", r#"{"latest": "1.0.0"}"#));
    let (sys, report) = gather(sys);
    let lint = row(&report, "corp-lint");
    assert_eq!((lint.status.word, lint.latest.source.as_deref()), (StatusWord::Current, Some("npm.corp.example")));
    let update = lint.action(Verb::Update).expect("an update");
    assert!(
        update.command.windows(2).any(|pair| pair[0] == "--registry" && pair[1] == "https://npm.corp.example"),
        "{:?}",
        update.command
    );
    assert!(!sys.fetched().iter().any(|url| url.contains("registry.npmjs.org/-/package/@corp")), "{:?}", sys.fetched());
}

#[test]
fn a_private_npm_package_is_not_asked_of_the_public_registry() {
    let mut sys = fixture("linux-wsl");
    sys.add_file(
        &format!("{NODE}/lib/node_modules/internal-cli/package.json"),
        r#"{"name": "internal-cli", "version": "1.2.0", "private": true}"#,
    );
    sys.add_file(&format!("{NODE}/lib/node_modules/internal-cli/cli.js"), "#!/usr/bin/env node\n");
    sys.add_link(&format!("{NODE}/bin/internal-cli"), "../lib/node_modules/internal-cli/cli.js");
    // Companion command of a multi-binary npm package collapses into managed.
    sys.add_file(&format!("{NODE}/lib/node_modules/internal-cli/helper.js"), "#!/usr/bin/env node\n");
    sys.add_link(&format!("{NODE}/bin/internal-helper"), "../lib/node_modules/internal-cli/helper.js");
    let (sys, report) = gather(sys);

    let cli = row(&report, "internal-cli");
    assert_eq!((installed(cli), cli.status.word), ("1.2.0", StatusWord::CannotTell));
    assert!(cli.action(Verb::Update).is_none(), "private package has no public update");
    assert!(cli.action(Verb::Remove).is_some(), "private package can still be removed");
    assert!(!sys.fetched().iter().any(|url| url.contains("internal-cli")), "{:?}", sys.fetched());

    let helper = row(&report, "internal-helper");
    assert_eq!(helper.status.reason, "comes with internal-cli");
    assert!(is_managed(helper), "npm companion command collapses under managed");
}

#[test]
fn an_npm_launcher_on_windows_leads_to_its_package() {
    let npm_folder = r"C:\Users\sam\AppData\Roaming\npm";
    let mut sys = fixture("windows");
    sys.add_file(
        &format!(r"{npm_folder}\biome.cmd"),
        "@ECHO off\r\nnode \"%~dp0\\node_modules\\@biomejs\\biome\\bin\\biome\" %*\r\n",
    );
    sys.add_file(
        &format!(r"{npm_folder}\node_modules\@biomejs\biome\package.json"),
        r#"{"name": "@biomejs/biome", "version": "2.3.5"}"#,
    );
    sys.add_web(web("https://registry.npmjs.org/-/package/@biomejs%2fbiome/dist-tags", r#"{"latest": "2.3.5"}"#));
    let (_, report) = gather(sys);
    let biome = row(&report, "biome");
    assert_eq!((&biome.owner, biome.install.prefix.as_deref()), (&Owner::Npm, Some(npm_folder)));
    assert_eq!((installed(biome), biome.status.word), ("2.3.5", StatusWord::Current));
    // npm's own commands are not claimed.
    for path in [r"C:\Program Files\nodejs\npm.cmd", r"C:\Program Files\nodejs\npx.cmd"] {
        assert!(row_at(&report, path).actions.is_empty(), "{path}");
    }
}

#[test]
fn an_npm_package_is_updated_and_removed_through_the_npm_that_owns_it() {
    let npm = r"C:\Program Files\nodejs\npm.cmd";
    let package = r"C:\Users\sam\AppData\Roaming\npm\node_modules\prettier\package.json";
    let mut sys = fixture("windows");
    sys.add_run(FakeRun {
        stdout: "changed 1 package in 2s\n".to_string(),
        writes: vec![FakeWrite {
            path: package.to_string(),
            text: r#"{"name": "prettier", "version": "3.7.4"}"#.to_string(),
        }],
        ..run(npm, &["install", "-g", "prettier@latest"])
    });
    sys.add_run(FakeRun {
        removes: vec![r"C:\Users\sam\AppData\Roaming\npm\prettier.cmd".to_string(), package.to_string()],
        ..run(npm, &["uninstall", "-g", "prettier"])
    });
    let (sys, report) = gather(sys);
    let prettier = row(&report, "prettier");
    let update = plan_of(&sys, prettier, Verb::Update);
    assert!(update.blocked.is_none() && update.asks_nothing(), "{:?}", update.blocked);
    assert_eq!(update.changes, [r"npm replaces the package prettier under C:\Users\sam\AppData\Roaming\npm."]);
    let outcome =
        actions::carry_out(sys.clone(), catalog(), &update, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(outcome.message, "prettier: 3.6.2 to 3.7.4. Now current.");

    let report = muster::checks::gather(sys.clone(), catalog(), Options::default());
    let remove = plan_of(&sys, row(&report, "prettier"), Verb::Remove);
    let outcome =
        actions::carry_out(sys.clone(), catalog(), &remove, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(outcome.message, r"prettier is no longer at C:\Users\sam\AppData\Roaming\npm\prettier.cmd.");
    sys.assert_clean();

    // On Linux the npm on PATH must own the package's folder.
    let mut sys = fixture("linux-wsl");
    sys.add_simple_run(&format!("{NODE}/bin/npm"), &["prefix", "-g"], "/usr/local\n");
    let (sys, report) = gather(sys);
    let blocked = plan_of(&sys, row(&report, "prettier"), Verb::Remove).blocked.expect("another npm");
    assert!(blocked.contains("Another npm installed it."), "{blocked}");
}

// uv tool

const UV_TOOLS: &str = "/home/sam/.local/share/uv/tools";

fn receipt(package: &str, entrypoints: &[&str]) -> String {
    let lines: Vec<String> = entrypoints
        .iter()
        .map(|path| {
            format!(
                "    {{ name = \"{}\", install-path = \"{path}\", from = \"{package}\" }},",
                path.rsplit(['/', '\\']).next().unwrap_or(path).trim_end_matches(".exe")
            )
        })
        .collect();
    format!("[tool]\nrequirements = [{{ name = \"{package}\" }}]\nentrypoints = [\n{}\n]\n", lines.join("\n"))
}

fn metadata(package: &str, version: &str) -> String {
    format!(
        "Metadata-Version: 2.4\nName: {package}\nVersion: {version}\nSummary: A tool\n\nVersion: 9.9.9 is in the long description\n"
    )
}

/// The Linux fixture with ruff and httpie installed by `uv tool install`.
fn with_uv_tools() -> FakeSystem {
    let mut sys = fixture("linux-wsl");
    let bin = "/home/sam/.local/bin";
    sys.add_file(&format!("{UV_TOOLS}/ruff/uv-receipt.toml"), &receipt("ruff", &[&format!("{bin}/ruff")]));
    sys.add_file(&format!("{UV_TOOLS}/ruff/bin/ruff"), "\u{0}ELF");
    sys.add_file(
        &format!("{UV_TOOLS}/ruff/lib/python3.12/site-packages/ruff-0.14.2.dist-info/METADATA"),
        &metadata("ruff", "0.14.2"),
    );
    sys.add_link(&format!("{bin}/ruff"), &format!("{UV_TOOLS}/ruff/bin/ruff"));
    let commands = ["http", "https", "httpie"];
    let entrypoints: Vec<String> = commands.iter().map(|name| format!("{bin}/{name}")).collect();
    let entrypoints: Vec<&str> = entrypoints.iter().map(String::as_str).collect();
    sys.add_file(&format!("{UV_TOOLS}/httpie/uv-receipt.toml"), &receipt("httpie", &entrypoints));
    sys.add_file(
        &format!("{UV_TOOLS}/httpie/lib/python3.12/site-packages/httpie-3.2.4.dist-info/METADATA"),
        &metadata("httpie", "3.2.4"),
    );
    for name in commands {
        sys.add_file(&format!("{UV_TOOLS}/httpie/bin/{name}"), "#!/home/sam/.local/share/uv/tools/httpie/bin/python\n");
        sys.add_link(&format!("{bin}/{name}"), &format!("{UV_TOOLS}/httpie/bin/{name}"));
    }
    sys.add_web(web(
        "https://pypi.org/pypi/ruff/json",
        r#"{"info": {"name": "ruff", "version": "0.14.3"}, "releases": {}}"#,
    ));
    sys.add_web(web("https://pypi.org/pypi/httpie/json", r#"{"info": {"name": "httpie", "version": "3.2.4"}}"#));
    sys
}

#[test]
fn a_uv_tool_is_read_from_its_receipt_and_metadata() {
    let (sys, report) = gather(with_uv_tools());
    let ruff = row(&report, "ruff");
    let owner = Owner::Manager { id: "uv-tools".into(), name: "uv tool".into() };
    assert_eq!((ruff.kind, &ruff.owner, ruff.install.kind), (Kind::Program, &owner, InstallKind::UvTool));
    assert_eq!(ruff.install.package.as_deref(), Some("ruff"));
    assert_eq!((installed(ruff), ruff.status.reason.as_str()), ("0.14.2", "0.14.2 to 0.14.3"));
    assert_eq!(ruff.latest.source.as_deref(), Some("pypi.org"));
    assert!(
        ruff.evidence
            .iter()
            .any(|fact| fact.fact == "installed version" && fact.source.ends_with("ruff-0.14.2.dist-info/METADATA"))
    );
    let uv = "/home/sam/.local/bin/uv";
    assert_eq!(
        ruff.action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![uv.to_string(), "tool".into(), "upgrade".into(), "ruff".into()])
    );
    assert_eq!(
        ruff.action(Verb::Remove).map(|action| action.command.clone()),
        Some(vec![uv.to_string(), "tool".into(), "uninstall".into(), "ruff".into()])
    );

    // Three commands of one tool: one row, and two that come with it.
    let httpie = row(&report, "httpie");
    assert_eq!((httpie.status.word, httpie.install.kind), (StatusWord::Current, InstallKind::UvTool));
    for name in ["http", "https"] {
        let item = row(&report, name);
        assert_eq!((item.status.reason.as_str(), &item.owner), ("comes with httpie", &owner), "{name}");
        assert!(is_managed(item), "{name}");
    }
    assert!(!sys.ran().iter().any(|line| line.contains("ruff") || line.contains("http")), "{:?}", sys.ran());
}

#[test]
fn a_uv_tool_is_upgraded_with_uv() {
    let mut sys = with_uv_tools();
    let site = format!("{UV_TOOLS}/ruff/lib/python3.12/site-packages");
    sys.add_run(FakeRun {
        writes: vec![FakeWrite {
            path: format!("{site}/ruff-0.14.3.dist-info/METADATA"),
            text: metadata("ruff", "0.14.3"),
        }],
        removes: vec![format!("{site}/ruff-0.14.2.dist-info/METADATA")],
        ..run("/home/sam/.local/bin/uv", &["tool", "upgrade", "ruff"])
    });
    let (sys, report) = gather(sys);
    let plan = plan_of(&sys, row(&report, "ruff"), Verb::Update);
    assert!(plan.blocked.is_none() && plan.asks_nothing(), "{:?}", plan.blocked);
    assert_eq!(plan.changes, ["uv upgrades the tool ruff and the commands it put in /home/sam/.local/bin."]);
    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(outcome.message, "ruff: 0.14.2 to 0.14.3. Now current.");
    sys.assert_clean();
}

#[test]
fn a_uv_tool_on_windows_is_found_from_its_receipt() {
    let tools = r"C:\Users\sam\AppData\Roaming\uv\tools";
    let exe = r"C:\Users\sam\.local\bin\ruff.exe";
    let mut sys = fixture("windows");
    sys.add_file(&format!(r"{tools}\ruff\uv-receipt.toml"), &receipt("ruff", &[&exe.replace('\\', r"\\")]));
    sys.add_file(
        &format!(r"{tools}\ruff\Lib\site-packages\ruff-0.14.2.dist-info\METADATA"),
        &metadata("ruff", "0.14.2"),
    );
    sys.add_file(exe, "MZ");
    sys.add_web(web("https://pypi.org/pypi/ruff/json", r#"{"info": {"version": "0.14.2"}}"#));
    let (_, report) = gather(sys);
    let ruff = row(&report, "ruff");
    assert_eq!(
        (ruff.install.kind, installed(ruff), ruff.status.word),
        (InstallKind::UvTool, "0.14.2", StatusWord::Current)
    );
    // uv is not on PATH here: the command is shown, not run.
    assert_eq!(ruff.actions.len(), 1);
    let hint = ruff.action(Verb::Update).expect("a hint");
    assert_eq!(hint.how, How::Hint);
    assert_eq!(hint.text.as_deref(), Some("uv was not found on PATH. With uv, the command is: uv tool upgrade ruff"));
}

// cargo install

const CARGO_BIN: &str = "/home/sam/.cargo/bin";

const CRATES2: &str = r#"{"installs": {
  "ripgrep 14.1.1 (registry+https://github.com/rust-lang/crates.io-index)": {"version_req": null, "bins": ["rg"], "features": [], "all_features": false, "no_default_features": false, "profile": "release", "target": "x86_64-unknown-linux-gnu", "rustc": "rustc 1.90.0"},
  "bat 0.26.0 (registry+https://github.com/rust-lang/crates.io-index)": {"bins": ["bat"]},
  "my-tool 0.3.0 (git+https://github.com/sam/my-tool#0a1b2c3d)": {"bins": ["my-tool"]}
}}"#;

const RIPGREP_INDEX: &str = concat!(
    r#"{"name":"ripgrep","vers":"14.1.1","deps":[],"cksum":"00","features":{},"yanked":false}"#,
    "\n",
    r#"{"name":"ripgrep","vers":"14.2.0","deps":[],"cksum":"01","features":{},"yanked":false}"#,
    "\n",
    r#"{"name":"ripgrep","vers":"15.0.0-rc.1","deps":[],"cksum":"02","features":{},"yanked":false}"#,
    "\n",
    r#"{"name":"ripgrep","vers":"15.0.0","deps":[],"cksum":"03","features":{},"yanked":true}"#,
    "\n"
);

fn with_crates() -> FakeSystem {
    let mut sys = fixture("linux-wsl");
    sys.add_file("/home/sam/.cargo/.crates2.json", CRATES2);
    for name in ["rg", "bat", "my-tool"] {
        sys.add_file(&format!("{CARGO_BIN}/{name}"), "\u{0}ELF");
    }
    sys.add_web(web("https://index.crates.io/ri/pg/ripgrep", RIPGREP_INDEX));
    sys.add_web(web("https://index.crates.io/3/b/bat", r#"{"name":"bat","vers":"0.26.0","yanked":false}"#));
    sys
}

#[test]
fn the_crates_io_index_path_follows_the_name_length() {
    assert_eq!(index_path("x"), "1/x");
    assert_eq!(index_path("fd"), "2/fd");
    assert_eq!(index_path("bat"), "3/b/bat");
    assert_eq!(index_path("ripgrep"), "ri/pg/ripgrep");
    assert_eq!(index_path("Inflector"), "in/fl/inflector");
}

#[test]
fn a_crate_from_cargo_install_is_read_from_cargo_s_record() {
    let (sys, report) = gather(with_crates());
    let owner = Owner::Manager { id: "cargo".into(), name: "cargo".into() };
    let cargo = format!("{CARGO_BIN}/cargo");

    let rg = row(&report, "rg");
    assert_eq!(
        (&rg.owner, rg.install.kind, rg.install.package.as_deref()),
        (&owner, InstallKind::Cargo, Some("ripgrep"))
    );
    // The newest release that is not yanked and not a pre-release.
    assert_eq!((installed(rg), rg.status.reason.as_str()), ("14.1.1", "14.1.1 to 14.2.0"));
    assert_eq!(rg.latest.source.as_deref(), Some("crates.io"));
    assert_eq!(
        rg.action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![cargo.clone(), "install".into(), "--root".into(), "/home/sam/.cargo".into(), "ripgrep".into()])
    );
    assert_eq!(
        rg.action(Verb::Remove).map(|action| action.command.clone()),
        Some(vec![cargo.clone(), "uninstall".into(), "--root".into(), "/home/sam/.cargo".into(), "ripgrep".into()])
    );
    assert_eq!(row(&report, "bat").status.word, StatusWord::Current);

    // A crate from git has no published latest version, and is only removed.
    let tool = row(&report, "my-tool");
    assert_eq!(tool.latest.state, LatestState::NoSource);
    assert_eq!(
        (tool.status.word, tool.status.reason.as_str()),
        (StatusWord::CannotTell, "no published latest version")
    );
    assert!(tool.action(Verb::Update).is_none());
    assert_eq!(
        tool.action(Verb::Remove).map(|action| action.command.clone()),
        Some(vec![cargo, "uninstall".into(), "--root".into(), "/home/sam/.cargo".into(), "my-tool".into()])
    );

    // rustup's commands are not in cargo's record and stay with rustup.
    for name in ["cargo", "rustc"] {
        let item = row_at(&report, &format!("{CARGO_BIN}/{name}"));
        assert_eq!((&item.owner, item.status.reason.as_str()), (&owner, "managed by cargo"), "{name}");
        assert!(item.actions.is_empty() && is_managed(item), "{name}");
    }
    assert!(!sys.ran().iter().any(|line| line.starts_with(CARGO_BIN)), "nothing of cargo's is run: {:?}", sys.ran());
    let fetched = sys.fetched();
    assert!(fetched.contains(&"https://index.crates.io/ri/pg/ripgrep".to_string()), "{fetched:?}");
}

#[test]
fn a_crate_is_built_again_to_update_it() {
    let mut sys = with_crates();
    sys.add_run(FakeRun {
        writes: vec![FakeWrite {
            path: "/home/sam/.cargo/.crates2.json".to_string(),
            text: CRATES2.replace("ripgrep 14.1.1", "ripgrep 14.2.0"),
        }],
        ..run(&format!("{CARGO_BIN}/cargo"), &["install", "--root", "/home/sam/.cargo", "ripgrep"])
    });
    let (sys, report) = gather(sys);
    let plan = plan_of(&sys, row(&report, "rg"), Verb::Update);
    assert!(plan.blocked.is_none() && plan.asks_nothing(), "{:?}", plan.blocked);
    assert_eq!(
        plan.changes,
        [
            format!("cargo builds ripgrep from crates.io again and replaces its commands in {CARGO_BIN}."),
            "Building a crate can take a few minutes.".to_string(),
        ]
    );
    let mut session = Session::new(sys.clone(), false, false);
    session.catalog = catalog();
    let mut screen = Screen::new(false, false);
    let done = session.start(&mut screen, &plan);
    let Overlay::Running { note, .. } = &screen.overlay else { panic!("the running panel") };
    assert_eq!(note, "A build can take a few minutes.");
    let outcome = done.recv_timeout(Duration::from_secs(60)).expect("a result").expect("it ran");
    assert_eq!(outcome.message, "rg: 14.1.1 to 14.2.0. Now current.");
    sys.assert_clean();
}

#[test]
fn a_crate_on_windows_is_named_without_exe() {
    let bin = r"C:\Users\sam\.cargo\bin";
    let mut sys = fixture("windows");
    let path = sys.env("Path").expect("a Path");
    sys.set_env("Path", &format!("{path};{bin}"));
    sys.add_file(r"C:\Users\sam\.cargo\.crates2.json", &CRATES2.replace(r#"["rg"]"#, r#"["rg.exe"]"#));
    sys.add_file(&format!(r"{bin}\rg.exe"), "MZ");
    sys.add_file(&format!(r"{bin}\cargo.exe"), "MZ");
    sys.add_web(web("https://index.crates.io/ri/pg/ripgrep", RIPGREP_INDEX));
    let (_, report) = gather(sys);
    let rg = row_at(&report, &format!(r"{bin}\rg.exe"));
    assert_eq!((rg.install.kind, installed(rg)), (InstallKind::Cargo, "14.1.1"));
    let update = rg.action(Verb::Update).expect("cargo updates it");
    assert_eq!(
        update.command,
        [
            format!(r"{bin}\cargo.exe"),
            "install".to_string(),
            "--root".to_string(),
            r"C:\Users\sam\.cargo".to_string(),
            "ripgrep".to_string()
        ]
    );
    assert!(row_at(&report, &format!(r"{bin}\cargo.exe")).actions.is_empty());
}

// The catalog and the JSON

#[test]
fn the_catalog_names_mise_tools_and_checks_them() {
    let catalog = catalog();
    for id in ["gh", "helm", "kubectl", "skaffold", "flyctl", "mongosh", "pandoc"] {
        assert_eq!(catalog.entry(id).and_then(|entry| entry.mise.as_deref()), Some(id), "{id}");
    }
    for id in ["concourse-fly", "uv", "yt-dlp", "postman", "muster", "mise"] {
        assert_eq!(catalog.entry(id).and_then(|entry| entry.mise.clone()), None, "{id}");
    }
    let entry = |mise: &str| {
        format!(
            "format = 1\n[[program]]\nid = \"tool\"\nname = \"Tool\"\ncommands = [\"tool\"]\nmise = {mise:?}\n\
             [[program.install]]\nkind = \"file\"\ncontains = \"example.org/tool\"\n[program.latest]\nsource = \"none\"\n"
        )
    };
    for good in ["jq", "aqua:cli/cli", "npm:@biomejs/biome", "ubi:owner/repo"] {
        let mut catalog = Catalog::default();
        catalog.add_file("own.toml", &entry(good), false);
        assert!(catalog.problems().is_empty(), "{good}: {:?}", catalog.problems());
    }
    for bad in ["", "-y", "jq tool", "jq;rm"] {
        let mut catalog = Catalog::default();
        catalog.add_file("own.toml", &entry(bad), false);
        let problems = catalog.problems();
        assert!(
            problems.iter().any(|(_, problem)| problem.contains("must be a plain tool name")),
            "{bad}: {problems:?}"
        );
    }
}

#[test]
fn the_json_names_the_new_install_kinds_and_keeps_its_old_shape() {
    let (_, report) = gather(with_mise(MISE_PATH));
    let jq = serde_json::to_value(&row(&report, "jq").install).expect("JSON");
    assert_eq!(jq, serde_json::json!({"kind": "mise", "package": "jq", "prefix": null, "requested": "1.7"}));
    let (_, report) = gather(with_uv_tools());
    let ruff = serde_json::to_value(&row(&report, "ruff").install).expect("JSON");
    assert_eq!(ruff, serde_json::json!({"kind": "uv_tool", "package": "ruff", "prefix": null}));
    let (_, report) = gather(with_crates());
    let rg = serde_json::to_value(&row(&report, "rg").install).expect("JSON");
    assert_eq!(rg["kind"], "cargo");
    let text = serde_json::to_string(&report).expect("JSON");
    let back: Report = serde_json::from_str(&text).expect("it reads back");
    assert_eq!(back, report);
}

// SDKMAN

fn sdkman_owner() -> Owner {
    Owner::Manager { id: "sdkman".into(), name: "SDKMAN".into() }
}

#[test]
fn sdkman_candidates_are_read_from_their_current_link() {
    let (sys, report) = gather(linux_with_sdkman());
    let java = row(&report, "Java");
    assert_eq!(java.paths.found, format!("{SDKMAN}/candidates/java/current/bin/java"));
    assert_eq!(
        java.id,
        format!("linux:program:java:{SDKMAN}/candidates/java/current/bin/java"),
        "the id keeps the command"
    );
    assert_eq!((java.kind, &java.owner, java.install.kind), (Kind::Program, &sdkman_owner(), InstallKind::Sdkman));
    assert_eq!((java.install.package.as_deref(), java.install.prefix.as_deref()), (Some("java"), Some(SDKMAN)));
    // The newest build of the same major version and vendor: not 25, not
    // zulu, not the fx build.
    assert_eq!(installed(java), "21.0.11-tem");
    assert_eq!(java.status.reason, "21.0.11-tem to 21.0.13.1+2-tem");
    assert_eq!(
        (java.latest.channel.as_deref(), java.latest.source.as_deref()),
        (Some("21-tem"), Some("api.sdkman.io"))
    );
    assert!(
        java.evidence.iter().any(|fact| fact.fact == "installed version"
            && fact.source == format!("read from {SDKMAN}/candidates/java/current"))
    );
    for name in ["javac", "javadoc", "jar"] {
        let item = row(&report, name);
        assert_eq!((item.status.reason.as_str(), &item.owner), ("comes with Java", &sdkman_owner()), "{name}");
        assert!(is_managed(item), "{name} is tucked away with the managed rows");
    }

    // Once the latest version is read, the update installs that exact build.
    let update = java.action(Verb::Update).expect("an update");
    assert_eq!(update.how, How::Run);
    assert_eq!(update.short_command().as_deref(), Some("sdk install java 21.0.13.1+2-tem"));
    assert_eq!(update.command[0], BASH);
    assert_eq!(&update.command[3..], ["--", SDKMAN, "java", "21.0.13.1+2-tem"]);
    assert!(!update.command[2].contains("java") && !update.command[2].contains(SDKMAN), "values are arguments");
    let remove = java.action(Verb::Remove).expect("a removal");
    assert_eq!(remove.short_command().as_deref(), Some("sdk uninstall java 21.0.11-tem"));
    assert_eq!(&remove.command[3..], ["--", SDKMAN, "java", "21.0.11-tem"]);

    // An absolute link works the same, and a candidate other than Java
    // takes SDKMAN's default version.
    let gradle = row(&report, "Gradle");
    assert_eq!((installed(gradle), gradle.status.reason.as_str()), ("9.5.1", "9.5.1 to 9.9.4"));
    assert_eq!(
        gradle.action(Verb::Update).and_then(|action| action.short_command()).as_deref(),
        Some("sdk install gradle 9.9.4")
    );

    // Nothing is run to read them.
    assert_eq!(sys.ran(), Vec::<String>::new());
    let fetched = sys.fetched();
    assert!(fetched.contains(&format!("https://api.sdkman.io/2/candidates/java/{}/versions/all", sdkman_platform())));
}

#[test]
fn a_java_update_runs_sdk_and_reads_the_new_current_link() {
    let (sys, report) = gather(linux_with_sdkman());
    let java = row(&report, "Java");
    let plan = plan_of(&sys, java, Verb::Update);
    assert!(plan.blocked.is_none() && plan.asks_nothing(), "{:?}", plan.blocked);
    assert_eq!(
        plan.changes,
        ["SDKMAN installs java 21.0.13.1+2-tem and makes it the version in use. 21.0.11-tem stays installed."]
    );
    let shown = actions::describe(&plan);
    assert!(shown.contains("Command:  sdk install java 21.0.13.1+2-tem"), "{shown}");
    assert!(!shown.contains("Program:") && !shown.contains("bash"), "the shell is not shown:\n{shown}");

    // The made-up sdk installs the build and moves the link.
    let new = format!("{SDKMAN}/candidates/java/21.0.13.1+2-tem");
    let mut sys = linux_with_sdkman();
    let args: Vec<&str> = plan.action.command[1..].iter().map(String::as_str).collect();
    sys.add_run(FakeRun {
        writes: ["java", "javac", "javadoc", "jar"]
            .iter()
            .map(|command| FakeWrite { path: format!("{new}/bin/{command}"), text: "\u{0}ELF".to_string() })
            .collect(),
        links: vec![FakeLink {
            path: format!("{SDKMAN}/candidates/java/current"),
            target: "21.0.13.1+2-tem".to_string(),
        }],
        ..run(BASH, &args)
    });
    let sys = std::sync::Arc::new(sys);
    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(outcome.message, "Java: 21.0.11-tem to 21.0.13.1+2-tem. Now current.");
    sys.assert_clean();
}

#[test]
fn offline_java_is_never_upgraded_blindly() {
    let (sys, report) = gather_with(linux_with_sdkman(), Options { offline: true });
    let java = row(&report, "Java");
    let update = java.action(Verb::Update).expect("an update");
    assert_eq!(update.how, How::Hint, "no sdk upgrade, which could move Java to 25");
    let blocked = plan_of(&sys, java, Verb::Update).blocked.expect("nothing runs");
    assert!(blocked.contains("newest 21 (tem) build"), "{blocked}");
    // Gradle has no major version to keep, so SDKMAN's own upgrade is offered.
    let gradle = row(&report, "Gradle");
    let update = gradle.action(Verb::Update).expect("an update");
    assert_eq!((update.how, update.short_command().as_deref()), (How::Run, Some("sdk upgrade gradle")));
    let plan = plan_of(&sys, gradle, Verb::Update);
    assert_eq!(plan.changes, ["SDKMAN upgrades gradle to its default version and makes it the version in use."]);
}

#[test]
fn sdkman_without_its_init_script_only_shows_the_commands() {
    let mut sys = linux_with_sdkman();
    sys.delete(&format!("{SDKMAN}/bin"));
    let (_, report) = gather(sys);
    let java = row(&report, "Java");
    assert!(java.actions.iter().all(|action| action.how == How::Hint), "{:?}", java.actions);
    let update = java.action(Verb::Update).and_then(|action| action.text.clone()).unwrap_or_default();
    assert!(update.ends_with("the command is: sdk install java 21.0.13.1+2-tem"), "{update}");
    // A candidate whose current link is broken stays passive.
    let mut sys = linux_with_sdkman();
    sys.delete(&format!("{SDKMAN}/candidates/gradle/9.5.1"));
    sys.add_file(&format!("{SDKMAN}/candidates/gradle/9.4.0/bin/gradle"), "#!/bin/sh\n");
    let (_, report) = gather(sys);
    assert!(report.items.iter().all(|item| item.name != "Gradle"), "no Gradle row without its version");
}

// nvm

const NVM: &str = "/home/sam/.nvm";

/// Node.js's release list: 26.15.0 is the newest release and the newest LTS.
const INDEX_TAB: &str = "version\tdate\tfiles\tnpm\tv8\tuv\tzlib\topenssl\tmodules\tlts\tsecurity\n\
    v27.0.0-rc.1\t2026-12-09\tlinux-x64\t12.2.3\t15.6\t1.52.1\t1.4\t4.1.1\t153\t-\t-\n\
    v26.15.0\t2026-12-07\tlinux-x64\t11.21.3\t14.6\t1.52.1\t1.4\t3.5.10\t147\tLithium\ttrue\n\
    v26.1.0\t2026-05-06\tlinux-x64\t11.13.0\t14.6\t1.52.1\t1.3.1\t3.5.6\t147\t-\t-\n\
    v24.12.0\t2026-11-11\tlinux-x64\t11.6.2\t13.6\t1.51.0\t1.3.1\t3.5.4\t137\tKrypton\t-\n";

/// The Linux fixture with nvm's script, a default alias, npx and corepack
/// beside node, and Node.js 24 kept as well.
fn with_nvm(alias: Option<&str>) -> FakeSystem {
    let mut sys = fixture("linux-wsl");
    sys.add_file(BASH, "\u{0}ELF");
    sys.add_file(&format!("{NVM}/nvm.sh"), "# nvm\n");
    if let Some(alias) = alias {
        sys.add_file(&format!("{NVM}/alias/default"), &format!("{alias}\n"));
    }
    sys.add_file(&format!("{NODE}/lib/node_modules/npm/bin/npx-cli.js"), "#!/usr/bin/env node\n");
    sys.add_link(&format!("{NODE}/bin/npx"), "../lib/node_modules/npm/bin/npx-cli.js");
    sys.add_file(&format!("{NODE}/lib/node_modules/corepack/dist/corepack.js"), "#!/usr/bin/env node\n");
    sys.add_link(&format!("{NODE}/bin/corepack"), "../lib/node_modules/corepack/dist/corepack.js");
    sys.add_file(&format!("{NVM}/versions/node/v24.12.0/bin/node"), "\u{0}ELF");
    sys.add_web(web(nvm::INDEX, INDEX_TAB));
    sys
}

const ACTIVE_NODE: &str = "/home/sam/.nvm/versions/node/v26.15.0";

fn two_nodes() -> FakeSystem {
    let mut sys = with_nvm(Some("lts/*"));
    let path = sys.env("PATH").unwrap();
    sys.set_env("PATH", &format!("{ACTIVE_NODE}/bin:{path}"));
    sys.add_file(&format!("{ACTIVE_NODE}/bin/node"), "\u{0}ELF");
    sys.add_file(&format!("{ACTIVE_NODE}/lib/node_modules/npm/bin/npm-cli.js"), "#!/usr/bin/env node\n");
    sys.add_file(
        &format!("{NODE}/lib/node_modules/my-private/package.json"),
        r#"{"name":"my-private","version":"1.2.3","private":true}"#,
    );
    sys.add_file(
        &format!("{NODE}/lib/node_modules/@example/copy/package.json"),
        r#"{"name":"@example/copy","version":"1.2.3"}"#,
    );
    sys
}

#[test]
fn inactive_node_versions_expand_under_the_active_one_and_offer_a_package_review() {
    use muster::ui::Request;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let (sys, report) = gather(two_nodes());
    let active = row_at(&report, &format!("{ACTIVE_NODE}/bin/node"));
    let old = row_at(&report, &format!("{NODE}/bin/node"));
    assert_eq!(old.paths.shadowed_by.as_deref(), Some(active.paths.found.as_str()));
    let mut screen = Screen::new(false, false);
    screen.items = report.items.clone();
    screen.system = Some(report.system.clone());
    let press = |screen: &mut Screen, c: char| screen.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    assert!(screen.select_id(&active.id));
    assert!(!screen.visible().iter().any(|&i| screen.items[i].id == old.id));
    assert_eq!(old.status.word, StatusWord::UpdateAvailable);
    screen.attention_only = true;
    assert!(!screen.visible().iter().any(|&i| screen.items[i].id == old.id));
    screen.attention_only = false;
    screen.filter = "node inactive".into();
    assert_eq!(screen.visible().iter().map(|&i| &screen.items[i].id).collect::<Vec<_>>(), [&old.id]);
    screen.filter.clear();
    press(&mut screen, 'v');
    press(&mut screen, 'j');
    assert_eq!(screen.selected().unwrap().id, old.id);
    assert!(matches!(press(&mut screen, 'p'), Some(Request::Plan(Verb::Migrate))));
    let session = Session::new(sys.clone(), false, false);
    session.open_plan(&mut screen, Verb::Remove);
    let Overlay::Confirm(removal) = &screen.overlay else { panic!("{:?}", screen.overlay) };
    assert!(removal.warnings.iter().any(|w| w.contains("my-private")));
    assert!(matches!(press(&mut screen, 'p'), Some(Request::Plan(Verb::Migrate))));
    session.open_plan(&mut screen, Verb::Migrate);
    let Overlay::Confirm(migration) = &screen.overlay else { panic!("{:?}", screen.overlay) };
    assert_eq!(migration.verb, Verb::Migrate);
    press(&mut screen, 'n');
    press(&mut screen, 'v');
    assert_eq!(screen.selected().unwrap().id, active.id);
    sys.assert_clean();
}

#[test]
fn migration_rechecks_the_destination_and_never_removes_the_source() {
    let (sys, report) = gather(two_nodes());
    let source = row_at(&report, &format!("{NODE}/bin/node"));
    let plan = plan_of(&sys, source, Verb::Migrate);
    let args = &plan.action.command;
    assert_eq!(args[0], format!("{ACTIVE_NODE}/bin/node"));
    assert!(args.contains(&"@example/copy@1.2.3".into()));
    assert!(!args.iter().any(|arg| arg.contains("my-private")));
    assert!(plan.warnings.iter().any(|w| w.contains("my-private")));
    let target = format!("{ACTIVE_NODE}/lib/node_modules/@example/copy/package.json");
    let mut fake = two_nodes();
    let writes: Vec<_> = args
        .iter()
        .skip_while(|a| a.as_str() != "--")
        .skip(1)
        .map(|spec| {
            let (name, version) = spec.rsplit_once('@').unwrap();
            FakeWrite {
                path: format!("{ACTIVE_NODE}/lib/node_modules/{name}/package.json"),
                text: serde_json::json!({"name":name,"version":version}).to_string(),
            }
        })
        .collect();
    let count = writes.len();
    fake.add_run(FakeRun { program: args[0].clone(), args: args[1..].to_vec(), writes, ..Default::default() });
    let sys = std::sync::Arc::new(fake);
    let offline =
        actions::carry_out(sys.clone(), catalog(), &plan, Options { offline: true }, Output::Kept).unwrap_err();
    assert!(offline.contains("offline") && sys.ran().is_empty());
    let result = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).unwrap();
    assert!(result.message.contains(&format!("Verified {count} global")), "{}", result.message);
    assert!(sys.text_of(&target).is_some());
    assert!(sys.text_of(&source.paths.found).is_some());
    let attempts = sys.ran().len();
    assert!(actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).is_err());
    assert_eq!(sys.ran().len(), attempts);
    sys.assert_clean();
}

#[test]
fn successful_exit_still_requires_verifying_each_global_package() {
    let (sys, report) = gather(two_nodes());
    let plan = plan_of(&sys, row_at(&report, &format!("{NODE}/bin/node")), Verb::Migrate);
    let mut fake = two_nodes();
    let args = &plan.action.command;
    fake.add_run(FakeRun { program: args[0].clone(), args: args[1..].to_vec(), ..Default::default() });
    let sys = std::sync::Arc::new(fake);
    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).unwrap();
    assert_eq!(outcome.exit, Some(0));
    assert!(outcome.verification_error.as_deref().unwrap().contains("could not be verified"));
    assert_eq!(
        muster::ui::result::ActionResult::completed(&plan, &outcome, Duration::ZERO).tone,
        muster::ui::result::Tone::Attention
    );
    assert!(sys.text_of(&plan.item.paths.found).is_some());
    sys.assert_clean();
}

#[test]
fn a_migration_skips_custom_registries_links_local_sources_and_existing_packages() {
    let mut fake = two_nodes();
    fake.add_file("/home/sam/.npmrc", "@example:registry=https://internal.example/\n");
    fake.add_link(&format!("{NODE}/lib/node_modules/my-link"), "/home/sam/repo");
    fake.add_file(
        &format!("{NODE}/lib/node_modules/my-local/package.json"),
        r#"{"name":"my-local","version":"1.0.0","_resolved":"file:/home/sam/repo"}"#,
    );
    fake.add_file(
        &format!("{ACTIVE_NODE}/lib/node_modules/prettier/package.json"),
        r#"{"name":"prettier","version":"99.0.0"}"#,
    );
    let (sys, report) = gather(fake);
    let source = row_at(&report, &format!("{NODE}/bin/node"));
    let migration = plan_of(&sys, source, Verb::Migrate);
    let command = migration.action.command.join(" ");
    for key in ["@example/copy", "my-private", "my-local", "my-link", "prettier"] {
        assert!(!command.contains(key), "{command}");
    }
    assert!(migration.warnings.join(" ").contains("my-link"));
    let mut held = source.clone();
    held.held = Some(muster::model::Hold { reason: None, version: None, since: None });
    assert!(plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), &held, Verb::Migrate).is_err());
}

fn nvm_owner() -> Owner {
    Owner::Manager { id: "nvm".into(), name: "nvm".into() }
}

#[test]
fn nvm_claims_node_and_its_own_commands_only() {
    let (sys, report) = gather(with_nvm(Some("lts/*")));
    let node = row_at(&report, &format!("{NODE}/bin/node"));
    assert_eq!((node.name.as_str(), &node.owner, node.install.kind), ("Node.js", &nvm_owner(), InstallKind::Nvm));
    assert_eq!((node.install.prefix.as_deref(), node.install.requested.as_deref()), (Some(NVM), Some("lts/*")));
    assert_eq!((installed(node), node.status.reason.as_str()), ("26.1.0", "26.1.0 to 26.15.0"));
    assert_eq!((node.latest.channel.as_deref(), node.latest.source.as_deref()), (Some("lts/*"), Some("nodejs.org")));
    assert!(
        node.evidence
            .iter()
            .any(|fact| fact.fact == "channel"
                && fact.source == format!("default alias \"lts/*\" in {NVM}/alias/default"))
    );
    for name in ["npm", "npx", "corepack"] {
        let item = row_at(&report, &format!("{NODE}/bin/{name}"));
        assert_eq!((item.status.reason.as_str(), &item.owner), ("comes with Node.js", &nvm_owner()), "{name}");
        assert!(is_managed(item), "{name}");
    }
    // Global npm packages in the same folder stay npm's.
    for path in ["prettier", "dsh", "pi"].map(|name| format!("{NODE}/bin/{name}")) {
        let item = row_at(&report, &path);
        assert_eq!((&item.owner, item.install.kind), (&Owner::Npm, InstallKind::Npm), "{path}");
    }
    let update = node.action(Verb::Update).expect("an update");
    assert_eq!(update.short_command().as_deref(), Some("nvm install --lts --reinstall-packages-from=v26.1.0"));
    assert_eq!(&update.command[..2], [BASH, "-c"]);
    assert_eq!(&update.command[3..], ["--", NVM, "v26.1.0"]);
    // Node.js 24 is kept too, so this version can go.
    let remove = node.action(Verb::Remove).expect("a removal");
    assert_eq!((remove.how, remove.short_command().as_deref()), (How::Run, Some("nvm uninstall v26.1.0")));
    assert!(!sys.ran().iter().any(|line| line.starts_with(BASH)), "nothing of nvm's is run: {:?}", sys.ran());
}

#[test]
fn an_nvm_update_installs_the_new_version_and_reads_it_from_its_folder() {
    let (sys, report) = gather(with_nvm(Some("lts/*")));
    let node = row_at(&report, &format!("{NODE}/bin/node"));
    let plan = plan_of(&sys, node, Verb::Update);
    assert!(plan.blocked.is_none() && plan.asks_nothing(), "{:?}", plan.blocked);
    assert_eq!(
        plan.changes,
        [
            "nvm installs Node.js 26.15.0 and installs the global npm packages of 26.1.0 into it again. 26.1.0 stays installed.",
            "Shells that are open keep 26.1.0: open a new terminal, or run `nvm use` in them.",
        ]
    );

    let mut sys = with_nvm(Some("lts/*"));
    let args: Vec<&str> = plan.action.command[1..].iter().map(String::as_str).collect();
    let new = format!("{NVM}/versions/node/v26.15.0/bin");
    sys.add_run(FakeRun {
        writes: vec![FakeWrite { path: format!("{new}/node"), text: "\u{0}ELF".to_string() }],
        ..run(BASH, &args)
    });
    let sys = std::sync::Arc::new(sys);
    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(
        outcome.message,
        "Node.js: 26.1.0 to 26.15.0. Now current.\nShells that are open still use 26.1.0: open a new terminal, or run \
         `nvm use` in them."
    );
    let after = outcome.after.expect("the new row");
    assert_eq!(after.paths.found, format!("{new}/node"));
    assert!(sys.env("PATH").is_some_and(|path| path.starts_with(&new)), "the new folder leads PATH");
    sys.assert_clean();
}

#[test]
fn a_pinned_node_keeps_its_major_version_and_waits_for_the_check() {
    let (sys, report) = gather(with_nvm(Some("v26.1.0")));
    let node = row_at(&report, &format!("{NODE}/bin/node"));
    assert_eq!((node.latest.channel.as_deref(), node.status.reason.as_str()), (Some("v26"), "26.1.0 to 26.15.0"));
    let update = node.action(Verb::Update).expect("an update");
    assert_eq!(
        update.short_command().as_deref(),
        Some("nvm install v26.15.0 --reinstall-packages-from=v26.1.0 && nvm alias default v26.15.0")
    );
    assert_eq!(&update.command[3..], ["--", NVM, "v26.15.0", "v26.1.0"]);
    // It is nvm's default, so it is not removed from here.
    let remove = node.action(Verb::Remove).expect("a hint");
    assert_eq!(remove.how, How::Hint);
    assert!(remove.text.as_deref().is_some_and(|text| text.contains("nvm alias default v24.12.0")), "{remove:?}");
    let blocked = plan_of(&sys, node, Verb::Remove).blocked.expect("blocked");
    assert!(blocked.contains("is nvm's default version"), "{blocked}");

    // Offline, the exact version is not known: nothing runs.
    let (sys, report) = gather_with(with_nvm(Some("v26.1.0")), Options { offline: true });
    let node = row_at(&report, &format!("{NODE}/bin/node"));
    let blocked = plan_of(&sys, node, Verb::Update).blocked.expect("blocked");
    assert!(blocked.contains("names it once the latest version is checked"), "{blocked}");
}

#[test]
fn nvm_windows_installs_then_switches_with_nvm_use() {
    let roaming = r"C:\Users\sam\AppData\Roaming";
    let home = format!(r"{roaming}\nvm");
    let link = r"C:\nvm4w\nodejs";
    let program = format!(r"{home}\nvm.exe");
    let mut sys = FakeSystem::new(SystemKind::Windows);
    sys.set_env("USERPROFILE", r"C:\Users\sam")
        .set_env("APPDATA", roaming)
        .set_env("LOCALAPPDATA", r"C:\Users\sam\AppData\Local")
        .set_env("Path", &format!("{home};{link}"));
    sys.add_file(&program, "MZ");
    for name in ["node.exe", "npm.cmd", "npx.cmd"] {
        sys.add_file(&format!(r"{home}\v26.1.0\{name}"), "MZ");
    }
    sys.add_file(&format!(r"{home}\v24.12.0\node.exe"), "MZ");
    sys.add_link(link, &format!(r"{home}\v26.1.0"));
    sys.add_web(web(nvm::INDEX, INDEX_TAB));
    sys.add_run(FakeRun {
        writes: vec![FakeWrite { path: format!(r"{home}\v26.15.0\node.exe"), text: "MZ".to_string() }],
        ..run(&program, &["install", "26.15.0"])
    });
    sys.add_run(FakeRun {
        links: vec![FakeLink { path: link.to_string(), target: format!(r"{home}\v26.15.0") }],
        ..run(&program, &["use", "26.15.0"])
    });
    let (sys, report) = gather(sys);
    let node = row_at(&report, &format!(r"{link}\node.exe"));
    assert_eq!((node.name.as_str(), &node.owner, installed(node)), ("Node.js", &nvm_owner(), "26.1.0"));
    assert_eq!(node.status.reason, "26.1.0 to 26.15.0");
    assert_eq!(row_at(&report, &format!(r"{link}\npm.cmd")).status.reason, "comes with Node.js");
    let update = node.action(Verb::Update).expect("an update");
    assert_eq!(update.command, [program.as_str(), "install", "26.15.0"]);

    let plan = plan_of(&sys, node, Verb::Update);
    assert!(plan.blocked.is_none(), "{:?}", plan.blocked);
    assert!(!plan.asks_nothing(), "nvm use may bring up the administrator prompt");
    assert_eq!(plan.follow_up(), Some(vec![program.clone(), "use".to_string(), "26.15.0".to_string()]));
    assert_eq!(plan.changes[0], "nvm installs Node.js 26.15.0, then `nvm use 26.15.0` switches to it.");
    let outcome = actions::carry_out(sys.clone(), catalog(), &plan, Options::default(), Output::Kept).expect("it runs");
    assert_eq!(outcome.message, "Ran `nvm use 26.15.0` after it.\nNode.js: 26.1.0 to 26.15.0. Now current.");
    sys.assert_clean();
}

// rustup

const RUSTUP_HOME: &str = "/home/sam/.rustup";

fn manifest(version: &str) -> String {
    format!(
        "manifest-version = \"2\"\ndate = \"2026-11-27\"\n\n[pkg.cargo]\nversion = \"0.101.0 (3acc79c0c 2026-11-05)\"\n\n\
         [pkg.rust]\nversion = \"{version} (20ddd0171 2026-11-25)\"\ngit_commit_hash = \"20ddd01\"\n\n\
         [pkg.rust.target.x86_64-unknown-linux-gnu]\navailable = true\n"
    )
}

/// The Linux fixture with rustup: cargo, rustc and rustdoc are links to
/// rustup, the stable toolchain has Rust 1.100.0, and 1.100.1 is out.
/// ripgrep and rust-analyzer were installed with `cargo install`.
fn with_rustup(toolchain: &str) -> FakeSystem {
    let mut sys = with_crates();
    sys.add_file(
        "/home/sam/.cargo/.crates2.json",
        &CRATES2.replace(
            r#""bat 0.26.0"#,
            r#""rust-analyzer 2026.12.1 (registry+https://github.com/rust-lang/crates.io-index)": {"bins": ["rust-analyzer"]}, "bat 0.26.0"#,
        ),
    );
    sys.add_file(&format!("{CARGO_BIN}/rust-analyzer"), "\u{0}ELF");
    sys.add_web(web("https://index.crates.io/ru/st/rust-analyzer", r#"{"name":"rust-analyzer","vers":"2026.12.1"}"#));
    sys.add_file(&format!("{CARGO_BIN}/rustup"), "\u{0}ELF rustup");
    for proxy in ["cargo", "rustc", "rustdoc"] {
        sys.add_link(&format!("{CARGO_BIN}/{proxy}"), "rustup");
    }
    sys.add_file(
        &format!("{RUSTUP_HOME}/settings.toml"),
        &format!("version = \"12\"\ndefault_toolchain = \"{toolchain}\"\nprofile = \"default\"\n"),
    );
    sys.add_file(
        &format!(
            "{RUSTUP_HOME}/toolchains/stable-x86_64-unknown-linux-gnu/lib/rustlib/multirust-channel-manifest.toml"
        ),
        &manifest("1.100.0"),
    );
    sys.add_web(web("https://static.rust-lang.org/dist/channel-rust-stable.toml", &manifest("1.100.1")));
    sys
}

fn rustup_owner() -> Owner {
    Owner::Manager { id: "rustup".into(), name: "rustup".into() }
}

#[test]
fn rustup_s_commands_are_one_rust_row_and_cargo_keeps_its_crates() {
    let (sys, report) = gather(with_rustup("stable-x86_64-unknown-linux-gnu"));
    let rust = row(&report, "Rust");
    assert_eq!(rust.paths.found, format!("{CARGO_BIN}/rustup"));
    let mut also = rust.paths.also.clone();
    also.sort();
    assert_eq!(also, ["cargo", "rustc", "rustdoc"].map(|name| format!("{CARGO_BIN}/{name}")), "links merge into it");
    assert_eq!((&rust.owner, rust.install.kind), (&rustup_owner(), InstallKind::Rustup));
    assert_eq!((rust.install.package.as_deref(), rust.install.prefix.as_deref()), (Some("stable"), Some(RUSTUP_HOME)));
    assert_eq!((installed(rust), rust.status.reason.as_str()), ("1.100.0", "1.100.0 to 1.100.1"));
    assert_eq!(
        (rust.latest.channel.as_deref(), rust.latest.source.as_deref()),
        (Some("stable"), Some("static.rust-lang.org"))
    );
    assert!(rust.evidence.iter().any(|fact| fact.fact == "installed version"
        && fact.source.ends_with("stable-x86_64-unknown-linux-gnu/lib/rustlib/multirust-channel-manifest.toml")));
    let update = rust.action(Verb::Update).expect("an update");
    assert_eq!(update.command, [format!("{CARGO_BIN}/rustup").as_str(), "update", "stable"]);
    // Removing Rust is never one key away.
    let remove = rust.action(Verb::Remove).expect("a hint");
    assert_eq!(remove.how, How::Hint);
    assert!(remove.text.as_deref().is_some_and(|text| text.ends_with("rustup self uninstall")), "{remove:?}");

    // Crates of cargo install stay cargo's, rust-analyzer among them.
    let cargo = Owner::Manager { id: "cargo".into(), name: "cargo".into() };
    for name in ["rg", "rust-analyzer"] {
        assert_eq!(row(&report, name).owner, cargo, "{name}");
    }
    assert!(!sys.ran().iter().any(|line| line.starts_with(CARGO_BIN)), "{:?}", sys.ran());

    let plan = plan_of(&sys, rust, Verb::Update);
    assert!(plan.blocked.is_none() && plan.asks_nothing(), "{:?}", plan.blocked);
    assert_eq!(
        plan.changes,
        [
            format!("rustup downloads the newest stable toolchain into {RUSTUP_HOME}."),
            "A toolchain download can take a few minutes.".to_string(),
        ]
    );
    let blocked = plan_of(&sys, rust, Verb::Remove).blocked.expect("only shown");
    assert!(blocked.contains("rustup self uninstall"), "{blocked}");
}

#[test]
fn a_pinned_rust_toolchain_has_no_latest_version() {
    let (sys, report) = gather(with_rustup("1.99.0-x86_64-unknown-linux-gnu"));
    let rust = row(&report, "Rust");
    assert_eq!((installed(rust), rust.latest.state), ("1.99.0", LatestState::NoSource));
    assert_eq!(rust.action(Verb::Update).map(|action| action.how), Some(How::Hint));
    assert!(!sys.fetched().iter().any(|url| url.contains("static.rust-lang.org")), "{:?}", sys.fetched());
}

#[test]
fn rustup_on_windows_collapses_its_exe_copies() {
    let cargo_bin = r"C:\Users\sam\.cargo\bin";
    let rustup_home = r"C:\Users\sam\.rustup";
    let mut sys = FakeSystem::new(SystemKind::Windows);
    sys.set_env("USERPROFILE", r"C:\Users\sam")
        .set_env("APPDATA", r"C:\Users\sam\AppData\Roaming")
        .set_env("LOCALAPPDATA", r"C:\Users\sam\AppData\Local")
        .set_env("Path", cargo_bin);
    for name in ["rustup", "cargo", "rustc", "rustfmt", "cargo-clippy"] {
        sys.add_file(&format!(r"{cargo_bin}\{name}.exe"), "MZ rustup");
    }
    sys.add_file(&format!(r"{rustup_home}\settings.toml"), "default_toolchain = \"stable-x86_64-pc-windows-gnu\"\n");
    sys.add_file(
        &format!(r"{rustup_home}\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\multirust-channel-manifest.toml"),
        &manifest("1.100.1"),
    );
    sys.add_web(web("https://static.rust-lang.org/dist/channel-rust-stable.toml", &manifest("1.100.1")));
    let (sys, report) = gather(sys);
    let rust = row(&report, "Rust");
    assert_eq!(rust.paths.found, format!(r"{cargo_bin}\rustup.exe"));
    assert_eq!(
        (installed(rust), rust.status.word, rust.status.reason.as_str()),
        ("1.100.1", StatusWord::Current, "channel: stable")
    );
    for name in ["cargo", "rustc", "rustfmt", "cargo-clippy"] {
        let item = row(&report, name);
        assert_eq!((item.status.reason.as_str(), &item.owner), ("comes with Rust", &rustup_owner()), "{name}");
        assert!(is_managed(item), "{name}");
    }
    let blocked = plan_of(&sys, rust, Verb::Update).blocked.expect("current");
    assert!(blocked.contains("is current (1.100.1)"), "{blocked}");
}

// Review fixes: winget verification and copying

#[test]
fn a_shadowed_winget_is_not_used() {
    let mut sys = fixture("windows");
    let fake = r"C:\Users\sam\first\winget.exe";
    sys.add_file(fake, "MZ this is not winget");
    let path = sys.env("PATH").unwrap_or_default();
    sys.set_env("Path", &format!(r"C:\Users\sam\first;{path}"));
    let (sys, report) = gather(sys);
    let gh = row(&report, "GitHub CLI");
    let update = gh.action(Verb::Update).expect("a hint");
    assert_eq!(update.how, How::Hint, "{:?}", update);
    assert!(
        update.text.as_deref().is_some_and(|text| text.contains("winget was not found on PATH")),
        "{:?}",
        update.text
    );
    let helm = row(&report, "Helm");
    assert!(helm.action(Verb::Adopt).is_some_and(|action| action.how == How::Hint), "{:?}", helm.actions);
    assert!(!sys.ran().iter().any(|line| line.contains("winget")), "{:?}", sys.ran());
    assert!(!sys.fetched().iter().any(|url| url.contains("winget")), "{:?}", sys.fetched());
}

#[test]
fn find_new_copy_refuses_a_link_back_to_the_hand_copy() {
    let hand = r"C:\Users\sam\tools\helm.exe";
    let link = r"C:\Users\sam\AppData\Local\Microsoft\WinGet\Links\helm.exe";
    let package = r"C:\Users\sam\AppData\Local\Microsoft\WinGet\Packages\Helm.Helm_x\helm.exe";
    let mut sys = fixture("windows");
    sys.add_link(link, hand);
    let catalog = catalog();
    let entry = catalog.entry("helm").expect("helm");
    let dirs = Dirs::read(&sys);
    assert_eq!(winget::find_new_copy(&sys, &dirs, entry, "Helm.Helm", "helm", hand), None);

    sys.add_file(package, "\u{0}helm.sh/helm/v4\u{0}");
    sys.add_link(link, package);
    assert_eq!(winget::find_new_copy(&sys, &dirs, entry, "Helm.Helm", "helm", hand), Some(link.to_string()));
}

// Review fixes: mise

#[test]
fn mise_does_not_overwrite_a_startup_file_it_cannot_read() {
    let mut sys = linux("/home/sam/.local/bin");
    sys.set_env("SHELL", "/bin/bash");
    sys.add_folder("/home/sam/.bashrc");
    let dirs = Dirs::read(&sys);
    let error = mise::ensure_shims_on_path(&sys, &dirs, SHIMS).expect_err("it cannot read the file");
    assert!(error.contains("could not be read"), "{error}");
    assert_eq!(sys.info("/home/sam/.bashrc").unwrap().kind, muster::system::FileKind::Folder);
}

#[test]
fn a_listed_mise_tool_without_a_latest_version_is_not_current() {
    let mut sys = with_mise(MISE_PATH);
    let outdated = r#"{"gh": {"latest": "2.106.0"}, "jq": {"latest": null}, "helm": {"name": "helm"}}"#;
    sys.add_run(answer(MISE, &["outdated", "--global", "--json"], outdated));
    let (_, report) = gather(sys);
    assert_eq!(row(&report, "GitHub CLI").status.word, StatusWord::UpdateAvailable);
    for name in ["jq", "Helm"] {
        let item = row(&report, name);
        assert_eq!(item.status.word, StatusWord::NotChecked, "{name}: {:?}", item.status);
        assert!(item.status.reason.contains("without a latest version"), "{name}: {}", item.status.reason);
    }
    assert_eq!(row(&report, "uv").status.word, StatusWord::Current, "absent from outdated is current");
}

#[test]
fn an_npm_global_inside_mise_node_is_not_a_node_companion() {
    let node_install = format!("{INSTALLS}/node/22.0.0");
    let mut sys = linux(&format!("{node_install}/bin:/home/sam/.local/bin"));
    sys.add_file(MISE, "\u{0}ELF see https://mise.jdx.dev for help\u{0}");
    sys.add_simple_run(MISE, &["--version"], "2026.12.6 linux-x64 (2026-12-01)\n");
    sys.add_web(FakeWeb {
        url: "https://github.com/jdx/mise/releases/latest".to_string(),
        location: Some("https://github.com/jdx/mise/releases/tag/v2026.12.6".to_string()),
        ..FakeWeb::default()
    });
    sys.add_file(&format!("{node_install}/bin/node"), "\u{0}ELF");
    sys.add_file(&format!("{node_install}/bin/npm"), "#!/bin/sh\n");
    sys.add_file(
        &format!("{node_install}/lib/node_modules/prettier/package.json"),
        r#"{"name": "prettier", "version": "3.6.2"}"#,
    );
    sys.add_file(&format!("{node_install}/lib/node_modules/prettier/bin/prettier.cjs"), "#!/usr/bin/env node\n");
    sys.add_link(&format!("{node_install}/bin/prettier"), "../lib/node_modules/prettier/bin/prettier.cjs");
    sys.add_simple_run(MISE, &["ls", "--global", "--json"], &listed(&[("node", "22.0.0", "latest")]));
    sys.add_simple_run(MISE, &["outdated", "--global", "--json"], "{}");
    sys.add_web(web("https://registry.npmjs.org/-/package/prettier/dist-tags", r#"{"latest": "3.6.2"}"#));
    let (_, report) = gather(sys);
    let prettier = row(&report, "prettier");
    assert_eq!(
        (&prettier.owner, prettier.install.kind, prettier.install.package.as_deref()),
        (&Owner::Npm, InstallKind::Npm, Some("prettier"))
    );
    assert_eq!(prettier.status.word, StatusWord::Current);
    assert_eq!(row(&report, "node").install.kind, InstallKind::Mise);
}

// Review fixes: cargo roots and uv/cargo ownership

#[test]
fn cargo_actions_bind_the_selected_install_root() {
    let root = "/opt/cargo-root";
    let mut sys = fixture("linux-wsl");
    sys.set_env("CARGO_INSTALL_ROOT", root);
    let path = sys.env("PATH").unwrap_or_default();
    sys.set_env("PATH", &format!("{root}/bin:{path}"));
    sys.add_file(&format!("{root}/.crates2.json"), CRATES2);
    for name in ["rg", "bat", "my-tool"] {
        sys.add_file(&format!("{root}/bin/{name}"), "\u{0}ELF");
    }
    sys.add_web(web("https://index.crates.io/ri/pg/ripgrep", RIPGREP_INDEX));
    sys.add_web(web("https://index.crates.io/3/b/bat", r#"{"name":"bat","vers":"0.26.0","yanked":false}"#));
    let (_, report) = gather(sys);
    let cargo = format!("{CARGO_BIN}/cargo");
    let rg = row(&report, "rg");
    assert_eq!(rg.install.prefix.as_deref(), Some(root));
    assert_eq!(
        rg.action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![cargo.clone(), "install".into(), "--root".into(), root.into(), "ripgrep".into()])
    );
    assert_eq!(
        row(&report, "my-tool").action(Verb::Remove).map(|action| action.command.clone()),
        Some(vec![cargo, "uninstall".into(), "--root".into(), root.into(), "my-tool".into()])
    );

    let config_root = "/home/sam/custom-cargo";
    let mut sys = fixture("linux-wsl");
    sys.add_file("/home/sam/.cargo/config.toml", &format!("[install]\nroot = \"{config_root}\"\n"));
    let path = sys.env("PATH").unwrap_or_default();
    sys.set_env("PATH", &format!("{config_root}/bin:{path}"));
    sys.add_file(&format!("{config_root}/.crates2.json"), CRATES2);
    for name in ["rg", "bat", "my-tool"] {
        sys.add_file(&format!("{config_root}/bin/{name}"), "\u{0}ELF");
    }
    sys.add_web(web("https://index.crates.io/ri/pg/ripgrep", RIPGREP_INDEX));
    sys.add_web(web("https://index.crates.io/3/b/bat", r#"{"name":"bat","vers":"0.26.0","yanked":false}"#));
    let (_, report) = gather(sys);
    assert_eq!(
        row(&report, "rg").action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![
            format!("{CARGO_BIN}/cargo"),
            "install".into(),
            "--root".into(),
            config_root.into(),
            "ripgrep".into()
        ])
    );
}

#[test]
fn cargo_installed_uv_keeps_cargo_actions_and_catalog_identity() {
    let mut sys = fixture("linux-wsl");
    sys.delete("/home/sam/.local/bin/uv");
    let cargo_bin = "/home/sam/.cargo/bin";
    let path = sys.env("PATH").unwrap_or_default();
    sys.set_env("PATH", &format!("{cargo_bin}:{path}"));
    sys.add_file(
        "/home/sam/.cargo/.crates2.json",
        r#"{"installs": {"uv 0.13.5 (registry+https://github.com/rust-lang/crates.io-index)": {"bins": ["uv"]}}}"#,
    );
    sys.add_file(&format!("{cargo_bin}/uv"), "\u{0}ELF astral-sh/uv\u{0}");
    sys.add_web(web("https://index.crates.io/2/uv", r#"{"name":"uv","vers":"0.14.0","yanked":false}"#));
    let (sys, report) = gather(sys);
    let uv = row_at(&report, &format!("{cargo_bin}/uv"));
    assert_eq!(uv.name, "uv");
    assert_eq!(uv.catalog.as_deref(), Some("uv"));
    assert_eq!(uv.owner, Owner::Manager { id: "cargo".into(), name: "cargo".into() });
    assert_eq!((uv.install.kind, uv.install.package.as_deref()), (InstallKind::Cargo, Some("uv")));
    assert_eq!(installed(uv), "0.13.5");
    assert_eq!(
        uv.action(Verb::Update).map(|action| action.command.clone()),
        Some(vec![
            format!("{CARGO_BIN}/cargo"),
            "install".into(),
            "--root".into(),
            "/home/sam/.cargo".into(),
            "uv".into()
        ])
    );
    assert!(sys.fetched().iter().any(|url| url.contains("index.crates.io/2/uv")), "{:?}", sys.fetched());
    assert!(!sys.fetched().iter().any(|url| url.contains("astral-sh/uv")), "{:?}", sys.fetched());
}

#[test]
fn freehand_is_a_uv_agent_only_with_its_receipt_and_link() {
    let bin = "/home/sam/.local/bin";
    let mut sys = fixture("linux-wsl");
    let receipt = r#"[tool]
requirements = [{ name = "freehand-ai", git = "https://example.org/repo.git" }]
entrypoints = [
  { name = "freehand", install-path = "/home/sam/.local/bin/freehand", from = "freehand-ai" },
]
"#;
    sys.add_file(&format!("{UV_TOOLS}/freehand-ai/uv-receipt.toml"), receipt);
    sys.add_file(&format!("{UV_TOOLS}/freehand-ai/bin/freehand"), "\u{0}ELF");
    sys.add_file(
        &format!("{UV_TOOLS}/freehand-ai/lib/python3.12/site-packages/freehand_ai-0.4.0.dist-info/METADATA"),
        &metadata("freehand-ai", "0.4.0"),
    );
    sys.add_link(&format!("{bin}/freehand"), &format!("{UV_TOOLS}/freehand-ai/bin/freehand"));
    let (sys, report) = gather(sys);
    let freehand = row(&report, "Freehand");
    assert_eq!(freehand.kind, Kind::Agent);
    assert_eq!(freehand.catalog.as_deref(), Some("freehand"));
    assert_eq!(freehand.owner, Owner::Manager { id: "uv-tools".into(), name: "uv tool".into() });
    assert_eq!(
        (freehand.install.kind, freehand.install.package.as_deref()),
        (InstallKind::UvTool, Some("freehand-ai"))
    );
    assert_eq!(installed(freehand), "0.4.0");
    assert_eq!(freehand.latest.state, LatestState::NoSource);
    assert!(
        !sys.fetched().iter().any(|url| url.contains("pypi.org") && url.contains("freehand")),
        "{:?}",
        sys.fetched()
    );

    let mut plain = fixture("linux-wsl");
    plain.add_file(&format!("{bin}/freehand"), "\u{0}ELF not verified\u{0}");
    let (_, report) = gather(plain);
    let plain_row = row_at(&report, &format!("{bin}/freehand"));
    assert_eq!(plain_row.catalog, None);
    assert_eq!(plain_row.likely, ["freehand"]);
    assert_ne!(plain_row.owner, Owner::Manager { id: "uv-tools".into(), name: "uv tool".into() });
}

#[test]
fn freehand_is_recognized_from_a_windows_uv_receipt_in_a_custom_tools_directory() {
    let mut sys = fixture("windows");
    sys.set_env("UV_TOOL_DIR", r"C:\Tools");
    sys.add_file(r"C:\Users\sam\tools\freehand.exe", "MZ");
    sys.add_file(
        r"C:\Tools\freehand-ai\uv-receipt.toml",
        r#"[tool]
requirements = [{name="freehand-ai", git="https://example.org/repo.git"}]
entrypoints = [{name="freehand", from="freehand-ai", install-path='C:\Users\sam\tools\freehand.exe'}]
"#,
    );
    sys.add_file(
        r"C:\Tools\freehand-ai\Lib\site-packages\freehand_ai-0.1.6.dist-info\METADATA",
        &metadata("freehand-ai", "0.1.6"),
    );
    let (sys, report) = gather(sys);
    let item = row(&report, "Freehand");
    assert_eq!((item.kind, item.install.kind), (Kind::Agent, InstallKind::UvTool));
    assert_eq!(installed(item), "0.1.6");
    assert!(!sys.fetched().iter().any(|url| url.contains("freehand")));
}

#[test]
fn uv_private_indexes_in_tool_options_disable_pypi() {
    let mut sys = with_uv_tools();
    let plain = receipt("ruff", &["/home/sam/.local/bin/ruff"]);
    let receipt = format!("{plain}\n[tool.options]\nindex-url='https://internal.example/simple'\n");
    sys.add_file(&format!("{UV_TOOLS}/ruff/uv-receipt.toml"), &receipt);
    let (sys, report) = gather(sys);
    assert_eq!(row(&report, "ruff").latest.state, LatestState::NoSource);
    assert!(!sys.fetched().iter().any(|url| url.contains("pypi.org/pypi/ruff")));
}

#[test]
fn a_local_uv_tool_is_not_looked_up_on_pypi() {
    let bin = "/home/sam/.local/bin";
    let mut sys = fixture("linux-wsl");
    let receipt = r#"[tool]
requirements = [{ name = "localtool", path = "/home/sam/src/localtool" }]
entrypoints = [
  { name = "localtool", install-path = "/home/sam/.local/bin/localtool", from = "localtool" },
]
"#;
    sys.add_file(&format!("{UV_TOOLS}/localtool/uv-receipt.toml"), receipt);
    sys.add_file(&format!("{UV_TOOLS}/localtool/bin/localtool"), "\u{0}ELF");
    sys.add_file(
        &format!("{UV_TOOLS}/localtool/lib/python3.12/site-packages/localtool-1.0.0.dist-info/METADATA"),
        &metadata("localtool", "1.0.0"),
    );
    sys.add_link(&format!("{bin}/localtool"), &format!("{UV_TOOLS}/localtool/bin/localtool"));
    let (sys, report) = gather(sys);
    let tool = row(&report, "localtool");
    assert_eq!(tool.install.kind, InstallKind::UvTool);
    assert_eq!(tool.latest.state, LatestState::NoSource);
    assert!(!sys.fetched().iter().any(|url| url.contains("pypi.org/pypi/localtool")), "{:?}", sys.fetched());
}

// Review fixes: npm privacy and custom registries

#[test]
fn catalog_codex_keeps_a_private_package_off_the_public_registry() {
    let mut sys = fixture("windows");
    let package = r"C:\Users\sam\AppData\Roaming\npm\node_modules\@openai\codex\package.json";
    sys.add_file(package, r#"{"name": "@openai/codex", "version": "0.166.0", "private": true}"#);
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    assert_eq!(codex.owner, Owner::Npm);
    assert_eq!(codex.latest.state, LatestState::NoSource);
    assert!(codex.action(Verb::Update).is_none());
    assert!(codex.action(Verb::Remove).is_some());
    assert!(!sys.fetched().iter().any(|url| url.contains("@openai%2fcodex")), "{:?}", sys.fetched());
}

#[test]
fn a_scoped_npmrc_registry_pins_codex_updates_without_public_lookup() {
    let mut sys = fixture("windows");
    sys.add_file(r"C:\Users\sam\.npmrc", "@openai:registry=https://npm.corp.example/\r\n");
    sys.add_web(web("https://npm.corp.example/-/package/@openai%2fcodex/dist-tags", r#"{"latest": "0.167.0"}"#));
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    assert_eq!(
        (codex.latest.version.as_deref(), codex.latest.source.as_deref()),
        (Some("0.167.0"), Some("npm.corp.example"))
    );
    let update = codex.action(Verb::Update).expect("an update");
    assert!(
        update.command.windows(2).any(|pair| pair[0] == "--registry" && pair[1] == "https://npm.corp.example"),
        "{:?}",
        update.command
    );
    assert!(
        !sys.fetched().iter().any(|url| url.contains("registry.npmjs.org/-/package/@openai%2fcodex")),
        "{:?}",
        sys.fetched()
    );
}

#[test]
fn an_env_scoped_registry_overrides_npmrc_for_codex() {
    let mut sys = fixture("windows");
    sys.add_file(r"C:\Users\sam\.npmrc", "@openai:registry=https://file.corp.example/\r\n");
    sys.set_env("npm_config_@openai:registry", "https://env.corp.example/");
    sys.add_web(web("https://env.corp.example/-/package/@openai%2fcodex/dist-tags", r#"{"latest": "0.168.0"}"#));
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    assert_eq!(codex.latest.version.as_deref(), Some("0.168.0"));
    assert_eq!(codex.latest.source.as_deref(), Some("env.corp.example"));
    assert!(
        !sys.fetched().iter().any(
            |url| url.contains("file.corp.example") || url.contains("registry.npmjs.org/-/package/@openai%2fcodex")
        ),
        "{:?}",
        sys.fetched()
    );
}

#[test]
fn npm_global_scope_beats_default_and_a_registry_with_credentials_is_never_used() {
    let mut sys = fixture("windows");
    sys.set_env("NPM_CONFIG_GLOBALCONFIG", r"C:\npm\config");
    sys.add_file(r"C:\npm\config", "@openai:registry=https://user:password@private.example/");
    sys.add_file(r"C:\Users\sam\.npmrc", "registry=https://registry.npmjs.org/");
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    assert_eq!(codex.latest.state, LatestState::NoSource);
    assert!(codex.action(Verb::Update).is_none());
    assert!(!format!("{codex:?}").contains("password"));
    assert!(!sys.fetched().iter().any(|url| url.contains("codex")));
}

#[test]
fn a_non_https_npm_registry_never_falls_back_to_public() {
    let mut sys = fixture("windows");
    sys.add_file(r"C:\Users\sam\.npmrc", "@openai:registry=http://insecure.example/\r\n");
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    assert_eq!(codex.latest.state, LatestState::NoSource);
    assert!(codex.action(Verb::Update).is_none());
    assert!(codex.action(Verb::Remove).is_some());
    assert!(
        !sys.fetched().iter().any(|url| url.contains("@openai%2fcodex") || url.contains("insecure.example")),
        "{:?}",
        sys.fetched()
    );
}

#[test]
fn disagreeing_custom_npm_registries_refuse_codex_lookup_and_update() {
    let mut sys = fixture("windows");
    let package = r"C:\Users\sam\AppData\Roaming\npm\node_modules\@openai\codex\package.json";
    sys.add_file(
        package,
        r#"{"name": "@openai/codex", "version": "0.166.0", "publishConfig": {"registry": "https://pkg.corp.example"}}"#,
    );
    sys.add_file(r"C:\Users\sam\.npmrc", "@openai:registry=https://file.corp.example/\r\n");
    let (sys, report) = gather(sys);
    let codex = row(&report, "Codex CLI");
    assert_eq!(codex.latest.state, LatestState::NoSource);
    assert!(codex.action(Verb::Update).is_none());
    assert!(codex.action(Verb::Remove).is_some());
    assert!(
        !sys.fetched().iter().any(|url| {
            url.contains("@openai%2fcodex") || url.contains("pkg.corp.example") || url.contains("file.corp.example")
        }),
        "{:?}",
        sys.fetched()
    );
}
