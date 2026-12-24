//! The skill panel only chooses what to review. Every preview and write
//! uses the same planner as the CLI.
use super::{
    Overlay, Request, Screen, Session,
    sheet::{Row, Sheet},
};
use crate::actions::sharing::{self, Mode, Plan};
use crate::skills::coverage::{self, Report};
use ratatui::crossterm::event::KeyCode;

#[derive(Clone, Debug)]
pub enum Task {
    Show { selector: String, local: bool },
    Share(String, String),
    Centralize(String, Mode, Vec<String>),
    Prefer(String, Vec<String>),
    Undo(String),
    Apply(Box<Plan>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Centralize,
    Recipients(Mode),
    Details,
    Share,
    Defaults,
    Recovery,
}

#[derive(Clone, Debug)]
pub struct Panel {
    pub report: Report,
    pub source: Option<String>,
    pub page: Page,
    chosen: Vec<String>,
    cursor: usize,
}

impl Session {
    pub fn skill_task(&self, task: Task) -> Overlay {
        let sys = self.sys.as_ref();
        let result = match task {
            Task::Show { selector, local } => coverage::inspect(sys, &selector, self.with_wsl).map(|report| {
                let chosen = report.preferred.as_ref().map(|p| p.roots.clone()).unwrap_or_default();
                let source = local.then_some(selector);
                Overlay::Skills(Box::new(Panel { report, source, page: Page::Overview, chosen, cursor: 1 }))
            }),
            Task::Apply(p) => sharing::apply(sys, &p).map(|text| {
                let result = match p.operation {
                    sharing::Operation::Centralize => "Verified one master. Undo before editing.",
                    sharing::Operation::Share => "Independent copy verified.",
                    sharing::Operation::Restore => "Original layout restored.",
                    sharing::Operation::Undo => "Copy moved to recovery.",
                    sharing::Operation::Prefer => "Defaults saved. Nothing was copied.",
                    sharing::Operation::Unchanged => "No changes.",
                };
                Overlay::SkillDone { name: p.name, result, text, details: false }
            }),
            other => {
                let plan = match other {
                    Task::Share(path, key) => sharing::share(sys, &path, &key),
                    Task::Centralize(path, mode, keys) => sharing::centralize(sys, &path, mode, &keys),
                    Task::Prefer(path, keys) => sharing::prefer(sys, &path, &keys),
                    Task::Undo(id) => sharing::undo(sys, &id),
                    _ => unreachable!(),
                };
                plan.map(|plan| {
                    if plan.unchanged() {
                        Overlay::Notice { title: plan.name.clone(), text: plan.preview() }
                    } else {
                        Overlay::SkillConfirm { plan: Box::new(plan), details: false }
                    }
                })
            }
        };
        result.unwrap_or_else(|text| Overlay::Notice { title: "Review skill".into(), text })
    }
}

impl Panel {
    fn can_share(&self) -> bool {
        self.source.is_some()
            && self.report.copies.first().is_some_and(|copy| copy.managed.is_none() && !copy.linked && copy.readable)
    }

    fn can_centralize(&self) -> bool {
        self.can_share()
            || (self.source.is_some()
                && self.report.copies.first().is_some_and(|c| c.readable && c.managed.is_none() && c.master.is_some()))
    }
}

pub(super) fn agent(name: &str) -> &str {
    match name {
        "claude" => "Claude",
        "codex" => "Codex",
        "pi" => "Pi",
        "opencode" => "OpenCode",
        "hermes" => "Hermes",
        "cursor" => "Cursor",
        "antigravity" => "Antigravity",
        "shared" => "Shared",
        "windows" => "Windows",
        "linux" => "Linux",
        _ => name,
    }
}

pub(super) fn names<T: AsRef<str>>(keys: &[T]) -> String {
    keys.iter().map(|s| agent(s.as_ref())).collect::<Vec<_>>().join(", ")
}

impl Sheet {
    fn readers(&mut self, plan: &Plan) {
        let extra: Vec<_> = plan.readers.iter().filter(|r| !plan.roots.contains(r)).collect();
        if !extra.is_empty() {
            self.warn(format!("May also be read by {}", names(&extra)));
        }
    }

    pub(super) fn review(plan: &Plan, details: bool, selected: Option<&crate::model::Item>) -> Self {
        let update = selected.is_some_and(|i| i.status.word == crate::model::StatusWord::UpdateAvailable);
        let source = || {
            selected
                .filter(|i| i.paths.found == plan.source)
                .and_then(|i| i.skill.as_ref())
                .map(|s| names(&s.agents))
                .unwrap_or_else(|| plan.source.clone())
        };
        use sharing::Operation::*;
        let title = format!("{} · {}", plan.name, agent(plan.environment()));
        if details {
            let mut page = Self::new(format!("Details · {title}"), " d back  esc back ");
            page.text(plan.preview());
            return page;
        }
        let mut page = Self::new(title, " y apply  n cancel  d details ");
        match plan.operation {
            Centralize | Restore => {
                let m = plan.migration().expect("migration always has a layout");
                let undo = plan.operation == Restore;
                page.title = format!("{} · {:?} · {}", if undo { "Undo" } else { "Share" }, m.mode, page.title);
                if undo {
                    page.pair("Restore", names(&plan.roots));
                    page.pair("Changes", format!("{} verified moves", m.moves));
                    page.text("Only unchanged files and links will move.");
                    page.pair("Readers", names(&plan.readers));
                } else {
                    if !m.links.is_empty() {
                        page.pair("Link to master", names(&m.links));
                    }
                    if !m.direct.is_empty() {
                        page.pair("Read directly", names(&m.direct));
                    }
                    if !m.separate.is_empty() {
                        page.pair("Keep separate", names(&m.separate));
                    }
                    let location = if m.mode == Mode::Universal { "~/.agents/skills" } else { "Muster data" };
                    page.pair(if m.existing { "Keep master" } else { "New master" }, location);
                    if m.originals > 0 {
                        page.text("Originals kept. Undo before editing.");
                    }
                    page.text("Edits affect all readers. Review scripts first.");
                    page.readers(plan);
                    if m.mode == Mode::Universal {
                        page.warn("Future agents can discover this skill.");
                    }
                    if update {
                        page.warn("Uses your local version. Update still available.");
                    }
                }
            }
            Prefer => {
                page.title = format!("Defaults · {}", page.title);
                page.pair("Source", source());
                page.pair("Suggest", names(&plan.roots));
                page.text("Saves a preference. No files are copied.");
                page.readers(plan);
            }
            Share => {
                page.title = format!("Copy · {}", page.title);
                page.pair("From", source());
                page.pair("To", names(&plan.roots));
                page.text("Independent copy. Review scripts first.");
                page.readers(plan);
                if update {
                    page.warn("Copies the installed version, without updating.");
                }
            }
            Undo => {
                page.title = format!("Undo copy · {}", page.title);
                page.pair("Move aside", names(&plan.roots));
                page.pair("Readers", names(&plan.readers));
                page.text("Keep this copy in recovery. Other copies stay put.");
            }
            Unchanged => page.text(plan.preview()),
        }
        for warning in &plan.warnings {
            page.warn(warning.clone());
        }
        page
    }
}

impl Panel {
    fn overview(&self, update: bool) -> Sheet {
        let mut page = Sheet::new(self.report.name.clone(), " d details  esc close ");
        let report = &self.report;
        let multiple = report.copies.len() > 1;
        let identical = multiple && report.copies.iter().skip(1).all(|c| c.relation == "Same files");
        let summary = if identical {
            format!("{} identical copies", report.copies.len())
        } else if multiple {
            format!("{} copies", report.copies.len())
        } else {
            "Availability".into()
        };
        page.title = format!("{} · {summary}", page.title);
        let cross_system = report.copies.iter().any(|c| c.environment != report.local);
        let simple = identical
            && !cross_system
            && report.preferred.is_none()
            && report.copies.iter().all(|c| c.readable && c.managed.is_none() && c.mode.is_none() && !c.linked);
        if simple {
            let agents: Vec<_> = report.copies.iter().flat_map(|c| &c.agents).collect();
            page.pair("Found in", names(&agents));
            page.pair("Selected", names(&report.copies[0].agents));
        }
        for (index, copy) in report.copies.iter().enumerate().filter(|_| !simple) {
            let mut label = names(&copy.agents);
            if cross_system {
                label = format!("{} · {label}", agent(&copy.environment));
            }
            let mut state = if let Some(manager) = &copy.managed {
                format!("managed by {manager}")
            } else if !copy.readable {
                "Cannot read".into()
            } else if let Some(mode) = &copy.mode {
                mode.clone()
            } else if copy.linked {
                "Linked".into()
            } else if index == 0 {
                "Selected".into()
            } else {
                String::new()
            };
            if index > 0 && (state.is_empty() || copy.relation != "Same files") {
                if !state.is_empty() {
                    state.push_str(" · ");
                }
                state.push_str(&copy.relation);
            }
            if report.preferred.as_ref().is_some_and(|p| p.source == copy.path) {
                state.push_str(" · default");
            }
            page.pair(&label, state);
        }
        for note in &report.notes {
            page.warn(note.clone());
        }
        if update {
            page.warn("Newer version available upstream.");
        }
        if self.source.is_none() {
            page.text("Read-only. Make changes inside WSL.");
        } else {
            page.keys = match (self.can_share(), self.can_centralize(), report.placements.is_empty()) {
                (true, _, true) => " c centralize  s copy  f defaults  d details ",
                (true, _, false) => " c centralize  s copy  f defaults  r undo  d details ",
                (_, true, _) => " c centralize  r undo  d details ",
                (_, _, false) => " r undo  d details ",
                _ => " d details  esc close ",
            };
        }
        page
    }
    /// Keep the source and automatic readers visible, without offering
    /// toggles that would do nothing. Number the remaining choices in order.
    fn choices(&self) -> Vec<(&coverage::Location, Option<usize>)> {
        let mut next = 0;
        self.report
            .locations
            .iter()
            .filter_map(|r| {
                let mut locked = false;
                if let Page::Recipients(mode) = self.page {
                    if r.key == "shared" {
                        return None;
                    }
                    locked = self.report.copies.first().is_some_and(|c| c.agents.contains(&r.key))
                        || (mode == Mode::Universal
                            && (self
                                .report
                                .locations
                                .iter()
                                .any(|loc| loc.key == "shared" && loc.readers.contains(&r.key))
                                || (r.key == "claude" && r.status == "Found")));
                }
                let number = (!locked).then(|| {
                    next += 1;
                    next
                });
                Some((r, number))
            })
            .collect()
    }

    pub(super) fn content(&self, update: bool) -> Sheet {
        let title = |task: &str| format!("{} · {task}", self.report.name);
        match self.page {
            Page::Overview => self.overview(update),
            Page::Centralize => {
                let mut page = Sheet::new(title("Where to share?"), " ↑↓ move  enter choose  esc back ");
                for (i, text) in [
                    "u  Universal    Use the shared folder",
                    "s  Selective    Link only chosen folders",
                    "i  Independent  Keep copies separate",
                ]
                .iter()
                .enumerate()
                {
                    page.rows.push(Row::Choice((*text).into(), self.cursor == i + 1));
                }
                page
            }
            Page::Details => {
                let mut page = Sheet::new(title("Details"), " d back  esc back ");
                page.text(self.report.details());
                page.text(self.report.summary());
                page
            }
            Page::Recipients(_) | Page::Share | Page::Defaults => {
                let (task, keys) = match self.page {
                    Page::Recipients(Mode::Universal) => ("Universal", " space toggle  enter review  esc back "),
                    Page::Recipients(_) => ("Selective", " space toggle  enter review  esc back "),
                    Page::Share => ("Copy to", " enter review  esc back "),
                    _ => ("Default destinations", " space toggle  enter review  esc back "),
                };
                let mut page = Sheet::new(title(task), keys);
                let choices = self.choices();
                let included: Vec<_> = choices.iter().filter(|(_, n)| n.is_none()).map(|(r, _)| &r.key).collect();
                if !included.is_empty() {
                    page.pair("Included", names(&included));
                }
                for (r, n) in choices {
                    let Some(n) = n else { continue };
                    let selected = self.chosen.contains(&r.key);
                    let mark = if self.page == Page::Share {
                        if selected { "★" } else { " " }
                    } else if selected {
                        "[x]"
                    } else {
                        "[ ]"
                    };
                    let state = match r.status.as_str() {
                        "Found" if self.page == Page::Share => " · already here",
                        "Found" => " · installed",
                        "No copy found" => "",
                        s if s.starts_with("No copy here") => " · may already see it",
                        _ => " · check folder",
                    };
                    page.rows.push(Row::Choice(format!("{n}  {mark}  {}{state}", agent(&r.key)), n == self.cursor));
                }
                page
            }
            Page::Recovery => {
                let mut page = Sheet::new(title("Undo"), " number review  esc back ");
                for (i, p) in self.report.placements.iter().take(9).enumerate() {
                    page.pair(&format!("{}  {}", i + 1, p.status), &p.destination);
                }
                if self.report.placements.is_empty() {
                    page.text("No saved changes.");
                }
                if self.report.placements.len() > 9 {
                    page.text("More in muster skills history.");
                }
                page
            }
        }
    }

    pub(super) fn key(mut self: Box<Self>, screen: &mut Screen, key: KeyCode) -> Option<Request> {
        let source = self.source.clone();
        let old = self.page.clone();
        let count = match self.page {
            Page::Centralize => 3,
            Page::Share | Page::Defaults | Page::Recipients(_) => {
                self.choices().iter().filter(|(_, n)| n.is_some()).count()
            }
            _ => 0,
        };
        let key = if count == 0 {
            key
        } else {
            match key {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.cursor = self.cursor.saturating_sub(1).max(1);
                    key
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.cursor = (self.cursor + 1).min(count);
                    key
                }
                KeyCode::Enter if self.page == Page::Centralize => KeyCode::Char(['u', 's', 'i'][self.cursor - 1]),
                KeyCode::Char(' ') | KeyCode::Enter if self.page == Page::Share || key == KeyCode::Char(' ') => {
                    KeyCode::Char((b'0' + self.cursor as u8) as char)
                }
                _ => key,
            }
        };
        let task = match (&self.page, key) {
            (Page::Overview, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) => return None,
            (Page::Overview, KeyCode::Char('d')) => {
                self.page = Page::Details;
                None
            }
            (Page::Overview, KeyCode::Char('c')) if self.can_centralize() => {
                self.page = Page::Centralize;
                None
            }
            (Page::Centralize, KeyCode::Char(key @ ('u' | 's'))) => {
                self.chosen.clear();
                self.page = Page::Recipients(if key == 'u' { Mode::Universal } else { Mode::Selective });
                None
            }
            (Page::Centralize, KeyCode::Char('i')) => {
                self.page = Page::Overview;
                None
            }
            (Page::Recipients(mode), KeyCode::Enter) => Some(Task::Centralize(source?, *mode, self.chosen.clone())),
            (Page::Recipients(_), KeyCode::Esc) => {
                self.chosen = self.report.preferred.as_ref().map(|p| p.roots.clone()).unwrap_or_default();
                self.page = Page::Centralize;
                None
            }
            (Page::Overview, KeyCode::Char('s')) if self.can_share() => {
                self.page = Page::Share;
                None
            }
            (Page::Overview, KeyCode::Char('f')) if self.can_share() => {
                self.page = Page::Defaults;
                None
            }
            (Page::Overview, KeyCode::Char('r')) if source.is_some() => {
                self.page = Page::Recovery;
                None
            }
            (Page::Defaults, KeyCode::Enter) if !self.chosen.is_empty() => {
                Some(Task::Prefer(source?, self.chosen.clone()))
            }
            (page, KeyCode::Char(n @ '1'..='9')) => {
                let i = usize::from(n as u8 - b'1');
                let choice = self.choices().into_iter().find(|(_, n)| *n == Some(i + 1)).map(|(r, _)| r.key.clone());
                match page {
                    Page::Share => choice.zip(source).map(|(r, path)| Task::Share(path, r)),
                    Page::Defaults | Page::Recipients(_) => {
                        if let Some(key) = choice {
                            self.cursor = i + 1;
                            if self.chosen.contains(&key) {
                                self.chosen.retain(|v| *v != key)
                            } else {
                                self.chosen.push(key)
                            }
                        }
                        None
                    }
                    Page::Recovery => self.report.placements.get(i).map(|p| Task::Undo(p.id.clone())),
                    _ => None,
                }
            }
            (Page::Details, KeyCode::Char('d')) | (_, KeyCode::Esc) => {
                if self.page == Page::Defaults {
                    self.chosen = self.report.preferred.as_ref().map(|p| p.roots.clone()).unwrap_or_default();
                }
                self.page = Page::Overview;
                None
            }
            _ => None,
        };
        if let Some(task) = task {
            return Some(Request::Skill(task));
        }
        if old != self.page {
            self.cursor = if self.page == Page::Share {
                self.choices().into_iter().find(|(r, _)| r.status != "Found").and_then(|(_, n)| n).unwrap_or(1)
            } else {
                1
            };
            screen.panel = Default::default();
        }
        screen.overlay = Overlay::Skills(self);
        None
    }
}
