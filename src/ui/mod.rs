//! The screen: its state, its keys, and the loop that draws it.
//!
//! The state ([`Screen`]) and the work behind the keys ([`Session`]) do not
//! touch the terminal, so the tests drive them with a made-up machine. Only
//! [`run`] reads keys and draws.

mod appearance;
mod popup;
pub mod result;
mod sheet;
use result::{ActionResult, Page};
pub mod skills;
pub mod theme;
pub mod view;

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::Rect;

use crate::actions::{self, Outcome, Output, Plan, adopt};
use crate::catalog::Catalog;
use crate::checks::{self, Event, Options};
use crate::holds;
use crate::latest;
use crate::managers::AdopterKind;
use crate::model::{self, Action, How, InstallKind, Item, Kind, Note, StatusWord, Summary, SystemRef, Verb};
use crate::output::table;
use crate::platform::Dirs;
use crate::probe::{self, Probe, version};
use crate::system::System;
use crate::system::console::Console;
use crate::wsl::{self, WslRows};
use theme::Theme;

/// The heading of the rows that something else manages.
pub const MANAGED: &str = "Managed by something else";

/// True for a row that needs the user: an update, a failure, or a reading
/// that did not end in an answer. A held row never does: the user chose its
/// version.
pub fn needs_attention(item: &Item) -> bool {
    !item.is_held()
        && matches!(
            item.status.word,
            StatusWord::UpdateAvailable | StatusWord::Broken | StatusWord::NotChecked | StatusWord::CannotTell
        )
}

/// True when this point is inside the area.
fn inside(area: Rect, at: (u16, u16)) -> bool {
    let (x, y) = at;
    x >= area.x && x < area.right() && y >= area.y && y < area.bottom()
}

/// What the loading thread reports.
pub enum Msg {
    /// The scan is done: the rows, with their slow readings still to come.
    Scan {
        catalog: Arc<Catalog>,
        system: SystemRef,
        items: Vec<Item>,
        notes: Vec<Note>,
        readings: usize,
        /// The home folder, written as `~` on the screen.
        home: Option<String>,
    },
    /// One installed or latest version arrived.
    Reading(Event),
    /// The rows of the WSL system arrived.
    Wsl(WslRows),
    /// Every reading has arrived or run out of time.
    Closed,
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Heading {
        title: String,
        count: usize,
    },
    /// A row: the position of its item.
    Row(usize),
    Gap,
}

/// One group of rows: its heading, and whether its rows are listed one by
/// one or only counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub rows: Vec<usize>,
    pub listed: bool,
}

/// What is drawn over the list.
#[derive(Clone, Debug, Default)]
pub enum Overlay {
    #[default]
    None,
    Skills(Box<skills::Panel>),
    Colours(Box<appearance::Picker>),
    SkillConfirm {
        plan: Box<actions::sharing::Plan>,
        details: bool,
    },
    SkillDone {
        name: String,
        result: &'static str,
        text: String,
        details: bool,
    },
    SavingSkill,
    Checking {
        title: String,
    },
    /// The exact command, waiting for yes or no.
    Confirm(Box<Plan>),
    /// More than one manager can take a program copied by hand: one plan for
    /// each, waiting for the number of one.
    Choose {
        title: String,
        choices: Vec<Plan>,
    },
    Result(Box<ActionResult>),
    AdoptHint {
        item_id: String,
        title: String,
        managers: String,
        details: String,
    },
    /// Text that any key closes.
    Notice {
        title: String,
        text: String,
    },
    /// An action is running. No key closes it.
    Running {
        title: String,
        /// The command, or what muster itself is doing.
        what: String,
        /// What to expect while it runs.
        note: String,
        /// How long it has run. The loop keeps this up to date.
        elapsed: Duration,
        console: Console,
        has_command: bool,
        details: bool,
        versions: Option<String>,
    },
    Help,
}

/// One place the mouse can click, as the last draw laid it out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Click {
    pub area: Rect,
    pub what: ClickWhat,
}

/// What a click on a recorded place does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickWhat {
    /// A group in the sidebar: its place among the groups shown.
    Group(usize),
    /// The view of all rows.
    All,
    /// The view of only the rows that need the user.
    Attention,
    /// The notes.
    Notes,
    /// A row of the list: its place among the visible rows.
    Row(usize),
}

/// What the last drawn frame answers to the mouse. The view fills it in on
/// every draw; a click or a turn of the wheel looks only at these regions.
/// Nothing is recorded while an overlay is up, the filter is being typed,
/// or the window is too small.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mouse {
    pub clicks: Vec<Click>,
    /// The sidebar: its wheel steps the groups.
    pub sidebar: Option<Rect>,
    /// The rows of the list: their wheel scrolls the list.
    pub list: Option<Rect>,
    /// The record of the selected row: its wheel scrolls it.
    pub detail: Option<Rect>,
}

/// What a key asks of the loop.
#[derive(Clone, Debug)]
pub enum Request {
    Skill(skills::Task),
    SaveColours(appearance::Settings),
    Quit,
    Refresh,
    /// Work out the action for the selected row and show it.
    Plan(Verb),
    /// The user said yes to this plan.
    Run(Box<Plan>),
    Restore(Box<actions::Recovery>),
    /// Hold the selected row at its version, or release its hold.
    Hold,
}

#[derive(Clone, Debug, Default)]
struct PanelScroll {
    top: usize,
    page: usize,
    last: usize,
    reviewed: bool,
    program_details: bool,
}

/// Everything the screen shows.
#[derive(Clone, Debug)]
pub struct Screen {
    pub system: Option<SystemRef>,
    /// The home folder of this system. Paths in it are shown from `~`.
    pub home: Option<String>,
    pub items: Vec<Item>,
    pub notes: Vec<Note>,
    /// The scan has not reported yet.
    pub scanning: bool,
    /// Slow readings still to come.
    pub readings: usize,
    pub wsl_pending: bool,
    pub offline: bool,
    pub filter: String,
    /// The filter is being typed.
    pub typing: bool,
    /// List the rows that something else manages one by one.
    pub show_managed: bool,
    /// An expanded nvm group is keyed by the active item, including its system.
    node_group: Option<String>,
    skill_group: Option<String>,
    /// The detail of the selected row fills the screen.
    pub expanded: bool,
    /// Only the rows that need the user are listed.
    pub attention_only: bool,
    pub overlay: Overlay,
    colours: appearance::Settings,
    /// What the last drawn frame laid out for the mouse.
    pub mouse: Mouse,
    panel: PanelScroll,
    too_small: bool,
    console_size: (u16, u16),
    wsl_notes: Vec<Note>,
    // Results from a scan that began before an action are now stale.
    refreshed: bool,
    /// One line for the user, shown until the next key.
    pub message: Option<String>,
    /// The id of the selected row, and its place when that row is gone.
    selected: Option<String>,
    fallback: usize,
    /// The first list line in sight. The view keeps the selection in sight.
    pub top: usize,
    /// How far a page key moves. Set by the view.
    pub page: usize,
    /// The first line of the detail in sight.
    pub detail_top: usize,
    /// How far a page key moves the expanded detail. Set by the view.
    pub detail_page: usize,
}

impl Screen {
    pub fn new(offline: bool, with_wsl: bool) -> Screen {
        Screen {
            system: None,
            home: None,
            items: Vec::new(),
            notes: Vec::new(),
            scanning: true,
            readings: 0,
            wsl_pending: with_wsl,
            offline,
            filter: String::new(),
            typing: false,
            show_managed: false,
            node_group: None,
            skill_group: None,
            expanded: false,
            attention_only: false,
            overlay: Overlay::None,
            colours: appearance::Settings::default(),
            mouse: Mouse::default(),
            panel: PanelScroll::default(),
            too_small: false,
            console_size: (14, 76),
            wsl_notes: Vec::new(),
            refreshed: false,
            message: None,
            selected: None,
            fallback: 0,
            top: 0,
            page: 10,
            detail_top: 0,
            detail_page: 10,
        }
    }

    /// True when every word of the filter is somewhere in the row, and the
    /// row needs the user when only those are listed.
    fn matches(&self, item: &Item) -> bool {
        if self.attention_only && !self.requires_attention(item) {
            return false;
        }
        let wanted = self.filter.trim().to_lowercase();
        if wanted.is_empty() {
            return true;
        }
        let mut row = format!(
            "{} {} {} {} {} {}{}",
            item.name,
            if self.inactive_node(item) { "inactive" } else { item.status.word.as_str() },
            item.owner.label(),
            item.system.label(),
            item.paths.found,
            item.kind.as_str(),
            if item.is_held() { " held" } else { "" }
        )
        .to_lowercase();
        if let Some(skill) = &item.skill {
            row.push_str(
                &format!(
                    " {} {} {} {}",
                    skill.agents.join(" "),
                    skill.description,
                    skill.source.as_deref().unwrap_or_default(),
                    crate::skills::Skill::label(item)
                )
                .to_lowercase(),
            );
        }
        wanted.split_whitespace().all(|word| row.contains(word))
    }

    fn node_parent(&self, item: &Item) -> Option<&Item> {
        if item.install.kind != InstallKind::Nvm {
            return None;
        }
        let first = item.paths.shadowed_by.as_deref()?;
        self.items.iter().find(|active| {
            active.install.kind == InstallKind::Nvm
                && active.system == item.system
                && active.install.prefix == item.install.prefix
                && item.install.prefix.is_some()
                && active.paths.shadowed_by.is_none()
                && item.system.kind.same(&active.paths.found, first)
        })
    }

    // The active version is the update target. Keep problems and holds
    // visible on older versions, but don't count them as pending upgrades.
    fn inactive_node(&self, item: &Item) -> bool {
        matches!(item.status.word, StatusWord::UpdateAvailable | StatusWord::Current)
            && self.node_parent(item).is_some()
    }

    fn requires_attention(&self, item: &Item) -> bool {
        needs_attention(item) && !self.inactive_node(item)
    }

    fn node_count(&self, item: &Item) -> usize {
        if item.install.kind != InstallKind::Nvm {
            return 0;
        }
        let active = self.node_parent(item).unwrap_or(item);
        1 + self
            .items
            .iter()
            .filter(|other| {
                other.install.kind == InstallKind::Nvm
                    && other.system == active.system
                    && other.install.prefix == active.install.prefix
                    && other
                        .paths
                        .shadowed_by
                        .as_deref()
                        .is_some_and(|p| active.system.kind.same(p, &active.paths.found))
            })
            .count()
    }

    // Group only rows with the same visible evidence. File equality is
    // checked on demand in Skills, never inferred from a matching name.
    fn skill_sets(&self, filtered: bool) -> std::collections::BTreeMap<usize, Vec<usize>> {
        let mut groups = std::collections::BTreeMap::new();
        for (index, item) in self.items.iter().enumerate() {
            if let Some(skill) = &item.skill
                && (!filtered || self.matches(item))
                && !table::is_managed(item)
            {
                let key = (&item.name, item.system.label(), view::tui_status(item), &skill.source, item.owner.label());
                groups.entry(key).or_insert_with(Vec::new).push(index);
            }
        }
        groups
            .into_values()
            .filter(|rows| rows.len() > 1)
            .map(|mut rows| {
                rows.sort_by_key(|i| &self.items[*i].paths.found);
                let head = rows[0];
                (head, rows)
            })
            .collect()
    }

    fn hidden_skills(&self, filtered: bool) -> std::collections::BTreeSet<usize> {
        self.skill_sets(filtered)
            .into_iter()
            .filter(|(head, _)| self.skill_group.as_ref() != Some(&self.items[*head].id))
            .flat_map(|(_, rows)| rows.into_iter().skip(1))
            .collect()
    }

    fn toggle_versions(&mut self) {
        if let Some(index) = self.selected_index().filter(|i| self.items[*i].kind == Kind::Skill) {
            if let Some((head, _)) = self.skill_sets(true).into_iter().find(|(_, rows)| rows.contains(&index)) {
                let id = self.items[head].id.clone();
                self.skill_group = (self.skill_group.as_ref() != Some(&id)).then(|| id.clone());
                self.selected = Some(id);
                self.expanded = false;
                self.detail_top = 0;
            }
            return;
        }
        let Some(item) = self.selected().filter(|i| self.node_count(i) > 1) else { return };
        let id = self.node_parent(item).unwrap_or(item).id.clone();
        self.node_group = (self.node_group.as_ref() != Some(&id)).then(|| id.clone());
        self.selected = Some(id);
        self.expanded = false;
        self.detail_top = 0;
    }

    /// The rows of one kind, or with no kind the rows something else manages.
    fn group(&self, kind: Option<Kind>) -> Vec<usize> {
        let mut rows: Vec<usize> = (0..self.items.len())
            .filter(|&index| {
                let item = &self.items[index];
                let here = match kind {
                    Some(kind) => item.kind == kind && !table::is_managed(item),
                    None => table::is_managed(item),
                };
                here && self.matches(item)
                    && !self
                        .node_parent(item)
                        .is_some_and(|parent| self.node_group.as_ref() != Some(&parent.id) && self.matches(parent))
            })
            .collect();
        if kind == Some(Kind::Skill) && rows.len() > 1 {
            let hidden = self.hidden_skills(true);
            rows.retain(|i| !hidden.contains(i));
        }
        rows.sort_by_cached_key(|&index| {
            let item = &self.items[index];
            let parent = self.node_parent(item);
            (
                item.name.to_lowercase(),
                item.system.label(),
                parent.unwrap_or(item).paths.found.clone(),
                parent.is_some(),
                item.paths.found.clone(),
            )
        });
        rows
    }

    /// True when the managed rows are listed one by one: asked for, or a
    /// filter is looking for them.
    pub fn managed_listed(&self) -> bool {
        self.show_managed || !self.filter.trim().is_empty()
    }

    /// The groups that have rows, in the order shown.
    pub fn groups(&self) -> Vec<Group> {
        let kinds = Kind::ALL.iter().map(|kind| Group {
            title: kind.heading().to_string(),
            rows: self.group(Some(*kind)),
            listed: true,
        });
        let managed = std::iter::once(Group {
            title: MANAGED.to_string(),
            rows: self.group(None),
            listed: self.managed_listed(),
        });
        kinds.chain(managed).filter(|group| !group.rows.is_empty()).collect()
    }

    /// The list from top to bottom: a heading for each group that has rows.
    pub fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for group in self.groups() {
            if !lines.is_empty() {
                lines.push(Line::Gap);
            }
            lines.push(Line::Heading { title: group.title, count: group.rows.len() });
            if group.listed {
                lines.extend(group.rows.into_iter().map(Line::Row));
            }
        }
        lines
    }

    /// The items of the rows that can be selected, in the order shown.
    pub fn visible(&self) -> Vec<usize> {
        self.lines()
            .into_iter()
            .filter_map(|line| if let Line::Row(index) = line { Some(index) } else { None })
            .collect()
    }

    /// The place of the selected row among the visible ones.
    pub fn position(&self) -> Option<usize> {
        self.position_in(&self.visible())
    }

    fn position_in(&self, visible: &[usize]) -> Option<usize> {
        if visible.is_empty() {
            return None;
        }
        let by_id = self.selected.as_ref().and_then(|id| visible.iter().position(|&index| &self.items[index].id == id));
        Some(by_id.unwrap_or(self.fallback.min(visible.len() - 1)))
    }

    pub fn selected(&self) -> Option<&Item> {
        self.selected_index().map(|index| &self.items[index])
    }

    /// The item of the selected row.
    pub fn selected_index(&self) -> Option<usize> {
        let visible = self.visible();
        self.position_in(&visible).map(|position| visible[position])
    }

    /// Moves to the first row of the next group, or of the one before. The
    /// last group is followed by the first.
    fn jump(&mut self, forward: bool) {
        let groups: Vec<Group> = self.groups().into_iter().filter(|group| group.listed).collect();
        let visible = self.visible();
        let Some(chosen) = self.selected_index() else { return };
        let Some(at) = groups.iter().position(|group| group.rows.contains(&chosen)) else { return };
        let next = if forward { (at + 1) % groups.len() } else { (at + groups.len() - 1) % groups.len() };
        if let Some(position) = visible.iter().position(|&index| index == groups[next].rows[0]) {
            self.select(position);
            self.align_group(groups[next].rows[0]);
        }
    }

    /// Moves to the next row that needs the user, or to the one before. Past
    /// the last such row comes the first.
    fn next_attention(&mut self, forward: bool) {
        let visible = self.visible();
        let count = visible.len();
        let at = self.position().unwrap_or(0);
        let found = (1..=count)
            .map(|step| if forward { (at + step) % count } else { (at + 2 * count - step) % count })
            .find(|&position| self.requires_attention(&self.items[visible[position]]));
        match found {
            Some(position) => self.select(position),
            None => self.message = Some("No visible row needs attention.".to_string()),
        }
    }

    /// Selects the first row of the group at this place in the sidebar. The
    /// rows something else manages are listed first when they are only
    /// counted.
    fn go_to_group(&mut self, place: usize) {
        let Some(group) = self.groups().into_iter().nth(place) else { return };
        if !group.listed {
            self.show_managed = true;
        }
        if let Some(&first) = group.rows.first() {
            let id = self.items[first].id.clone();
            self.select_id(&id);
            self.align_group(first);
        }
    }

    fn align_group(&mut self, first: usize) {
        if let Some(line) = self.lines().iter().position(|line| matches!(line, Line::Row(i) if *i == first)) {
            self.top = line.saturating_sub(1);
        }
    }

    /// Selects the row at this place, or the nearest one.
    pub fn select(&mut self, position: usize) {
        let visible = self.visible();
        let Some(last) = visible.len().checked_sub(1) else { return };
        let position = position.min(last);
        self.selected = Some(self.items[visible[position]].id.clone());
        self.fallback = position;
        self.detail_top = 0;
    }

    /// Selects the row with this id, when it is in sight.
    pub fn select_id(&mut self, id: &str) -> bool {
        let visible = self.visible();
        match visible.iter().position(|&index| self.items[index].id == id) {
            Some(position) => {
                self.select(position);
                true
            }
            None => false,
        }
    }

    fn step(&mut self, by: isize) {
        if let Some(position) = self.position() {
            self.select(position.saturating_add_signed(by));
        }
    }

    /// The counts for the summary line.
    pub fn summary(&self) -> Summary {
        Summary::of(&self.items)
    }

    /// What is still being read, when something is.
    pub fn loading(&self) -> Option<String> {
        if self.scanning {
            Some("reading the folders on PATH".to_string())
        } else if self.readings > 0 {
            let noun = if self.readings == 1 { "version" } else { "versions" };
            Some(format!("{} {noun} still to come", self.readings))
        } else if self.wsl_pending {
            Some("reading WSL".to_string())
        } else {
            None
        }
    }

    /// Takes in a report from the loading thread.
    pub fn absorb(&mut self, msg: Msg) {
        match msg {
            Msg::Scan { system, items, notes, readings, home, .. } => {
                self.refreshed = false;
                self.wsl_notes.clear();
                self.system = Some(system);
                self.home = home;
                self.items = items;
                self.notes = notes;
                self.readings = readings;
                self.scanning = false;
            }
            Msg::Reading(_) | Msg::Closed if self.refreshed => {}
            Msg::Reading(event) => {
                checks::apply(&mut self.items, event);
                self.readings = self.readings.saturating_sub(1);
            }
            Msg::Closed => {
                checks::close(&mut self.items);
                self.readings = 0;
            }
            Msg::Wsl(rows) => {
                self.items.extend(rows.items);
                self.wsl_notes = rows.notes;
                self.notes.extend(self.wsl_notes.iter().cloned());
                self.wsl_pending = false;
            }
        }
    }

    /// Tells the panel of a running action how long it has run.
    pub fn set_elapsed(&mut self, now: Duration) {
        if let Overlay::Running { elapsed, .. } = &mut self.overlay {
            *elapsed = now;
        }
    }

    /// Acts on one key. Returns what the loop has to do, when the key asks
    /// for more than a change of the screen.
    pub fn on_key(&mut self, key: KeyEvent) -> Option<Request> {
        if matches!(self.overlay, Overlay::SavingSkill) {
            return None;
        }
        // While an updater owns the keyboard, none of its keystrokes may
        // trigger a second action or close Muster.
        if let Overlay::Running { console, details, has_command, .. } = &mut self.overlay {
            if !self.too_small && *has_command {
                popup::key(console, details, key);
            }
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(Request::Quit);
        }
        if self.too_small {
            return (key.code == KeyCode::Char('q')).then_some(Request::Quit);
        }
        self.message = None;
        let choosing = matches!(&self.overlay, Overlay::Skills(p) if matches!(p.page,
            skills::Page::Share | skills::Page::Defaults | skills::Page::Recipients(_)));
        if !matches!(self.overlay, Overlay::None)
            && self.panel.last > 0
            && !(choosing && matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::Char(' ' | 'j' | 'k')))
        {
            let scroll = &mut self.panel;
            let next = match key.code {
                KeyCode::Up | KeyCode::Char('k') => Some(scroll.top.saturating_sub(1)),
                KeyCode::Down | KeyCode::Char('j') => Some(scroll.top + 1),
                KeyCode::PageUp => Some(scroll.top.saturating_sub(scroll.page)),
                KeyCode::PageDown | KeyCode::Char(' ') => Some(scroll.top + scroll.page),
                KeyCode::Home | KeyCode::Char('g') => Some(0),
                KeyCode::End | KeyCode::Char('G') => Some(scroll.last),
                _ => None,
            };
            if let Some(top) = next {
                scroll.top = top.min(scroll.last);
                return None;
            }
            if (matches!(self.overlay, Overlay::Confirm(_) | Overlay::SkillConfirm { .. })
                || matches!(&self.overlay, Overlay::Result(r) if r.page == Page::ConfirmRestore))
                && matches!(key.code, KeyCode::Char('y' | 'Y'))
                && scroll.top < scroll.last
            {
                return None;
            }
        }
        match std::mem::take(&mut self.overlay) {
            Overlay::Skills(panel) => return panel.key(self, key.code),
            Overlay::Colours(picker) => return picker.key(&mut self.overlay, key.code),
            Overlay::SavingSkill => unreachable!(),
            Overlay::SkillDone { name, result, text, details } => {
                if key.code == KeyCode::Char('d') || (details && key.code == KeyCode::Esc) {
                    self.overlay = Overlay::SkillDone { name, result, text, details: !details };
                    self.panel = PanelScroll::default();
                }
                return None;
            }
            Overlay::SkillConfirm { plan, details } => {
                match key.code {
                    KeyCode::Char('y' | 'Y') if !details && self.panel.reviewed => {
                        return Some(Request::Skill(skills::Task::Apply(plan)));
                    }
                    KeyCode::Char('d') | KeyCode::Esc if details || key.code == KeyCode::Char('d') => {
                        self.panel = PanelScroll::default();
                        self.overlay = Overlay::SkillConfirm { plan, details: !details };
                    }
                    KeyCode::Esc | KeyCode::Char('n' | 'N' | 'q') => {}
                    _ => self.overlay = Overlay::SkillConfirm { plan, details },
                }
                return None;
            }
            Overlay::Checking { title } => match key.code {
                KeyCode::Char('q') => return Some(Request::Quit),
                KeyCode::Esc => return None,
                KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k') => {}
                _ => {
                    self.overlay = Overlay::Checking { title };
                    return None;
                }
            },
            Overlay::Confirm(plan) => {
                if key.code == KeyCode::Char('d') || (self.panel.program_details && key.code == KeyCode::Esc) {
                    self.panel = PanelScroll { program_details: !self.panel.program_details, ..Default::default() };
                    self.overlay = Overlay::Confirm(plan);
                    return None;
                }
                if self.panel.program_details && !matches!(key.code, KeyCode::Char('n' | 'N' | 'q')) {
                    self.overlay = Overlay::Confirm(plan);
                    return None;
                }
                return match key.code {
                    KeyCode::Char('p')
                        if !self.offline
                            && plan.can_review_globals()
                            && self.selected().is_some_and(|i| i.id == plan.item.id) =>
                    {
                        self.panel = PanelScroll::default();
                        Some(Request::Plan(Verb::Migrate))
                    }
                    KeyCode::Char('y' | 'Y') => Some(Request::Run(plan)),
                    KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc => {
                        self.message = Some("Nothing was changed.".to_string());
                        None
                    }
                    _ => {
                        self.overlay = Overlay::Confirm(plan);
                        None
                    }
                };
            }
            Overlay::Choose { title, mut choices } => {
                match key.code {
                    KeyCode::Char(digit @ '1'..='9') if usize::from(digit as u8 - b'0') <= choices.len() => {
                        self.panel = PanelScroll::default();
                        let chosen = choices.swap_remove(usize::from(digit as u8 - b'1'));
                        self.overlay = if chosen.blocked.is_some() {
                            Overlay::Notice { title, text: view::tilde(&blocked_text(&chosen), self.home.as_deref()) }
                        } else {
                            Overlay::Confirm(Box::new(chosen))
                        };
                    }
                    KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc => {
                        self.message = Some("Nothing was changed.".to_string());
                    }
                    _ => self.overlay = Overlay::Choose { title, choices },
                }
                return None;
            }
            Overlay::Result(mut result) => {
                let previous = result.page;
                result.page = match (result.page, key.code) {
                    (Page::ConfirmRestore, KeyCode::Char('y' | 'Y')) => {
                        return result.recovery.take().map(|r| Request::Restore(Box::new(r)));
                    }
                    (Page::ConfirmRestore, KeyCode::Esc | KeyCode::Char('n' | 'N')) => Page::Recovery,
                    (Page::ConfirmRestore, _) => Page::ConfirmRestore,
                    (Page::Recovery, KeyCode::Enter) if result.recovery.is_some() => Page::ConfirmRestore,
                    (Page::Details, KeyCode::Char('d') | KeyCode::Esc | KeyCode::Enter)
                    | (Page::Recovery, KeyCode::Char('r') | KeyCode::Esc) => Page::Summary,
                    (_, KeyCode::Char('d')) => Page::Details,
                    (_, KeyCode::Char('r')) if result.recovery.is_some() => Page::Recovery,
                    (_, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q')) => return None,
                    (page, _) => page,
                };
                if previous != result.page {
                    self.panel = PanelScroll::default();
                }
                self.overlay = Overlay::Result(result);
                return None;
            }
            Overlay::AdoptHint { item_id, title, managers, details } => {
                self.panel = PanelScroll::default();
                match key.code {
                    KeyCode::Char('a') if self.selected().is_some_and(|i| i.id == item_id) => {
                        return Some(Request::Plan(Verb::Adopt));
                    }
                    KeyCode::Char('d') => self.overlay = Overlay::Notice { title, text: details },
                    KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => {}
                    _ => self.overlay = Overlay::AdoptHint { item_id, title, managers, details },
                }
                return None;
            }
            // Any key closes these.
            Overlay::Notice { .. } | Overlay::Help | Overlay::Running { .. } => return None,
            Overlay::None => {}
        }
        self.panel = PanelScroll::default();
        if self.typing {
            match key.code {
                KeyCode::Enter => self.typing = false,
                KeyCode::Esc => {
                    self.typing = false;
                    self.filter.clear();
                }
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(letter) => self.filter.push(letter),
                _ => {}
            }
            return None;
        }
        let page = self.page.max(1) as isize;
        let detail_page = self.detail_page.max(1);
        match key.code {
            KeyCode::Char('q') => return Some(Request::Quit),
            KeyCode::Char('t') => {
                self.overlay = Overlay::Colours(Box::new(appearance::Picker::new(self.colours.clone())))
            }
            KeyCode::Esc if self.expanded => self.expanded = false,
            // Esc takes back the filter first, then the view of what needs the user.
            KeyCode::Esc if !self.filter.is_empty() => self.filter.clear(),
            KeyCode::Esc => self.attention_only = false,
            KeyCode::Up | KeyCode::Char('k') if self.expanded => self.detail_top = self.detail_top.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') if self.expanded => self.detail_top = self.detail_top.saturating_add(1),
            KeyCode::PageUp if self.expanded => self.detail_top = self.detail_top.saturating_sub(detail_page),
            KeyCode::PageDown if self.expanded => self.detail_top = self.detail_top.saturating_add(detail_page),
            KeyCode::Home | KeyCode::Char('g') if self.expanded => self.detail_top = 0,
            KeyCode::End | KeyCode::Char('G') if self.expanded => self.detail_top = usize::MAX,
            // The compact preview has no scrolling. Open the full record first.
            KeyCode::Char('J' | 'K') if !self.expanded && self.selected().is_some() => {
                self.expanded = true;
                self.detail_top = 0;
            }
            KeyCode::Char('J') => self.detail_top = self.detail_top.saturating_add(1),
            KeyCode::Char('K') => self.detail_top = self.detail_top.saturating_sub(1),
            KeyCode::Char('!') => {
                self.attention_only = !self.attention_only;
                self.expanded = false;
                self.top = 0;
                self.detail_top = 0;
            }
            KeyCode::Char(']') if !self.expanded => self.next_attention(true),
            KeyCode::Char('[') if !self.expanded => self.next_attention(false),
            KeyCode::Char(digit @ '1'..='7') if !self.expanded => self.go_to_group(usize::from(digit as u8 - b'1')),
            KeyCode::Up | KeyCode::Char('k') => self.step(-1),
            KeyCode::Down | KeyCode::Char('j') => self.step(1),
            KeyCode::PageUp => self.step(-page),
            KeyCode::PageDown => self.step(page),
            KeyCode::Home | KeyCode::Char('g') => self.select(0),
            KeyCode::End | KeyCode::Char('G') => self.select(usize::MAX),
            KeyCode::Tab if !self.expanded => self.jump(true),
            KeyCode::BackTab if !self.expanded => self.jump(false),
            KeyCode::Char('/') => {
                self.expanded = false;
                self.typing = true;
            }
            KeyCode::Enter => {
                self.expanded = !self.expanded && self.selected().is_some();
                self.detail_top = 0;
            }
            KeyCode::Char('s') if self.selected().is_some_and(|i| i.kind == Kind::Skill) => {
                let item = self.selected()?;
                let local = self.system.as_ref() == Some(&item.system);
                let selector = if local { item.paths.found.clone() } else { item.name.clone() };
                return Some(Request::Skill(skills::Task::Show { selector, local }));
            }
            KeyCode::Char('u' | 'x' | 'a' | 'h') | KeyCode::Delete
                if self.selected().is_some_and(|item| item.kind == Kind::Skill) =>
            {
                self.message = Some("Press s for skill availability, differences and sharing.".into());
            }
            KeyCode::Char('v') => self.toggle_versions(),
            KeyCode::Char('p') if self.selected().and_then(|i| self.node_parent(i)).is_some() => {
                return Some(Request::Plan(Verb::Migrate));
            }
            KeyCode::Char('u') if self.selected().and_then(|i| self.node_parent(i)).is_some() => {
                self.message = Some("Select the active Node.js version to update it.".into());
            }
            KeyCode::Char('u') => return Some(Request::Plan(Verb::Update)),
            KeyCode::Char('x') | KeyCode::Delete => return Some(Request::Plan(Verb::Remove)),
            KeyCode::Char('a') => return Some(Request::Plan(Verb::Adopt)),
            KeyCode::Char('h') => return Some(Request::Hold),
            KeyCode::Char('r') => return Some(Request::Refresh),
            KeyCode::Char('m') => self.show_managed = !self.show_managed,
            KeyCode::Char('n') => self.open_notes(),
            KeyCode::Char('?') => self.overlay = Overlay::Help,
            _ => {}
        }
        None
    }

    /// Opens the notes, or says there are none.
    fn open_notes(&mut self) {
        let text = if self.notes.is_empty() {
            "There are no notes.".to_string()
        } else {
            // More than one note: each starts with a bullet.
            let bullet = if self.notes.len() > 1 { "• " } else { "" };
            self.notes.iter().map(|note| format!("{bullet}{}", note.text)).collect::<Vec<_>>().join("\n\n")
        };
        self.overlay = Overlay::Notice { title: "Notes".to_string(), text };
    }

    /// Acts on one mouse event, over the regions the last draw recorded.
    /// Returns whether the screen changed. A click never confirms an action
    /// and nothing is sent to a running command: the list, its record and
    /// the sidebar answer to the mouse, and they never run a plan.
    pub fn on_mouse(&mut self, mouse: MouseEvent) -> bool {
        if !matches!(self.overlay, Overlay::None) || self.typing || self.too_small {
            return false;
        }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => self.mouse_click((mouse.column, mouse.row)),
            MouseEventKind::ScrollUp => self.mouse_wheel((mouse.column, mouse.row), false),
            MouseEventKind::ScrollDown => self.mouse_wheel((mouse.column, mouse.row), true),
            // Releases, drags and bare moves change nothing; ignoring the
            // moves keeps the screen from redrawing for every motion.
            _ => false,
        }
    }

    /// Acts on a left click over the clickable places the last draw
    /// recorded.
    fn mouse_click(&mut self, at: (u16, u16)) -> bool {
        self.message = None;
        let Some(what) = self.mouse.clicks.iter().find(|click| inside(click.area, at)).map(|click| click.what) else {
            return true;
        };
        match what {
            ClickWhat::Group(place) => {
                self.go_to_group(place);
                true
            }
            // Like the `!` key: the views change together.
            ClickWhat::All if self.attention_only => {
                self.attention_only = false;
                self.expanded = false;
                self.top = 0;
                self.detail_top = 0;
                true
            }
            ClickWhat::Attention if !self.attention_only => {
                self.attention_only = true;
                self.expanded = false;
                self.top = 0;
                self.detail_top = 0;
                true
            }
            ClickWhat::Notes => {
                self.open_notes();
                true
            }
            ClickWhat::Row(position) => {
                self.select(position);
                true
            }
            _ => false,
        }
    }

    /// Turns the wheel over the sidebar into a step between groups, and
    /// over the list or the record into a few lines of scrolling.
    fn mouse_wheel(&mut self, at: (u16, u16), down: bool) -> bool {
        let over = |area: Option<Rect>| area.is_some_and(|area| inside(area, at));
        if over(self.mouse.sidebar) {
            self.jump(down);
            return true;
        }
        if over(self.mouse.list) {
            // Drawing keeps the selection in view. Moving only the viewport
            // would cause the next frame to snap back to the original row.
            self.step(if down { 3 } else { -3 });
            return true;
        }
        if over(self.mouse.detail) {
            if down {
                self.detail_top = self.detail_top.saturating_add(3);
            } else {
                self.detail_top = self.detail_top.saturating_sub(3);
            }
            return true;
        }
        false
    }
}

/// The work behind the keys: loading, planning an action and carrying it out.
#[derive(Clone)]
pub struct Session {
    pub sys: Arc<dyn System>,
    pub options: Options,
    pub with_wsl: bool,
    /// The catalog of the last scan.
    pub catalog: Arc<Catalog>,
}

impl Session {
    pub fn new(sys: Arc<dyn System>, offline: bool, with_wsl: bool) -> Session {
        Session { sys, options: Options { offline }, with_wsl, catalog: Arc::new(Catalog::default()) }
    }

    /// Starts reading the machine on its own thread. The rows arrive first,
    /// then each slow reading as it is done.
    pub fn load(&self) -> Receiver<Msg> {
        let (sender, receiver) = mpsc::channel();
        let (sys, options, with_wsl) = (Arc::clone(&self.sys), self.options, self.with_wsl);
        thread::spawn(move || {
            let dirs = Dirs::read(sys.as_ref());
            let catalog = Arc::new(Catalog::load(sys.as_ref(), &dirs));
            let probe = probe::probe(sys.as_ref(), &catalog, &dirs);
            let events = checks::start(Arc::clone(&sys), Arc::clone(&catalog), &probe, options);
            let readings = probe.readings();
            let Probe { system, items, mut notes, .. } = probe;
            notes.extend(checks::catalog_notes(&catalog));
            let home = dirs.home;
            if sender.send(Msg::Scan { catalog, system, items, notes, readings, home }).is_err() {
                return;
            }
            if with_wsl {
                let sender = sender.clone();
                thread::spawn(move || {
                    let _ = sender.send(Msg::Wsl(wsl::read(sys.as_ref(), options.offline)));
                });
            }
            // Each reading has its own limit. This one only guards against a
            // thread that never reports.
            let deadline = Instant::now() + latest::LIMIT + version::MAX_RUN_LIMIT + Duration::from_secs(5);
            while let Ok(event) = events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                if sender.send(Msg::Reading(event)).is_err() {
                    return;
                }
            }
            let _ = sender.send(Msg::Closed);
        });
        receiver
    }

    /// Takes in a report from the loading thread.
    pub fn absorb(&mut self, screen: &mut Screen, msg: Msg) {
        if let Msg::Scan { catalog, .. } = &msg {
            self.catalog = Arc::clone(catalog);
        }
        screen.absorb(msg);
    }

    /// Works out the action for the selected row. Opens the confirmation
    /// with the exact command, or a notice that says why there is nothing to
    /// confirm. Nothing is changed here.
    pub fn open_plan(&self, screen: &mut Screen, verb: Verb) {
        if let Some(item) = screen.selected() {
            screen.overlay = self.prepare(item, verb);
            screen.panel = PanelScroll::default();
        }
    }

    /// Only the result channel can open a confirmation. Dropping it on
    /// cancellation also discards a late result from a slow manager.
    pub fn begin_plan(&self, screen: &mut Screen, verb: Verb) -> Option<Receiver<Overlay>> {
        let item = screen.selected()?.clone();
        let session = self.clone();
        let (tx, rx) = mpsc::channel();
        screen.panel = PanelScroll::default();
        screen.overlay = Overlay::Checking { title: format!("{} {}", verb_title(verb), item.name) };
        thread::spawn(move || {
            let _ = tx.send(session.prepare(&item, verb));
        });
        Some(rx)
    }

    fn prepare(&self, item: &Item, verb: Verb) -> Overlay {
        let title = format!("{} {}", verb_title(verb), item.name);
        if let Err(text) = actions::check_offline(self.options, verb) {
            return Overlay::Notice { title, text };
        }
        if verb == Verb::Adopt
            && (item.installed.state == model::InstalledState::Pending
                || item.latest.state == model::LatestState::Pending)
        {
            return Overlay::Notice {
                title,
                text: "Still checking versions. Try again when the check finishes so you can review compatibility."
                    .into(),
            };
        }
        if item.system.kind != self.sys.kind() {
            let text = format!(
                "This row is in {}. From here it can only be read. Run muster inside that system to {} it.",
                item.system.label(),
                verb.as_str()
            );
            return Overlay::Notice { title, text };
        }
        let dirs = Dirs::read(self.sys.as_ref());
        // Two managers or more can take a program copied by hand: the user
        // chooses one, then confirms its plan.
        let adopters: Vec<AdopterKind> = item
            .actions
            .iter()
            .filter(|action| action.verb == Verb::Adopt && action.how == How::Adopt)
            .filter_map(AdopterKind::of)
            .collect();
        if verb == Verb::Update
            && !item.is_held()
            && !adopters.is_empty()
            && item.action(verb).is_some_and(|a| a.how == How::Hint)
        {
            return Overlay::AdoptHint {
                item_id: item.id.clone(),
                title,
                managers: adopters.iter().map(|kind| kind.name()).collect::<Vec<_>>().join(" or "),
                details: item.action(verb).and_then(|a| a.text.clone()).unwrap_or_default(),
            };
        }
        if verb == Verb::Adopt && adopters.len() >= 2 {
            let plans: Result<Vec<Plan>, String> = adopters
                .iter()
                .map(|kind| adopt::plan_with(self.sys.as_ref(), &self.catalog, &dirs, item, None, Some(kind.name())))
                .collect();
            return match plans {
                Ok(choices) => Overlay::Choose { title, choices },
                Err(why) => Overlay::Notice { title, text: why },
            };
        }
        let home = dirs.home.as_deref();
        match actions::plan(self.sys.as_ref(), &self.catalog, &dirs, item, verb) {
            Err(why) => Overlay::Notice { title, text: view::tilde(&why, home) },
            // Only why it cannot run: the command and its changes would not
            // happen.
            Ok(plan) if plan.blocked.is_some() || plan.action.how == How::Hint => {
                Overlay::Notice { title, text: view::tilde(&blocked_text(&plan), home) }
            }
            Ok(plan) => Overlay::Confirm(Box::new(plan)),
        }
    }

    /// Starts a plan the user said yes to on a thread of its own, and shows
    /// on the screen that it is running. Interactive commands get a PTY.
    pub fn start(&self, screen: &mut Screen, plan: &Plan) -> Receiver<Result<Outcome, String>> {
        let name = &plan.item.name;
        let found = view::short_path(&plan.item.paths.found, screen.home.as_deref());
        let (title, what, note) = match (plan.action.how, plan.verb) {
            (How::MoveAside, _) => (
                format!("Remove {name}"),
                format!("Moving {found} to the restore folder"),
                "Then the row is read again.".to_string(),
            ),
            (How::Delete, _) => {
                (format!("Remove {name}"), format!("Deleting {found}"), "Then the row is read again.".to_string())
            }
            (How::Adopt, _) => {
                let then = if plan.path_setup.is_some() { ", adds the shims to PATH" } else { "" };
                (
                    format!("Adopt {name}"),
                    plan.action.short_command().unwrap_or_default(),
                    format!("Installs, checks the new copy{then}, then moves the hand copy."),
                )
            }
            (_, verb) => (
                format!("{} {name}", verb_title(verb)),
                plan.action.short_command().unwrap_or_default(),
                running_note(plan),
            ),
        };
        let interactive = !plan.asks_nothing();
        let (rows, cols) = screen.console_size;
        let console = Console::new(interactive, rows, cols);
        let versions = if plan.verb == Verb::Update {
            plan.item.installed.version.as_ref().map(|old| match &plan.item.latest.version {
                Some(new) if new != old => format!("{old} → {new}"),
                _ => format!("Installed {old}"),
            })
        } else {
            None
        };
        screen.panel = PanelScroll::default();
        screen.overlay = Overlay::Running {
            title,
            what,
            note,
            elapsed: Duration::ZERO,
            console: console.clone(),
            has_command: !plan.action.command.is_empty(),
            details: interactive,
            versions,
        };
        let (sender, receiver) = mpsc::channel();
        let (sys, catalog, options, plan) =
            (Arc::clone(&self.sys), Arc::clone(&self.catalog), self.options, plan.clone());
        thread::spawn(move || {
            let _ = sender.send(actions::carry_out(sys, catalog, &plan, options, Output::Popup(&console)));
        });
        receiver
    }

    /// Carries out a plan the user said yes to with the terminal handed to
    /// the command, and puts the row as read afterwards into the list.
    /// Returns the lines for the user.
    pub fn carry_out(&self, screen: &mut Screen, plan: &Plan) -> String {
        let result =
            actions::carry_out(Arc::clone(&self.sys), Arc::clone(&self.catalog), plan, self.options, Output::Terminal);
        self.finish(screen, result)
    }

    /// Keep the result and recovery instructions until the user dismisses them.
    pub fn complete(&self, screen: &mut Screen, plan: &Plan, result: Result<Outcome, String>, elapsed: Duration) {
        let mut summary = match &result {
            Ok(outcome) => ActionResult::completed(plan, outcome, elapsed),
            Err(error) => {
                ActionResult::failed(format!("{} {}", verb_title(plan.verb), plan.item.name), error.clone(), elapsed)
            }
        };
        if let Overlay::Running { console, .. } = &screen.overlay {
            let output = console.with_screen(|s| s.contents());
            if !output.trim().is_empty() && !summary.details.contains(output.trim()) {
                summary.details.push_str("\n\n");
                summary.details.push_str(output.trim());
            }
        }
        self.finish(screen, result);
        screen.message = None;
        screen.panel = PanelScroll::default();
        screen.overlay = Overlay::Result(Box::new(summary));
    }

    pub fn restore(&self, entry: &actions::Recovery) -> ActionResult {
        let start = Instant::now();
        let dirs = Dirs::read(self.sys.as_ref());
        let result = if actions::restore::list(self.sys.as_ref(), &dirs).contains(&entry.moved) {
            actions::restore::put_back(self.sys.as_ref(), &entry.moved)
        } else {
            Err("The recovery entry changed or no longer exists. Nothing was restored.".into())
        };
        match result {
            Ok(()) => ActionResult::restored(entry, start.elapsed()),
            Err(error) => ActionResult::failed(format!("Restore {}", entry.moved.name), error, start.elapsed()),
        }
    }

    /// Holds the selected row at its installed version, or releases its
    /// hold. The row is marked at once; nothing else is read again.
    pub fn toggle_hold(&self, screen: &mut Screen) {
        let Some(index) = screen.selected_index() else { return };
        let item = screen.items[index].clone();
        let verb = if item.is_held() { "Release" } else { "Hold" };
        let title = format!("{verb} {}", item.name);
        if item.system.kind != self.sys.kind() {
            let text = format!(
                "This row is in {}. From here it can only be read. Run muster inside that system to hold it.",
                item.system.label()
            );
            screen.overlay = Overlay::Notice { title, text };
            return;
        }
        let dirs = Dirs::read(self.sys.as_ref());
        let result = if item.is_held() {
            holds::release(self.sys.as_ref(), &dirs, &item.id).map(|_| None)
        } else {
            holds::add(self.sys.as_ref(), &dirs, &item, None).map(Some)
        };
        match result {
            Ok(Some(entry)) => {
                let at = entry.version.as_deref().map(|version| format!(" at {version}")).unwrap_or_default();
                screen.items[index].held =
                    Some(model::Hold { reason: entry.reason, version: entry.version.clone(), since: entry.since });
                screen.message = Some(format!("Held {}{at}. It is not updated until h releases it.", item.name));
            }
            Ok(None) => {
                screen.items[index].held = None;
                screen.message = Some(format!("{} is no longer held.", item.name));
            }
            Err(why) => screen.overlay = Overlay::Notice { title, text: why },
        }
    }

    /// Refresh every local row, preserving read-only WSL rows and notes.
    pub fn finish(&self, screen: &mut Screen, result: Result<Outcome, String>) -> String {
        let text = match result {
            Ok(outcome) => {
                let mut report = outcome.inventory;
                report.items.extend(screen.items.drain(..).filter(|item| item.system.kind != self.sys.kind()));
                report.notes.extend(screen.wsl_notes.iter().cloned());
                screen.items = report.items;
                screen.notes = report.notes;
                screen.refreshed = true;
                screen.readings = 0;
                screen.selected = outcome.after.map(|item| item.id);
                screen.detail_top = 0;
                if screen.selected.is_none() {
                    screen.expanded = false;
                }
                outcome.message
            }
            Err(error) => error,
        };
        screen.message = text.lines().last().map(str::to_string);
        text
    }
}

/// Why a plan cannot run, for a notice: its reason alone, or the hint.
fn blocked_text(plan: &Plan) -> String {
    plan.blocked.clone().or_else(|| plan.action.text.clone()).unwrap_or_else(|| actions::describe(plan))
}

/// The verb as the title of a panel.
fn verb_title(verb: Verb) -> &'static str {
    match verb {
        Verb::Update => "Update",
        Verb::Remove => "Remove",
        Verb::Adopt => "Adopt",
        Verb::Migrate => "Migrate packages",
    }
}

/// What to expect while a command runs inside the screen, in a few words.
fn running_note(plan: &Plan) -> String {
    if plan.is_own() {
        return "The new file is checked before it replaces the old one.".to_string();
    }
    let slow = match plan.item.install.kind {
        InstallKind::Cargo if plan.verb == Verb::Update => "A build can take a few minutes.",
        InstallKind::Mise | InstallKind::UvTool | InstallKind::Sdkman | InstallKind::Nvm | InstallKind::Rustup => {
            "A download can take a few minutes."
        }
        _ => "A large package can take a few minutes.",
    };
    let then = plan.follow_up().map(|command| {
        let next = Action { verb: plan.verb, how: How::Run, command, text: None, display: None };
        format!(" Then `{}`.", next.short_command().unwrap_or_default())
    });
    format!("{slow}{}", then.unwrap_or_default())
}

/// A length of time in words: "8 s", "1 min 12 s".
pub fn took(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes, seconds) => format!("{minutes} min {seconds} s"),
    }
}

/// Opens the screen and runs until the user quits.
pub fn run(sys: Arc<dyn System>, offline: bool, with_wsl: bool) -> Result<(), String> {
    let theme = Theme::detect(|name| std::env::var(name).ok(), cfg!(windows));
    let mut session = Session::new(sys, offline, with_wsl);
    let mut screen = Screen::new(offline, with_wsl);
    match appearance::Settings::load(session.sys.as_ref()) {
        Ok(settings) => screen.colours = settings,
        Err(error) => screen.message = Some(error),
    }
    let mut terminal = ratatui::try_init().map_err(|error| format!("the screen could not be opened: {error}"))?;
    // The guard turns mouse reporting off when this function returns, and
    // also when a panic unwinds out of the event loop, so the shell gets
    // its mouse back either way.
    let _mouse_off = MouseOff;
    let _ = execute!(io::stdout(), event::EnableMouseCapture);
    let result = event_loop(&mut terminal, &mut session, &mut screen, &theme);
    ratatui::restore();
    result
}

/// Turns the terminal's mouse reporting off when the screen goes away, on
/// exit or on a panic.
struct MouseOff;

impl Drop for MouseOff {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), event::DisableMouseCapture);
    }
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    session: &mut Session,
    screen: &mut Screen,
    theme: &Theme,
) -> Result<(), String> {
    let failed = |error: io::Error| format!("the terminal failed: {error}");
    let mut inbox = session.load();
    let mut stale = true;
    // The action that is running inside the screen: when it started, and
    // where its result arrives.
    let mut preparation: Option<Receiver<Overlay>> = None;
    struct Job {
        started: Instant,
        done: Receiver<Result<Outcome, String>>,
        plan: Box<Plan>,
    }
    let mut job: Option<Job> = None;
    loop {
        while let Ok(msg) = inbox.try_recv() {
            session.absorb(screen, msg);
            stale = true;
        }
        if let Some(rx) = preparation.take()
            && matches!(screen.overlay, Overlay::Checking { .. } | Overlay::SavingSkill)
        {
            match rx.try_recv() {
                Ok(overlay) => {
                    if matches!(screen.overlay, Overlay::SavingSkill) {
                        screen.scanning = true;
                        screen.wsl_pending = session.with_wsl;
                        inbox = session.load();
                    }
                    screen.overlay = overlay;
                    stale = true;
                }
                Err(TryRecvError::Empty) => preparation = Some(rx),
                Err(TryRecvError::Disconnected) => {
                    screen.overlay = Overlay::Notice { title: "Check failed".into(), text: "Try again.".into() };
                    stale = true;
                }
            }
        }
        if let Some(Job { started, done, plan }) = job.take() {
            match done.try_recv() {
                Ok(Err(_)) if matches!(&screen.overlay, Overlay::Running { console, .. } if console.needs_terminal()) =>
                {
                    attached(terminal, session, screen, &plan)?;
                }
                Ok(result) => {
                    session.complete(screen, &plan, result, started.elapsed());
                }
                Err(TryRecvError::Empty) => {
                    screen.set_elapsed(started.elapsed());
                    job = Some(Job { started, done, plan });
                }
                Err(TryRecvError::Disconnected) => {
                    session.complete(
                        screen,
                        &plan,
                        Err("The action stopped without a result. Refresh the inventory before trying again.".into()),
                        started.elapsed(),
                    );
                }
            }
            // Drawn again on every turn, so the bar moves and the clock runs.
            stale = true;
        }
        if stale {
            terminal.draw(|frame| view::draw(frame, screen, theme)).map_err(failed)?;
            stale = false;
        }
        if !event::poll(Duration::from_millis(80)).map_err(failed)? {
            continue;
        }
        let request = match event::read().map_err(failed)? {
            TermEvent::Key(key) if key.kind != KeyEventKind::Release => {
                stale = true;
                screen.on_key(key)
            }
            TermEvent::Mouse(mouse) => {
                // The screen redraws only when the mouse changed it; the
                // bare moves in between do not.
                if screen.on_mouse(mouse) {
                    stale = true;
                }
                None
            }
            TermEvent::Resize(..) => {
                stale = true;
                None
            }
            _ => None,
        };
        match request {
            None => {}
            Some(Request::Quit) => return Ok(()),
            Some(Request::Refresh) => {
                screen.scanning = true;
                screen.wsl_pending = session.with_wsl;
                inbox = session.load();
            }
            Some(Request::Plan(verb)) => preparation = session.begin_plan(screen, verb),
            Some(Request::Skill(task)) => {
                let worker = session.clone();
                let (tx, rx) = mpsc::channel();
                screen.panel = PanelScroll::default();
                screen.overlay = if matches!(task, skills::Task::Apply(_)) {
                    Overlay::SavingSkill
                } else {
                    Overlay::Checking { title: "Checking skill folders".into() }
                };
                thread::spawn(move || {
                    let _ = tx.send(worker.skill_task(task));
                });
                preparation = Some(rx);
            }
            Some(Request::SaveColours(settings)) => match settings.save(session.sys.as_ref(), &screen.colours) {
                Ok(()) => {
                    screen.colours = settings;
                    screen.message = Some("Colours saved.".into());
                }
                Err(text) => screen.overlay = Overlay::Notice { title: "Cannot save colours".into(), text },
            },
            Some(Request::Hold) => session.toggle_hold(screen),
            Some(Request::Restore(entry)) => {
                screen.overlay = Overlay::Result(Box::new(session.restore(&entry)));
                screen.scanning = true;
                screen.wsl_pending = session.with_wsl;
                inbox = session.load();
            }
            Some(Request::Run(plan)) => {
                job = Some(Job { started: Instant::now(), done: session.start(screen, &plan), plan });
            }
        }
    }
}

/// Fallback only if the embedded terminal could not be opened. Never
/// replay an updater that has already started.
fn attached(terminal: &mut DefaultTerminal, session: &Session, screen: &mut Screen, plan: &Plan) -> Result<(), String> {
    ratatui::restore();
    // The command gets the mouse back while it owns the terminal.
    let _ = execute!(io::stdout(), event::DisableMouseCapture);
    println!("Running {} in your terminal.\n", plan.action.short_command().unwrap_or_default());
    let started = Instant::now();
    let result = actions::carry_out(
        Arc::clone(&session.sys),
        Arc::clone(&session.catalog),
        plan,
        session.options,
        Output::Terminal,
    );
    session.complete(screen, plan, result, started.elapsed());
    *terminal = ratatui::try_init().map_err(|error| format!("the screen could not be opened again: {error}"))?;
    let _ = execute!(io::stdout(), event::EnableMouseCapture);
    terminal.clear().map_err(|error| format!("the terminal failed: {error}"))
}
