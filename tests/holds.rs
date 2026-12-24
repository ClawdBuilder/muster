//! Holds: rows the user keeps at their version. They are still read, shown
//! quietly, and never offered for an update.

mod common;

use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use common::{Scripted, catalog, fixture, row};
use muster::actions::{self, plan};
use muster::checks::{self, Options};
use muster::cli::{self, Cli};
use muster::model::{Hold, Item, Report, StatusWord, Summary, Verb};
use muster::output::table::{self, TableOptions};
use muster::platform::Dirs;
use muster::system::fake::FakeSystem;
use muster::ui::theme::{Depth, Ground, Theme};
use muster::ui::{Msg, Overlay, Request, Screen, Session, view};
use muster::wsl::WslRows;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const HOLDS: &str = "/home/sam/.config/muster/holds.toml";
const GH_ID: &str = "linux:program:gh:/home/sam/.local/bin/gh";

/// Runs one command line against the machine and returns muster's answer
/// and what it said.
fn muster(sys: &Arc<FakeSystem>, args: &[&str]) -> (Result<u8, String>, String) {
    let cli = Cli::parse_from(std::iter::once("muster").chain(args.iter().copied()));
    let mut out = Vec::new();
    let mut prompter = Scripted::new(true);
    let result = cli::run(&cli, sys.clone(), &mut out, &mut prompter, false);
    sys.assert_clean();
    (result, prompter.text())
}

fn report_of(sys: &Arc<FakeSystem>) -> Report {
    let report = checks::gather(sys.clone(), catalog(), Options::default());
    sys.assert_clean();
    report
}

fn linux() -> Arc<FakeSystem> {
    Arc::new(fixture("linux-wsl"))
}

#[test]
fn a_hold_is_written_to_holds_toml_and_marks_the_row() {
    let sys = linux();
    let (result, said) = muster(&sys, &["hold", "gh", "--reason", "matches the team's version"]);
    assert_eq!(result, Ok(0), "{said}");
    assert!(said.contains("Held GitHub CLI at 2.92.0. muster shows it quietly and does not update it."), "{said}");
    assert!(said.contains("Release it with: muster unhold gh"), "{said}");
    // Only the installed version was read: a hold asks no server.
    assert!(sys.fetched().is_empty(), "{:?}", sys.fetched());

    let file = sys.text_of(HOLDS).expect("holds.toml is written");
    for line in [
        "format = 1",
        "[[hold]]",
        &format!("id = \"{GH_ID}\""),
        "name = \"GitHub CLI\"",
        "version = \"2.92.0\"",
        "reason = \"matches the team's version\"",
        "since = \"2026-12-03T10:00:00Z\"",
    ] {
        assert!(file.lines().any(|known| known == line), "{line:?} is not in:\n{file}");
    }

    // Read again: the row is held, and its versions are still read.
    let report = report_of(&sys);
    let gh = row(&report, "GitHub CLI");
    assert_eq!(
        gh.held,
        Some(Hold {
            reason: Some("matches the team's version".to_string()),
            version: Some("2.92.0".to_string()),
            since: Some("2026-12-03T10:00:00Z".to_string()),
        })
    );
    assert_eq!(gh.status.word, StatusWord::UpdateAvailable);
    assert_eq!(gh.latest.version.as_deref(), Some("2.106.0"));
    assert!(report.items.iter().filter(|item| item.id != GH_ID).all(|item| item.held.is_none()));

    // The summary counts it under its status and as held.
    let summary = &report.summary;
    assert_eq!((summary.held, summary.update_available, summary.all_current), (1, 2, false));
    let line = summary.line();
    assert!(line.contains("1 update available") && line.contains("1 held"), "{line}");

    // In the JSON only the held row and the summary say so.
    let json = serde_json::to_value(&report).expect("JSON");
    let items = json["items"].as_array().expect("items");
    let held: Vec<&serde_json::Value> = items.iter().filter(|item| item.get("held").is_some()).collect();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["held"]["reason"], "matches the team's version");
    assert_eq!(json["summary"]["held"], 1);
}

#[test]
fn an_unheld_report_has_no_held_fields() {
    let report = report_of(&linux());
    let json = serde_json::to_value(&report).expect("JSON");
    assert!(json["items"].as_array().expect("items").iter().all(|item| item.get("held").is_none()));
    assert!(json["summary"].get("held").is_none());
}

#[test]
fn a_held_row_is_quiet_in_the_table() {
    let sys = linux();
    muster(&sys, &["hold", "gh", "--reason", "matches the team's version"]).0.expect("held");
    let report = report_of(&sys);

    let plain = table::render(&report, &TableOptions::default());
    let lines: Vec<&str> = plain.lines().collect();
    let at = lines.iter().position(|line| line.contains("GitHub CLI")).expect("the gh row");
    assert!(lines[at].contains(" held ") && !lines[at].contains("update available"), "{}", lines[at]);
    assert_eq!(
        lines[at + 1].trim(),
        "held at 2.92.0 since 2026-12-03: matches the team's version; update available: 2.92.0 to 2.106.0"
    );

    // With colour the held row has none; the other update keeps its amber.
    let coloured = table::render(&report, &TableOptions { colour: true, ..TableOptions::default() });
    let amber = "\u{1b}[33m";
    let gh = coloured.lines().find(|line| line.contains("GitHub CLI")).expect("the gh row");
    assert!(!gh.contains(amber), "{gh:?}");
    let dsh = coloured.lines().find(|line| line.starts_with("  dsh")).expect("the dsh row");
    assert!(dsh.contains(amber), "{dsh:?}");
}

#[test]
fn a_held_row_is_not_updated() {
    let sys = linux();
    muster(&sys, &["hold", "dsh", "--reason", "pinned by the team"]).0.expect("held");
    let report = report_of(&sys);
    let dsh = row(&report, "dsh");
    let planned = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), dsh, Verb::Update).expect("a plan");
    assert_eq!(
        planned.blocked.as_deref(),
        Some("dsh is held (pinned by the team). Unhold it first with `muster unhold dsh` or press h.")
    );

    // On the command line: the plan is shown, nothing is asked or run.
    let mut prompter = Scripted::new(true);
    actions::act(sys.clone(), catalog(), "dsh", Verb::Update, Options::default(), &mut prompter).expect("shown");
    assert!(prompter.asked.is_empty());
    assert!(prompter.text().contains("dsh is held (pinned by the team)."), "{}", prompter.text());
    assert!(!sys.ran().iter().any(|line| line.contains("install -g")), "{:?}", sys.ran());

    // Removal is still offered.
    let removal = plan(sys.as_ref(), &catalog(), &Dirs::read(sys.as_ref()), dsh, Verb::Remove).expect("a plan");
    assert!(removal.blocked.is_none(), "{:?}", removal.blocked);
}

#[test]
fn holds_are_listed_and_released_by_name_path_or_id() {
    let sys = linux();
    let (_, said) = muster(&sys, &["holds"]);
    assert_eq!(said, "Nothing is held.");

    muster(&sys, &["hold", "gh"]).0.expect("held");
    muster(&sys, &["hold", "concourse-fly", "--reason", "matches Concourse server"]).0.expect("held");
    let (_, said) = muster(&sys, &["holds"]);
    for part in [
        "Held. Release one with: muster unhold <id>",
        "  GitHub CLI",
        "      held at 2.92.0 since 2026-12-03",
        "  Concourse fly",
        "      held at 7.11.2 since 2026-12-03: matches Concourse server",
        "      linux:program:concourse-fly:/home/sam/.local/bin/fly",
    ] {
        assert!(said.lines().any(|line| line == part), "{part:?} is not in:\n{said}");
    }

    // Holding again changes the reason; there is still one hold for the row.
    muster(&sys, &["hold", "gh", "--reason", "waiting for 3.0"]).0.expect("held again");
    let file = sys.text_of(HOLDS).expect("holds.toml");
    assert_eq!(file.matches("[[hold]]").count(), 2, "{file}");
    assert!(file.contains("reason = \"waiting for 3.0\""), "{file}");

    // Released by name, then by path.
    let (result, said) = muster(&sys, &["unhold", "Concourse fly"]);
    assert_eq!((result, said.as_str()), (Ok(0), "Concourse fly is no longer held."));
    let (result, said) = muster(&sys, &["unhold", "/home/sam/.local/bin/gh"]);
    assert_eq!((result, said.as_str()), (Ok(0), "GitHub CLI is no longer held."));
    assert!(!sys.text_of(HOLDS).unwrap_or_default().contains("[[hold]]"));
    let (result, _) = muster(&sys, &["unhold", "gh"]);
    assert_eq!(result, Err("No hold is called \"gh\". `muster holds` lists them.".to_string()));
}

#[test]
fn a_hold_can_be_released_after_its_row_is_gone() {
    let mut machine = fixture("linux-wsl");
    machine.add_file(
        HOLDS,
        "format = 1\n\n[[hold]]\nid = \"linux:program:helm:/home/sam/.local/bin/helm-old\"\nname = \"Helm\"\nversion = \"3.14.0\"\n",
    );
    let sys = Arc::new(machine);
    let (result, said) = muster(&sys, &["unhold", "helm"]);
    assert_eq!((result, said.as_str()), (Ok(0), "Helm is no longer held."));
}

#[test]
fn only_rows_with_a_version_are_held_and_reasons_are_one_line() {
    let sys = linux();
    let (result, _) = muster(&sys, &["hold", "mytool"]);
    assert_eq!(result, Err("mytool has no version, so there is nothing to hold.".to_string()));
    let (result, _) = muster(&sys, &["hold", "gh", "--reason", "one\ntwo"]);
    assert_eq!(result, Err("The reason must be one line of text.".to_string()));
    assert!(sys.text_of(HOLDS).is_none(), "nothing was written");
}

#[test]
fn a_holds_file_that_cannot_be_read_holds_nothing_and_says_why() {
    for (content, why) in
        [("format = 2\n", "has format 2, and this muster reads format 1"), ("[[hold]\n", "is not valid")]
    {
        let mut machine = fixture("linux-wsl");
        machine.add_file(HOLDS, content);
        let report = report_of(&Arc::new(machine));
        let note = report.notes.iter().find(|note| note.code == "holds-unreadable").expect("a note");
        assert!(note.text.contains(why) && note.text.ends_with("No row is held."), "{}", note.text);
        assert!(report.items.iter().all(|item| item.held.is_none()));
    }
}

/// Two rows with a version: one current, one with an update.
fn two_rows() -> Vec<Item> {
    let report = report_of(&linux());
    ["Antigravity", "GitHub CLI"].iter().map(|name| row(&report, name).clone()).collect()
}

fn hold(item: &mut Item) {
    item.held = Some(Hold { reason: None, version: item.installed.version.clone(), since: None });
}

#[test]
fn a_held_row_counts_as_settled() {
    let mut items = two_rows();
    let summary = Summary::of(&items);
    assert!(!summary.all_current);
    assert_eq!(summary.line(), "2 rows: 1 current, 1 update available.");

    hold(&mut items[1]);
    let summary = Summary::of(&items);
    assert!(summary.all_current, "every row that is not held is current");
    assert_eq!((summary.held, summary.update_available, summary.current), (1, 1, 1), "counted under its status too");
    assert_eq!(summary.items, summary.current + summary.update_available, "the counts still add up");
    assert_eq!(summary.line(), "All 2 rows with a version are current or held (1 held).");

    let one = vec![items[1].clone()];
    assert_eq!(Summary::of(&one).line(), "The 1 row with a version is held.");
}

// The screen

const PLAIN: Theme = Theme { depth: Depth::None, ground: Ground::Dark };

fn loaded(sys: Arc<FakeSystem>) -> (Session, Screen) {
    let mut session = Session::new(sys.clone(), false, false);
    let mut screen = Screen::new(false, false);
    let inbox = session.load();
    while let Ok(msg) = inbox.recv_timeout(Duration::from_secs(60)) {
        session.absorb(&mut screen, msg);
    }
    sys.assert_clean();
    (session, screen)
}

fn text(screen: &mut Screen, theme: &Theme, width: u16, height: u16) -> (String, ratatui::buffer::Buffer) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a terminal in memory");
    terminal.draw(|frame| view::draw(frame, screen, theme)).expect("drawn");
    let buffer = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..height {
        let line: String = (0..width).map(|x| buffer[(x, y)].symbol()).collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    (out, buffer)
}

fn press(screen: &mut Screen, code: KeyCode) -> Option<Request> {
    screen.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn find(screen: &mut Screen, words: &str) {
    press(screen, KeyCode::Esc);
    press(screen, KeyCode::Char('/'));
    for letter in words.chars() {
        press(screen, KeyCode::Char(letter));
    }
    press(screen, KeyCode::Enter);
    assert_eq!(screen.visible().len(), 1, "{words:?} names one row");
}

#[test]
fn h_holds_the_row_on_the_screen_and_h_again_releases_it() {
    let sys = linux();
    let (session, mut screen) = loaded(sys.clone());
    find(&mut screen, "github");
    assert!(matches!(press(&mut screen, KeyCode::Char('h')), Some(Request::Hold)));
    session.toggle_hold(&mut screen);
    let gh = screen.selected().expect("gh").clone();
    assert_eq!(gh.held.as_ref().and_then(|hold| hold.version.as_deref()), Some("2.92.0"));
    assert_eq!(screen.message.as_deref(), Some("Held GitHub CLI at 2.92.0. It is not updated until h releases it."));
    assert!(sys.text_of(HOLDS).is_some_and(|file| file.contains(GH_ID)));

    // The row says held, quietly, and its record says how to release it.
    press(&mut screen, KeyCode::Esc);
    find(&mut screen, "github");
    let (seen, _) = text(&mut screen, &PLAIN, 130, 46);
    let line = seen.lines().find(|line| line.contains("GitHub CLI") && line.contains("2.106.0")).expect("the row");
    let cells: Vec<&str> = line.split("  ").map(str::trim).filter(|cell| !cell.is_empty()).collect();
    assert_eq!(cells[..5], ["> GitHub CLI", "2.92.0", "2.106.0", "held", "Manual"]);
    assert!(seen.contains("Press h to release this hold"), "{seen}");
    press(&mut screen, KeyCode::Enter);
    let (seen, _) = text(&mut screen, &PLAIN, 130, 46);
    press(&mut screen, KeyCode::Enter);
    assert!(seen.contains("Held        held at 2.92.0 since 2026-12-03  (h to unhold)"), "{seen}");
    // A held row's update keeps its place under ACTIONS, quiet, with a dot for its key.
    let update = seen.lines().find(|line| line.contains("·  Update   ")).expect("the held update");
    assert!(!update.contains("u  Update"), "a held row offers no update key:\n{seen}");

    // The filter finds held rows.
    press(&mut screen, KeyCode::Esc);
    find(&mut screen, "held");

    // An update is refused and says why.
    session.open_plan(&mut screen, Verb::Update);
    let Overlay::Notice { text: why, .. } = &screen.overlay else { panic!("a notice") };
    assert!(why.contains("GitHub CLI is held. Unhold it first with `muster unhold gh` or press h."), "{why}");
    press(&mut screen, KeyCode::Esc);

    // h again releases it.
    find(&mut screen, "github");
    session.toggle_hold(&mut screen);
    assert!(screen.selected().is_some_and(|item| item.held.is_none()));
    assert_eq!(screen.message.as_deref(), Some("GitHub CLI is no longer held."));
    assert!(!sys.text_of(HOLDS).unwrap_or_default().contains("[[hold]]"));
}

#[test]
fn a_held_row_is_not_amber_and_not_counted_as_needing_you() {
    let sys = linux();
    let (session, mut screen) = loaded(sys);
    find(&mut screen, "github");
    session.toggle_hold(&mut screen);
    press(&mut screen, KeyCode::Esc);

    let theme = Theme { depth: Depth::Full, ground: Ground::Dark };
    let (seen, buffer) = text(&mut screen, &theme, 150, 50);
    // The agent is the only update counted. Other programs need checks.
    let programs = |text: &str| {
        text.lines()
            .find(|line| line.contains("Programs"))
            .expect("the programs group")
            .split('│')
            .next()
            .unwrap()
            .to_string()
    };
    assert!(programs(&seen).contains('!'), "{seen}");
    assert!(seen.contains("1 update ") && seen.contains("1 held"), "{seen}");

    let y = seen.lines().position(|line| line.contains("GitHub CLI") && line.contains("held")).expect("the row");
    let line = seen.lines().nth(y).expect("the row");
    let x = line.find(" held").expect("the word") + 1;
    let x = line[..x].chars().count() as u16;
    let amber = theme.status(StatusWord::UpdateAvailable).fg;
    assert_ne!(buffer[(x, y as u16)].fg, amber.unwrap_or_default(), "{line}");

    // With only the held item visible its group has no attention mark.
    find(&mut screen, "github");
    let (filtered, _) = text(&mut screen, &theme, 150, 50);
    assert!(!programs(&filtered).contains('!'), "{filtered}");
}

#[test]
fn a_wsl_row_cannot_be_held_from_windows() {
    let (_, linux_screen) = loaded(linux());
    let (mut session, mut screen) = loaded(Arc::new(fixture("windows")));
    session.absorb(&mut screen, Msg::Wsl(WslRows { items: linux_screen.items.clone(), notes: Vec::new() }));
    find(&mut screen, "dsh");
    session.toggle_hold(&mut screen);
    let Overlay::Notice { text: why, .. } = &screen.overlay else { panic!("a notice") };
    assert_eq!(
        why,
        "This row is in wsl: Ubuntu-24.04. From here it can only be read. Run muster inside that system to hold it."
    );
    assert!(screen.selected().is_some_and(|item| item.held.is_none()));
}
