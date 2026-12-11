//! Helpers shared by the tests.
#![allow(dead_code)]

use std::path::Path;
use std::sync::Arc;

use muster::actions::Prompter;
use muster::catalog::Catalog;
use muster::checks::{self, Options};
use muster::model::{Item, Report};
use muster::system::fake::{FakeRun, FakeSystem, FakeWeb};

/// One of the made-up machines in `tests/fixtures`.
pub fn fixture(name: &str) -> FakeSystem {
    FakeSystem::from_fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(name))
}

/// Where muster is on the Windows machine of `windows_with_muster`.
pub const MUSTER: &str = r"C:\Users\sam\.local\bin\muster.exe";

/// The Windows machine with muster 0.1.3 on PATH and release 0.2.0 published.
/// Its update leaves a file that answers with the new version.
pub fn windows_with_muster() -> FakeSystem {
    let mut sys = fixture("windows");
    sys.add_file(MUSTER, "\u{0}muster-json-begin\u{0}");
    sys.add_simple_run(MUSTER, &["--version"], "muster 0.1.3\n");
    sys.add_web(FakeWeb {
        url: "https://github.com/ClawdBuilder/muster/releases/latest".to_string(),
        location: Some("https://github.com/ClawdBuilder/muster/releases/tag/v0.2.0".to_string()),
        ..FakeWeb::default()
    });
    sys.add_run(FakeRun {
        program: MUSTER.to_string(),
        args: vec!["self-update".to_string()],
        stdout: "muster 0.2.0 is installed\n".to_string(),
        then: vec![FakeRun {
            program: MUSTER.to_string(),
            args: vec!["--version".to_string()],
            stdout: "muster 0.2.0\n".to_string(),
            ..FakeRun::default()
        }],
        ..FakeRun::default()
    });
    sys
}

pub fn catalog() -> Arc<Catalog> {
    let catalog = Catalog::built_in();
    assert!(catalog.problems().is_empty(), "the built-in catalog has problems: {:?}", catalog.problems());
    Arc::new(catalog)
}

/// The full report of a made-up machine. Fails when the machine was asked
/// something its fixture does not answer.
pub fn gather(sys: FakeSystem) -> (Arc<FakeSystem>, Report) {
    gather_with(sys, Options::default())
}

pub fn gather_with(sys: FakeSystem, options: Options) -> (Arc<FakeSystem>, Report) {
    let sys = Arc::new(sys);
    let report = checks::gather(sys.clone(), catalog(), options);
    sys.assert_clean();
    (sys, report)
}

/// The one row with this name.
pub fn row<'a>(report: &'a Report, name: &str) -> &'a Item {
    let rows: Vec<&Item> = report.items.iter().filter(|item| item.name == name).collect();
    match rows.as_slice() {
        [row] => row,
        [] => panic!(
            "no row is named {name:?}; rows: {:?}",
            report.items.iter().map(|item| &item.name).collect::<Vec<_>>()
        ),
        many => {
            panic!("{} rows are named {name:?}: {:?}", many.len(), many.iter().map(|item| &item.id).collect::<Vec<_>>())
        }
    }
}

/// The row found at this path.
pub fn row_at<'a>(report: &'a Report, path: &str) -> &'a Item {
    report.items.iter().find(|item| item.paths.found == path).unwrap_or_else(|| {
        panic!("no row at {path:?}; rows: {:?}", report.items.iter().map(|item| &item.paths.found).collect::<Vec<_>>())
    })
}

/// A prompter that answers every question the same way and keeps what it
/// was told.
pub struct Scripted {
    pub answer: bool,
    pub said: Vec<String>,
    pub asked: Vec<String>,
}

impl Scripted {
    pub fn new(answer: bool) -> Scripted {
        Scripted { answer, said: Vec::new(), asked: Vec::new() }
    }

    pub fn text(&self) -> String {
        self.said.join("\n")
    }
}

impl Prompter for Scripted {
    fn say(&mut self, text: &str) {
        self.said.push(text.to_string());
    }

    fn confirm(&mut self, question: &str) -> bool {
        self.asked.push(question.to_string());
        self.answer
    }
}

/// winget on the Windows machine: the app alias Windows puts on PATH.
pub const WINGET: &str = r"C:\Users\sam\AppData\Local\Microsoft\WindowsApps\winget.exe";
/// mise on the Windows machine of `windows_with_mise`.
pub const WINDOWS_MISE: &str = r"C:\Users\sam\.local\bin\mise.exe";
/// mise's shims folder on that machine.
pub const WINDOWS_SHIMS: &str = r"C:\Users\sam\AppData\Local\mise\shims";

/// The Windows machine with mise on PATH as well as winget, so the hand copy
/// of Helm can go to either. With `shims_on_path`, mise's shims folder comes
/// first on PATH.
pub fn windows_with_mise(shims_on_path: bool) -> FakeSystem {
    use muster::system::System;
    let mut sys = fixture("windows");
    sys.add_file(WINDOWS_MISE, "\u{0}see https://mise.jdx.dev for help\u{0}");
    sys.add_simple_run(WINDOWS_MISE, &["--version"], "2026.12.6 windows-x64 (2026-12-01)\n");
    sys.add_simple_run(WINDOWS_MISE, &["ls", "--global", "--json"], "{}");
    sys.add_web(FakeWeb {
        url: "https://github.com/jdx/mise/releases/latest".to_string(),
        location: Some("https://github.com/jdx/mise/releases/tag/v2026.12.6".to_string()),
        ..FakeWeb::default()
    });
    sys.add_folder(WINDOWS_SHIMS);
    if shims_on_path {
        let path = sys.env("PATH").unwrap_or_default();
        sys.set_env("Path", &format!("{WINDOWS_SHIMS};{path}"));
    }
    sys
}
