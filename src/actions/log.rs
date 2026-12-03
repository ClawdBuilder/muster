//! The action log: one JSON line per action in `<data folder>/log.jsonl`.

use serde::Serialize;

use super::Plan;
use crate::model::Item;
use crate::platform::{Dirs, rfc3339};
use crate::system::System;

#[derive(Clone, Debug, Serialize)]
struct State {
    version: Option<String>,
    status: String,
}

impl State {
    fn of(item: &Item) -> State {
        State { version: item.installed.version.clone(), status: item.status.word.as_str().to_string() }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    time: String,
    item: String,
    verb: String,
    /// The command that was run. Empty for a move.
    command: Vec<String>,
    exit: Option<i32>,
    before: State,
    /// The item as read again afterwards. None when it is gone or was not read.
    after: Option<State>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl Entry {
    pub fn new(now: i64, plan: &Plan, exit: Option<i32>, after: Option<&Item>, error: Option<&str>) -> Entry {
        Entry {
            time: rfc3339(now),
            item: plan.item.id.clone(),
            verb: plan.verb.as_str().to_string(),
            command: plan.action.command.clone(),
            exit,
            before: State::of(&plan.item),
            after: after.map(State::of),
            error: error.map(str::to_string),
        }
    }
}

/// Adds one line to the log. A log that cannot be written does not stop the
/// action.
pub fn append(sys: &dyn System, dirs: &Dirs, entry: &Entry) {
    let (Some(folder), Some(file)) = (&dirs.data, dirs.log_file()) else { return };
    let Ok(mut line) = serde_json::to_string(entry) else { return };
    line.push('\n');
    let _ = sys.create_folder(folder);
    let _ = sys.append(&file, line.as_bytes());
}
