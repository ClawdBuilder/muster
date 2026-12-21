//! The JSON and the table, the command line, and the WSL reader.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use common::{Scripted, fixture, gather};
use muster::cli::{self, Cli};
use muster::model::{Kind, Report};
use muster::output::{json, table};
use muster::system::System;
use muster::system::fake::{FakeRun, FakeSystem};
use muster::wsl;

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name)
}

#[test]
fn direct_self_update_checks_confirmation_and_holds_before_downloading() {
    let cli = Cli::try_parse_from(["muster", "self-update"]).unwrap();
    let sys = Arc::new(common::windows_with_muster());
    let mut no = Scripted::new(false);
    cli::run(&cli, sys.clone(), &mut Vec::new(), &mut no, false).unwrap();
    assert_eq!(no.asked.len(), 1);
    assert!(no.text().contains(common::MUSTER));
    assert!(sys.fetched().is_empty());
    let dirs = muster::platform::Dirs::read(sys.as_ref());
    let (_, report) = gather(common::windows_with_muster());
    muster::holds::add(sys.as_ref(), &dirs, common::row(&report, "muster"), None).unwrap();
    let mut yes = Scripted::new(true);
    let error = cli::run(&cli, sys.clone(), &mut Vec::new(), &mut yes, false).unwrap_err();
    assert!(error.contains("held") && sys.fetched().is_empty() && yes.asked.is_empty());
}

#[test]
fn offline_blocks_network_actions_even_with_a_yes() {
    for command in [vec!["self-update"], vec!["update", "codex"], vec!["adopt", "helm"]] {
        let sys = Arc::new(common::windows_with_muster());
        let cli = Cli::try_parse_from(["muster", "--offline"].into_iter().chain(command)).unwrap();
        let mut yes = Scripted::new(true);
        let error = cli::run(&cli, sys.clone(), &mut Vec::new(), &mut yes, false).unwrap_err();
        assert!(error.contains("offline"), "{error}");
        assert!(yes.asked.is_empty() && sys.fetched().is_empty() && sys.ran().is_empty());
    }
}

/// Compares a report with its stored JSON. Run the tests with MUSTER_BLESS=1
/// to write the stored files again after a change that is meant.
fn check_golden(report: &Report, name: &str) {
    let text = json::render(report, false);
    let path = golden(name);
    if std::env::var_os("MUSTER_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("the golden folder");
        std::fs::write(&path, &text).expect("the golden file is written");
    }
    let stored = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let stored: serde_json::Value = serde_json::from_str(&stored).expect("the stored file is JSON");
    let now: serde_json::Value = serde_json::from_str(&text).expect("the output is JSON");
    if stored != now {
        let stored_items = stored["items"].as_array().cloned().unwrap_or_default();
        let now_items = now["items"].as_array().cloned().unwrap_or_default();
        for (index, item) in now_items.iter().enumerate() {
            assert_eq!(stored_items.get(index), Some(item), "item {index} of {name} differs");
        }
        assert_eq!(stored, now, "{name} differs outside its items");
    }
}

#[test]
fn the_json_for_windows_equals_the_stored_file() {
    let (_, report) = gather(fixture("windows"));
    check_golden(&report, "list-windows.json");
}

#[test]
fn the_json_for_linux_equals_the_stored_file() {
    let (_, report) = gather(fixture("linux-wsl"));
    check_golden(&report, "list-linux-wsl.json");
}

#[test]
fn the_json_carries_a_format_number_and_reads_back() {
    let (_, report) = gather(fixture("windows"));
    let text = json::render(&report, false);
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(value["format"], 1);
    assert_eq!(value["system"]["kind"], "windows");
    for key in ["items", "notes", "summary"] {
        assert!(!value[key].is_null(), "{key} is missing");
    }
    let item = &value["items"][0];
    for field in [
        "id",
        "kind",
        "name",
        "system",
        "paths",
        "install",
        "owner",
        "installed",
        "latest",
        "status",
        "evidence",
        "actions",
    ] {
        assert!(!item[field].is_null(), "an item has no {field}");
    }
    let back: Report = serde_json::from_str(&text).expect("the JSON reads back into a report");
    assert_eq!(back, report);
}

/// Runs the command line against a made-up machine and returns what it printed.
fn run(sys: FakeSystem, args: &[&str]) -> (String, u8, Scripted) {
    let cli = Cli::try_parse_from(std::iter::once("muster").chain(args.iter().copied())).expect("the arguments parse");
    let sys: Arc<dyn System> = Arc::new(sys);
    let mut out = Vec::new();
    let mut prompter = Scripted::new(false);
    let code = cli::run(&cli, sys, &mut out, &mut prompter, false).expect("the command runs");
    (String::from_utf8(out).expect("UTF-8"), code, prompter)
}

#[test]
fn with_json_nothing_but_the_json_is_printed() {
    let (text, code, _) = run(fixture("linux-wsl"), &["list", "--json"]);
    assert_eq!(code, 0);
    assert!(text.starts_with('{') && text.ends_with("}\n"));
    let report: Report = serde_json::from_str(&text).expect("the whole output is one JSON object");
    assert!(report.items.len() > 20);

    // With the marker: the marker line, then only the JSON.
    let (text, _, _) = run(fixture("linux-wsl"), &["list", "--json", "--marker"]);
    let (first, rest) = text.split_once('\n').expect("two parts");
    assert_eq!(first, "muster-json-begin 1");
    serde_json::from_str::<Report>(rest).expect("only JSON follows the marker");
}

#[test]
fn kind_narrows_the_list() {
    let (text, _, _) = run(fixture("linux-wsl"), &["list", "--json", "--kind", "agents"]);
    let report: Report = serde_json::from_str(&text).expect("JSON");
    assert!(!report.items.is_empty() && report.items.iter().all(|item| item.kind == Kind::Agent));
    assert_eq!(report.summary.items, report.items.len());

    // The table's summary counts the rows it shows.
    let (text, _, _) = run(fixture("linux-wsl"), &["list", "--kind", "agents"]);
    assert!(text.ends_with("7 rows: 3 current, 1 update available, 1 cannot tell, 2 broken.\n"), "{text}");

    let (text, _, _) = run(fixture("linux-wsl"), &["list", "--kind", "programs"]);
    assert!(text.contains("Programs (") && !text.contains("Agents ("), "{text}");
    assert!(text.contains("/home/sam/.cargo/bin/cargo"), "each managed program is listed:\n{text}");
}

#[test]
fn finding_updates_is_not_a_failure() {
    let (text, code, _) = run(fixture("windows"), &["list"]);
    assert_eq!(code, 0);
    assert!(text.contains("update available"));
}

#[test]
fn offline_makes_no_request_and_says_so_on_every_row() {
    let sys = Arc::new(fixture("windows"));
    let cli = Cli::try_parse_from(["muster", "list", "--offline"]).expect("parses");
    let mut out = Vec::new();
    cli::run(&cli, sys.clone(), &mut out, &mut Scripted::new(false), false).expect("runs");
    let text = String::from_utf8(out).expect("UTF-8");
    assert_eq!(sys.fetched(), Vec::<String>::new());
    assert!(text.contains("offline: checks were turned off"), "{text}");
    assert!(text.contains("10 not checked"), "{text}");
    assert!(!text.contains(" current"), "{text}");
}

#[test]
fn the_table_groups_rows_and_ends_with_notes_and_the_summary() {
    let (_, report) = gather(fixture("windows"));
    let text = table::render(&report, &table::TableOptions::default());
    let position = |needle: &str| text.find(needle).unwrap_or_else(|| panic!("{needle:?} is not in:\n{text}"));
    let order = [
        "Agents (6)",
        "Programs (",
        "Your scripts (1)",
        "Leftovers (2)",
        "Unknown programs (2)",
        "Managed by something else (",
        "Notes",
        "rows:",
    ];
    for pair in order.windows(2) {
        assert!(position(pair[0]) < position(pair[1]), "{} comes before {}", pair[0], pair[1]);
    }
    assert!(
        text.contains("NAME          SYSTEM   INSTALLED  LATEST            STATUS            MANAGED BY"),
        "{text}"
    );
    let codex = text.lines().find(|line| line.contains("Codex CLI")).expect("the codex row");
    let cells: Vec<&str> = codex.split("  ").map(str::trim).filter(|cell| !cell.is_empty()).collect();
    assert_eq!(
        cells,
        [
            "Codex CLI",
            "windows",
            "0.166.0",
            "0.173.0",
            "update available",
            "npm",
            r"C:\Users\sam\AppData\Roaming\npm\codex.cmd"
        ]
    );
    assert!(text.contains("2.1.331 (stable)"), "the channel is shown beside the version:\n{text}");
    let agy = text.lines().find(|line| line.contains("Antigravity")).expect("the agy row");
    assert!(agy.contains("1.5.23") && agy.contains("1.5.24") && agy.contains("update available"), "{agy}");
    assert!(text.contains("likely kubectl, not confirmed"), "{text}");
    assert!(text.ends_with(&format!("{}\n", report.summary.line())));
    assert!(!text.contains('\u{1b}'), "no colour codes unless asked");

    let coloured = table::render(&report, &table::TableOptions { colour: true, ..table::TableOptions::default() });
    assert!(coloured.contains("\u{1b}[33mupdate available"), "status words are coloured on a terminal");
}

#[test]
fn the_catalog_command_reports_and_fails_on_a_bad_file() {
    let (text, code, _) = run(fixture("windows"), &["catalog"]);
    assert_eq!(code, 0);
    assert!(text.contains("All catalog files passed their checks"), "{text}");
    assert!(text.contains(r"*.toml in C:\Users\sam\AppData\Roaming\muster\catalog"), "{text}");

    let mut sys = fixture("windows");
    sys.add_file(r"C:\Users\sam\AppData\Roaming\muster\catalog\own.toml", "format = 9\n");
    let (text, code, _) = run(sys, &["catalog"]);
    assert_eq!(code, 1);
    assert!(text.contains("SKIPPED: it has format 9"), "{text}");

    // A skipped file is also a note in the list.
    let mut sys = fixture("windows");
    sys.add_file(r"C:\Users\sam\AppData\Roaming\muster\catalog\own.toml", "format = 9\n");
    let (text, code, _) = run(sys, &["list"]);
    assert_eq!(code, 0);
    assert!(
        text.contains(r"The catalog file C:\Users\sam\AppData\Roaming\muster\catalog\own.toml was skipped"),
        "{text}"
    );
}

#[test]
fn restore_lists_what_was_moved() {
    let (_, _, prompter) = run(fixture("windows"), &["restore"]);
    assert_eq!(prompter.said, ["Nothing has been moved aside."]);
}

#[test]
fn there_is_no_yes_flag() {
    assert!(Cli::try_parse_from(["muster", "update", "codex", "--yes"]).is_err());
    assert!(Cli::try_parse_from(["muster", "update", "codex", "-y"]).is_err());
    assert!(Cli::try_parse_from(["muster", "remove", "codex", "--force"]).is_err());
}

/// `wsl.exe` prints its own messages as UTF-16.
fn utf16(text: &str) -> String {
    text.chars().flat_map(|c| [c, '\u{0}']).collect()
}

const WSL: &str = r"C:\Windows\System32\wsl.exe";

/// The Windows machine with a WSL whose inner muster prints `inner`.
fn windows_with_wsl(inner_stdout: &str, inner_stderr: &str, offline: bool) -> FakeSystem {
    let mut sys = fixture("windows");
    sys.add_simple_run(WSL, &["-l", "-q"], &utf16("Ubuntu-24.04\r\ndocker-desktop\r\n"));
    let command = if offline { "muster list --json --marker --offline" } else { "muster list --json --marker" };
    sys.add_run(FakeRun {
        program: WSL.to_string(),
        args: vec![
            "-e".into(),
            "sh".into(),
            "-c".into(),
            format!("s=$(getent passwd $(id -u) | cut -d: -f7); [ -x $s ] || s=/bin/sh; exec $s -lic '{command}'"),
        ],
        stdout: inner_stdout.to_string(),
        stderr: inner_stderr.to_string(),
        ..FakeRun::default()
    });
    sys
}

#[test]
fn the_wsl_reader_ignores_text_before_the_marker() {
    let (_, linux) = gather(fixture("linux-wsl"));
    let inner = format!("Welcome to Ubuntu!\n{{\"not\": \"ours\"}}\n\n{}", json::render(&linux, true));
    let read = wsl::read_marked(&inner).expect("the report is read");
    assert_eq!(read, linux);

    let sys = windows_with_wsl(&inner, "bash: no job control in this shell\n", false);
    let rows = wsl::read(&sys, false);
    sys.assert_clean();
    assert_eq!(rows.items.len(), linux.items.len());
    for item in &rows.items {
        assert_eq!(item.system.wsl.as_deref(), Some("Ubuntu-24.04"));
        assert!(item.actions.is_empty(), "WSL rows are read-only from Windows");
    }
    assert!(rows.notes.iter().all(|note| note.text.starts_with("WSL (Ubuntu-24.04): ")));
}

#[test]
fn the_wsl_reader_handles_a_missing_marker() {
    assert!(wsl::read_marked("bash: muster: command not found\n").is_err());
    assert!(wsl::read_marked("muster-json-begin 1\nnot json").is_err());

    let sys = windows_with_wsl("", "bash: line 1: muster: command not found\n", false);
    let rows = wsl::read(&sys, false);
    assert!(rows.items.is_empty());
    assert_eq!(rows.notes.len(), 1);
    assert_eq!(rows.notes[0].code, "wsl-muster-missing");
    let text = &rows.notes[0].text;
    assert!(text.starts_with("muster was not found inside WSL (Ubuntu-24.04)"), "{text}");
    assert!(text.contains("Copy the Linux muster to ~/.local/bin/muster there."), "{text}");
    assert!(text.contains("muster: command not found"), "{text}");
}

#[test]
fn list_with_wsl_shows_both_systems_side_by_side() {
    let (_, linux) = gather(fixture("linux-wsl"));
    let sys = windows_with_wsl(&json::render(&linux, true), "", false);
    let (text, code, _) = run(sys, &["list", "--wsl", "--json"]);
    assert_eq!(code, 0);
    let report: Report = serde_json::from_str(&text).expect("JSON");
    let systems = |name: &str| -> Vec<String> {
        report.items.iter().filter(|item| item.name == name).map(|item| item.system.label()).collect()
    };
    assert_eq!(systems("Claude Code"), ["windows", "wsl: Ubuntu-24.04"]);
    // codex: installed on Windows; inside WSL it only resolves to the Windows copy.
    let codex: Vec<_> = report.items.iter().filter(|item| item.name == "Codex CLI").collect();
    assert_eq!(codex.len(), 2);
    assert_eq!(codex[0].status.word.as_str(), "update available");
    assert_eq!(codex[1].status.reason, "resolves to the Windows copy; does not start here");
    assert!(codex[1].actions.is_empty());
    assert_eq!(report.summary.items, report.items.len());
}

#[test]
fn wsl_is_asked_offline_when_windows_is() {
    let (_, linux) = gather(fixture("linux-wsl"));
    let sys = Arc::new(windows_with_wsl(&json::render(&linux, true), "", true));
    let rows = wsl::read(sys.as_ref(), true);
    sys.assert_clean();
    assert!(!rows.items.is_empty());
}

#[test]
fn a_machine_without_wsl_gets_a_note() {
    let mut sys = fixture("windows");
    sys.delete(WSL);
    let rows = wsl::read(&sys, false);
    assert_eq!(rows.notes[0].text, "WSL is not installed on this system.");

    let mut sys = fixture("windows");
    sys.add_simple_run(WSL, &["-l", "-q"], "");
    let rows = wsl::read(&sys, false);
    assert_eq!(rows.notes[0].text, "WSL has no Linux distribution installed.");
    assert_eq!(wsl::read(&fixture("linux-wsl"), false).notes[0].code, "wsl-not-windows");
}
