//! Keep the decision about success separate from formatting command output.
use std::time::Duration;

use super::{AdopterKind, How, InstallKind, Outcome, Plan, StatusWord, Verb, took, verb_title};
use crate::actions::Recovery;
use crate::managers::winget;
use crate::output::table::human_size;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Success,
    Attention,
    Failure,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Summary,
    Details,
    Recovery,
    ConfirmRestore,
}

#[derive(Clone, Debug)]
pub struct ActionResult {
    pub title: String,
    pub tone: Tone,
    pub headline: String,
    pub fields: Vec<(&'static str, String)>,
    pub details: String,
    pub recovery: Option<Recovery>,
    pub page: Page,
}

impl ActionResult {
    pub fn failed(title: String, error: String, elapsed: Duration) -> Self {
        Self {
            title,
            tone: Tone::Failure,
            headline: "Action failed".into(),
            fields: vec![
                ("Next step", "Open details for the error and any recovery steps.".into()),
                ("Time", took(elapsed)),
            ],
            details: error,
            recovery: None,
            page: Page::Summary,
        }
    }

    pub fn completed(plan: &Plan, outcome: &Outcome, elapsed: Duration) -> Self {
        let after = outcome.after.as_ref();
        let old = outcome.before.installed.version.as_deref();
        let new = after.and_then(|item| item.installed.version.as_deref());
        let verb = plan.verb;
        let title = format!("{} {}", verb_title(verb), plan.item.name);
        let mut fields = Vec::new();
        let mut details = outcome.message.clone();
        if let Some(command) = plan.action.short_command() {
            details = format!("{command}\n\n{details}");
        }
        let (tone, headline) = if outcome.stopped {
            (Tone::Failure, "Command timed out")
        } else if plan.is_winget() && outcome.exit == Some(winget::NO_APPLICABLE_UPGRADE) {
            (Tone::Attention, "No upgrade available from winget")
        } else if plan.action.how == How::Run && outcome.exit != Some(0) {
            if let Some(code) = outcome.exit {
                fields.push(("Exit code", code.to_string()));
            }
            (Tone::Failure, "Command failed")
        } else if outcome.verification_error.is_some() {
            fields.push(("Next step", "Check details before removing the old version.".into()));
            (Tone::Attention, "Package verification incomplete")
        } else if after.is_some_and(|i| i.status.word == StatusWord::Broken) {
            (Tone::Attention, "Installation needs attention")
        } else {
            match verb {
                Verb::Adopt if after.is_none() => (Tone::Attention, "Installed. Open a new terminal to verify."),
                Verb::Adopt => (Tone::Success, "Successfully adopted"),
                Verb::Migrate => (Tone::Success, "Global packages installed"),
                Verb::Update if new.is_none() => (Tone::Attention, "Could not verify the installed version"),
                Verb::Update if old == new => (Tone::Attention, "Version unchanged"),
                Verb::Update => (Tone::Success, "Successfully updated"),
                Verb::Remove if after.is_some() => (Tone::Attention, "Still detected after removal"),
                Verb::Remove if plan.action.how == How::Delete => (Tone::Success, "Permanently deleted"),
                Verb::Remove if outcome.recovery.is_some() => (Tone::Success, "Moved to recovery"),
                Verb::Remove => (Tone::Success, "Successfully removed"),
            }
        };
        if verb == Verb::Migrate {
            if let Some(source) = old {
                fields.push(("From Node.js", source.to_string()));
            }
            if let Some(target) = plan
                .action
                .command
                .first()
                .and_then(|p| p.strip_suffix("/bin/node"))
                .and_then(|dir| dir.rsplit('/').next())
            {
                fields.push(("To Node.js", target.to_owned()));
            }
            fields.push(("Original copy", "Kept".into()));
        } else if let Some(version) = new.or(old) {
            let mut value = match (old, new) {
                (Some(from), Some(to)) if from != to => format!("{from} → {to}"),
                _ => version.to_owned(),
            };
            if let Some(item) = after.filter(|_| new.is_some()) {
                match item.status.word {
                    StatusWord::Current => value.push_str("  ·  Current"),
                    StatusWord::UpdateAvailable => value.push_str("  ·  Update available"),
                    _ => {}
                }
            }
            fields.push((if new.is_none() && verb != Verb::Remove { "Previous" } else { "Version" }, value));
        }
        if let Some(manager) = AdopterKind::of(&plan.action).filter(|_| verb == Verb::Adopt) {
            fields.push(("Managed by", manager.name().into()));
        } else if plan.action.how == How::Run && !plan.is_own() {
            fields.push(("Managed by", if plan.is_winget() { "winget".into() } else { plan.item.owner.label() }));
        }
        if outcome.recovery.is_some() {
            fields.push(("Previous copy", "Saved for recovery".into()));
        }
        if plan.action.how == How::Delete && after.is_none() {
            fields.push(("Space freed", human_size(plan.item.file.size)));
        }
        if tone == Tone::Success && verb == Verb::Update {
            if plan.is_own() {
                fields.push(("Next step", "Reopen Muster to use the new version.".into()));
            } else if plan.item.install.kind == InstallKind::Nvm && !plan.is_nvm_windows() {
                fields.push(("Next step", "Open a new terminal or run nvm use.".into()));
            }
        }
        if tone == Tone::Failure {
            fields.push(("Next step", "Open details for the command output.".into()));
        }
        fields.push(("Time", took(elapsed)));
        Self {
            title,
            tone,
            headline: headline.into(),
            fields,
            details,
            recovery: outcome.recovery.clone(),
            page: Page::Summary,
        }
    }

    pub fn restored(entry: &Recovery, elapsed: Duration) -> Self {
        let mut fields = Vec::new();
        if let Some(version) = &entry.moved.version {
            fields.push(("Version", version.clone()));
        }
        fields.push(("Location", "Original folder".into()));
        let mut details = format!("Restored to {}", entry.moved.origin);
        if let Some(undo) = &entry.undo {
            fields.push(("Next step", "The managed copy remains. See details to finish undoing adoption.".into()));
            details.push_str(&format!("\n\nTo remove the managed copy separately, run\n{undo}"));
        }
        fields.push(("Time", took(elapsed)));
        Self {
            title: format!("Restore {}", entry.moved.name),
            tone: if entry.undo.is_some() { Tone::Attention } else { Tone::Success },
            headline: "Original copy restored".into(),
            fields,
            details,
            recovery: None,
            page: Page::Summary,
        }
    }
}
