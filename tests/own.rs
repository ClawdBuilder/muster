//! muster's own update: the new file is fetched, checked and run before it
//! replaces the old one, and a failure on the way changes nothing.

use muster::actions::own::{self, Done, Watcher};
use muster::platform::SystemKind;
use muster::system::System;
use muster::system::fake::{FakeRun, FakeSystem, FakeWeb};

const LATEST: &str = "https://github.com/ClawdBuilder/muster/releases/latest";
const RELEASE: &str = "https://github.com/ClawdBuilder/muster/releases/download/v0.2.0";
const OLD_FILE: &str = "the old muster";
const NEW_FILE: &str = "the new muster";

/// Keeps what the update said.
#[derive(Default)]
struct Seen {
    said: Vec<String>,
    bytes: Vec<(u64, Option<u64>)>,
}

impl Watcher for Seen {
    fn say(&mut self, text: &str) {
        self.said.push(text.to_string());
    }

    fn fetched(&mut self, done: u64, total: Option<u64>) {
        self.bytes.push((done, total));
    }
}

fn web(url: &str, body: &str) -> FakeWeb {
    FakeWeb { url: url.to_string(), body: body.to_string(), ..FakeWeb::default() }
}

fn folder_of(kind: SystemKind) -> &'static str {
    match kind {
        SystemKind::Linux => "/home/sam/.local/bin",
        SystemKind::Windows => r"C:\Users\sam\.local\bin",
    }
}

/// The lines of a SHA256SUMS that names both release files with the sum of
/// `content`.
fn sums_of(content: &str) -> String {
    let sum = own::sha256_hex(content.as_bytes());
    format!("{sum}  muster-linux-x86_64\n{sum}  muster-windows-x86_64.exe\n")
}

/// A machine with a muster file and release 0.2.0 published at `base`.
/// Returns the machine and the path of its muster.
fn machine_at(kind: SystemKind, base: &str) -> (FakeSystem, String) {
    let folder = folder_of(kind);
    let exe = kind.join(folder, if kind == SystemKind::Windows { "muster.exe" } else { "muster" });
    let mut sys = FakeSystem::new(kind);
    sys.add_folder(folder);
    sys.add_file_with(&exe, OLD_FILE, OLD_FILE.len() as u64, true);
    sys.add_web(FakeWeb {
        url: LATEST.to_string(),
        location: Some("https://github.com/ClawdBuilder/muster/releases/tag/v0.2.0".to_string()),
        ..FakeWeb::default()
    });
    sys.add_web(web(&format!("{base}/SHA256SUMS"), &sums_of(NEW_FILE)));
    sys.add_web(web(&format!("{base}/{}", own::asset(kind)), NEW_FILE));
    sys.add_simple_run(&format!("{exe}.new"), &["--version"], "muster 0.2.0\n");
    (sys, exe)
}

fn machine(kind: SystemKind) -> (FakeSystem, String) {
    machine_at(kind, RELEASE)
}

/// Runs the update of a muster 0.1.3 and expects it to fail. Nothing may be
/// left changed.
fn failure(sys: &FakeSystem, exe: &str) -> String {
    let error = own::update(sys, exe, "0.1.3", &mut Seen::default()).expect_err("the update must fail");
    assert!(error.ends_with("Nothing was changed."), "{error}");
    assert_eq!(sys.text_of(exe).as_deref(), Some(OLD_FILE), "the old file is still in place");
    assert!(sys.info(&format!("{exe}.new")).is_err(), "the fetched file is removed");
    error
}

#[test]
fn the_sum_is_written_as_sha256sums_writes_it() {
    assert_eq!(own::sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

#[test]
fn on_linux_the_checked_file_takes_the_place_of_the_old_one() {
    let (sys, exe) = machine(SystemKind::Linux);
    let mut seen = Seen::default();
    let done = own::update(&sys, &exe, "0.1.3", &mut seen).expect("the update works");
    assert_eq!(done, Done::Updated { from: "0.1.3".to_string(), to: "0.2.0".to_string() });
    assert_eq!(own::report(&done, &exe), "muster 0.2.0 is installed at /home/sam/.local/bin/muster (it was 0.1.3).");

    assert_eq!(sys.text_of(&exe).as_deref(), Some(NEW_FILE));
    assert!(sys.info(&exe).expect("the file").executable, "the new file can be run");
    assert!(sys.info(&format!("{exe}.new")).is_err());
    assert_eq!(sys.list(folder_of(SystemKind::Linux)).expect("the folder"), ["muster"]);

    // The release of the tag, not "latest": both files are of one release.
    assert_eq!(
        sys.fetched(),
        [LATEST.to_string(), format!("{RELEASE}/SHA256SUMS"), format!("{RELEASE}/muster-linux-x86_64")]
    );
    assert_eq!(
        seen.said,
        [
            "Reading the newest release of muster.".to_string(),
            format!("Downloading muster 0.2.0 from {RELEASE}/muster-linux-x86_64"),
            "Checked against SHA256SUMS.".to_string(),
        ]
    );
    let size = NEW_FILE.len() as u64;
    assert_eq!(seen.bytes.last(), Some(&(size, Some(size))), "the download is reported as it goes");
    sys.assert_clean();
}

#[test]
fn on_windows_the_running_file_is_moved_aside_first() {
    let (mut sys, exe) = machine(SystemKind::Windows);
    // These filenames alone do not prove that muster created them.
    sys.add_file(&format!("{exe}.old"), "an older muster");
    sys.add_file(&format!("{exe}.old.1796000000"), "an even older muster");
    sys.add_file(&format!("{exe}.old-backup"), "personal backup");
    let done = own::update(&sys, &exe, "0.1.3", &mut Seen::default()).expect("the update works");
    assert_eq!(done, Done::Updated { from: "0.1.3".to_string(), to: "0.2.0".to_string() });
    assert_eq!(sys.text_of(&exe).as_deref(), Some(NEW_FILE));
    assert_eq!(sys.text_of(&format!("{exe}.old")).as_deref(), Some("an older muster"));
    assert_eq!(sys.text_of(&format!("{exe}.old.1796000000")).as_deref(), Some("an even older muster"));
    assert_eq!(sys.text_of(&format!("{exe}.old-backup")).as_deref(), Some("personal backup"));
    assert!(sys.fetched().contains(&format!("{RELEASE}/muster-windows-x86_64.exe")));
    sys.assert_clean();
}

#[test]
fn a_muster_that_is_not_older_than_the_release_is_left_alone() {
    for current in ["0.2.0", "0.3.0-dev"] {
        let (sys, exe) = machine(SystemKind::Linux);
        let done = own::update(&sys, &exe, current, &mut Seen::default()).expect("nothing to do is not a failure");
        assert_eq!(done, Done::Current { version: current.to_string(), newest: "0.2.0".to_string() });
        assert_eq!(
            own::report(&done, &exe),
            format!("muster {current} is current: the newest release is 0.2.0. Nothing was changed.")
        );
        assert_eq!(sys.fetched(), [LATEST], "nothing is downloaded");
        assert_eq!(sys.text_of(&exe).as_deref(), Some(OLD_FILE));
    }
}

#[test]
fn a_file_that_does_not_match_its_checksum_is_not_installed() {
    for kind in [SystemKind::Linux, SystemKind::Windows] {
        let (mut sys, exe) = machine(kind);
        sys.add_web(web(&format!("{RELEASE}/{}", own::asset(kind)), "something else"));
        let error = failure(&sys, &exe);
        assert!(error.contains("does not match SHA256SUMS"), "{error}");
        assert!(error.contains(&own::sha256_hex(b"something else")), "{error}");
        assert!(!sys.ran().iter().any(|line| line.contains(".new")), "a file that fails the check is not run");
    }
}

#[test]
fn a_release_without_a_line_for_this_system_is_not_installed() {
    let (mut sys, exe) = machine(SystemKind::Linux);
    let sum = own::sha256_hex(NEW_FILE.as_bytes());
    sys.add_web(web(
        &format!("{RELEASE}/SHA256SUMS"),
        &format!("{sum}  muster-windows-x86_64.exe\nnot-a-sum  muster-linux-x86_64\n"),
    ));
    let error = failure(&sys, &exe);
    assert!(error.contains("SHA256SUMS has no line for muster-linux-x86_64"), "{error}");
    assert!(!sys.fetched().iter().any(|url| url.ends_with("muster-linux-x86_64")), "the file is not fetched");
}

#[test]
fn without_a_network_nothing_is_changed() {
    let (mut sys, exe) = machine(SystemKind::Linux);
    sys.go_offline();
    let error = failure(&sys, &exe);
    assert!(error.contains("could not read its newest release") && error.contains("offline"), "{error}");
}

#[test]
fn a_download_that_fails_changes_nothing() {
    let (mut sys, exe) = machine(SystemKind::Windows);
    sys.add_web(FakeWeb {
        url: format!("{RELEASE}/muster-windows-x86_64.exe"),
        error: Some("timeout".to_string()),
        ..FakeWeb::default()
    });
    let error = failure(&sys, &exe);
    assert!(error.contains("could not be downloaded: it took too long"), "{error}");

    let (mut sys, exe) = machine(SystemKind::Linux);
    sys.add_web(FakeWeb { url: format!("{RELEASE}/SHA256SUMS"), status: Some(404), ..FakeWeb::default() });
    let error = failure(&sys, &exe);
    assert!(error.contains("SHA256SUMS answered with status 404"), "{error}");
}

#[test]
fn a_folder_that_cannot_be_written_stops_the_update_before_any_download() {
    let (mut sys, exe) = machine(SystemKind::Linux);
    sys.add_read_only(folder_of(SystemKind::Linux));
    let error = failure(&sys, &exe);
    assert!(error.contains("You cannot write to /home/sam/.local/bin"), "{error}");
    assert!(error.contains("does not ask for more rights"), "{error}");
    assert_eq!(sys.fetched(), [LATEST]);
}

#[test]
fn a_new_file_that_does_not_run_is_not_installed() {
    let answers = [
        FakeRun { exit: 1, ..FakeRun::default() },
        FakeRun { stdout: "something else 1.0\n".to_string(), ..FakeRun::default() },
        FakeRun { fails: Some("not a program".to_string()), ..FakeRun::default() },
    ];
    for (answer, wanted) in
        answers.into_iter().zip(["did not run (exit code 1)", "does not answer as muster", "not a program"])
    {
        let (mut sys, exe) = machine(SystemKind::Linux);
        sys.add_run(FakeRun { program: format!("{exe}.new"), args: vec!["--version".to_string()], ..answer });
        let error = failure(&sys, &exe);
        assert!(error.contains(wanted), "{error}");
    }
}

#[test]
fn another_address_can_serve_the_files() {
    let (mut sys, exe) = machine_at(SystemKind::Linux, "https://mirror.example/muster");
    sys.set_env("MUSTER_BASE_URL", "https://mirror.example/muster/");
    let mut seen = Seen::default();
    let done = own::update(&sys, &exe, "0.1.3", &mut seen).expect("the update works");
    assert_eq!(done, Done::Updated { from: "0.1.3".to_string(), to: "0.2.0".to_string() });
    assert_eq!(sys.text_of(&exe).as_deref(), Some(NEW_FILE));
    assert_eq!(
        sys.fetched(),
        ["https://mirror.example/muster/SHA256SUMS", "https://mirror.example/muster/muster-linux-x86_64"],
        "GitHub is not asked"
    );
    assert_eq!(seen.said[0], "Downloading https://mirror.example/muster/muster-linux-x86_64");
}

#[test]
fn the_progress_line_shows_a_bar_the_share_and_the_size() {
    let half = own::progress_line(1_572_864, Some(3_145_728));
    assert_eq!(half, format!("{}{}  50%  1.5 of 3.0 MB", "█".repeat(12), "░".repeat(12)));
    assert!(own::progress_line(3_145_728, Some(3_145_728)).starts_with(&"█".repeat(24)));
    assert!(own::progress_line(0, Some(3_145_728)).starts_with(&"░".repeat(24)));
    // More than the server said: the bar stays full.
    assert!(own::progress_line(9_000_000, Some(3_145_728)).contains("100%"));
    // No size from the server: only what has arrived.
    assert_eq!(own::progress_line(1_572_864, None), "1.5 MB");
    assert_eq!(own::progress_line(10, Some(0)), "0.0 MB");
}
