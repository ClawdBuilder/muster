//! Helpers shared by the tests.
#![allow(dead_code)]

use std::path::Path;
use std::sync::Arc;

use muster::actions::Prompter;
use muster::catalog::Catalog;
use muster::checks::{self, Options};
use muster::model::{Item, Report};
use muster::system::fake::FakeSystem;

/// One of the made-up machines in `tests/fixtures`.
pub fn fixture(name: &str) -> FakeSystem {
    FakeSystem::from_fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(name))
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
