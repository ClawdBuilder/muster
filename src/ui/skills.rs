//! The skill panel only chooses what to review. Every preview and write
//! uses the same planner as the CLI.
use super::{Overlay, Request, Screen, Session};
use crate::actions::sharing::{self, Plan};
use crate::skills::coverage::{self, Report};
use ratatui::crossterm::event::KeyCode;

#[derive(Clone, Debug)]
pub enum Task {
    Show { selector: String, local: bool },
    Share(String, String),
    Prefer(String, Vec<String>),
    Undo(String),
    Apply(Box<Plan>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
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
}

impl Session {
    pub fn skill_task(&self, task: Task) -> Overlay {
        let sys = self.sys.as_ref();
        let result = match task {
            Task::Show { selector, local } => coverage::inspect(sys, &selector, self.with_wsl).map(|report| {
                let chosen = report.preferred.as_ref().map(|p| p.roots.clone()).unwrap_or_default();
                let source = local.then_some(selector);
                Overlay::Skills(Box::new(Panel { report, source, page: Page::Overview, chosen }))
            }),
            Task::Apply(p) => {
                sharing::apply(sys, &p).map(|text| Overlay::Notice { title: format!("{} · Done", p.name), text })
            }
            other => {
                let plan = match other {
                    Task::Share(path, key) => sharing::share(sys, &path, &key),
                    Task::Prefer(path, keys) => sharing::prefer(sys, &path, &keys),
                    Task::Undo(id) => sharing::undo(sys, &id),
                    _ => unreachable!(),
                };
                plan.map(|plan| {
                    if plan.unchanged() {
                        Overlay::Notice { title: plan.name.clone(), text: plan.preview() }
                    } else {
                        Overlay::SkillConfirm(Box::new(plan))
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

    pub fn content(&self) -> (String, &'static str) {
        let local = self.source.is_some();
        match self.page {
            Page::Overview => {
                let mut text = self.report.summary();
                let keys = if !local {
                    text.push_str("\nRead-only here. Open Muster inside WSL to make changes.");
                    " d diff  esc close "
                } else if !self.can_share() {
                    text.push_str("\nChoose a plain, readable personal copy to share.");
                    " d diff  r undo  esc close "
                } else {
                    " d diff  s share  f defaults  r undo "
                };
                (text, keys)
            }
            Page::Details => (self.report.details(), " d back  esc back "),
            Page::Defaults | Page::Share => {
                let mut lines = vec![if self.page == Page::Defaults {
                    "Choose default recipients. Nothing is copied.".to_owned()
                } else {
                    "Choose one destination to review.".to_owned()
                }];
                for (i, r) in self.report.locations.iter().enumerate() {
                    let mark = if self.chosen.contains(&r.key) { "★" } else { " " };
                    lines.push(format!("{} {mark} {} · {}  ({})", i + 1, r.key, r.status, r.readers.join(", ")));
                }
                (
                    lines.join("\n"),
                    if self.page == Page::Defaults {
                        " number toggle  enter review  esc back "
                    } else {
                        " number review  esc back "
                    },
                )
            }
            Page::Recovery => {
                let mut lines = vec!["Choose a placement to review. Changed copies stay in place.".into()];
                for (i, p) in self.report.placements.iter().take(9).enumerate() {
                    lines.push(format!("{}  {}\n   {}", i + 1, p.status, p.destination));
                }
                if self.report.placements.is_empty() {
                    lines.push("No saved placements.".into())
                }
                if self.report.placements.len() > 9 {
                    lines.push("See all placements with muster skills history.".into())
                }
                (lines.join("\n"), " number review  esc back ")
            }
        }
    }

    pub(super) fn key(mut self: Box<Self>, screen: &mut Screen, key: KeyCode) -> Option<Request> {
        let source = self.source.clone();
        let old = self.page.clone();
        let task = match (&self.page, key) {
            (Page::Overview, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) => return None,
            (Page::Overview, KeyCode::Char('d')) => {
                self.page = Page::Details;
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
                let choice = self.report.locations.get(i);
                match page {
                    Page::Share => choice.zip(source).map(|(r, path)| Task::Share(path, r.key.clone())),
                    Page::Defaults => {
                        if let Some(r) = choice {
                            if self.chosen.contains(&r.key) {
                                self.chosen.retain(|v| v != &r.key)
                            } else {
                                self.chosen.push(r.key.clone())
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
            screen.panel = Default::default();
        }
        screen.overlay = Overlay::Skills(self);
        None
    }
}
