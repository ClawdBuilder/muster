//! The screen, drawn into memory and driven by keys, against the made-up
//! machines.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{fixture, linux_with_sdkman, windows_with_mise, windows_with_muster};
use muster::catalog::Catalog;
use muster::checks::{self, Options};
use muster::model::{Evidence, Kind, StatusWord, Verb};
use muster::platform::Dirs;
use muster::probe;
use muster::system::fake::FakeSystem;
use muster::ui::theme::{Depth, Ground, Theme};
use muster::ui::{Click, ClickWhat, Msg, Overlay, Request, Screen, Session, needs_attention, view};
use muster::wsl::WslRows;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::Color;

const PLAIN: Theme = Theme { depth: Depth::None, ground: Ground::Dark };

/// A screen filled from a made-up machine, as it is once loading has ended.
fn loaded(name: &str) -> (Arc<FakeSystem>, Session, Screen) {
    loaded_from(fixture(name))
}

fn loaded_from(sys: FakeSystem) -> (Arc<FakeSystem>, Session, Screen) {
    let sys = Arc::new(sys);
    let mut session = Session::new(sys.clone(), false, false);
    let mut screen = Screen::new(false, false);
    let inbox = session.load();
    while let Ok(msg) = inbox.recv_timeout(Duration::from_secs(60)) {
        session.absorb(&mut screen, msg);
    }
    sys.assert_clean();
    assert_eq!(screen.loading(), None);
    (sys, session, screen)
}

fn drawn(screen: &mut Screen, theme: &Theme, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a terminal in memory");
    terminal.draw(|frame| view::draw(frame, screen, theme)).expect("the screen is drawn");
    terminal.backend().buffer().clone()
}

/// The drawn screen as lines of text.
fn text(screen: &mut Screen, width: u16, height: u16) -> String {
    let buffer = drawn(screen, &PLAIN, width, height);
    let mut out = String::new();
    for y in 0..height {
        let line: String = (0..width).map(|x| buffer[(x, y)].symbol()).collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn press(screen: &mut Screen, code: KeyCode) -> Option<Request> {
    screen.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// A left click at this cell, and whether the screen changed.
fn click_at(screen: &mut Screen, x: u16, y: u16) -> bool {
    let mouse =
        MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::NONE };
    screen.on_mouse(mouse)
}

/// A turn of the wheel at this cell, down or up, and whether the screen
/// changed.
fn wheel_at(screen: &mut Screen, x: u16, y: u16, down: bool) -> bool {
    let kind = if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp };
    screen.on_mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE })
}

/// The middle of a region.
fn middle(area: Rect) -> (u16, u16) {
    (area.x + area.width / 2, area.y + area.height / 2)
}

/// True when `one` lies within `other`.
fn within(one: Rect, other: Rect) -> bool {
    one.x >= other.x && one.y >= other.y && one.right() <= other.right() && one.bottom() <= other.bottom()
}

/// The recorded click for this group, found by its title.
fn group_click(screen: &Screen, title: &str) -> Click {
    let place = screen.groups().iter().position(|group| group.title == title).expect("the group");
    screen.mouse.clicks.iter().find(|click| click.what == ClickWhat::Group(place)).cloned().expect("the group's click")
}

fn type_text(screen: &mut Screen, letters: &str) {
    for letter in letters.chars() {
        assert!(press(screen, KeyCode::Char(letter)).is_none());
    }
}

fn selected_name(screen: &Screen) -> String {
    screen.selected().map(|item| item.name.clone()).unwrap_or_default()
}

/// Narrows the list to one row by typing its name.
fn find(screen: &mut Screen, name: &str) {
    press(screen, KeyCode::Esc);
    press(screen, KeyCode::Char('/'));
    type_text(screen, name);
    press(screen, KeyCode::Enter);
    assert_eq!(screen.visible().len(), 1, "{name:?} names one row");
}

#[test]
fn the_list_the_detail_and_the_summary_are_drawn() {
    let (_, _, mut screen) = loaded("windows");
    // The rules under the column names and over the status bar take a row
    // each: 48 rows keep every group in sight.
    let seen = text(&mut screen, 130, 48);
    for part in [
        " muster ",
        "NAME",
        "INSTALLED",
        "LATEST",
        "STATUS",
        "AGENTS  6",
        "PROGRAMS  ",
        "YOUR SCRIPTS  1",
        "LEFTOVERS  2",
        "UNKNOWN PROGRAMS  2",
        "MANAGED BY SOMETHING ELSE  ",
        "m lists them",
        "Ready",
        "enter detail",
        "1 of ",
        "q quit",
        "u update",
        "3 notes",
    ] {
        assert!(seen.contains(part), "{part:?} is not on the screen:\n{seen}");
    }
    // One row: its cells in order.
    let codex = seen.lines().find(|line| line.contains("Codex CLI")).expect("the codex row");
    let cells: Vec<&str> = codex.split("  ").map(str::trim).filter(|cell| !cell.is_empty()).collect();
    assert_eq!(cells, ["Codex CLI", "0.166.0", "0.173.0", "update", "npm"]);
    // A row with no version has no word: that is its normal state. The JSON
    // and the table keep their words.
    let rows = |seen: &str| seen.lines().filter(|line| !line.starts_with(" ■ ")).collect::<Vec<_>>().join("\n");
    assert!(!rows(&seen).contains("no version"), "only the summary counts them:\n{seen}");
    let notes = seen.lines().find(|line| line.trim_start().starts_with("notes")).expect("the script row");
    assert_eq!(notes.trim(), "notes", "a script needs no version placeholders");
    // One system only: it is in the header, not in a column.
    assert!(!seen.contains("SYSTEM"), "{seen}");
    assert!(seen.lines().next().is_some_and(|line| line.ends_with("windows")), "{seen}");
    // The first row is selected and its detail is below.
    assert_eq!(selected_name(&screen), "Antigravity");
    assert!(seen.contains("> Antigravity"), "{seen}");
    assert!(seen.contains("1.5.23 → 1.5.24") && seen.contains("Self-managed"), "{seen}");
    assert!(!seen.contains("AppData") && !seen.contains("github.com"), "{seen}");
    assert!(seen.contains("Press u to review the update"), "{seen}");
    let mut expanded = screen.clone();
    press(&mut expanded, KeyCode::Enter);
    let full = text(&mut expanded, 130, 48);
    assert!(full.contains(r"Path        ~\AppData\Local\agy\bin\agy.exe  (238 MB · 2026-09-21)"), "{full}");
    assert!(full.contains("u  Update   agy update"), "{full}");
    assert!(full.contains("Version     1.5.23 → 1.5.24  (github.com/google-antigravity/antigravity-cli)"), "{full}");
    assert!(full.contains("Managed by  itself · single file"), "{full}");
    assert!(!seen.contains("Status ") && !seen.contains("1.5.23 to 1.5.24"), "the versions are said once:\n{seen}");
    // The open row has its tab, with what it is beside it, on a rule.
    let tab = seen.lines().position(|line| line.starts_with(" Antigravity   agent on windows")).expect("the tab");
    assert!(seen.lines().nth(tab + 1).is_some_and(|line| line.starts_with("─────")), "{seen}");
    // A window this wide has no sidebar.
    assert!(!seen.contains("GROUPS"), "{seen}");
    // The summary leaves detailed counts to the CLI.
    assert!(seen.contains("23 items   8 updates"), "{seen}");
    assert!(!seen.contains("All "), "the summary must not overclaim:\n{seen}");
}

#[test]
fn keys_move_the_selection() {
    let (_, _, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Down);
    assert_eq!(selected_name(&screen), "Claude Code");
    press(&mut screen, KeyCode::Char('j'));
    assert_eq!(selected_name(&screen), "Codex CLI");
    let seen = text(&mut screen, 130, 44);
    assert!(seen.contains("> Codex CLI"), "{seen}");
    assert!(seen.contains("Managed by npm") && !seen.contains("npm install"), "{seen}");
    press(&mut screen, KeyCode::Enter);
    let seen = text(&mut screen, 130, 44);
    press(&mut screen, KeyCode::Enter);
    assert!(seen.contains("u  Update   npm install -g @openai/codex@latest"), "{seen}");
    assert!(
        !seen.contains(r#""C:\Program Files\nodejs\npm.cmd" install"#),
        "the path waits for the confirmation:\n{seen}"
    );
    assert!(seen.contains(r"Also        ~\AppData\Roaming\npm\codex.ps1"), "{seen}");
    press(&mut screen, KeyCode::Up);
    press(&mut screen, KeyCode::Char('k'));
    press(&mut screen, KeyCode::Up);
    assert_eq!(selected_name(&screen), "Antigravity", "the first row is the end");
    press(&mut screen, KeyCode::End);
    assert_eq!(screen.position(), Some(screen.visible().len() - 1));
    assert_eq!(selected_name(&screen), "kubectl");
    press(&mut screen, KeyCode::PageUp);
    assert!(screen.position() < Some(screen.visible().len() - 1));
    press(&mut screen, KeyCode::Home);
    assert_eq!(screen.position(), Some(0));
}

#[test]
fn a_short_window_scrolls_to_keep_the_selection_in_sight() {
    let (_, _, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Char('m'));
    let seen = text(&mut screen, 100, 14);
    assert!(seen.contains("> Antigravity") && !seen.contains("kubectl"), "{seen}");
    press(&mut screen, KeyCode::End);
    let seen = text(&mut screen, 100, 14);
    let name = selected_name(&screen);
    assert!(seen.contains(&format!("> {name}")), "{seen}");
    assert!(!seen.contains("Antigravity"), "{seen}");
    press(&mut screen, KeyCode::Home);
    let seen = text(&mut screen, 100, 14);
    assert!(
        seen.contains("AGENTS  6") && seen.contains("> Antigravity"),
        "the heading comes back with the first row:\n{seen}"
    );
}

#[test]
fn the_filter_narrows_the_list() {
    let (_, _, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Char('/'));
    assert!(screen.typing);
    type_text(&mut screen, "codex");
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("Filter: codex"), "{seen}");
    assert!(seen.contains("Codex CLI") && !seen.contains("Droid"), "{seen}");
    assert_eq!(selected_name(&screen), "Codex CLI");
    // q is a letter while typing, not quit.
    assert!(press(&mut screen, KeyCode::Char('q')).is_none());
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("No row matches \"codexq\"."), "{seen}");
    press(&mut screen, KeyCode::Backspace);
    press(&mut screen, KeyCode::Enter);
    assert!(!screen.typing);
    assert!(text(&mut screen, 120, 40).contains("filter: codex"), "the kept filter is named in the header");
    // Every word must match: "cod" alone is also in "Claude Code".
    press(&mut screen, KeyCode::Esc);
    press(&mut screen, KeyCode::Char('/'));
    type_text(&mut screen, "cod");
    assert_eq!(screen.visible().len(), 3);
    type_text(&mut screen, " npm");
    assert_eq!(screen.visible().len(), 1);
    press(&mut screen, KeyCode::Enter);
    // A status word filters too, and reaches the managed rows.
    press(&mut screen, KeyCode::Esc);
    assert_eq!(screen.filter, "");
    press(&mut screen, KeyCode::Char('/'));
    type_text(&mut screen, "update available");
    press(&mut screen, KeyCode::Enter);
    assert_eq!(screen.visible().len(), 8);
    press(&mut screen, KeyCode::Esc);
    press(&mut screen, KeyCode::Char('/'));
    type_text(&mut screen, "prettier");
    assert_eq!(selected_name(&screen), "prettier");
}

#[test]
fn managed_rows_are_counted_until_asked_for() {
    let (_, _, mut screen) = loaded("linux-wsl");
    let before = screen.visible().len();
    let seen = text(&mut screen, 120, 54);
    // nvm's node is a row of its own, "Node.js"; npm comes with it.
    assert!(seen.contains("MANAGED BY SOMETHING ELSE  6") && !seen.contains("rustc"), "{seen}");
    assert!(seen.contains("Node.js") && seen.contains("26.1.0"), "{seen}");
    press(&mut screen, KeyCode::Char('m'));
    assert_eq!(screen.visible().len(), before + 6);
    let seen = text(&mut screen, 170, 70);
    assert!(seen.contains("rustc") && !seen.contains("m lists them"), "{seen}");
    assert!(seen.contains("Another copy comes first") && !seen.contains("~/.local/bin/pi"), "{seen}");
    assert!(seen.contains("broken"), "{seen}");
    assert!(seen.contains("wsl: Ubuntu-24.04"), "{seen}");
}

#[test]
fn a_command_run_through_bash_is_confirmed_as_the_user_would_type_it() {
    let (sys, session, mut screen) = loaded_from(linux_with_sdkman());
    find(&mut screen, "Gradle");
    press(&mut screen, KeyCode::Enter);
    let detail = text(&mut screen, 120, 40);
    press(&mut screen, KeyCode::Enter);
    assert!(detail.contains("sdk install gradle 9.9.4"), "{detail}");
    session.open_plan(&mut screen, Verb::Update);
    assert!(matches!(screen.overlay, Overlay::Confirm(_)), "{:?}", screen.overlay);
    let seen = text(&mut screen, 120, 40);
    for part in [
        " Update Gradle  9.5.1 → 9.9.4 ",
        "Command   sdk install gradle 9.9.4",
        "makes it the version in use",
        "Run update?",
    ] {
        assert!(seen.contains(part), "{part:?} is not in the confirmation:\n{seen}");
    }
    for hidden in ["bash", "sdkman-init.sh", "Program "] {
        assert!(!seen.contains(hidden), "{hidden:?} is in the confirmation:\n{seen}");
    }
    assert!(sys.ran().is_empty(), "nothing runs before yes: {:?}", sys.ran());
}

#[test]
fn removing_node_discloses_the_loss_of_global_packages() {
    let mut sys = fixture("linux-wsl");
    sys.add_file(common::BASH, "\u{0}ELF");
    sys.add_file("/home/sam/.nvm/nvm.sh", "# nvm");
    sys.add_file("/home/sam/.nvm/alias/default", "v24.12.0\n");
    sys.add_file("/home/sam/.nvm/versions/node/v24.12.0/bin/node", "\u{0}ELF");
    let (_, session, mut screen) = loaded_from(sys);
    find(&mut screen, "Node.js");
    session.open_plan(&mut screen, Verb::Remove);
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("global npm packages"), "{seen}");
}

#[test]
fn enter_opens_the_full_detail() {
    let (_, _, mut screen) = loaded("linux-wsl");
    find(&mut screen, "claude");
    press(&mut screen, KeyCode::Enter);
    assert!(screen.expanded);
    let seen = text(&mut screen, 120, 30);
    for part in [
        " Claude Code ",
        "agent on wsl: Ubuntu-24.04",
        "Version     2.1.334  current  (latest · downloads.claude.ai)",
        "Managed by  itself · single file",
        "Path        ~/.local/bin/claude  (229 MB · 2026-09-21)",
        "Real file   ~/.local/share/claude/versions/2.1.334",
        "ACTIONS ──",
        "EVIDENCE ──",
        "■ installed version: 2.1.334",
        "□ found: ~/.local/bin/claude  (a folder on PATH)",
        "enter list",
    ] {
        assert!(seen.contains(part), "{part:?} is not in the detail:\n{seen}");
    }
    assert!(!seen.contains("NAME"), "the list gives way to the detail:\n{seen}");
    press(&mut screen, KeyCode::Down);
    assert_eq!(screen.detail_top, 1);
    press(&mut screen, KeyCode::Esc);
    assert!(!screen.expanded);
}

#[test]
fn an_update_shows_the_exact_command_and_waits_for_yes() {
    let (sys, session, mut screen) = loaded("windows");
    find(&mut screen, "codex");
    assert!(matches!(press(&mut screen, KeyCode::Char('u')), Some(Request::Plan(Verb::Update))));
    session.open_plan(&mut screen, Verb::Update);
    assert!(matches!(screen.overlay, Overlay::Confirm(_)));
    let seen = text(&mut screen, 120, 40);
    for part in [
        " Update Codex CLI  0.166.0 → 0.173.0 ",
        "Command   npm install -g @openai/codex@latest",
        "d details",
        "Run update?",
        "y yes",
        "n no",
    ] {
        assert!(seen.contains(part), "{part:?} is not in the confirmation:\n{seen}");
    }
    // The command and affected installation stay visible. Paths are optional.
    let inside = seen.lines().filter(|line| line.contains('╎') && !line.trim_matches([' ', '╎']).is_empty()).count();
    assert_eq!(inside, 2, "{seen}");
    assert!(seen.contains("npm replaces the package @openai/codex"), "{seen}");
    assert!(!seen.contains("npm.cmd"));
    press(&mut screen, KeyCode::Char('d'));
    let details = text(&mut screen, 120, 40);
    assert!(details.contains(r"Program   C:\Program Files\nodejs\npm.cmd"), "{details}");
    assert!(press(&mut screen, KeyCode::Char('y')).is_none());
    press(&mut screen, KeyCode::Esc);
    // In a small window the command and the question are both still in sight.
    let small = text(&mut screen, 62, 12);
    assert!(small.contains("npm install -g @openai/codex@latest") && small.contains("Run update?"), "{small}");
    assert!(!sys.ran().iter().any(|line| line.contains("install -g")), "nothing runs before yes");

    // Any other key leaves the question open. "n" closes it.
    assert!(press(&mut screen, KeyCode::Enter).is_none());
    assert!(matches!(screen.overlay, Overlay::Confirm(_)));
    assert!(press(&mut screen, KeyCode::Char('n')).is_none());
    assert!(matches!(screen.overlay, Overlay::None));
    assert!(text(&mut screen, 120, 40).contains("Nothing was changed."));
    assert!(!sys.ran().iter().any(|line| line.contains("install -g")));

    // Yes: the loop is handed the plan, runs it, and the row is read again.
    session.open_plan(&mut screen, Verb::Update);
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else {
        panic!("yes hands the plan to the loop")
    };
    let said = session.carry_out(&mut screen, &plan);
    assert_eq!(said, "Codex CLI: 0.166.0 to 0.173.0. Now current.");
    assert!(sys.ran().contains(&r"C:\Program Files\nodejs\npm.cmd install -g @openai/codex@latest".to_string()));
    let codex = screen.selected().expect("codex is still selected");
    assert_eq!((codex.installed.version.as_deref(), codex.status.word), (Some("0.173.0"), StatusWord::Current));
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("Codex CLI: 0.166.0 to 0.173.0. Now current."), "{seen}");
    sys.assert_clean();
}

#[test]
fn hermes_runs_in_a_popup_and_a_failed_update_leaves_the_error_visible() {
    use muster::system::fake::FakeRun;
    let mut sys = fixture("windows");
    let program = r"C:\Users\sam\AppData\Local\hermes\bin\hermes.exe";
    sys.add_simple_run(program, &["--version"], "Hermes Agent v0.23.5");
    sys.add_run(FakeRun {
        program: program.into(),
        args: vec!["update".into()],
        exit: 7,
        stdout: "Downloading\r\u{1b}[2KChecking files\n".into(),
        stderr: "Could not apply the update".into(),
        ..FakeRun::default()
    });
    let (sys, session, mut screen) = loaded_from(sys);
    let id = screen.items.iter().find(|item| item.name == "Hermes Agent").unwrap().id.clone();
    assert!(screen.select_id(&id));
    session.open_plan(&mut screen, Verb::Update);
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else { panic!("expected a confirmation") };
    let done = session.start(&mut screen, &plan);
    assert!(matches!(&screen.overlay, Overlay::Running { console, details: true, .. } if console.interactive()));
    let result = done.recv_timeout(Duration::from_secs(10)).unwrap();
    for (width, height) in [(120, 32), (60, 12), (80, 24)] {
        let popup = text(&mut screen, width, height);
        for part in ["Update Hermes Agent", "hermes update", "Checking files", "Could not apply the update"] {
            assert!(popup.contains(part), "{part}: {popup}");
        }
        assert!(!popup.contains("Downloading") && !popup.contains("[2K"));
    }
    press(&mut screen, KeyCode::F(2));
    assert!(matches!(screen.overlay, Overlay::Running { details: false, .. }));
    press(&mut screen, KeyCode::Char('d'));
    assert!(matches!(screen.overlay, Overlay::Running { details: true, .. }));
    session.complete(&mut screen, &plan, result, Duration::from_secs(2));
    assert!(matches!(screen.overlay, Overlay::Result(_)));
    let compact = text(&mut screen, 100, 28);
    assert!(
        compact.contains("Command failed") && compact.contains("Exit code") && !compact.contains("Could not apply"),
        "{compact}"
    );
    press(&mut screen, KeyCode::Char('d'));
    let seen = text(&mut screen, 100, 28);
    assert!(seen.contains("exit code 7") && seen.contains("Could not apply the update"), "{seen}");
    assert!(!seen.contains("Downloading") && !seen.contains("[2K"), "{seen}");
    assert_eq!(sys.ran().iter().filter(|s| s.ends_with("hermes.exe update")).count(), 1);
    sys.assert_clean();
}

#[test]
fn an_npm_update_runs_inside_the_screen_which_shows_that_it_is_running() {
    let (sys, session, mut screen) = loaded("windows");
    find(&mut screen, "codex");
    session.open_plan(&mut screen, Verb::Update);
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else {
        panic!("yes hands the plan to the loop")
    };
    assert!(plan.asks_nothing(), "npm asks nothing, so the screen stays open");
    let done = session.start(&mut screen, &plan);

    // Keep command output behind d. The compact view has the versions and timer.
    screen.set_elapsed(Duration::from_secs(72));
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains(" Update Codex CLI "), "{seen}");
    assert!(seen.contains("0.166.0 → 0.173.0") && !seen.contains("npm install -g"), "{seen}");
    assert!(seen.contains("1:12 · ") && seen.contains("d details"), "{seen}");
    let bar = |seen: &str| seen.lines().find(|line| line.contains('━')).map(str::to_string).expect("a bar");
    screen.set_elapsed(Duration::from_millis(72_600));
    assert_ne!(bar(&seen), bar(&text(&mut screen, 120, 40)), "the bar moves");
    // It also fits a small window.
    let small = text(&mut screen, 62, 12);
    assert!(small.contains("1:12 · ") && small.contains('━'), "{small}");

    // No key ends the action or muster while it runs.
    assert!(press(&mut screen, KeyCode::Char('q')).is_none());
    assert!(press(&mut screen, KeyCode::Esc).is_none());
    assert!(screen.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)).is_none());
    assert!(matches!(screen.overlay, Overlay::Running { .. }));

    // The terminal retains command output through the inventory refresh.
    let result = done.recv_timeout(Duration::from_secs(60)).expect("the action reports");
    press(&mut screen, KeyCode::Char('d'));
    let details = text(&mut screen, 120, 40);
    assert!(
        details.contains("npm install -g @openai/codex@latest") && details.contains("changed 1 package"),
        "{details}"
    );
    press(&mut screen, KeyCode::Char('d'));
    assert!(!text(&mut screen, 120, 40).contains("changed 1 package"));
    session.complete(&mut screen, &plan, result, Duration::from_secs(75));
    let seen = text(&mut screen, 120, 40);
    assert!(
        seen.contains("Successfully updated") && seen.contains("0.166.0 → 0.173.0") && seen.contains("1 min 15 s"),
        "{seen}"
    );
    assert!(!seen.contains("changed 1 package"));
    press(&mut screen, KeyCode::Char('d'));
    assert!(text(&mut screen, 120, 40).contains("changed 1 package"));
    press(&mut screen, KeyCode::Esc);
    press(&mut screen, KeyCode::Enter);
    assert!(sys.ran().contains(&r"C:\Program Files\nodejs\npm.cmd install -g @openai/codex@latest".to_string()));
    let codex = screen.selected().expect("codex is still selected");
    assert_eq!((codex.installed.version.as_deref(), codex.status.word), (Some("0.173.0"), StatusWord::Current));
    assert!(matches!(screen.overlay, Overlay::None));
    sys.assert_clean();
}

#[test]
fn muster_s_own_update_runs_inside_the_screen() {
    let (sys, session, mut screen) = loaded_from(windows_with_muster());
    find(&mut screen, "muster");
    assert_eq!(selected_name(&screen), "muster");
    session.open_plan(&mut screen, Verb::Update);
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("muster self-update"), "{seen}");
    press(&mut screen, KeyCode::Char('d'));
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("Checks    Verifies SHA256SUMS and tests the new file before replacing."), "{seen}");
    assert!(seen.contains(r"Program   ~\.local\bin\muster.exe"), "{seen}");
    press(&mut screen, KeyCode::Char('d'));
    assert!(text(&mut screen, 120, 40).contains("Run update?"));
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else {
        panic!("yes hands the plan to the loop")
    };
    assert!(plan.asks_nothing(), "muster's own update asks nothing, so the screen stays open");
    let done = session.start(&mut screen, &plan);

    screen.set_elapsed(Duration::from_secs(3));
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains(" Update muster "), "{seen}");
    assert!(seen.contains("0:03 · ") && seen.contains("d details"), "{seen}");
    // The fake download can finish before the first frame.
    assert!(seen.contains('━') || seen.contains("100%"), "{seen}");

    let result = done.recv_timeout(Duration::from_secs(60)).expect("the action reports");
    session.complete(&mut screen, &plan, result, Duration::from_secs(4));
    let compact = text(&mut screen, 100, 28);
    assert!(compact.contains("Reopen Muster") && compact.contains("4 s"), "{compact}");
    press(&mut screen, KeyCode::Char('d'));
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("This window is still muster 0.1.3. Close it and open muster again."), "{seen}");
    assert!(seen.contains("muster: 0.1.3 to 0.2.0. Now current."), "{seen}");
    sys.assert_clean();
}

#[test]
fn a_failed_npm_update_shows_what_npm_said() {
    let (sys, session, mut screen) = loaded("windows");
    find(&mut screen, "droid");
    session.open_plan(&mut screen, Verb::Update);
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else {
        panic!("yes hands the plan to the loop")
    };
    let done = session.start(&mut screen, &plan);
    let result = done.recv_timeout(Duration::from_secs(60)).expect("the action reports");
    session.complete(&mut screen, &plan, result, Duration::from_secs(8));
    assert!(matches!(screen.overlay, Overlay::Result(_)));
    let compact = text(&mut screen, 60, 12);
    assert!(compact.contains("Command failed") && compact.contains("8 s"), "{compact}");
    press(&mut screen, KeyCode::Char('d'));
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("The command ended with exit code 1."), "{seen}");
    assert!(seen.contains("npm error code EPERM"), "{seen}");
    assert!(seen.contains("Droid is still 0.233.0 (update available)."), "{seen}");
    sys.assert_clean();
}

#[test]
fn a_removal_moves_the_file_aside_and_the_row_leaves_the_list() {
    let (sys, session, mut screen) = loaded("windows");
    find(&mut screen, "helm");
    assert!(matches!(press(&mut screen, KeyCode::Char('x')), Some(Request::Plan(Verb::Remove))));
    session.open_plan(&mut screen, Verb::Remove);
    let seen = text(&mut screen, 130, 40);
    assert!(seen.contains(r"Moves     ~\tools\helm.exe → restore folder"), "{seen}");
    assert!(seen.contains(" Remove Helm  3.14.0 ") && seen.contains("Move to restore?"), "{seen}");
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else {
        panic!("yes hands the plan to the loop")
    };
    let result = session.start(&mut screen, &plan).recv_timeout(Duration::from_secs(60)).unwrap();
    session.complete(&mut screen, &plan, result, Duration::from_secs(1));
    let summary = text(&mut screen, 80, 24);
    assert!(summary.contains("Saved for recovery") && !summary.contains("20261203-100000-helm"), "{summary}");
    assert!(!screen.items.iter().any(|item| item.name == "Helm"));
    assert_eq!(sys.text_of(r"C:\Users\sam\tools\helm.exe"), None);
    press(&mut screen, KeyCode::Char('r'));
    assert!(text(&mut screen, 100, 25).contains("muster restore 20261203-100000-helm"));
    assert!(press(&mut screen, KeyCode::Char('y')).is_none());
    press(&mut screen, KeyCode::Enter);
    assert!(text(&mut screen, 90, 20).contains("Restore original?"));
    text(&mut screen, 55, 10);
    assert!(press(&mut screen, KeyCode::Char('y')).is_none());
    text(&mut screen, 100, 25);
    assert_eq!(sys.text_of(r"C:\Users\sam\tools\helm.exe"), None);
    let Some(Request::Restore(entry)) = press(&mut screen, KeyCode::Char('y')) else { panic!("expected restore") };
    screen.overlay = Overlay::Result(Box::new(session.restore(&entry)));
    assert!(text(&mut screen, 80, 22).contains("Original copy restored"));
    assert!(sys.text_of(r"C:\Users\sam\tools\helm.exe").is_some());
    assert_eq!(session.restore(&entry).tone, muster::ui::result::Tone::Failure);
    press(&mut screen, KeyCode::Enter);
    assert!(matches!(screen.overlay, Overlay::None));
}

#[test]
fn a_leftover_is_deleted_inside_the_screen() {
    let path = r"C:\Users\sam\.local\bin\claude.exe.old.1796263646097.11992";
    let (sys, session, mut screen) = loaded("windows");
    find(&mut screen, "claude.exe.old");
    let seen = text(&mut screen, 200, 40);
    assert!(seen.contains("Old copy · 400 MB") && seen.contains("Permanent deletion"), "{seen}");
    press(&mut screen, KeyCode::Enter);
    assert!(text(&mut screen, 200, 40).contains("x  Remove   Delete permanently (400 MB)"));
    press(&mut screen, KeyCode::Enter);
    session.open_plan(&mut screen, Verb::Remove);
    let seen = text(&mut screen, 130, 40);
    assert!(seen.contains(" Delete claude.exe.old.1796263646097.11992 (400 MB) "), "{seen}");
    assert!(seen.contains(r"File      ~\.local\bin\claude.exe.old.1796263646097.11992"), "{seen}");
    assert!(seen.contains("Effect    Permanent delete (400 MB freed)") && seen.contains("Delete?"), "{seen}");
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else {
        panic!("yes hands the plan to the loop")
    };
    assert!(plan.asks_nothing(), "muster deletes the file itself, so the screen stays open");
    let done = session.start(&mut screen, &plan);
    let seen = text(&mut screen, 130, 40);
    assert!(seen.contains("Deleting ") && seen.contains("Wait for it to end."), "{seen}");
    let result = done.recv_timeout(std::time::Duration::from_secs(60)).expect("the action reports");
    let said = session.finish(&mut screen, result);
    assert!(
        said.starts_with("claude.exe.old.1796263646097.11992 was deleted. ") && said.ends_with(" freed."),
        "{said}"
    );
    assert!(!screen.items.iter().any(|item| item.paths.found == path), "the row leaves the list");
    assert!(!muster::system::exists(sys.as_ref(), path));
    assert!(muster::system::exists(sys.as_ref(), r"C:\Users\sam\.local\bin\claude.exe"));
}

#[test]
fn rows_muster_cannot_act_on_say_why() {
    let (sys, session, mut screen) = loaded("windows");
    let ran = sys.ran().len();
    let notice = |screen: &mut Screen, name: &str, verb: Verb| {
        find(screen, name);
        session.open_plan(screen, verb);
        let Overlay::Notice { title, text } = screen.overlay.clone() else {
            panic!("{name}: a notice, not a question")
        };
        let seen = self::text(screen, 120, 40);
        assert!(seen.contains("Press any key."), "{seen}");
        // Any key closes it and nothing was asked.
        assert!(press(screen, KeyCode::Char('y')).is_none());
        assert!(matches!(screen.overlay, Overlay::None));
        (title, text)
    };
    let (title, why) = notice(&mut screen, "birdtool", Verb::Remove);
    assert_eq!(title, "Remove birdtool");
    assert!(why.contains("does not act on files it has not identified"), "{why}");
    let (_, why) = notice(&mut screen, "kubectl", Verb::Update);
    assert!(why.contains("it is not identified"), "{why}");
    let (_, why) = notice(&mut screen, "npx", Verb::Remove);
    assert!(why.contains("managed by the Node.js installer"), "{why}");
    // A manual copy offers review, and still exposes the release link.
    find(&mut screen, "helm");
    session.open_plan(&mut screen, Verb::Update);
    assert!(matches!(screen.overlay, Overlay::AdoptHint { .. }));
    assert!(press(&mut screen, KeyCode::Char('y')).is_none());
    press(&mut screen, KeyCode::Char('d'));
    let Overlay::Notice { text: why, .. } = &screen.overlay else { panic!("details") };
    assert!(why.contains("See https://github.com/helm/helm/releases"), "{why}");
    press(&mut screen, KeyCode::Esc);
    // Current: nothing to update.
    let (_, why) = notice(&mut screen, "claude current", Verb::Update);
    assert!(why.contains("There is nothing to update."), "{why}");
    assert_eq!(sys.ran().len(), ran, "nothing was run");
}

#[test]
fn resize_and_scroll_cannot_confirm_an_invisible_plan() {
    let (_, session, mut screen) = loaded("windows");
    find(&mut screen, "helm");
    session.open_plan(&mut screen, Verb::Adopt);
    assert!(text(&mut screen, 55, 10).contains("needs a window"));
    assert!(press(&mut screen, KeyCode::Char('y')).is_none());
    assert!(matches!(screen.overlay, Overlay::Confirm(_)));
    let top = text(&mut screen, 60, 12);
    assert!(top.contains("scroll"), "{top}");
    assert!(press(&mut screen, KeyCode::Char('y')).is_none());
    press(&mut screen, KeyCode::End);
    let end = text(&mut screen, 60, 12);
    assert!(end.contains("--version 3") && end.contains("y yes"), "{end}");
    assert!(matches!(press(&mut screen, KeyCode::Char('y')), Some(Request::Run(_))));
    text(&mut screen, 59, 12);
    for key in ['a', 'h', 'x', 'u'] {
        assert!(press(&mut screen, KeyCode::Char(key)).is_none());
    }
}

#[test]
fn short_help_and_long_notices_can_be_read_to_the_end() {
    let (_, _, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Char('?'));
    assert!(text(&mut screen, 80, 24).contains("scroll"));
    press(&mut screen, KeyCode::PageDown);
    assert!(text(&mut screen, 80, 24).contains("kept at its version by you"));
    press(&mut screen, KeyCode::Esc);
    screen.overlay = Overlay::Notice { title: "Notes".into(), text: "text\n".repeat(40) + "final line" };
    text(&mut screen, 60, 12);
    press(&mut screen, KeyCode::End);
    assert!(text(&mut screen, 60, 12).contains("final line"));
}

#[test]
fn preparation_is_cancellable_and_adoption_waits_for_versions() {
    let (_, session, mut screen) = loaded("windows");
    find(&mut screen, "codex");
    let job = session.begin_plan(&mut screen, Verb::Update).unwrap();
    assert!(text(&mut screen, 80, 24).contains("esc cancel"));
    press(&mut screen, KeyCode::Esc);
    assert!(matches!(job.recv_timeout(Duration::from_secs(5)), Ok(Overlay::Confirm(_))));
    assert!(matches!(screen.overlay, Overlay::None));
    find(&mut screen, "helm");
    let index = screen.selected_index().unwrap();
    let latest = std::mem::replace(&mut screen.items[index].latest, muster::model::Latest::pending());
    session.open_plan(&mut screen, Verb::Adopt);
    assert!(matches!(screen.overlay, Overlay::Notice { .. }));
    screen.items[index].latest = latest;
    session.open_plan(&mut screen, Verb::Adopt);
    assert!(text(&mut screen, 110, 32).contains("crosses a major version"));
}

#[test]
fn after_an_action_refreshes_all_local_rows_and_keeps_wsl() {
    let (_, session, mut screen) = loaded("windows");
    let (_, _, linux) = loaded("linux-wsl");
    let remote = linux.items.len();
    screen.absorb(Msg::Wsl(WslRows { items: linux.items, notes: Vec::new() }));
    let mut companion = screen.items[0].clone();
    companion.id = "old companion".into();
    screen.items.push(companion);
    let id = screen.items.iter().find(|row| row.name == "Codex CLI" && row.system.wsl.is_none()).unwrap().id.clone();
    screen.select_id(&id);
    session.open_plan(&mut screen, Verb::Update);
    let Some(Request::Run(plan)) = press(&mut screen, KeyCode::Char('y')) else { panic!("a plan") };
    session.carry_out(&mut screen, &plan);
    assert!(!screen.items.iter().any(|row| row.id == "old companion"));
    assert_eq!(screen.items.iter().filter(|row| row.system.wsl.is_some()).count(), remote);
    assert_eq!(screen.selected().unwrap().id, id);
}

#[test]
fn wsl_rows_are_beside_the_windows_rows_and_are_read_only() {
    let (_, _, linux) = loaded("linux-wsl");
    let (_, mut session, mut screen) = loaded("windows");
    session.absorb(&mut screen, Msg::Wsl(WslRows { items: linux.items.clone(), notes: Vec::new() }));
    let narrow = text(&mut screen, 60, 18);
    assert!(narrow.contains("STATUS") && narrow.contains("update") && narrow.contains("WSL"), "{narrow}");
    find(&mut screen, "stale");
    assert!(text(&mut screen, 60, 18).contains("broken"));
    press(&mut screen, KeyCode::Esc);
    let seen = text(&mut screen, 150, 60);
    assert!(seen.contains("SYSTEM"), "two systems: the column is shown:\n{seen}");
    let claude: Vec<&str> =
        seen.lines().filter(|line| line.contains("Claude Code") && line.contains("2.1.33")).collect();
    assert_eq!(claude.len(), 2, "{seen}");
    assert!(claude[0].contains("windows") && claude[1].contains("wsl: Ubuntu-24.04"), "{claude:?}");

    find(&mut screen, "dsh");
    session.open_plan(&mut screen, Verb::Update);
    let Overlay::Notice { text: why, .. } = &screen.overlay else { panic!("a notice") };
    assert_eq!(
        why,
        "This row is in wsl: Ubuntu-24.04. From here it can only be read. Run muster inside that system to update it."
    );
}

#[test]
fn the_list_is_shown_at_once_and_filled_in_as_readings_arrive() {
    let sys = Arc::new(fixture("windows"));
    let catalog = Arc::new(Catalog::built_in());
    let dirs = Dirs::read(sys.as_ref());
    let found = probe::probe(sys.as_ref(), &catalog, &dirs);
    let mut screen = Screen::new(false, false);
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("Reading the folders on PATH..."), "{seen}");
    assert!(seen.contains("0 rows so far, reading the folders on PATH..."), "{seen}");

    let readings = found.version_jobs.len() + found.latest_jobs.len();
    let events = checks::start(sys.clone(), catalog.clone(), &found, Options::default());
    screen.absorb(Msg::Scan {
        catalog,
        system: found.system.clone(),
        items: found.items.clone(),
        notes: found.notes.clone(),
        readings,
        home: Dirs::read(sys.as_ref()).home,
    });
    // Before any reading: the rows are there, versions read from files are
    // there, the rest is marked as still to come, and nothing is counted.
    let seen = text(&mut screen, 120, 40);
    let codex = seen.lines().find(|line| line.contains("Codex CLI")).expect("codex");
    assert!(codex.contains("0.166.0") && codex.contains("..."), "{codex}");
    assert!(seen.contains(&format!("23 rows so far, {readings} versions still to come...")), "{seen}");
    assert!(!seen.contains("current"), "{seen}");

    for event in events {
        screen.absorb(Msg::Reading(event));
    }
    screen.absorb(Msg::Closed);
    assert_eq!(screen.loading(), None);
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("23 items   8 updates"), "{seen}");
}

#[test]
fn notes_and_help_open_and_close() {
    let (_, _, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Char('n'));
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains(" Notes ") && seen.contains("1 folder on PATH does not exist"), "{seen}");
    press(&mut screen, KeyCode::Char('q'));
    assert!(matches!(screen.overlay, Overlay::None), "a key closes the notes and does not quit");
    press(&mut screen, KeyCode::Char('?'));
    let seen = text(&mut screen, 120, 44);
    assert!(seen.contains(" Help ") && seen.contains("Nothing changes without your yes."), "{seen}");
    press(&mut screen, KeyCode::Esc);
    assert!(matches!(press(&mut screen, KeyCode::Char('q')), Some(Request::Quit)));
    assert!(matches!(press(&mut screen, KeyCode::Char('r')), Some(Request::Refresh)));
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    press(&mut screen, KeyCode::Char('/'));
    assert!(matches!(screen.on_key(ctrl_c), Some(Request::Quit)), "ctrl-c quits from anywhere");
}

/// The cell where this text starts, in a drawn screen.
fn cell_at<'a>(buffer: &'a Buffer, wanted: &str) -> &'a ratatui::buffer::Cell {
    let area = buffer.area;
    for y in 0..area.height {
        let line: Vec<&str> = (0..area.width).map(|x| buffer[(x, y)].symbol()).collect();
        let text: String = line.concat();
        if let Some(at) = text.find(wanted) {
            let x = text[..at].chars().count() as u16;
            return &buffer[(x, y)];
        }
    }
    panic!("{wanted:?} is not on the screen")
}

#[test]
fn normal_states_are_quiet_and_only_what_needs_the_user_is_coloured() {
    let (_, _, mut screen) = loaded("windows");
    let dark = Theme { depth: Depth::Full, ground: Ground::Dark };
    let buffer = drawn(&mut screen, &dark, 130, 44);
    let (ink, second, muted) =
        (Color::Rgb(0xee, 0xf5, 0xf6), Color::Rgb(0xcf, 0xde, 0xe2), Color::Rgb(0xa0, 0xb4, 0xbd));
    let (mint, ask, base) = (Color::Rgb(0x79, 0xdf, 0xca), Color::Rgb(0xff, 0xcf, 0x81), Color::Rgb(0x10, 0x17, 0x1c));
    // Update text stands out without a block of extra colour. A row with no
    // version says nothing at all.
    let current = cell_at(&buffer, "current      itself");
    assert_eq!(current.fg, second);
    let behind = cell_at(&buffer, "update       npm");
    assert_eq!((behind.fg, behind.bg), (ask, base));
    let rows: String = (0..40).flat_map(|y| (0..130).map(move |x| (x, y))).map(|at| buffer[at].symbol()).collect();
    assert!(!rows.contains("no version"), "only the summary on the last lines counts them");
    assert_eq!(cell_at(&buffer, "16 MB").fg, muted);
    // Mint is spent on the open row: its mark, its tab and the rule under it.
    let mark = cell_at(&buffer, "■ Antigravity");
    assert_eq!((mark.fg, mark.bg), (mint, Color::Rgb(0x19, 0x3c, 0x3e)));
    let tab = cell_at(&buffer, " Antigravity   agent on");
    assert_eq!((tab.fg, tab.bg), (Color::Rgb(0x10, 0x17, 0x1c), mint));
    // The tab is square: no slanted edge after it, and the space after it is
    // not mint.
    let after = cell_at(&buffer, "  agent on windows");
    assert_ne!(after.bg, mint);
    assert!(!buffer.content().iter().any(|cell| cell.symbol() == "◣"), "the tab has no slanted edge");
    // Keys and the name of the program are ink, not mint.
    assert_eq!(cell_at(&buffer, "muster").fg, ink);
    assert_eq!(cell_at(&buffer, "q quit").fg, ink);
    assert_eq!(cell_at(&buffer, "AGENTS").fg, muted);
    // The counts at the bottom: only the one that needs the user is coloured.
    assert_eq!(cell_at(&buffer, "8 updates").fg, ask);
    assert_eq!(cell_at(&buffer, "23 items").fg, second);
    assert_eq!(cell_at(&buffer, "■ Ready").fg, mint);

    // On the light theme mint is a fill only: its lines are teal.
    let light = drawn(&mut screen, &Theme { depth: Depth::Full, ground: Ground::Light }, 130, 44);
    let tab = cell_at(&light, " Antigravity   agent on");
    assert_eq!((tab.fg, tab.bg), (Color::Rgb(0x10, 0x17, 0x1c), mint));
    assert_eq!(cell_at(&light, "■ Antigravity").fg, Color::Rgb(0x11, 0x6c, 0x60));
    assert_eq!(cell_at(&light, "update       npm").fg, Color::Rgb(0x80, 0x4b, 0x08));
}

#[test]
fn a_wide_window_lists_the_groups_and_puts_the_record_beside_the_list() {
    let (_, _, mut screen) = loaded("windows");
    let seen = text(&mut screen, 200, 40);
    let lines: Vec<&str> = seen.lines().collect();
    // The sidebar: each group with its count, and what needs the user in it.
    assert!(lines[2].starts_with("  GROUPS"), "{seen}");
    // One rule runs under the names of the groups, the columns and the tab,
    // and meets the uprights in a cross.
    assert!(lines[3].starts_with("───") && lines[3].matches('┼').count() == 2, "{seen}");
    assert!(lines[1].matches('┬').count() == 2 && lines[37].matches('┴').count() == 2, "{seen}");
    let side: String = lines[4].chars().take(27).collect();
    assert!(side.starts_with("> Agents") && side.trim_end().ends_with('6'), "{seen}");
    assert!(side.contains('!') && lines[5].trim_start().starts_with("Programs"), "{seen}");
    // The views and the notes are under the groups.
    assert!(seen.contains("  VIEWS") && seen.contains("  All                  23"), "{seen}");
    assert!(seen.contains("! Needs attention     8"), "{seen}");
    assert!(seen.contains("  n Notes               3"), "{seen}");
    assert!(!seen.contains("! toggles") && !seen.contains("n shows them"), "{seen}");
    assert!(seen.contains("  Managed elsewhere") && seen.contains("  Unknown programs"), "{seen}");
    assert!(!seen.contains("SYSTEMS"), "one system needs no list of systems:\n{seen}");
    // The list is in the middle and the record is beside it, not under it.
    let head = lines[2];
    assert!(
        head.contains("NAME") && head.contains("STATUS") && head.contains(" Antigravity   agent on windows"),
        "{head}"
    );
    assert!(head.find("NAME") < head.find(" Antigravity "), "{head}");
    let codex =
        lines.iter().find(|line| line.contains("Codex CLI") && line.contains("0.173.0")).expect("the codex row");
    assert!(codex.contains('│'), "the record has an edge:\n{codex}");
    // Beside the list the record does not repeat its fields as evidence, and
    // its tab says where the evidence is.
    assert!(!seen.contains("ACTIONS ──") && !seen.contains("EVIDENCE") && !seen.contains("□ found: "), "{seen}");
    assert!(head.trim_end().ends_with("enter for details"), "{head}");

    // Tab goes to the first row of the next group, and round to the first.
    assert!(press(&mut screen, KeyCode::Tab).is_none());
    assert_eq!(selected_name(&screen), "GitHub CLI");
    let seen = text(&mut screen, 200, 40);
    assert!(seen.lines().any(|line| line.starts_with("> Programs")), "{seen}");
    press(&mut screen, KeyCode::BackTab);
    assert_eq!(selected_name(&screen), "Antigravity");
    press(&mut screen, KeyCode::BackTab);
    assert_eq!(selected_name(&screen), "birdtool", "before the first group comes the last one that is listed");
    press(&mut screen, KeyCode::Tab);
    assert_eq!(selected_name(&screen), "Antigravity");
}

#[test]
fn a_reading_that_stopped_is_a_bar_on_the_rows_line_and_the_question_is_a_dashed_box() {
    let mut sys = fixture("windows");
    sys.go_offline();
    let sys = Arc::new(sys);
    let mut session = Session::new(sys.clone(), false, false);
    let mut screen = Screen::new(false, false);
    let inbox = session.load();
    while let Ok(msg) = inbox.recv_timeout(Duration::from_secs(60)) {
        session.absorb(&mut screen, msg);
    }
    find(&mut screen, "codex");
    press(&mut screen, KeyCode::Enter);
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("■ installed version: 0.166.0"), "{seen}");
    assert!(seen.contains("━ latest version: not checked, offline"), "{seen}");
    let buffer = drawn(&mut screen, &Theme { depth: Depth::Full, ground: Ground::Dark }, 120, 40);
    let stopped = cell_at(&buffer, "latest version: not checked");
    assert_eq!((stopped.fg, stopped.bg), (Color::Rgb(0xff, 0xcf, 0x81), Color::Rgb(0x38, 0x2c, 0x1c)));

    // The confirmation waits for an answer: its edge is dashed.
    let (_, session, mut screen) = loaded("windows");
    find(&mut screen, "codex");
    session.open_plan(&mut screen, Verb::Update);
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("┌ Update Codex CLI  0.166.0 → 0.173.0 ╌╌"), "{seen}");
    assert!(seen.contains("└╌ Run update?  y yes  n no  d details ╌"), "{seen}");
    // A notice does not wait: its edge is solid.
    assert!(press(&mut screen, KeyCode::Char('n')).is_none());
    find(&mut screen, "helm");
    session.open_plan(&mut screen, Verb::Update);
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("┌ Update Helm ──") && !seen.contains('╌'), "{seen}");
}

fn theme_of(vars: &[(&str, &str)], windows: bool) -> Theme {
    Theme::detect(|name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string()), windows)
}

#[test]
fn the_theme_is_chosen_from_the_environment() {
    let full = Theme { depth: Depth::Full, ground: Ground::Dark };
    assert_eq!(theme_of(&[("COLORTERM", "truecolor"), ("TERM", "xterm-256color")], false), full);
    assert_eq!(theme_of(&[("WT_SESSION", "1"), ("TERM", "xterm-256color")], false), full);
    assert_eq!(theme_of(&[], true), full, "the Windows console draws 24-bit colour");
    assert_eq!(theme_of(&[("TERM", "xterm-256color")], false).depth, Depth::Indexed);
    assert_eq!(theme_of(&[("TERM", "xterm")], false).depth, Depth::Sixteen);
    assert_eq!(theme_of(&[], false).depth, Depth::Sixteen);
    assert_eq!(theme_of(&[("TERM", "dumb")], false).depth, Depth::None);
    assert_eq!(theme_of(&[("NO_COLOR", "1"), ("COLORTERM", "truecolor")], true).depth, Depth::None);
    assert_eq!(
        theme_of(&[("NO_COLOR", ""), ("COLORTERM", "truecolor")], false).depth,
        Depth::Full,
        "an empty NO_COLOR is not set"
    );
    assert_eq!(theme_of(&[("COLORFGBG", "0;15")], false).ground, Ground::Light);
    assert_eq!(theme_of(&[("COLORFGBG", "15;0")], false).ground, Ground::Dark);
    assert_eq!(theme_of(&[("COLORFGBG", "0;15"), ("MUSTER_THEME", "dark")], false).ground, Ground::Dark);
    assert_eq!(theme_of(&[("MUSTER_THEME", "light")], false).ground, Ground::Light);
}

#[test]
fn each_colour_depth_uses_only_its_own_colours() {
    let (_, session, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Down);
    let mut screens = vec![screen.clone()];
    let mut asking = screen.clone();
    find(&mut asking, "codex");
    session.open_plan(&mut asking, Verb::Update);
    screens.push(asking);
    let mut attention = screen.clone();
    press(&mut attention, KeyCode::Char('!'));
    screens.push(attention);

    for screen in &mut screens {
        let colours = |screen: &mut Screen, theme: Theme| -> Vec<Color> {
            drawn(screen, &theme, 120, 40).content.iter().flat_map(|cell| [cell.fg, cell.bg]).collect()
        };
        // No colour at all.
        let none = colours(screen, PLAIN);
        assert!(none.iter().all(|colour| *colour == Color::Reset), "NO_COLOR must print no colour");

        // 24-bit: the palette of the design reference.
        let full = colours(screen, Theme { depth: Depth::Full, ground: Ground::Dark });
        assert!(full.iter().all(|colour| matches!(colour, Color::Rgb(..) | Color::Reset)));
        for wanted in [Color::Rgb(0x10, 0x17, 0x1c), Color::Rgb(0xee, 0xf5, 0xf6), Color::Rgb(0xff, 0xcf, 0x81)] {
            assert!(full.contains(&wanted), "{wanted:?} is not used");
        }
        // A modal dims the previous selection to keep focus on the decision.
        assert_eq!(full.contains(&Color::Rgb(0x79, 0xdf, 0xca)), matches!(screen.overlay, Overlay::None));
        let light = colours(screen, Theme { depth: Depth::Full, ground: Ground::Light });
        assert!(light.contains(&Color::Rgb(0xf4, 0xf8, 0xf8)) && light.contains(&Color::Rgb(0x10, 0x17, 0x1c)));
        assert!(!light.contains(&Color::Rgb(0xee, 0xf5, 0xf6)), "no near-white text on the light background");

        // 256 colours: indexes only.
        let indexed = colours(screen, Theme { depth: Depth::Indexed, ground: Ground::Dark });
        assert!(indexed.iter().all(|colour| matches!(colour, Color::Indexed(_) | Color::Reset)));
        assert!(indexed.iter().any(|colour| matches!(colour, Color::Indexed(_))));

        // 16 colours: the terminal's named colours, and its own background.
        let sixteen = colours(screen, Theme { depth: Depth::Sixteen, ground: Ground::Dark });
        assert!(!sixteen.iter().any(|colour| matches!(colour, Color::Rgb(..) | Color::Indexed(_))));
        assert!(sixteen.contains(&Color::Yellow) && sixteen.contains(&Color::DarkGray));
    }
    let sixteen = drawn(&mut screens[0], &Theme { depth: Depth::Sixteen, ground: Ground::Dark }, 120, 40);
    assert!(!sixteen.content.iter().any(|cell| cell.fg == Color::Green), "a normal state has no colour of its own");
    assert!(sixteen.content.iter().any(|cell| cell.fg == Color::LightCyan), "the accent marks the open row");
}

#[test]
fn every_window_size_is_drawn() {
    let (_, session, screen) = loaded("windows");
    let mut screens = vec![screen.clone()];
    let mut next = screen.clone();
    press(&mut next, KeyCode::Char('m'));
    press(&mut next, KeyCode::End);
    screens.push(next.clone());
    press(&mut next, KeyCode::Enter);
    screens.push(next);
    for key in ['?', 'n', '/'] {
        let mut next = screen.clone();
        press(&mut next, KeyCode::Char(key));
        screens.push(next);
    }
    let mut asking = screen.clone();
    find(&mut asking, "codex");
    session.open_plan(&mut asking, Verb::Update);
    screens.push(asking);
    screens.push(Screen::new(true, true));
    // Only what needs the user, with and without a filter, and with nothing
    // that needs the user.
    let mut attention = screen.clone();
    press(&mut attention, KeyCode::Char('!'));
    screens.push(attention.clone());
    press(&mut attention, KeyCode::Char('/'));
    type_text(&mut attention, "npm");
    press(&mut attention, KeyCode::Enter);
    screens.push(attention);
    let mut calm = screen.clone();
    calm.items.retain(|item| !needs_attention(item));
    press(&mut calm, KeyCode::Char('!'));
    screens.push(calm);
    // The detail scrolled in place, and scrolled to its end when expanded.
    let mut scrolled = screen.clone();
    for _ in 0..40 {
        press(&mut scrolled, KeyCode::Char('J'));
    }
    screens.push(scrolled.clone());
    press(&mut scrolled, KeyCode::Enter);
    press(&mut scrolled, KeyCode::End);
    screens.push(scrolled);
    // The chooser of a manager, with mise's shims not on PATH yet, and the
    // confirmation of mise's plan, which puts them there.
    let (_, choosing_session, mut choosing) = loaded_from(windows_with_mise(false));
    find(&mut choosing, "helm");
    choosing_session.open_plan(&mut choosing, Verb::Adopt);
    assert!(matches!(choosing.overlay, Overlay::Choose { .. }), "{:?}", choosing.overlay);
    screens.push(choosing.clone());
    press(&mut choosing, KeyCode::Char('2'));
    assert!(matches!(&choosing.overlay, Overlay::Confirm(plan) if plan.path_setup.is_some()), "{:?}", choosing.overlay);
    screens.push(choosing);
    // A notice that says only why an action cannot run.
    let mut blocked = screen.clone();
    find(&mut blocked, "claude agent");
    session.open_plan(&mut blocked, Verb::Update);
    assert!(matches!(blocked.overlay, Overlay::Notice { .. }), "{:?}", blocked.overlay);
    screens.push(blocked);

    let themes = [
        Theme { depth: Depth::Full, ground: Ground::Dark },
        Theme { depth: Depth::Full, ground: Ground::Light },
        Theme { depth: Depth::Indexed, ground: Ground::Dark },
        Theme { depth: Depth::Sixteen, ground: Ground::Dark },
        PLAIN,
    ];
    for theme in &themes {
        for screen in &mut screens {
            for width in [1, 2, 9, 30, 59, 60, 61, 79, 80, 100, 132, 250] {
                for height in [1, 2, 5, 11, 12, 13, 14, 15, 16, 17, 24, 40, 70] {
                    let buffer = drawn(screen, theme, width, height);
                    if theme.depth == Depth::None {
                        assert!(
                            buffer.content.iter().all(|cell| cell.fg == Color::Reset && cell.bg == Color::Reset),
                            "NO_COLOR must print no colour at {width} by {height}"
                        );
                    }
                }
            }
        }
    }
    let small = text(&mut screens[0], 50, 10);
    assert!(small.contains("muster needs a window of at least 60 by 12."), "{small}");
}

#[test]
fn bang_lists_only_what_needs_attention_and_esc_takes_back_the_filter_first() {
    let (_, _, mut screen) = loaded("windows");
    let all = screen.visible().len();
    assert!(press(&mut screen, KeyCode::Char('!')).is_none());
    assert!(screen.attention_only);
    let visible = screen.visible();
    assert_eq!(visible.len(), 8, "the eight rows with an update");
    assert!(visible.iter().all(|&index| needs_attention(&screen.items[index])));
    let seen = text(&mut screen, 130, 48);
    assert!(seen.lines().next().is_some_and(|line| line.contains("attention only  (esc clears)")), "{seen}");
    assert!(seen.contains("! all") && !seen.contains("Claude Code") && !seen.contains("kubectl"), "{seen}");

    // The filter narrows the view further.
    press(&mut screen, KeyCode::Char('/'));
    type_text(&mut screen, "npm");
    press(&mut screen, KeyCode::Enter);
    let narrowed = screen.visible();
    assert!(!narrowed.is_empty() && narrowed.len() < 8, "{narrowed:?}");
    assert!(narrowed.iter().all(|&index| needs_attention(&screen.items[index])));
    assert_eq!(selected_name(&screen), "Codex CLI");
    let header = text(&mut screen, 130, 48).lines().next().unwrap_or_default().to_string();
    assert!(header.contains("attention only") && header.contains("filter: npm"), "{header}");

    // Esc takes back the filter, then the view.
    press(&mut screen, KeyCode::Esc);
    assert!(screen.filter.is_empty() && screen.attention_only);
    assert_eq!(screen.visible().len(), 8);
    press(&mut screen, KeyCode::Esc);
    assert!(!screen.attention_only);
    assert_eq!(screen.visible().len(), all);

    // ! leaves the expanded detail and toggles back.
    press(&mut screen, KeyCode::Enter);
    assert!(screen.expanded);
    press(&mut screen, KeyCode::Char('!'));
    assert!(screen.attention_only && !screen.expanded);
    press(&mut screen, KeyCode::Char('!'));
    assert!(!screen.attention_only);
}

#[test]
fn with_nothing_to_attend_to_the_view_says_so_in_a_dashed_box() {
    let (_, _, mut screen) = loaded("windows");
    screen.items.retain(|item| !needs_attention(item));
    press(&mut screen, KeyCode::Char('!'));
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("Nothing needs attention. Press ! or esc to show all rows."), "{seen}");
    assert!(seen.contains("┌╌╌"), "{seen}");
    press(&mut screen, KeyCode::Esc);
    assert!(!screen.attention_only && !screen.visible().is_empty());
}

#[test]
fn brackets_jump_between_the_rows_that_need_attention() {
    let (_, _, mut screen) = loaded("windows");
    assert_eq!(selected_name(&screen), "Antigravity");
    press(&mut screen, KeyCode::Char(']'));
    assert_eq!(selected_name(&screen), "Codex CLI", "Claude Code is current and is passed over");
    press(&mut screen, KeyCode::Char(']'));
    assert_eq!(selected_name(&screen), "Droid");
    press(&mut screen, KeyCode::Char('['));
    assert_eq!(selected_name(&screen), "Codex CLI");
    // Before the first comes the last, and after the last the first.
    press(&mut screen, KeyCode::Home);
    press(&mut screen, KeyCode::Char('['));
    assert_eq!(selected_name(&screen), "yt-dlp");
    press(&mut screen, KeyCode::Char(']'));
    assert_eq!(selected_name(&screen), "Antigravity");

    // With no such row the selection stays and a line says why.
    screen.items.retain(|item| !needs_attention(item));
    press(&mut screen, KeyCode::Home);
    let before = selected_name(&screen);
    press(&mut screen, KeyCode::Char(']'));
    assert_eq!(selected_name(&screen), before);
    assert_eq!(screen.message.as_deref(), Some("No visible row needs attention."));
    assert!(text(&mut screen, 120, 40).contains("No visible row needs attention."));
}

#[test]
fn a_digit_jumps_to_the_group_at_that_place_in_the_sidebar() {
    let (_, _, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Char('2'));
    assert_eq!(selected_name(&screen), "GitHub CLI");
    press(&mut screen, KeyCode::Char('4'));
    assert!(selected_name(&screen).starts_with("agy.exe"), "{}", selected_name(&screen));
    press(&mut screen, KeyCode::Char('1'));
    assert_eq!(selected_name(&screen), "Antigravity");
    // The sixth group is only counted: the digit lists it and goes to it.
    assert!(!screen.show_managed);
    let managed = screen.groups()[5].clone();
    press(&mut screen, KeyCode::Char('6'));
    assert!(screen.show_managed);
    assert_eq!(screen.selected_index(), Some(managed.rows[0]));
    // A place with no group changes nothing.
    press(&mut screen, KeyCode::Char('1'));
    press(&mut screen, KeyCode::Char('7'));
    assert_eq!(selected_name(&screen), "Antigravity");
}

#[test]
fn short_previews_fit_and_expanded_details_scroll() {
    let (_, _, mut screen) = loaded("windows");
    let seen = text(&mut screen, 130, 24);
    assert!(seen.contains("enter for details") && !seen.contains("AppData"), "{seen}");
    assert!(seen.contains("1.5.23 → 1.5.24"), "{seen}");

    // Expanded, the page keys, home and end move the detail.
    find(&mut screen, "codex");
    press(&mut screen, KeyCode::Enter);
    press(&mut screen, KeyCode::End);
    let seen = text(&mut screen, 120, 20);
    assert!(screen.detail_top > 0, "{seen}");
    let tab = seen.lines().find(|line| line.starts_with(" Codex CLI ")).expect("the tab").to_string();
    assert!(tab.contains(" of ") && !tab.contains("enter"), "{tab}");
    press(&mut screen, KeyCode::Home);
    assert_eq!(screen.detail_top, 0);
    press(&mut screen, KeyCode::PageDown);
    assert!(screen.detail_top > 1);
}

#[test]
fn a_narrow_keys_line_keeps_the_main_actions_in_both_views() {
    let (_, _, mut screen) = loaded_from(linux_with_sdkman());
    find(&mut screen, "Gradle");
    for toggle in ["enter detail", "enter list"] {
        let seen = text(&mut screen, 60, 12);
        let keys = seen.lines().last().unwrap();
        for key in [toggle, "u update", "x remove", "? help", "q quit"] {
            assert!(keys.contains(key), "{key:?} missing from {keys:?}");
        }
        assert!(!keys.contains("h hold"), "{keys}");
        press(&mut screen, KeyCode::Enter);
    }
}

#[test]
fn the_keys_line_follows_the_selected_row() {
    let (_, session, mut screen) = loaded("windows");
    find(&mut screen, "github");
    session.toggle_hold(&mut screen);
    press(&mut screen, KeyCode::Esc);
    find(&mut screen, "github");
    assert!(screen.selected().is_some_and(|item| item.is_held()));
    let seen = text(&mut screen, 130, 48);
    let keys = seen.lines().rfind(|line| !line.is_empty()).unwrap_or_default().to_string();
    assert!(keys.contains("h unhold") && !keys.contains("u update"), "{keys}");

    // Unavailable actions do not take space from the usable keys.
    let dark = Theme { depth: Depth::Full, ground: Ground::Dark };
    let buffer = drawn(&mut screen, &dark, 130, 48);
    let ink = Color::Rgb(0xee, 0xf5, 0xf6);
    assert_eq!(cell_at(&buffer, "h unhold").fg, ink);
    assert_eq!(cell_at(&buffer, "q quit").fg, ink);

    // The view of what needs the user is named on its key while it is on.
    press(&mut screen, KeyCode::Esc);
    press(&mut screen, KeyCode::Char('!'));
    let buffer = drawn(&mut screen, &dark, 130, 48);
    assert_eq!(cell_at(&buffer, "! all").fg, Color::Rgb(0xff, 0xcf, 0x81));
    // While the filter is typed the line says how many rows match.
    press(&mut screen, KeyCode::Esc);
    press(&mut screen, KeyCode::Char('/'));
    type_text(&mut screen, "codex");
    assert!(text(&mut screen, 120, 40).contains("1 match   enter keeps it   esc clears it"));
}

#[test]
fn the_help_is_a_key_to_the_colours() {
    let (_, _, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Char('?'));
    let seen = text(&mut screen, 120, 44);
    for part in
        ["KEYS", "STATUS", "1–7", "jump to a group", "]  [", "scroll the detail", "tab  shift+tab", "list managed"]
    {
        assert!(seen.contains(part), "{part:?} is not in the help:\n{seen}");
    }
    // The words are the ones the list shows, and a row with no version has none.
    for word in ["not checked", "cannot tell", "broken", "held"] {
        assert!(seen.contains(word), "{word:?} is not in the help:\n{seen}");
    }
    let panel: String = seen.lines().filter(|line| line.contains('│')).collect::<Vec<_>>().join("\n");
    assert!(!panel.contains("no version") && !panel.contains("update available"), "{panel}");
    let dark = Theme { depth: Depth::Full, ground: Ground::Dark };
    let buffer = drawn(&mut screen, &dark, 120, 44);
    let word = cell_at(&buffer, "update            a newer");
    assert_eq!((word.fg, word.bg), (Color::Rgb(0xff, 0xcf, 0x81), Color::Rgb(0x15, 0x20, 0x27)));
    assert_eq!(cell_at(&buffer, "current           matches").fg, Color::Rgb(0xcf, 0xde, 0xe2));
    // The panel is only as wide as its text needs.
    let top = seen.lines().find(|line| line.contains(" Help ")).expect("the top edge");
    let edge: String = top.chars().skip_while(|letter| *letter != '┌').collect();
    let wide = edge.chars().position(|letter| letter == '┐').expect("the corner") + 1;
    assert!((52..=92).contains(&wide) && wide < 116, "{top}");
}

/// The screen of the Windows machine with winget and mise, Helm selected and
/// the chooser of a manager open.
fn choosing(shims_on_path: bool) -> (Arc<FakeSystem>, Session, Screen) {
    let (sys, session, mut screen) = loaded_from(windows_with_mise(shims_on_path));
    find(&mut screen, "helm");
    assert!(matches!(press(&mut screen, KeyCode::Char('a')), Some(Request::Plan(Verb::Adopt))));
    session.open_plan(&mut screen, Verb::Adopt);
    (sys, session, screen)
}

#[test]
fn with_two_managers_a_opens_a_chooser_and_a_number_picks_one() {
    let (sys, _, mut screen) = choosing(true);
    let Overlay::Choose { title, choices } = &screen.overlay else { panic!("a chooser: {:?}", screen.overlay) };
    assert_eq!(title, "Adopt Helm");
    assert_eq!(choices.len(), 2);
    let seen = text(&mut screen, 120, 40);
    for part in [
        " Adopt Helm ",
        "1  winget — official Windows manager (UAC prompt)",
        "   winget install --id Helm.Helm --exact",
        "2  mise — user-scope, no UAC, version pinning",
        "   mise use --global helm@latest",
        " Press 1–2 to choose, esc to cancel. ",
    ] {
        assert!(seen.contains(part), "{part:?} is not in:\n{seen}");
    }
    assert!(!seen.contains("blocked"), "{seen}");
    // The chooser is a solid panel; the confirmation after it is the gate.
    assert!(seen.contains("┌ Adopt Helm "), "{seen}");

    // Another key keeps it open; a number past the last does too.
    for key in [KeyCode::Char('x'), KeyCode::Char('3'), KeyCode::Enter, KeyCode::Char('y')] {
        assert!(press(&mut screen, key).is_none());
        assert!(matches!(screen.overlay, Overlay::Choose { .. }), "{key:?}: {:?}", screen.overlay);
    }

    // 1 is winget: its plan waits for a yes, and runs on the terminal.
    let mut first = screen.clone();
    assert!(press(&mut first, KeyCode::Char('1')).is_none());
    let Overlay::Confirm(plan) = &first.overlay else { panic!("a confirmation: {:?}", first.overlay) };
    assert_eq!(plan.action.short_command().as_deref(), Some("winget install --id Helm.Helm --exact"));
    assert!(!plan.asks_nothing());
    assert!(!plan.changes.iter().any(|change| change.contains("To use mise instead")), "{:?}", plan.changes);
    let seen = text(&mut first, 120, 40);
    assert!(seen.contains(" Adopt Helm  3.14.0 ") && seen.contains("Adopt?"), "{seen}");
    assert!(seen.contains("Note      Windows may prompt for admin (UAC)."), "{seen}");
    assert!(seen.contains(r"Moves     ~\tools\helm.exe → restore folder (after verify)"), "{seen}");
    assert!(seen.contains("Undo      muster restore, then winget uninstall --id Helm.Helm --exact"), "{seen}");
    let Some(Request::Run(run)) = press(&mut first, KeyCode::Char('y')) else { panic!("y runs it") };
    assert_eq!(run.action.command[1], "install");

    // 2 is mise: it asks nothing, so the screen would stay open.
    let mut second = screen.clone();
    press(&mut second, KeyCode::Char('2'));
    let Overlay::Confirm(plan) = &second.overlay else { panic!("a confirmation: {:?}", second.overlay) };
    assert_eq!(plan.action.short_command().as_deref(), Some("mise use --global helm@latest"));
    assert!(plan.asks_nothing());

    // Esc, q and n close it, and nothing was changed.
    for key in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('n')] {
        let mut closed = screen.clone();
        assert!(press(&mut closed, key).is_none(), "{key:?} does not quit");
        assert!(matches!(closed.overlay, Overlay::None), "{key:?}");
        assert_eq!(closed.message.as_deref(), Some("Nothing was changed."));
    }
    assert!(!sys.ran().iter().any(|line| line.contains(" install ") || line.contains(" use ")), "{:?}", sys.ran());
}

#[test]
fn without_the_shims_on_path_mise_s_choice_says_it_adds_them() {
    let (sys, _, mut screen) = choosing(false);
    let seen = text(&mut screen, 120, 40);
    assert!(!seen.contains("blocked"), "{seen}");
    press(&mut screen, KeyCode::Char('2'));
    let Overlay::Confirm(plan) = &screen.overlay else { panic!("a confirmation: {:?}", screen.overlay) };
    assert_eq!(plan.path_setup.as_deref(), Some("your Windows user PATH"));
    let seen = text(&mut screen, 120, 40);
    for part in [
        " Adopt Helm  3.14.0 ",
        "Command   mise use --global helm@latest",
        "PATH      Adds mise shims to your Windows user PATH",
        r"Moves     ~\tools\helm.exe → restore folder (after verify)",
        "Undo      muster restore, then mise unuse --global helm",
        "Warning   This crosses a major version (3.14.0 to 4.3.2).",
        "Adopt?  y yes  n no",
    ] {
        assert!(seen.contains(part), "{part:?} is not in:\n{seen}");
    }
    assert!(!seen.contains("UAC"), "mise needs no administrator: {seen}");
    assert!(sys.user_path().is_empty(), "nothing is changed before the yes");
}

#[test]
fn a_blocked_choice_is_marked_and_picking_it_says_only_why() {
    let mut sys = windows_with_mise(true);
    sys.add_read_only(r"C:\Users\sam\tools");
    let (_, session, mut screen) = loaded_from(sys);
    find(&mut screen, "helm");
    session.open_plan(&mut screen, Verb::Adopt);
    let seen = text(&mut screen, 120, 40);
    assert!(seen.contains("(blocked: You cannot write to"), "{seen}");
    press(&mut screen, KeyCode::Char('2'));
    let Overlay::Notice { title, text: why } = &screen.overlay else { panic!("a notice: {:?}", screen.overlay) };
    assert_eq!(title, "Adopt Helm");
    // Only the reason, with the home folder as ~: no command and no changes
    // that would not happen.
    assert_eq!(
        why,
        r"You cannot write to ~\tools, so muster could not move the hand copy aside. muster does not ask for more rights."
    );
}

#[test]
fn a_blocked_update_says_only_why() {
    let (_, session, mut screen) = loaded("windows");
    find(&mut screen, "claude agent");
    session.open_plan(&mut screen, Verb::Update);
    let Overlay::Notice { title, text } = &screen.overlay else { panic!("a notice: {:?}", screen.overlay) };
    assert_eq!(title, "Update Claude Code");
    assert_eq!(text, "Claude Code is current (2.1.331). There is nothing to update.");
    let seen = self::text(&mut screen, 120, 40);
    assert!(!seen.contains("Command") && !seen.contains("Changes"), "{seen}");
}

#[test]
fn with_one_manager_a_goes_straight_to_the_confirmation() {
    let (_, session, mut screen) = loaded("windows");
    find(&mut screen, "helm");
    session.open_plan(&mut screen, Verb::Adopt);
    let Overlay::Confirm(plan) = &screen.overlay else { panic!("a confirmation: {:?}", screen.overlay) };
    assert_eq!(plan.action.short_command().as_deref(), Some("winget install --id Helm.Helm --exact"));
}

#[test]
fn the_record_beside_the_list_keeps_only_what_its_fields_do_not_say() {
    // The full record explains a check that stopped.
    let mut sys = fixture("windows");
    sys.go_offline();
    let sys = Arc::new(sys);
    let mut session = Session::new(sys.clone(), false, false);
    let mut screen = Screen::new(false, false);
    let inbox = session.load();
    while let Ok(msg) = inbox.recv_timeout(Duration::from_secs(60)) {
        session.absorb(&mut screen, msg);
    }
    find(&mut screen, "codex");
    let seen = text(&mut screen, 200, 50);
    assert!(!screen.expanded);
    assert!(seen.contains("Update check unfinished"), "{seen}");
    assert!(!seen.contains("EVIDENCE ──") && !seen.contains("□ found: "), "{seen}");
    press(&mut screen, KeyCode::Enter);
    assert!(text(&mut screen, 200, 50).contains("━ latest version: not checked, offline"));

    // Go build data also waits for Enter.
    let (_, _, mut screen) = loaded("windows");
    find(&mut screen, "birdtool");
    let at = screen.selected_index().expect("the birdtool row");
    let item = &mut screen.items[at];
    assert_eq!(item.kind, Kind::Unknown);
    item.evidence.push(Evidence::new("go module", "github.com/acme/birdtool", "read from Go build info"));
    item.evidence.push(Evidence::new("go toolchain", "go1.26.2", "read from Go build info"));
    let seen = text(&mut screen, 200, 50);
    assert!(!seen.contains("github.com/acme/birdtool"), "{seen}");
    press(&mut screen, KeyCode::Enter);
    let seen = text(&mut screen, 200, 50);
    assert!(seen.contains("□ go module: github.com/acme/birdtool"), "{seen}");
    assert!(seen.contains("□ go toolchain: go1.26.2  (read from Go build info)"), "{seen}");
    assert!(seen.contains("□ found: "), "{seen}");
}

#[test]
fn the_full_record_has_the_evidence_and_keeps_each_source_whole() {
    let (_, _, mut screen) = loaded("windows");
    find(&mut screen, "codex");
    press(&mut screen, KeyCode::Enter);
    assert!(screen.expanded);

    // Wide, without a sidebar: each fact that fits is one line, with where it
    // was read from.
    let seen = text(&mut screen, 130, 60);
    assert!(seen.contains("EVIDENCE ──") && seen.contains("■ installed version: 0.166.0  ("), "{seen}");
    let found = seen.lines().find(|line| line.contains("□ found: ")).expect("the found fact");
    assert!(found.trim_end().ends_with(')'), "{seen}");
    assert!(!seen.contains("enter for evidence"), "{seen}");

    // The commands under ACTIONS start where the values above them do, and
    // name the program, not its path.
    let column = |start: &str| {
        let line = seen.lines().find(|line| line.trim_start().starts_with(start)).expect(start);
        line.len() - line.trim_start().len()
    };
    let path = seen.lines().find(|line| line.trim_start().starts_with("Path ")).expect(&seen);
    let value = path.find(r"~\").expect("the path's value");
    let update = seen.lines().find(|line| line.contains("u  Update   ")).expect("the update");
    assert_eq!(update.find("npm install -g @openai/codex@latest"), Some(value), "{seen}");
    assert_eq!(column("ACTIONS"), column("Path "), "{seen}");

    // Narrow: a source that does not fit after its value has lines of its
    // own, and no bracket is left at the end or the start of a line.
    let seen = text(&mut screen, 60, 80);
    assert!(seen.contains("EVIDENCE ──"), "{seen}");
    assert!(seen.lines().any(|line| line.trim_start().starts_with("│   ")), "{seen}");
    for line in seen.lines() {
        let line = line.trim_end();
        let body = line.trim_start().trim_start_matches(['│', '□', '■']).trim_start();
        assert!(!line.ends_with('(') && !line.ends_with("(read from"), "{line:?} in:\n{seen}");
        assert!(!body.starts_with(')'), "{line:?} in:\n{seen}");
    }
}

#[test]
fn clipped_preview_does_not_leave_an_orphaned_actions_heading_and_table_shortens_home() {
    let (_, _, mut screen) = loaded("windows");
    find(&mut screen, "codex");
    // At 80x24 the preview below the list has 5 text lines; the heading for
    // ACTIONS must not dangle alone on the fifth line with no action under it.
    let seen = text(&mut screen, 80, 24);
    assert!(!seen.contains("ACTIONS ──"), "orphaned heading in clipped preview:\n{seen}");
    assert!(seen.contains("enter for details"), "{seen}");

    // A broken symlink reason in the table also shortens the home folder to `~`.
    let (_, _, mut screen) = loaded("linux-wsl");
    find(&mut screen, "stale");
    let seen = text(&mut screen, 160, 40);
    assert!(!seen.contains("old/tool"), "{seen}");
    press(&mut screen, KeyCode::Enter);
    let seen = text(&mut screen, 160, 40);
    assert!(seen.contains("the link's target is missing: ~/old/tool"), "{seen}");
    assert!(!seen.contains("/home/sam/old/tool"), "{seen}");
}

#[test]
fn many_same_folder_aliases_collapse_into_one_compact_also_field() {
    let (_, _, mut screen) = loaded("linux-wsl");
    find(&mut screen, "github");
    let at = screen.selected_index().expect("selected");
    screen.items[at].paths.also = vec![
        "/home/sam/.local/bin/gh-a".to_string(),
        "/home/sam/.local/bin/gh-b".to_string(),
        "/home/sam/.local/bin/gh-c".to_string(),
    ];
    let seen = text(&mut screen, 160, 40);
    assert!(!seen.contains("gh-a"), "{seen}");
    press(&mut screen, KeyCode::Enter);
    let seen = text(&mut screen, 160, 40);
    assert!(seen.contains("Also        gh-a, gh-b, gh-c"), "{seen}");
    assert_eq!(seen.matches("Also ").count(), 1, "{seen}");
}

#[test]
fn clicking_skills_shows_the_agent_and_a_read_only_record() {
    let mut sys = fixture("windows");
    sys.add_file(
        r"C:\Users\sam\.codex\skills\sample-helper\SKILL.md",
        "---\nname: sample-helper\ndescription: Plan a calm migration.\n---\n",
    );
    let (_, _, mut screen) = loaded_from(sys);
    text(&mut screen, 160, 40);
    let (x, y) = middle(group_click(&screen, "Skills").area);
    assert!(click_at(&mut screen, x, y));
    assert_eq!(selected_name(&screen), "sample-helper");
    let list = text(&mut screen, 160, 40);
    assert!(list.contains("FOUND IN") && list.contains("no source"), "{list}");
    for action in ['u', 'x', 'a', 'h'] {
        assert!(press(&mut screen, KeyCode::Char(action)).is_none());
    }
    press(&mut screen, KeyCode::Enter);
    let details = text(&mut screen, 100, 24);
    assert!(
        details.contains("Plan a calm migration.") && details.contains("Found in") && details.contains("codex"),
        "{details}"
    );
}

#[test]
fn the_mouse_clicks_the_sidebar_like_the_keys_do() {
    let (_, _, mut screen) = loaded("windows");
    text(&mut screen, 200, 40);
    assert!(screen.mouse.sidebar.is_some(), "the sidebar answers to the mouse");

    // A click on a group selects its first row, as a digit does.
    let (x, y) = middle(group_click(&screen, "Programs").area);
    assert!(click_at(&mut screen, x, y));
    assert_eq!(selected_name(&screen), "GitHub CLI");
    assert!(!screen.expanded, "a click on a group does not open the record");

    // A click on the only-counted group lists it first.
    let managed_first = {
        let group =
            screen.groups().into_iter().find(|group| group.title == "Managed by something else").expect("the group");
        screen.items[group.rows[0]].name.clone()
    };
    let (x, y) = middle(group_click(&screen, "Managed by something else").area);
    assert!(click_at(&mut screen, x, y));
    assert!(screen.show_managed);
    assert_eq!(selected_name(&screen), managed_first);

    // The views and the notes answer to clicks too; the sidebar is redrawn
    // between them, so each click lands on a freshly recorded region.
    text(&mut screen, 200, 40);
    let attention =
        screen.mouse.clicks.iter().find(|click| click.what == ClickWhat::Attention).cloned().expect("attention");
    assert!(click_at(&mut screen, attention.area.x + 1, attention.area.y));
    assert!(screen.attention_only);
    text(&mut screen, 200, 40);
    let all = screen.mouse.clicks.iter().find(|click| click.what == ClickWhat::All).cloned().expect("all");
    assert!(click_at(&mut screen, all.area.x + 1, all.area.y));
    assert!(!screen.attention_only);
    text(&mut screen, 200, 40);
    let notes = screen.mouse.clicks.iter().find(|click| click.what == ClickWhat::Notes).cloned().expect("notes");
    assert!(click_at(&mut screen, notes.area.x + 1, notes.area.y));
    assert!(matches!(&screen.overlay, Overlay::Notice { title, .. } if title == "Notes"));
}

#[test]
fn the_wheel_over_the_sidebar_steps_between_groups() {
    let (_, _, mut screen) = loaded("windows");
    text(&mut screen, 200, 40);
    let side = screen.mouse.sidebar.expect("the sidebar answers the wheel");
    let (x, y) = (side.x + 2, side.y + 2);
    // One group down, two up: before the first group comes the last one
    // that is listed, as shift+tab does.
    assert!(wheel_at(&mut screen, x, y, true));
    assert_eq!(selected_name(&screen), "GitHub CLI");
    assert!(wheel_at(&mut screen, x, y, false));
    assert_eq!(selected_name(&screen), "Antigravity");
    assert!(wheel_at(&mut screen, x, y, false));
    assert_eq!(selected_name(&screen), "birdtool", "the wheel steps round the end");
    assert!(wheel_at(&mut screen, x, y, true));
    assert_eq!(selected_name(&screen), "Antigravity", "and back over the top");
    // A wheel elsewhere leaves the selection alone.
    assert!(!wheel_at(&mut screen, 100, 0, true));
    assert_eq!(selected_name(&screen), "Antigravity");
}

#[test]
fn a_click_picks_a_row_and_the_wheel_scrolls_the_list_and_the_record() {
    let (_, _, mut screen) = loaded("windows");
    text(&mut screen, 130, 48);
    assert!(screen.mouse.sidebar.is_none(), "no sidebar at this width");
    let rows: Vec<&Click> =
        screen.mouse.clicks.iter().filter(|click| matches!(click.what, ClickWhat::Row(_))).collect();
    assert!(!rows.is_empty());
    // The third row answers a click with a selection only; Enter opens the record.
    let (x, y) = middle(rows[2].area);
    assert!(click_at(&mut screen, x, y));
    assert_eq!(screen.position(), Some(2));
    assert!(!screen.expanded, "a click selects; enter opens the record");

    // The wheel over the list scrolls it, and back.
    let list = screen.mouse.list.expect("the list answers the wheel");
    assert!(wheel_at(&mut screen, list.x + 1, list.y + 1, true));
    text(&mut screen, 130, 48);
    assert_eq!(screen.position(), Some(5));
    assert!(wheel_at(&mut screen, list.x + 1, list.y + 1, false));
    text(&mut screen, 130, 48);
    assert_eq!(screen.position(), Some(2));

    // The wheel over the expanded record scrolls it, and back.
    press(&mut screen, KeyCode::Enter);
    text(&mut screen, 130, 48);
    assert!(screen.expanded);
    let detail = screen.mouse.detail.expect("the record answers the wheel");
    assert!(wheel_at(&mut screen, detail.x + 1, detail.y + 1, true));
    assert_eq!(screen.detail_top, 3);
    assert!(wheel_at(&mut screen, detail.x + 1, detail.y + 1, false));
    assert_eq!(screen.detail_top, 0);
}

#[test]
fn clicks_are_quiet_under_an_overlay_while_typing_and_when_too_small() {
    let (_, session, mut screen) = loaded("windows");
    text(&mut screen, 200, 40);
    let group =
        screen.mouse.clicks.iter().find(|click| matches!(click.what, ClickWhat::Group(_))).cloned().expect("a region");
    let (x, y) = middle(group.area);

    // A confirmation is over the screen: nothing is recorded, and a click
    // can never say yes.
    find(&mut screen, "codex");
    session.open_plan(&mut screen, Verb::Update);
    text(&mut screen, 200, 40);
    assert!(matches!(screen.overlay, Overlay::Confirm(_)));
    assert!(screen.mouse.clicks.is_empty(), "the overlay takes the clicks");
    assert!(!click_at(&mut screen, x, y));
    assert!(!wheel_at(&mut screen, x, y, true));
    assert!(matches!(screen.overlay, Overlay::Confirm(_)), "a click never confirms");

    // The filter is being typed: the clicks are quiet until Enter.
    let (_, _, mut screen) = loaded("windows");
    press(&mut screen, KeyCode::Char('/'));
    text(&mut screen, 200, 40);
    assert!(screen.mouse.clicks.is_empty(), "typing takes the clicks");
    assert!(!click_at(&mut screen, x, y));
    assert!(screen.typing);

    // A window too small to draw records nothing either.
    text(&mut screen, 55, 10);
    assert!(screen.mouse.clicks.is_empty(), "a window too small records nothing");
    assert!(!click_at(&mut screen, x, y));
}

#[test]
fn the_recorded_regions_match_the_drawn_sidebar_and_the_list() {
    let (_, _, mut screen) = loaded("windows");
    let buffer = drawn(&mut screen, &PLAIN, 200, 40);
    let side = screen.mouse.sidebar.expect("the sidebar is recorded");
    assert_eq!((side.x, side.width), (0, 28), "the sidebar keeps its width");

    // One region per group, in drawing order, each over its drawn row.
    let mut order: Vec<u16> = Vec::new();
    for (place, group) in screen.groups().into_iter().enumerate() {
        let click = group_click(&screen, &group.title);
        assert!(within(click.area, side), "the group's region lies in the sidebar");
        let title = if group.title == "Managed by something else" { "Managed elsewhere" } else { group.title.as_str() };
        let line: String = (0..click.area.width).map(|w| buffer[(click.area.x + w, click.area.y)].symbol()).collect();
        assert!(line.contains(title), "{title:?} is drawn over its region: {line:?}");
        assert_eq!(click.what, ClickWhat::Group(place));
        order.push(click.area.y);
    }
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "the groups follow one another");

    // An attention mark is part of the group rather than another row.
    let agents = group_click(&screen, "Agents");
    assert_eq!(agents.area.height, 1);
    assert!((0..agents.area.width).any(|w| buffer[(agents.area.x + w, agents.area.y)].symbol() == "!"));

    // The views follow the groups, inside the sidebar, without overlap.
    let views: Vec<Click> = screen
        .mouse
        .clicks
        .iter()
        .filter(|click| matches!(click.what, ClickWhat::All | ClickWhat::Attention | ClickWhat::Notes))
        .cloned()
        .collect();
    assert_eq!(views.len(), 3, "all, attention and notes are recorded");
    let last_bottom = order.iter().max().map(|&y| y + 1).unwrap_or(0);
    for view in &views {
        assert!(within(view.area, side), "the views lie in the sidebar");
        assert!(view.area.y >= last_bottom, "the views follow the groups");
    }

    // Each drawn row has a region over its line, with its place among the
    // visible rows, and the list keeps the wheel to itself.
    let list = screen.mouse.list.expect("the list is recorded");
    let rows: Vec<Click> =
        screen.mouse.clicks.iter().filter(|click| matches!(click.what, ClickWhat::Row(_))).cloned().collect();
    assert!(!rows.is_empty(), "the rows are recorded");
    for (place, row) in rows.iter().enumerate() {
        assert_eq!(row.what, ClickWhat::Row(place), "the row regions carry their place");
        assert!(within(row.area, list), "the row regions lie in the list");
    }
    assert!(rows.windows(2).all(|pair| pair[1].area.y > pair[0].area.y), "the rows follow one another");
    assert!(rows[0].area.y >= list.y, "the rows start where the list rows are");
}

#[test]
fn the_mouse_regions_are_laid_out_anew_on_every_draw() {
    let (_, _, mut screen) = loaded("windows");
    text(&mut screen, 200, 40);
    assert!(screen.mouse.sidebar.is_some());
    assert!(screen.mouse.detail.is_none(), "the beside preview does not scroll");
    assert!(screen.mouse.clicks.iter().any(|click| matches!(click.what, ClickWhat::Group(_))));

    // A narrower window draws no sidebar: only the rows remain recorded.
    text(&mut screen, 130, 48);
    assert!(screen.mouse.sidebar.is_none());
    assert!(screen.mouse.detail.is_none() && screen.mouse.list.is_some());
    assert!(screen.mouse.clicks.iter().all(|click| matches!(click.what, ClickWhat::Row(_))), "only the rows remain");

    // Expanded, the full record answers the wheel.
    press(&mut screen, KeyCode::Enter);
    text(&mut screen, 130, 48);
    assert!(screen.expanded && screen.mouse.detail.is_some() && screen.mouse.list.is_none());

    // With no rows there is nothing to click or scroll.
    press(&mut screen, KeyCode::Esc);
    screen.items.clear();
    text(&mut screen, 130, 48);
    assert!(screen.mouse.clicks.is_empty(), "no rows, no clicks");
    assert!(screen.mouse.detail.is_none() && screen.mouse.list.is_none());
}

#[test]
fn skills_use_a_scrollable_local_plan_and_require_visible_confirmation() {
    use muster::system::System;
    use muster::ui::skills::Task;
    let mut sys = fixture("windows");
    let source = r"C:\Users\sam\.codex\skills\sample-helper";
    let copy = r"C:\Users\sam\.pi\agent\skills\sample-helper";
    sys.add_file(&format!(r"{source}\SKILL.md"), "---\nname: sample-helper\n---\nSample.\n");
    let (sys, session, mut screen) = loaded_from(sys);
    text(&mut screen, 160, 40);
    let (x, y) = middle(group_click(&screen, "Skills").area);
    assert!(click_at(&mut screen, x, y));
    fn run(session: &Session, screen: &mut Screen, key: KeyCode) {
        let Some(Request::Skill(task)) = press(screen, key) else { panic!("missing task for {key:?}") };
        screen.overlay = session.skill_task(task);
    }
    let key = KeyCode::Char;
    run(&session, &mut screen, key('s'));
    let overview = text(&mut screen, 110, 30);
    assert!(!overview.contains("Search folders") && overview.contains("s copy"), "{overview}");
    assert!(!overview.contains(source));
    press(&mut screen, key('d'));
    assert!(text(&mut screen, 110, 30).contains(source));
    press(&mut screen, KeyCode::Esc);
    press(&mut screen, key('f'));
    press(&mut screen, key('3'));
    run(&session, &mut screen, KeyCode::Enter);
    assert!(text(&mut screen, 110, 30).contains("No files are copied"));
    press(&mut screen, key('n'));
    for cancel in [true, false] {
        run(&session, &mut screen, key('s'));
        press(&mut screen, key('s'));
        run(&session, &mut screen, key('3'));
        let preview = text(&mut screen, 140, 35);
        assert!(!preview.contains(copy) && preview.contains("Independent copy"), "{preview}");
        press(&mut screen, key('d'));
        let details = text(&mut screen, 140, 35);
        assert!(details.contains(copy) && details.contains("muster skills undo"), "{details}");
        assert!(press(&mut screen, key('y')).is_none());
        press(&mut screen, KeyCode::Esc);
        text(&mut screen, 55, 10);
        assert!(press(&mut screen, key('y')).is_none());
        assert!(text(&mut screen, 60, 12).contains("y apply"));
        assert!(sys.info(copy).is_err());
        if cancel {
            press(&mut screen, key('n'));
            assert!(sys.info(copy).is_err());
        } else {
            run(&session, &mut screen, key('y'));
            assert!(sys.info(copy).is_ok());
        }
    }
    screen.overlay = session.skill_task(Task::Show { selector: "sample-helper".into(), local: false });
    let remote = text(&mut screen, 110, 30);
    assert!(remote.contains("inside WSL") && !remote.contains("s share"), "{remote}");
    for action in ['s', 'f', 'r', '3', 'y'] {
        assert!(press(&mut screen, key(action)).is_none());
        assert!(matches!(screen.overlay, Overlay::Skills(_)));
    }
    sys.assert_clean();
}

#[test]
fn a_managed_skill_can_be_compared_without_offering_sharing() {
    let mut sys = fixture("windows");
    let folder = r"C:\Users\sam\.claude\skills\synced\sample";
    sys.add_file(&format!(r"{folder}\SKILL.md"), "---\nname: sample\n---\nSample.\n");
    let (_, session, mut screen) = loaded_from(sys);
    screen.overlay = session.skill_task(muster::ui::skills::Task::Show { selector: folder.into(), local: true });
    press(&mut screen, KeyCode::Char('s'));
    let overview = text(&mut screen, 120, 32);
    assert!(overview.contains("managed by claude") && !overview.contains("s share"), "{overview}");
    press(&mut screen, KeyCode::Char('d'));
    assert!(text(&mut screen, 120, 32).contains(folder));
}

#[test]
fn centralization_is_reviewed_and_obeys_the_scroll_gate() {
    use muster::system::{FileKind, System};
    let mut sys = fixture("windows");
    let src = r"C:\Users\sam\.claude\skills\sample-helper";
    sys.add_file(&format!(r"{src}\SKILL.md"), "---\nname: sample-helper\n---\nSample.\n");
    let (sys, session, mut screen) = loaded_from(sys);
    text(&mut screen, 160, 40);
    let (x, y) = middle(group_click(&screen, "Skills").area);
    assert!(click_at(&mut screen, x, y));
    let key = KeyCode::Char;
    let Some(Request::Skill(task)) = press(&mut screen, key('s')) else { panic!() };
    screen.overlay = session.skill_task(task);
    press(&mut screen, key('c'));
    let options = text(&mut screen, 100, 30);
    for word in ["Universal", "Selective", "Independent"] {
        assert!(options.contains(word), "{options}");
    }
    press(&mut screen, key('i'));
    assert_eq!(sys.info(src).unwrap().kind, FileKind::Folder);
    press(&mut screen, key('c'));
    press(&mut screen, key('u'));
    let Some(Request::Skill(task)) = press(&mut screen, KeyCode::Enter) else { panic!() };
    screen.overlay = session.skill_task(task);
    let review = text(&mut screen, 130, 40);
    for visible in ["New master", ".agents", "May also be read", "Future agents", "Undo before editing"] {
        assert!(review.contains(visible), "{review}");
    }
    assert!(!review.contains("muster skills undo"));
    press(&mut screen, key('d'));
    assert!(text(&mut screen, 130, 40).contains("muster skills undo"));
    press(&mut screen, key('d'));
    // Exercise the scroll gate even when a typical plan fits in eight lines.
    let Overlay::SkillConfirm { plan, .. } = &mut screen.overlay else { panic!() };
    let warning_count = plan.warnings.len();
    plan.warnings.extend((0..10).map(|n| format!("Reader warning {n}")));
    assert!(!text(&mut screen, 60, 12).contains("y apply"));
    assert!(press(&mut screen, key('y')).is_none());
    press(&mut screen, KeyCode::End);
    assert!(text(&mut screen, 60, 12).contains("Reader warning 9"));
    let Overlay::SkillConfirm { plan, .. } = &mut screen.overlay else { panic!() };
    plan.warnings.truncate(warning_count);
    assert!(text(&mut screen, 60, 12).contains("y apply"));
    let Some(Request::Skill(confirm)) = press(&mut screen, key('y')) else { panic!() };
    screen.overlay = session.skill_task(confirm);
    let result = text(&mut screen, 120, 30);
    assert!(result.contains("Verified one master"), "{result}");
    assert_eq!(sys.info(src).unwrap().kind, FileKind::Link);
    sys.assert_clean();
}

#[test]
fn matching_skill_rows_expand_and_selective_preview_names_every_reader() {
    use muster::ui::skills::Task;
    let mut sys = fixture("windows");
    for dir in [".claude", ".codex", r".pi\agent"] {
        sys.add_file(
            &format!(r"C:\Users\sam\{dir}\skills\sample-helper\SKILL.md"),
            "---\nname: sample-helper\n---\nSample.\n",
        );
    }
    let (sys, session, mut screen) = loaded_from(sys);
    text(&mut screen, 160, 40);
    let (x, y) = middle(group_click(&screen, "Skills").area);
    assert!(click_at(&mut screen, x, y));
    let key = KeyCode::Char;
    let count = |s: &Screen| s.visible().iter().filter(|&&i| s.items[i].name == "sample-helper").count();
    assert_eq!(count(&screen), 1);
    let list = text(&mut screen, 160, 40);
    assert!(list.contains("sample-helper (3)") && list.contains("v copies"), "{list}");
    assert!(list.contains("FOUND IN") && list.contains("Claude, Codex, Pi"), "{list}");
    assert!(list.contains(&format!("{} items", screen.items.len() - 2)), "{list}");
    press(&mut screen, key('v'));
    assert_eq!(count(&screen), 3);
    assert!(text(&mut screen, 160, 40).contains(&format!("{} items", screen.items.len())));
    press(&mut screen, KeyCode::Down);
    assert_eq!(screen.selected().unwrap().skill.as_ref().unwrap().agents, ["codex"]);
    press(&mut screen, key('v'));
    assert_eq!(count(&screen), 1);
    let Some(Request::Skill(task)) = press(&mut screen, key('s')) else { panic!() };
    screen.overlay = session.skill_task(task);
    let overview = text(&mut screen, 60, 12);
    assert!(overview.contains("3 identical copies"), "{overview}");
    assert!(!overview.contains("Search folders"));
    press(&mut screen, key('c'));
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Enter);
    let options = text(&mut screen, 60, 12);
    assert!(options.contains("Included") && options.contains("Claude"), "{options}");
    press(&mut screen, key(' '));
    let Some(Request::Skill(task @ Task::Centralize(..))) = press(&mut screen, KeyCode::Enter) else { panic!() };
    screen.overlay = session.skill_task(task);
    let preview = text(&mut screen, 60, 12);
    for s in ["Claude, Codex", "Pi", "Keep separate", "Muster data", "OpenCode", "y apply", "d details"] {
        assert!(preview.contains(s), "{s}\n{preview}");
    }
    assert!(!preview.contains("Users") && !preview.contains("Recovery"));
    press(&mut screen, key('d'));
    assert!(text(&mut screen, 130, 40).contains("Preserve original"));
    assert!(press(&mut screen, key('y')).is_none());
    press(&mut screen, key('n'));
    assert!(matches!(screen.overlay, Overlay::None));
    let index = screen.items.iter().position(|i| i.name == "sample-helper").unwrap();
    screen.items[index].status.word = StatusWord::UpdateAvailable;
    assert_eq!(count(&screen), 2, "different statuses cannot be hidden");
    sys.assert_clean();
}

#[test]
fn colours_preview_live_cancel_and_support_hex_at_minimum_size() {
    let (_, _, mut screen) = loaded("windows");
    let dark = Theme { depth: Depth::Full, ground: Ground::Dark };
    let key = KeyCode::Char;
    let before = drawn(&mut screen, &dark, 60, 12);
    press(&mut screen, key('t'));
    assert!(text(&mut screen, 60, 12).contains("enter save"));
    press(&mut screen, KeyCode::Right);
    press(&mut screen, KeyCode::Right);
    let black = drawn(&mut screen, &dark, 60, 12);
    assert_eq!(black[(0, 0)].bg, Color::Rgb(9, 9, 9));
    press(&mut screen, KeyCode::Down);
    for c in "#70bbee".chars() {
        press(&mut screen, key(c));
    }
    assert!(press(&mut screen, KeyCode::Enter).is_none());
    assert!(text(&mut screen, 60, 12).contains("#70BBEE"));
    let preview = drawn(&mut screen, &dark, 60, 12);
    assert!(preview.content.iter().any(|c| c.fg == Color::Rgb(112, 187, 238) || c.bg == Color::Rgb(112, 187, 238)));
    press(&mut screen, KeyCode::Esc);
    assert_eq!(drawn(&mut screen, &dark, 60, 12), before);
    press(&mut screen, key('t'));
    press(&mut screen, key('r'));
    assert!(matches!(press(&mut screen, KeyCode::Enter), Some(Request::SaveColours(_))));
}
