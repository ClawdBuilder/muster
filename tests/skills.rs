//! End-to-end checks with a local machine and GitHub history made up in memory.
mod common;

use std::sync::Arc;

use clap::Parser;
use muster::cli::{self, Cli};
use muster::model::{Kind, Report, StatusWord};
use muster::platform::SystemKind;
use muster::system::fake::{FakeSystem, FakeWeb};
use serde_json::json;
use sha1::{Digest, Sha1};

const BASE: &str = "https://api.github.com/repos/sample/tools";
const SKILL: &str = "---\nname: example\ndescription: >\n  Review the\n  current project.\n---\n";
const PATH: &str = "/home/sam/.codex/skills/example";
const OLD: &str = "1111111111111111111111111111111111111111";

fn machine() -> FakeSystem {
    let mut sys = FakeSystem::new(SystemKind::Linux);
    sys.set_env("HOME", "/home/sam").set_env("PATH", "/home/sam/bin");
    sys.add_file("/home/sam/bin/unknown", "#!/usr/bin/env sh\n");
    sys.add_file("/home/sam/.config/muster/skills.toml", "[sources]\nexample = 'sample/tools/skills/example'");
    sys.add_file(&format!("{PATH}/SKILL.md"), &SKILL.replace('\n', "\r\n"));
    sys.add_file(&format!("{PATH}/scripts/lint.sh"), "old");
    sys
}

fn web(sys: &mut FakeSystem, path: &str, body: serde_json::Value) {
    sys.add_web(FakeWeb { url: format!("{BASE}/{path}"), body: body.to_string(), ..Default::default() });
}

fn tree(script: &str) -> serde_json::Value {
    let file = |name: &str, data: &str| {
        let id = Sha1::digest(format!("blob {}\0{data}", data.len()));
        let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
        json!({"path": format!("skills/example/{name}"), "mode":"100644", "sha":hex})
    };
    json!({"truncated":false, "tree":[file("SKILL.md", SKILL),file("scripts/lint.sh",script),
        {"path":"skills/example-other/SKILL.md","mode":"100644","sha":OLD}]})
}

fn list(sys: Arc<FakeSystem>, offline: bool) -> Report {
    let mut args = vec!["muster", "list", "--kind", "skills", "--json"];
    if offline {
        args.push("--offline");
    }
    let cli = Cli::try_parse_from(args).unwrap();
    let mut out = Vec::new();
    cli::run(&cli, sys.clone(), &mut out, &mut common::Scripted::new(false), false).unwrap();
    assert!(sys.ran().is_empty());
    sys.assert_clean();
    let report: Report = serde_json::from_slice(&out).unwrap();
    assert!(report.items.iter().all(|item| item.kind == Kind::Skill && item.actions.is_empty()));
    report
}

#[test]
fn a_script_only_update_requires_a_complete_older_match() {
    let mut sys = machine();
    web(&mut sys, "git/trees/HEAD?recursive=1", tree("new"));
    web(
        &mut sys,
        "commits?path=skills/example&per_page=5",
        json!([{"sha":"2222222222222222222222222222222222222222"},{"sha":OLD}]),
    );
    web(&mut sys, &format!("git/trees/{OLD}?recursive=1"), tree("old"));
    let report = list(Arc::new(sys), false);
    assert_eq!(report.summary.update_available, 1);
    let skill = report.items[0].skill.as_ref().unwrap();
    assert_eq!(skill.description, "Review the current project.");
    assert_eq!(skill.source.as_deref(), Some("sample/tools/skills/example"));
    assert_eq!(skill.changes, ["scripts/lint.sh"]);
}

#[test]
fn aliases_are_one_row_and_independent_copies_share_a_request() {
    let mut sys = machine();
    sys.add_link("/home/sam/.claude/skills/example", PATH);
    sys.add_file("/home/sam/.pi/agent/skills/example/SKILL.md", SKILL);
    sys.add_file("/home/sam/.pi/agent/skills/example/scripts/lint.sh", "old");
    web(&mut sys, "git/trees/HEAD?recursive=1", tree("old"));
    let sys = Arc::new(sys);
    let report = list(sys.clone(), false);
    assert_eq!(report.summary.current, 2, "{:?}", report.items);
    assert_eq!(sys.fetched().len(), 1);
    let shared = report.items.iter().find(|item| !item.paths.also.is_empty()).unwrap();
    assert_eq!(shared.skill.as_ref().unwrap().agents.len(), 2);
}

#[test]
fn separate_edited_copies_share_the_history_lookup() {
    let mut sys = machine();
    sys.add_file("/home/sam/.pi/agent/skills/example/SKILL.md", "# My edits");
    web(&mut sys, "git/trees/HEAD?recursive=1", tree("new"));
    web(&mut sys, "commits?path=skills/example&per_page=5", json!([{"sha": OLD}]));
    let sys = Arc::new(sys);
    let report = list(sys.clone(), false);
    assert_eq!(report.summary.cannot_tell, 2);
    assert_eq!(sys.fetched().len(), 2);
}

#[test]
fn an_extra_file_prevents_claiming_an_update_or_a_current_version() {
    let mut sys = machine();
    sys.add_file(&format!("{PATH}/custom.txt"), "keep me");
    web(&mut sys, "git/trees/HEAD?recursive=1", tree("old"));
    web(&mut sys, "commits?path=skills/example&per_page=5", json!([{"sha": OLD}]));
    let report = list(Arc::new(sys), false);
    assert_eq!(report.items[0].status.word, StatusWord::CannotTell);
    let skill = report.items[0].skill.as_ref().unwrap();
    assert_eq!(skill.source, None);
    assert_eq!(skill.changes, ["custom.txt"]);
}

#[test]
fn offline_unlisted_and_managed_skills_make_no_requests() {
    let sys = Arc::new(machine());
    assert_eq!(list(sys.clone(), true).summary.not_checked, 1);
    assert!(sys.fetched().is_empty());
    let mut local = FakeSystem::new(SystemKind::Linux);
    local.set_env("HOME", "/home/sam");
    local.add_file("/home/sam/.codex/skills/inhouse/SKILL.md", "# Private");
    local.add_file("/home/sam/.claude/skills/synced/bucket/tdd/SKILL.md", "---\nname: tdd\n---\n");
    let local = Arc::new(local);
    let report = list(local.clone(), false);
    assert_eq!(report.summary.no_version, 2);
    assert!(local.fetched().is_empty());
}

#[test]
fn truncated_trees_or_nested_links_cannot_establish_a_source() {
    for truncated in [true, false] {
        let mut sys = machine();
        if !truncated {
            sys.add_link(&format!("{PATH}/link"), "/home/sam/bin");
        }
        let mut index = tree("old");
        index["truncated"] = json!(truncated);
        web(&mut sys, "git/trees/HEAD?recursive=1", index);
        let report = list(Arc::new(sys), false);
        assert_eq!(report.summary.not_checked, 1);
    }
}

#[test]
fn a_program_list_does_not_check_skills() {
    let sys = Arc::new(machine());
    let cli = Cli::try_parse_from(["muster", "list", "--kind", "programs"]).unwrap();
    cli::run(&cli, sys.clone(), &mut Vec::new(), &mut common::Scripted::new(false), false).unwrap();
    assert!(sys.fetched().is_empty());
    sys.assert_clean();
}

#[test]
fn invalid_configuration_cannot_select_an_arbitrary_url() {
    let mut sys = machine();
    sys.add_file("/home/sam/.config/muster/skills.toml", "[sources]\nexample = 'sample/tools/../private?x=1'");
    let sys = Arc::new(sys);
    let report = list(sys.clone(), false);
    assert!(sys.fetched().is_empty());
    assert!(report.notes.iter().any(|note| note.code == "skills"));
}
