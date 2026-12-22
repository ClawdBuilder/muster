//! Real PTY smoke test. The nested process is just this test binary, never
//! an installed manager or updater.
use std::io::{self, IsTerminal, Write};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use muster::system::{RunOutput, RunRequest, System, console::Console, real::RealSystem};
use muster::ui::{Overlay, Screen};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[test]
#[ignore = "launched in a child terminal by the test below"]
fn prompt_child() {
    assert!(io::stdin().is_terminal());
    assert!(io::stdout().is_terminal());
    print!("Continue? ");
    io::stdout().flush().unwrap();
    let mut line = String::new();
    io::stdin().read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "dq");
    println!("answer received");
    eprintln!("test failure detail");
    std::process::exit(7);
}

fn launch(console: &Console, test: &'static str) -> mpsc::Receiver<io::Result<RunOutput>> {
    let worker = console.clone();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let exe = std::env::current_exe().unwrap();
        let args = ["--ignored", "--exact", test, "--nocapture"].map(str::to_owned);
        let request = RunRequest {
            program: exe.to_str().unwrap(),
            args: &args,
            output_cap: 65536,
            time_limit: Duration::from_secs(15),
        };
        let _ = tx.send(RealSystem::new().run_live(&request, &worker));
    });
    rx
}

// A PTY can deliver one redraw in several chunks. Wait until all the
// expected parts are visible together before sending the next key.
fn wait_for(console: &Console, rx: &mpsc::Receiver<io::Result<RunOutput>>, expected: &[&str]) {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let text = console.with_screen(|s| s.contents());
        if expected.iter().all(|part| text.contains(part)) {
            return;
        }
        if let Ok(result) = rx.try_recv() {
            panic!("child exited early: {result:?} {text}");
        }
        assert!(Instant::now() < deadline, "waiting for {expected:?}: {text}");
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn interactive_command_can_prompt_without_a_newline_and_read_from_the_popup() {
    let console = Console::new(true, 12, 74);
    let rx = launch(&console, "prompt_child");
    wait_for(&console, &rx, &["Continue?"]);
    console.resize(14, 72);
    thread::sleep(Duration::from_millis(120));
    let mut screen = Screen::new(false, false);
    screen.overlay = Overlay::Running {
        title: "Test update".into(),
        what: "prompt_child".into(),
        note: String::new(),
        elapsed: Duration::ZERO,
        console: console.clone(),
        details: true,
        has_command: true,
        versions: None,
    };
    // Hide, ignore q while hidden, reopen, then type both shortcuts
    // into the child. Neither should trigger a Muster action.
    for key in
        [KeyCode::F(2), KeyCode::Char('q'), KeyCode::Char('d'), KeyCode::Char('d'), KeyCode::Char('q'), KeyCode::Enter]
    {
        assert!(screen.on_key(KeyEvent::new(key, KeyModifiers::NONE)).is_none());
    }
    let result = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    let text = String::from_utf8_lossy(&result.stdout);
    assert_eq!(result.code, Some(7), "{text}");
    assert!(text.contains("answer received") && text.contains("test failure detail"), "{text}");
    assert!(!console.needs_terminal());
}

// Isolate the real event loop from the user's inventory. This mirrors Pi's
// managed Windows install, including its arguments and version file.
#[cfg(windows)]
#[test]
#[ignore = "launched inside a test terminal with a private home directory"]
fn batch_inventory_child() {
    use std::{fs, process};

    let root = std::env::temp_dir().join(format!("muster & batch {}", process::id()));
    fs::create_dir(&root).unwrap();
    let bin = root.join("bin");
    let catalog = root.join("config/muster/catalog");
    fs::create_dir(&bin).unwrap();
    fs::create_dir_all(&catalog).unwrap();
    fs::write(
        catalog.join("demo.toml"),
        r#"format = 1
[[agent]]
id = "demo"
name = "Demo Agent"
commands = ["demo"]
[[agent.install]]
kind = "folder"
path = "~/bin/demo.cmd"
version_file = "~/bin/version"
update = ["update", "--self"]
[agent.latest]
source = "none"
"#,
    )
    .unwrap();
    fs::write(bin.join("version"), "1.0.7\n").unwrap();
    fs::write(
        bin.join("demo.cmd"),
        r#"@echo off
if not "%~1"=="update" exit /b 3
if not "%~2"=="--self" exit /b 4
set /p "answer=Install demo? "
if not "%answer%"=="y" exit /b 5
> "%~dp0version" echo 1.0.8
"#
        .replace('\n', "\r\n"),
    )
    .unwrap();
    let status = process::Command::new(env!("CARGO_BIN_EXE_muster"))
        .current_dir(&root)
        .env("PATH", &bin)
        .env("USERPROFILE", &root)
        .env("HOME", &root)
        .env("APPDATA", root.join("config"))
        .env("LOCALAPPDATA", root.join("data"))
        .status()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert!(status.success());
}

#[cfg(windows)]
#[test]
fn batch_updater_stays_inside_the_inventory() {
    let console = Console::new(true, 24, 92);
    let rx = launch(&console, "batch_inventory_child");
    wait_for(&console, &rx, &["1.0.7"]);
    console.send(b"u".to_vec());
    wait_for(&console, &rx, &["Run update?"]);
    console.send(b"y".to_vec());
    wait_for(&console, &rx, &["Install demo?", "F2 hide", "demo update --self"]);
    console.send(b"y\r".to_vec());
    let summary = ["Successfully updated", "1.0.7 → 1.0.8", "d details"];
    wait_for(&console, &rx, &summary);
    console.send(b"d".to_vec());
    wait_for(&console, &rx, &["demo update --self", "d back"]);
    console.send(b"d".to_vec());
    wait_for(&console, &rx, &summary);
    console.send(b"\r".to_vec());
    wait_for(&console, &rx, &["1.0.8"]);
    console.send(b"q".to_vec());
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap().code, Some(0));
}
