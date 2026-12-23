//! Drawing the screen: the groups, the list, the record of the selected row,
//! the status bar and the confirmation.
//!
//! The look follows the Jig workbench (`docs/design-reference.md`). Normal
//! states are quiet and only what needs the user is coloured. The mint tab
//! marks the open row. A solid edge means present and a dashed one means
//! waiting. Nothing has a shadow: depth is a line or a step in tone.

use std::collections::BTreeSet;
use std::time::Duration;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::{Line as TextLine, Span};
use ratatui::widgets::{Block, Clear, Padding, Paragraph, Widget, Wrap};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::theme::{Depth, Theme};
use super::{Click, ClickWhat, Line, MANAGED, Mouse, Overlay, Screen};
use crate::actions::Plan;
use crate::holds;
use crate::managers::AdopterKind;
use crate::model::{Action, How, InstallKind, InstalledState, Item, Kind, LatestState, StatusWord, Verb};
use crate::output::table;

/// The smallest window the screen is drawn in.
pub const MIN_WIDTH: u16 = 60;
pub const MIN_HEIGHT: u16 = 12;

/// The text cut to a width, with a mark where it was cut.
fn fit(text: &str, width: usize) -> String {
    if UnicodeWidthStr::width(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for letter in text.chars() {
        let wide = UnicodeWidthChar::width(letter).unwrap_or(0);
        if used + wide + 1 > width {
            break;
        }
        out.push(letter);
        used += wide;
    }
    if width > 0 {
        out.push('…');
    }
    out
}

/// Writes text into at most `width` columns of one line. Returns the
/// columns used.
fn put(buf: &mut Buffer, x: u16, y: u16, width: u16, text: &str, style: Style) -> u16 {
    let area = buf.area;
    if width == 0 || y < area.y || y >= area.bottom() || x < area.x || x >= area.right() {
        return 0;
    }
    let width = width.min(area.right() - x);
    let text = fit(text, usize::from(width));
    buf.set_stringn(x, y, &text, usize::from(width), style);
    UnicodeWidthStr::width(text.as_str()).min(usize::from(width)) as u16
}

/// From this width the groups are also listed in a sidebar.
pub const SIDEBAR_FROM: u16 = 132;
const SIDEBAR: u16 = 28;
/// From this width of the list the record of the selected row is beside the
/// list. In a narrower window it is under the list.
const RECORD_FROM: u16 = 122;
/// What the list keeps when the record is beside it.
const LIST_KEEPS: u16 = 82;

/// The mark of the selected row and of its group.
fn marker(theme: &Theme) -> &'static str {
    if theme.depth == Depth::None { ">" } else { "■" }
}

/// The status of a row as the screen says it, in at most 11 letters. A row
/// with no version says nothing: that is its normal state. The words of the
/// JSON and of the table (`StatusWord::as_str`) are not changed by this.
pub fn tui_status(item: &Item) -> &'static str {
    if item.skill.is_some() {
        return crate::skills::Skill::label(item);
    }
    if item.is_held() {
        return "held";
    }
    match item.status.word {
        StatusWord::UpdateAvailable => "update",
        StatusWord::Current => "current",
        StatusWord::NotChecked => "not checked",
        StatusWord::CannotTell => "cannot tell",
        StatusWord::Broken => "broken",
        StatusWord::NoVersion => "",
    }
}

/// True for a home folder written the Windows way, whose paths are compared
/// without regard to case.
fn windows_home(home: &str) -> bool {
    home.contains('\\') || home.as_bytes().get(1) == Some(&b':')
}

/// A path with the home folder at its start written as `~`, for the screen
/// only. A path outside the home folder, or with no home folder known, is
/// kept as it is.
pub fn short_path(path: &str, home: Option<&str>) -> String {
    let Some(home) = home.map(|home| home.trim_end_matches(['/', '\\'])).filter(|home| !home.is_empty()) else {
        return path.to_string();
    };
    let Some(head) = path.get(..home.len()) else { return path.to_string() };
    let same = if windows_home(home) { head.eq_ignore_ascii_case(home) } else { head == home };
    let rest = &path[home.len()..];
    match rest.chars().next() {
        _ if !same => path.to_string(),
        None => "~".to_string(),
        Some('/' | '\\') => format!("~{rest}"),
        Some(_) => path.to_string(),
    }
}

/// Text with every path in it that starts in the home folder written from
/// `~`. A path starts the text or follows a space, a bracket or a quote.
pub fn tilde(text: &str, home: Option<&str>) -> String {
    let Some(home) = home.map(|home| home.trim_end_matches(['/', '\\'])).filter(|home| !home.is_empty()) else {
        return text.to_string();
    };
    let windows = windows_home(home);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let starts = at == 0 || text[..at].ends_with([' ', '(', '"', '\'', '`', '[', ',']);
        let here = text
            .get(at..at + home.len())
            .is_some_and(|head| if windows { head.eq_ignore_ascii_case(home) } else { head == home });
        let after = text[at + if here { home.len() } else { 0 }..].chars().next();
        if starts && here && matches!(after, None | Some('/' | '\\' | ' ' | ')' | '"' | '\'' | '`' | ',' | '.')) {
            out.push('~');
            at += home.len();
            continue;
        }
        let letter = text[at..].chars().next().expect("inside the text");
        out.push(letter);
        at += letter.len_utf8();
    }
    out
}

/// Draws everything.
pub fn draw(frame: &mut Frame, screen: &mut Screen, theme: &Theme) {
    let settings = match &screen.overlay {
        Overlay::Colours(picker) => &picker.draft,
        _ => &screen.colours,
    };
    let theme = &settings.apply(theme);
    let area = frame.area();
    screen.too_small = area.width < MIN_WIDTH || area.height < MIN_HEIGHT;
    // What the mouse can reach is laid out anew on every draw; anything not
    // drawn this time is nothing to click.
    screen.mouse = Mouse::default();
    if area.width == 0 || area.height == 0 {
        return;
    }
    frame.buffer_mut().set_style(area, theme.base());
    if screen.too_small {
        let text = format!(
            "muster needs a window of at least {MIN_WIDTH} by {MIN_HEIGHT}. This one is {} by {}.",
            area.width, area.height
        );
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }).style(theme.base()), area);
        return;
    }
    screen.console_size = super::popup::size(area);
    if let Overlay::Running { console, .. } = &screen.overlay {
        let (rows, cols) = screen.console_size;
        console.resize(rows, cols);
    }
    // From 14 rows a rule sets the status bar apart from the rows above it.
    // In a smaller window those rows are kept for the list.
    let (head, body, foot_rule, status, keys) = if area.height >= 14 {
        let [head, body, rule, status, keys] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
        (head, body, Some(rule), status, keys)
    } else {
        let [head, body, status, keys] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(1), Constraint::Length(1), Constraint::Length(1)])
                .areas(area);
        (head, body, None, status, keys)
    };
    let side = if body.width >= SIDEBAR_FROM && body.height >= 8 { SIDEBAR } else { 0 };
    let [left, main] = Layout::horizontal([Constraint::Length(side), Constraint::Min(1)]).areas(body);
    // The upright rules that meet the rule under the header and the one
    // over the status bar.
    let mut uprights: Vec<u16> = Vec::new();
    if side > 0 {
        uprights.push(left.right() - 1);
    }
    // Whether the main view has a rule on its second line, which the
    // sidebar's rule meets.
    let (ruled, place);
    // Inventory counts stay independent of search and reflect the same
    // collapsed copies as the list, including in mixed Windows/WSL views.
    let hidden = screen.hidden_skills(false);
    let inventory: Vec<_> = (0..screen.items.len()).filter(|i| !hidden.contains(i)).collect();
    let item = screen.selected().cloned();
    if screen.expanded && item.is_some() {
        record(frame, main, item.as_ref(), screen, theme, false);
        (ruled, place) = (main.height >= 2, None);
    } else {
        screen.expanded = false;
        if side > 0 && main.width >= RECORD_FROM && main.height >= 8 {
            let wide = (main.width / 3).min(main.width - LIST_KEEPS).min(68);
            let [rows, beside] = Layout::horizontal([Constraint::Min(1), Constraint::Length(wide)]).areas(main);
            let listed = list(frame.buffer_mut(), rows, screen, theme);
            (ruled, place) = (listed.ruled, listed.place);
            record(frame, beside, item.as_ref(), screen, theme, true);
            uprights.push(beside.x);
            if ruled && item.is_some() {
                // The list's rule meets the record's rule under its tab.
                put(frame.buffer_mut(), beside.x, beside.y + 1, 1, "┼", theme.panel().patch(theme.line_strong()));
            }
        } else {
            let pane = if main.height >= 16 { 5 } else { 0 };
            let [rows, below] = Layout::vertical([Constraint::Min(1), Constraint::Length(pane)]).areas(main);
            let listed = list(frame.buffer_mut(), rows, screen, theme);
            (ruled, place) = (listed.ruled, listed.place);
            if pane > 0 {
                record(frame, below, item.as_ref(), screen, theme, false);
            } else {
                screen.detail_top = 0;
            }
        }
    }
    let buf = frame.buffer_mut();
    if side > 0 {
        sidebar(buf, left, screen, theme, ruled, &inventory);
    }
    header(buf, head, screen, theme, place.as_deref());
    if let Some(rule) = foot_rule {
        put(buf, rule.x, rule.y, rule.width, &"─".repeat(usize::from(rule.width)), theme.line_strong());
    }
    for x in uprights {
        put(buf, x, head.y + 1, 1, "┬", theme.line_strong());
        if let Some(rule) = foot_rule {
            put(buf, x, rule.y, 1, "┴", theme.line_strong());
        }
    }
    status_bar(buf, status, screen, theme, &inventory);
    keys_line(frame, keys, screen, theme);
    overlay(frame, area, screen, theme);
}

/// Writes a word of the header when all of it fits before `end`, with a
/// column of its own fill on each side when it is filled. Moves `x` past it.
fn badge(buf: &mut Buffer, x: &mut u16, y: u16, end: u16, text: &str, style: Style, filled: bool) -> bool {
    let pad = u16::from(filled);
    let wide = UnicodeWidthStr::width(text) as u16 + 2 * pad;
    if *x + wide > end {
        return false;
    }
    if filled {
        buf.set_style(Rect { x: *x, y, width: wide, height: 1 }, style);
    }
    put(buf, *x + pad, y, wide, text, style);
    *x += wide + 2;
    true
}

/// The name on its rule. Beside it what narrows the list, and on the right
/// the place of the selection when the list had no room for it, and the
/// system.
fn header(buf: &mut Buffer, area: Rect, screen: &Screen, theme: &Theme, place: Option<&str>) {
    let start = area.x + 1 + put(buf, area.x + 1, area.y, area.width.saturating_sub(1), "muster", theme.strong());
    let system = screen.system.as_ref().map(|system| system.label());
    let both = [place, system.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("  ");
    let mut end = area.right();
    for right in [both, system.unwrap_or_default()] {
        let wide = UnicodeWidthStr::width(right.as_str()) as u16;
        if !right.is_empty() && wide + 2 < area.right().saturating_sub(start) {
            end = area.right() - wide - 1;
            put(buf, end, area.y, wide, &right, theme.muted());
            break;
        }
    }
    let end = end.saturating_sub(2);
    let mut x = start + 3;
    let kept = !screen.filter.is_empty() && !screen.typing;
    let mut narrowed = false;
    if screen.attention_only {
        narrowed |= badge(buf, &mut x, area.y, end, "attention only", theme.badge(), theme.fills());
    }
    if kept {
        let text = format!("filter: {}", screen.filter);
        narrowed |= badge(buf, &mut x, area.y, end, &text, theme.ask(), false);
    }
    if narrowed {
        badge(buf, &mut x, area.y, end, "(esc clears)", theme.muted(), false);
    }
    if screen.offline {
        badge(buf, &mut x, area.y, end, "offline", theme.ask(), false);
    }
    put(buf, area.x, area.y + 1, area.width, &"─".repeat(usize::from(area.width)), theme.line_strong());
}

/// One clickable line per group. An exclamation mark flags any rows
/// needing attention. The count always describes the whole group.
fn sidebar(buf: &mut Buffer, area: Rect, screen: &mut Screen, theme: &Theme, ruled: bool, inventory: &[usize]) {
    let panel = theme.panel();
    buf.set_style(area, panel);
    if area.width < 8 {
        return;
    }
    // The mouse reaches the sidebar only while the screen itself is open:
    // an overlay or a filter being typed takes the clicks.
    let mouse_on = matches!(screen.overlay, Overlay::None) && !screen.typing;
    if mouse_on {
        screen.mouse.sidebar = Some(area);
    }
    for y in area.y..area.bottom() {
        put(buf, area.right() - 1, y, 1, "│", panel.patch(theme.line_strong()));
    }
    let inner = Rect { width: area.width - 1, ..area };
    let entry = |buf: &mut Buffer, y: u16, name: &str, count: usize, style: Style, boxed: Style| {
        let count = format!(" {count} ");
        let wide = count.len() as u16;
        put(buf, inner.x + 2, y, inner.width.saturating_sub(wide + 4), name, style);
        if inner.width > wide + 4 {
            put(buf, inner.right() - wide - 1, y, wide, &count, boxed);
        }
    };
    let chosen = screen.selected_index();
    let mut y = inner.y;
    put(buf, inner.x + 2, y, inner.width.saturating_sub(3), "GROUPS", panel.patch(theme.label()));
    y += 1;
    if area.height >= 10 {
        put(buf, inner.x, y, inner.width, &"─".repeat(usize::from(inner.width)), panel.patch(theme.line()));
        put(buf, area.right() - 1, y, 1, if ruled { "┼" } else { "┤" }, panel.patch(theme.line_strong()));
        y += 1;
    }
    for (place, group) in screen.groups().into_iter().enumerate() {
        if y >= inner.bottom() {
            return;
        }
        let here = chosen.is_some_and(|index| group.rows.contains(&index));
        let name = if group.title == MANAGED { "Managed elsewhere" } else { group.title.as_str() };
        let style = if here {
            let style = theme.selected();
            buf.set_style(Rect { y, height: 1, ..inner }, style);
            put(buf, inner.x, y, 1, marker(theme), style.patch(theme.accent_line()));
            style
        } else if group.listed {
            panel.patch(theme.second())
        } else {
            panel.patch(theme.muted())
        };
        entry(buf, y, name, group.rows.len(), style, style.patch(theme.muted()));
        if group.rows.iter().any(|&index| screen.requires_attention(&screen.items[index])) {
            let x = inner.right().saturating_sub(group.rows.len().to_string().len() as u16 + 5);
            if x > inner.x + 2 + name.width() as u16 {
                put(buf, x, y, 1, "!", style.patch(theme.ask()));
            }
        }
        if mouse_on {
            screen.mouse.clicks.push(Click { area: Rect { y, height: 1, ..inner }, what: ClickWhat::Group(place) });
        }
        y += 1;
    }
    // With two systems on the screen: how many rows each has.
    let mut systems: Vec<(String, usize)> = Vec::new();
    for &i in inventory {
        let label = screen.items[i].system.label();
        match systems.iter_mut().find(|(name, _)| *name == label) {
            Some((_, count)) => *count += 1,
            None => systems.push((label, 1)),
        }
    }
    if systems.len() > 1 && y + 2 < inner.bottom() {
        y += 1;
        put(buf, inner.x + 2, y, inner.width.saturating_sub(3), "SYSTEMS", panel.patch(theme.label()));
        y += 1;
        for (name, count) in systems {
            if y >= inner.bottom() {
                return;
            }
            entry(buf, y, &name, count, panel.patch(theme.second()), theme.count());
            y += 1;
        }
    }
    // The views of the list, each with the key that opens it: every row,
    // only what needs the user, and the notes.
    let notes = !screen.notes.is_empty();
    if y + 3 + u16::from(notes) < inner.bottom() {
        y += 1;
        put(buf, inner.x + 2, y, inner.width.saturating_sub(3), "VIEWS", panel.patch(theme.label()));
        y += 1;
        let all = if screen.attention_only { panel.patch(theme.muted()) } else { panel.patch(theme.strong()) };
        entry(buf, y, "All", inventory.len(), all, theme.count());
        if mouse_on {
            screen
                .mouse
                .clicks
                .push(Click { area: Rect { x: inner.x, y, width: inner.width, height: 1 }, what: ClickWhat::All });
        }
        y += 1;
        let needing = inventory.iter().filter(|&&i| screen.requires_attention(&screen.items[i])).count();
        let name = if inner.width >= 24 { "! Needs attention" } else { "! Attention" };
        if screen.attention_only {
            let style = theme.selected();
            buf.set_style(Rect { y, height: 1, ..inner }, style);
            put(buf, inner.x, y, 1, marker(theme), style.patch(theme.accent_line()));
            entry(buf, y, name, needing, style, theme.count());
        } else {
            let boxed = if needing > 0 { theme.count_ask() } else { theme.count() };
            entry(buf, y, name, needing, panel.patch(theme.second()), boxed);
        }
        if mouse_on {
            screen.mouse.clicks.push(Click {
                area: Rect { x: inner.x, y, width: inner.width, height: 1 },
                what: ClickWhat::Attention,
            });
        }
        y += 1;
        if notes {
            entry(buf, y, "n Notes", screen.notes.len(), panel.patch(theme.second()), theme.count());
            if mouse_on {
                screen.mouse.clicks.push(Click {
                    area: Rect { x: inner.x, y, width: inner.width, height: 1 },
                    what: ClickWhat::Notes,
                });
            }
        }
    }
}

/// The widths of the list's columns. The last column takes what is left.
struct Columns {
    name: u16,
    system: u16,
    installed: u16,
    latest: u16,
    status: u16,
}

fn columns(screen: &Screen, rows: &[usize], width: u16) -> Columns {
    let widest = |cell: &dyn Fn(&Item) -> String, low: usize, high: usize| {
        let most =
            rows.iter().map(|&index| UnicodeWidthStr::width(cell(&screen.items[index]).as_str())).max().unwrap_or(0);
        most.clamp(low, high) as u16
    };
    let systems: BTreeSet<String> = screen.items.iter().map(|item| item.system.label()).collect();
    // One long name must not take half of a narrow window.
    let most = match width {
        102.. => 28,
        88..102 => 20,
        _ => 16,
    };
    let mut columns = Columns {
        name: widest(&display_name, 12, most),
        // One system: it is named in the header and needs no column.
        system: if systems.len() > 1 { widest(&|item| item.system.label(), 6, 18) } else { 0 },
        installed: widest(&table::installed_cell, 9, 14),
        latest: widest(&table::latest_cell, 6, if width >= 102 { 24 } else { 18 }),
        // The longest word the screen gives a status: "not checked".
        status: 11,
    };
    // Reserve the marker, scrollbar and status before spending space on
    // the distro name or long versions. Keep the system distinguishable.
    let required = |c: &Columns| {
        4 + [c.name, c.system, c.installed, c.latest, c.status]
            .into_iter()
            .filter(|width| *width != 0)
            .map(|width| width + 2)
            .sum::<u16>()
            - 2
    };
    if required(&columns) > width {
        columns.system = columns.system.min(6);
        columns.latest = columns.latest.min(9);
        columns.installed = columns.installed.min(9);
    }
    if required(&columns) > width {
        columns.name = columns.name.saturating_sub(required(&columns) - width).max(12);
    }
    if required(&columns) > width {
        columns.latest = 0;
    }
    columns
}

fn display_name(item: &Item) -> String {
    match (&item.kind, &item.owner) {
        (Kind::Leftover, crate::model::Owner::Manager { name, .. }) => format!("{name} (old copy)"),
        _ => item.name.clone(),
    }
}

/// Details, including paths and the reasons for failed checks, are in
/// the full record. Keep the manager column about ownership.
fn about(item: &Item) -> String {
    if let Some(skill) = &item.skill {
        return skill
            .source
            .as_deref()
            .map(|source| source.split('/').take(2).collect::<Vec<_>>().join("/"))
            .unwrap_or_else(|| {
                if matches!(item.owner, crate::model::Owner::Manager { .. }) {
                    item.owner.label()
                } else {
                    String::new()
                }
            });
    }
    if item.paths.shadowed_by.is_some() {
        return "Another copy comes first".into();
    }
    match item.kind {
        Kind::Unknown | Kind::Leftover => table::human_size(item.file.size),
        Kind::Script => String::new(),
        _ => match &item.owner {
            crate::model::Owner::Manager { id, .. } if id == "system" => "System".into(),
            crate::model::Owner::Nobody => "Manual".into(),
            _ => item.owner.label(),
        },
    }
}

/// One cell of a line of the list.
struct Cell {
    text: String,
    /// 0 leaves the column out.
    width: u16,
    style: Style,
    /// The cell is a chip: its fill reaches one column to each side of its
    /// word.
    chip: Option<Style>,
}

fn cell(text: impl Into<String>, width: u16, style: Style) -> Cell {
    Cell { text: text.into(), width, style, chip: None }
}

/// Writes the cells of one line. The last cell takes what is left.
fn cells(buf: &mut Buffer, area: Rect, cells: &[Cell]) {
    let mut x = area.x + 2;
    for (index, cell) in cells.iter().enumerate() {
        if cell.width == 0 {
            continue;
        }
        let left = area.right().saturating_sub(x);
        if left == 0 {
            break;
        }
        let width = if index == cells.len() - 1 { left } else { cell.width.min(left) };
        match cell.chip {
            Some(chip) => {
                let used = (UnicodeWidthStr::width(cell.text.as_str()) as u16).min(width);
                let fill = Rect { x: x - 1, y: area.y, width: (used + 2).min(area.right() - (x - 1)), height: 1 };
                buf.set_style(fill, chip);
                put(buf, x, area.y, width, &cell.text, chip);
            }
            None => {
                put(buf, x, area.y, width, &cell.text, cell.style);
            }
        }
        x = x.saturating_add(width + 2);
    }
}

/// What drawing the list left for the rest of the screen.
struct Listed {
    /// A rule is under the names of the columns.
    ruled: bool,
    /// The place of the selection, when the list had no room for it.
    place: Option<String>,
}

fn list(buf: &mut Buffer, area: Rect, screen: &mut Screen, theme: &Theme) -> Listed {
    let lines = screen.lines();
    let visible: Vec<_> = lines
        .iter()
        .filter_map(|line| match line {
            Line::Row(index) => Some(*index),
            _ => None,
        })
        .collect();
    let position = screen.position_in(&visible);
    let selected = position.map(|i| visible[i]);
    let widths = columns(screen, &visible, area.width);
    let ruled = area.height >= 10;
    let skip = 1 + u16::from(ruled);
    let rows = Rect { y: area.y + skip, height: area.height.saturating_sub(skip), ..area };
    let height = usize::from(rows.height);
    screen.page = height.saturating_sub(2).max(1);
    // The top heading describes the first visible section, even if the
    // cursor has entered a different section further down the list.
    let at = lines.iter().position(|line| matches!(line, Line::Row(index) if Some(*index) == selected));
    let mut top = screen.top.min(lines.len().saturating_sub(height));
    if let Some(at) = at {
        if at <= top {
            top = at.saturating_sub(1);
        }
        if at >= top + height {
            top = at + 1 - height;
        }
    }
    screen.top = top;
    let mut skills = lines[top..]
        .iter()
        .find_map(|line| match line {
            Line::Row(i) => Some(screen.items[*i].kind == Kind::Skill),
            _ => None,
        })
        .unwrap_or(false);
    let sets = screen.skill_sets(true);

    let top_line = Rect { height: 1, ..area };
    let label = theme.label();
    // Where the last column starts, and where the place of the selection goes.
    let before: u16 = [widths.name, widths.system, widths.installed, widths.latest, widths.status]
        .iter()
        .filter(|wide| **wide > 0)
        .map(|wide| wide + 2)
        .sum();
    let last = area.x + 2 + before;
    let place = position.map(|position| format!("{} of {}", position + 1, visible.len())).unwrap_or_default();
    let place_at = area.right().saturating_sub(place.len() as u16 + 1);
    // "MANAGED BY" is 10 wide. The last column is never left without its
    // name while it has room for it: the place then goes to the header.
    let (about_fits, place_fits) = if !place.is_empty() && last + 12 <= place_at {
        (true, true)
    } else if area.right().saturating_sub(last) >= 10 {
        (true, false)
    } else {
        (false, !place.is_empty() && place_at >= last)
    };
    cells(
        buf,
        top_line,
        &[
            cell("NAME", widths.name, label),
            cell("SYSTEM", widths.system, label),
            cell(if skills { "FOUND IN" } else { "INSTALLED" }, widths.installed, label),
            cell(if skills { "" } else { "LATEST" }, widths.latest, label),
            cell("STATUS", widths.status, label),
            cell(
                if !about_fits {
                    ""
                } else if skills {
                    "SOURCE"
                } else {
                    "MANAGED BY"
                },
                1,
                label,
            ),
        ],
    );
    if place_fits {
        put(buf, place_at, area.y, place.len() as u16, &place, theme.muted());
    }
    let listed = Listed { ruled, place: (!place_fits && !place.is_empty()).then_some(place) };
    // A rule sets the names of the columns apart from the first heading.
    if listed.ruled {
        put(buf, area.x, area.y + 1, area.width, &"─".repeat(usize::from(area.width)), theme.line());
    }

    if height == 0 {
        return listed;
    }
    if lines.is_empty() {
        let text = if screen.scanning {
            "Reading the folders on PATH...".to_string()
        } else if !screen.filter.trim().is_empty() {
            format!("No row matches \"{}\".", screen.filter.trim())
        } else if screen.attention_only {
            "Nothing needs attention. Press ! or esc to show all rows.".to_string()
        } else {
            "Nothing was found on PATH.".to_string()
        };
        // Nothing to show yet: a dashed box, as for everything that waits.
        let wide = UnicodeWidthStr::width(text.as_str()) as u16 + 4;
        if rows.height >= 4 && rows.width >= wide + 4 {
            let frame = Rect { x: rows.x + 2, y: rows.y + 1, width: wide, height: 3 };
            Block::bordered().border_set(DASHED).border_style(theme.line_strong()).render(frame, buf);
            put(buf, frame.x + 2, frame.y + 1, wide - 4, &text, theme.second());
        } else {
            put(buf, rows.x + 2, rows.y + rows.height.min(2) - 1, rows.width.saturating_sub(2), &text, theme.second());
        }
        return listed;
    }

    // The mouse reaches the rows only while nothing is over the screen and
    // the filter is not being typed.
    let mouse_on = matches!(screen.overlay, Overlay::None) && !screen.typing;
    if mouse_on {
        screen.mouse.list = Some(rows);
    }

    // A list longer than the window has a track on its right with a thumb
    // for the part in sight. Without colour the rows stay plain text.
    let bar = lines.len() > height && theme.depth != Depth::None && rows.width >= 20;
    let (content, tint) = if bar { (rows.width - 2, rows.width - 1) } else { (rows.width, rows.width) };
    // The place of each drawn row among the visible ones, for the click.
    let mut row_at = lines.iter().take(top).filter(|line| matches!(line, Line::Row(_))).count();
    for (offset, line) in lines.iter().skip(top).take(height).enumerate() {
        let here = Rect { y: rows.y + offset as u16, height: 1, width: content, ..rows };
        match line {
            Line::Gap => {}
            Line::Heading { title, count } => {
                let heading = format!("{}  {count}", title.to_uppercase());
                let next_skills = title == Kind::Skill.heading();
                if next_skills && !skills && heading.width() <= usize::from(widths.name) {
                    // Changing column meanings mid-list needs a local label.
                    cells(
                        buf,
                        here,
                        &[
                            cell(heading, widths.name, label),
                            cell("", widths.system, label),
                            cell("FOUND IN", widths.installed, label),
                            cell("", widths.latest, label),
                            cell("", widths.status, label),
                            cell("SOURCE", 1, label),
                        ],
                    );
                } else {
                    let x = here.x + 2;
                    let used = put(buf, x, here.y, here.width.saturating_sub(2), &heading, label);
                    if (title == Kind::Leftover.heading() || title == Kind::Unknown.heading())
                        && here.right() >= last + 4
                    {
                        put(buf, last, here.y, 4, "SIZE", label);
                    }
                    if title == MANAGED && !screen.managed_listed() {
                        put(
                            buf,
                            x + used + 2,
                            here.y,
                            here.width.saturating_sub(used + 4),
                            "m lists them",
                            theme.muted(),
                        );
                    }
                }
                skills = next_skills;
            }
            Line::Row(index) => {
                if mouse_on {
                    screen.mouse.clicks.push(Click { area: here, what: ClickWhat::Row(row_at) });
                }
                row_at += 1;
                let item = &screen.items[*index];
                let chosen = Some(*index) == selected;
                let base = if chosen { theme.selected() } else { theme.base() };
                if chosen {
                    buf.set_style(Rect { width: tint, ..here }, base);
                    put(buf, here.x, here.y, 1, marker(theme), base.patch(theme.accent_line()));
                }
                let word = item.status.word;
                let quiet = if word == StatusWord::NoVersion { theme.muted() } else { theme.second() };
                // The selected row keeps its bold ink.
                let plain = if chosen { base } else { base.patch(theme.second()) };
                let bundle = sets.get(index).filter(|_| screen.skill_group.as_ref() != Some(&item.id));
                let unversioned =
                    matches!(item.kind, Kind::Script | Kind::Leftover | Kind::Unknown) && word == StatusWord::NoVersion;
                let installed = if unversioned {
                    String::new()
                } else if let Some(rows) = bundle {
                    let agents = rows
                        .iter()
                        .filter_map(|&i| screen.items[i].skill.as_ref())
                        .flat_map(|s| &s.agents)
                        .map(|name| super::skills::agent(name))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let space = widths.installed + if widths.latest > 0 { widths.latest + 2 } else { 0 };
                    if agents.width() > usize::from(space) { format!("{} copies", rows.len()) } else { agents }
                } else {
                    item.skill
                        .as_ref()
                        .map(|skill| super::skills::names(&skill.agents))
                        .unwrap_or_else(|| table::installed_cell(item))
                };
                let installed_style = if installed == "-" {
                    base.patch(theme.muted())
                } else if installed == "?" && word == StatusWord::Broken {
                    base.patch(theme.deny())
                } else {
                    plain
                };
                let inactive = screen.inactive_node(item);
                let latest = if item.skill.is_some() || inactive || unversioned {
                    String::new()
                } else {
                    table::latest_cell(item)
                };
                let latest_style = if latest == "-" { base.patch(theme.muted()) } else { plain };
                // A held row is quiet whatever its versions say.
                let status = if inactive && !item.is_held() { "inactive" } else { tui_status(item) };
                let (status_style, chip) = if item.is_held() || inactive || status.is_empty() {
                    (base.patch(theme.muted()), None)
                } else {
                    (base.patch(theme.status(word)), theme.chip(word))
                };
                cells(
                    buf,
                    here,
                    &[
                        cell(
                            if let Some(rows) = bundle {
                                format!("{} ({})", item.name, rows.len())
                            } else if screen.node_parent(item).is_some() {
                                "  ↳ Node.js".to_owned()
                            } else if screen.node_count(item) > 1 {
                                format!("Node.js ({})", screen.node_count(item))
                            } else {
                                display_name(item)
                            },
                            widths.name,
                            base,
                        ),
                        cell(
                            if widths.system == 6 {
                                if item.system.wsl.is_some() {
                                    "WSL"
                                } else if item.system.kind == crate::platform::SystemKind::Windows {
                                    "Win"
                                } else {
                                    "Linux"
                                }
                                .to_string()
                            } else {
                                item.system.label()
                            },
                            widths.system,
                            base.patch(quiet),
                        ),
                        cell(
                            installed,
                            if item.skill.is_some() && widths.latest > 0 {
                                widths.installed + widths.latest + 2
                            } else {
                                widths.installed
                            },
                            installed_style,
                        ),
                        cell(latest, if item.skill.is_some() { 0 } else { widths.latest }, latest_style),
                        Cell { text: status.to_string(), width: widths.status, style: status_style, chip },
                        cell(
                            if screen.node_parent(item).is_some() {
                                "nvm".to_owned()
                            } else if screen.node_count(item) > 1 {
                                "nvm · Active".to_owned()
                            } else {
                                about(item)
                            },
                            u16::from(about_fits),
                            base.patch(quiet),
                        ),
                    ],
                );
            }
        }
    }
    if bar {
        let x = rows.right() - 1;
        let size = (height * height / lines.len()).max(1);
        let room = height - size;
        let at = (top * room / (lines.len() - height)).min(room);
        for offset in 0..height {
            let thumb = (at..at + size).contains(&offset);
            let (mark, style) = if thumb { ("┃", theme.line_strong()) } else { ("│", theme.line()) };
            put(buf, x, rows.y + offset as u16, 1, mark, style);
        }
    }
    listed
}

/// The start of a hint that only says muster has no command for the row.
const NO_COMMAND: &str = "muster has no update command";

/// What an action will run or do, as the record shows it: a command by the
/// program's name. The confirmation shows the program's full path before
/// anything runs.
fn action_text(item: &Item, action: &Action, home: Option<&str>) -> String {
    match action.how {
        How::Run | How::Adopt => action.short_command().or_else(|| action.full_command()).unwrap_or_default(),
        How::MoveAside => "Move to restore folder".to_string(),
        How::Delete => format!("Delete permanently ({})", table::human_size(item.file.size)),
        How::Hint => {
            let text = action.text.clone().unwrap_or_default();
            if !text.starts_with(NO_COMMAND) {
                return tilde(&text, home);
            }
            let url = text
                .split_whitespace()
                .find(|word| word.starts_with("https://") || word.starts_with("http://"))
                .map(|url| url.trim_end_matches(['.', ',', ')']));
            match url {
                Some(url) => format!("Manual ({url})"),
                None => "Manual".to_string(),
            }
        }
    }
}

/// A reading that stopped: what it was for, why, and whether it failed.
fn stops(item: &Item) -> Vec<(String, bool)> {
    let why = |reason: &Option<String>| reason.clone().unwrap_or_else(|| "no reason was given".to_string());
    let mut out = Vec::new();
    match item.installed.state {
        InstalledState::CannotTell => {
            out.push((format!("installed version: cannot tell, {}", why(&item.installed.reason)), false));
        }
        InstalledState::Broken => {
            out.push((format!("installed version: broken, {}", why(&item.installed.reason)), true))
        }
        _ => {}
    }
    match item.latest.state {
        LatestState::NotChecked => {
            out.push((format!("latest version: not checked, {}", why(&item.latest.reason)), false))
        }
        LatestState::CannotTell => {
            out.push((format!("latest version: cannot tell, {}", why(&item.latest.reason)), false))
        }
        LatestState::NoSource => out.push(("latest version: nobody publishes one".to_string(), false)),
        _ => {}
    }
    out
}

/// Text in pieces, each with its own style, wrapped at this width. The
/// spaces between words are kept as they are. A word longer than a line is
/// cut.
fn flow(pieces: &[(String, Style)], width: usize) -> Vec<Vec<Span<'static>>> {
    let width = width.max(1);
    let mut lines: Vec<Vec<Span<'static>>> = vec![Vec::new()];
    let mut used = 0;
    let mut gap = 0;
    let mut place = |word: &str, gap: usize, style: Style| {
        let wide = UnicodeWidthStr::width(word);
        if used > 0 && used + gap + wide <= width {
            let line = lines.last_mut().expect("there is always a line");
            line.push(Span::styled(format!("{}{word}", " ".repeat(gap)), style));
            used += gap + wide;
            return;
        }
        if used > 0 {
            lines.push(Vec::new());
            used = 0;
        }
        let mut piece = String::new();
        for letter in word.chars() {
            let wide = UnicodeWidthChar::width(letter).unwrap_or(0);
            if used + wide > width && used > 0 {
                lines.last_mut().expect("there is always a line").push(Span::styled(std::mem::take(&mut piece), style));
                lines.push(Vec::new());
                used = 0;
            }
            piece.push(letter);
            used += wide;
        }
        lines.last_mut().expect("there is always a line").push(Span::styled(piece, style));
    };
    for (text, style) in pieces {
        let mut word = String::new();
        for letter in text.chars() {
            if letter == ' ' {
                if !word.is_empty() {
                    place(&word, gap, *style);
                    word.clear();
                    gap = 0;
                }
                gap += 1;
            } else {
                word.push(letter);
            }
        }
        if !word.is_empty() {
            place(&word, gap, *style);
            gap = 0;
        }
    }
    lines
}

/// The width of the names in a record, with at least two spaces after the
/// longest name. The commands under `ACTIONS` start at the same column.
const LABEL: usize = 12;

/// A label that names a group, with a quiet rule after it to the right edge.
fn heading(name: &str, theme: &Theme, width: usize) -> TextLine<'static> {
    let wide = UnicodeWidthStr::width(name);
    let mut spans = vec![Span::styled(name.to_string(), theme.label())];
    if width > 12 && width > wide + 1 {
        spans.push(Span::styled(format!(" {}", "─".repeat(width - wide - 1)), theme.line()));
    }
    TextLine::from(spans)
}

/// A short preview tells the user what to do next. Technical details
/// and the sources for each reading are available with Enter.
fn preview(item: &Item, theme: &Theme, width: usize, screen: &Screen, beside: bool) -> Vec<TextLine<'static>> {
    if let Some(skill) = &item.skill {
        let state = match item.status.word {
            StatusWord::UpdateAvailable => "Newer version available upstream.",
            StatusWord::Current => "Matches the latest version.",
            StatusWord::CannotTell => "Local files differ from the source.",
            _ => &item.status.reason,
        };
        let status = theme.status(item.status.word);
        if !beside {
            return vec![
                TextLine::styled(fit(&skill.description, width), theme.second()),
                TextLine::styled(fit(state, width), status),
            ];
        }
        let mut lines = Vec::new();
        let description = wrap(&skill.description, width);
        for (i, part) in description.iter().take(3).enumerate() {
            let part = if i == 2 && description.len() > 3 { fit(&format!("{part} …"), width) } else { part.clone() };
            lines.push(TextLine::styled(part, theme.second()));
        }
        lines.push(TextLine::default());
        if let Some(source) = &skill.source {
            lines.push(TextLine::styled(fit(source, width), theme.muted()));
        }
        lines.extend(wrap(state, width).into_iter().take(3).map(|line| TextLine::styled(line, status)));
        lines.push(TextLine::default());
        lines.push(TextLine::from(vec![
            Span::styled("s  ", theme.strong()),
            Span::styled("Compare and share", theme.second()),
        ]));
        return lines;
    }
    let (installed, latest) = (table::installed_cell(item), table::latest_cell(item));
    let word = item.status.word;
    let (summary, style) = if let Some(hold) = &item.held {
        (holds::describe(hold), theme.second())
    } else if let Some(active) = screen.node_parent(item) {
        (format!("{installed} is inactive · {} runs first", table::installed_cell(active)), theme.second())
    } else if item.paths.shadowed_by.is_some() {
        ("Another copy runs first".to_string(), theme.ask())
    } else if item.installed.state == InstalledState::Pending || item.latest.state == LatestState::Pending {
        ("Checking versions…".into(), theme.muted())
    } else {
        let summary = match word {
            StatusWord::UpdateAvailable => format!("{installed} → {latest}"),
            StatusWord::Current => format!("{installed} is current"),
            StatusWord::Broken => "Cannot start this program".into(),
            StatusWord::NotChecked => "Update check unfinished".into(),
            StatusWord::CannotTell => "Version unknown".into(),
            StatusWord::NoVersion => match item.kind {
                Kind::Leftover => format!("Old copy · {}", table::human_size(item.file.size)),
                Kind::Script => "Your script".into(),
                Kind::Unknown => "Unidentified · never run".into(),
                _ => "Version unavailable".into(),
            },
        };
        (summary, theme.status(word))
    };
    let owner = match item.owner {
        crate::model::Owner::Nobody => "Manual install".to_string(),
        crate::model::Owner::Itself => "Self-managed".to_string(),
        crate::model::Owner::Unknown => String::new(),
        _ => format!("Managed by {}", item.owner.label()),
    };
    let mut result = Vec::new();
    if beside {
        result.extend(
            wrap(&summary, width).into_iter().map(|line| TextLine::styled(line, style.add_modifier(Modifier::BOLD))),
        );
        if !owner.is_empty() {
            result.extend(wrap(&owner, width).into_iter().map(|line| TextLine::styled(line, theme.second())));
        }
    } else {
        let mut line = vec![Span::styled(summary, style)];
        if !owner.is_empty() {
            line.push(Span::styled(format!("   {owner}"), theme.second()));
        }
        result.push(TextLine::from(line));
    }
    let hint = if screen.system.as_ref().is_some_and(|system| system.kind != item.system.kind) {
        "Read-only here · open muster in WSL to make changes"
    } else if item.is_held() {
        "Press h to release this hold"
    } else if screen.node_parent(item).is_some()
        && !screen.offline
        && item.system.kind == crate::platform::SystemKind::Linux
    {
        "Press p to review global packages before removing this version"
    } else if screen.node_count(item) > 1 {
        "Press v to show or hide the other Node.js versions"
    } else if item.kind == Kind::Leftover && item.action(Verb::Remove).is_some() {
        "Permanent deletion requires confirmation"
    } else if screen.offline {
        ""
    } else if item.action(Verb::Adopt).is_some_and(|action| action.how == How::Adopt) {
        if item.actions.iter().filter(|action| action.how == How::Adopt).count() > 1 {
            "Press a to choose a manager"
        } else {
            "Press a to review adoption"
        }
    } else if item.action(Verb::Update).is_some_and(|action| action.how == How::Run)
        && word == StatusWord::UpdateAvailable
    {
        "Press u to review the update"
    } else {
        ""
    };
    if !hint.is_empty() {
        if beside {
            result.push(TextLine::default());
            result.extend(wrap(hint, width).into_iter().map(|line| TextLine::styled(line, theme.second())));
        } else {
            result.push(TextLine::styled(fit(hint, width), theme.muted()));
        }
    }
    result
}

fn record_lines(item: &Item, theme: &Theme, width: usize, home: Option<&str>) -> Vec<TextLine<'static>> {
    let mut lines: Vec<TextLine<'static>> = Vec::new();
    // A name, then its value. The value's later lines stay under its first.
    let mut field = |name: &str, pieces: &[(String, Style)]| {
        for (index, spans) in flow(pieces, width.saturating_sub(LABEL)).into_iter().enumerate() {
            let lead = if index == 0 { format!("{name:<LABEL$}") } else { " ".repeat(LABEL) };
            let mut all = vec![Span::styled(lead, theme.muted())];
            all.extend(spans);
            lines.push(TextLine::from(all));
        }
    };
    let (second, muted) = (theme.second(), theme.muted());
    let short = |path: &str| short_path(path, home);
    let word = item.status.word;
    let held = item.is_held();
    let reason = item.status.reason.clone();
    if let Some(skill) = &item.skill {
        field("About", &[(skill.description.clone(), second)]);
        field("Found in", &[(skill.agents.join(" · "), second)]);
        field("Status", &[(reason, theme.status(word))]);
        if let Some(source) = &skill.source {
            field("Source", &[(source.clone(), second)]);
        }
        if !skill.changes.is_empty() {
            field("Differs", &[(skill.changes.join(", "), second)]);
        }
        field("Folder", &[(short(&item.paths.found), muted)]);
        for alias in &item.paths.also {
            field("Also", &[(short(alias), muted)]);
        }
        return lines;
    }

    // The two versions on one line, and the status only where that line
    // does not say it already.
    let versions = item.installed.state != InstalledState::None || item.latest.state != LatestState::None;
    if versions {
        let (installed, latest) = (table::installed_cell(item), table::latest_cell(item));
        let installed_style = if installed == "-" { muted } else { second };
        let from = match (&item.latest.channel, &item.latest.source) {
            (Some(channel), Some(source)) => format!("  ({channel} · {source})"),
            (None, Some(source)) => format!("  ({source})"),
            (Some(channel), None) => format!("  ({channel})"),
            (None, None) => String::new(),
        };
        // The channel is part of the source, so the latest version is shown bare.
        let bare = item.latest.version.clone().unwrap_or(latest.clone());
        let pieces = match word {
            StatusWord::UpdateAvailable => vec![
                (installed, installed_style),
                (" →".to_string(), muted),
                (format!(" {bare}"), if held { muted } else { theme.ask() }),
                (from, muted),
            ],
            StatusWord::Current => vec![(installed, installed_style), ("  current".to_string(), muted), (from, muted)],
            _ => {
                let mut pieces = vec![(installed, installed_style)];
                let shown = tui_status(item);
                if !held && !shown.is_empty() {
                    pieces.push((format!("  {shown}"), theme.status(word)));
                }
                if latest != "-" && latest != "?" {
                    pieces.push((format!("  latest {bare}"), muted));
                    pieces.push((from, muted));
                }
                if !reason.is_empty() {
                    pieces.push((format!("  {}", tilde(&reason, home)), second));
                }
                pieces
            }
        };
        field("Version", &pieces);
    } else if !reason.is_empty() {
        let shown = tui_status(item);
        let mut pieces = Vec::new();
        if !held && !shown.is_empty() {
            pieces.push((format!("{shown}  "), theme.status(word)));
        }
        pieces.push((tilde(&reason, home), second));
        field("Status", &pieces);
    }
    if let Some(hold) = &item.held {
        field("Held", &[(holds::describe(hold), second), ("  (h to unhold)".to_string(), theme.strong())]);
    }
    let mut managed = vec![(item.owner.label(), second)];
    if item.install.kind != InstallKind::Unknown {
        managed.push((format!(" · {}", item.install.kind.label()), muted));
    }
    field("Managed by", &managed);
    // The size and the date of the file go with its path.
    let mut path = vec![(short(&item.paths.found), second)];
    if item.file.size > 0 {
        let date =
            item.file.modified.as_deref().map(|time| format!(" · {}", &time[..time.len().min(10)])).unwrap_or_default();
        path.push((format!("  ({}{date})", table::human_size(item.file.size)), muted));
    }
    field("Path", &path);
    if item.paths.real != item.paths.found {
        field("Real file", &[(short(&item.paths.real), muted)]);
    }
    let same_folder = item.paths.also.len() > 2
        && item.system.kind.parent(&item.paths.found).is_some_and(|dir| {
            item.paths
                .also
                .iter()
                .all(|other| item.system.kind.parent(other).is_some_and(|parent| item.system.kind.same(&parent, &dir)))
        });
    if same_folder {
        let names: Vec<String> = item.paths.also.iter().map(|other| item.system.kind.file_name(other)).collect();
        field("Also", &[(names.join(", "), muted)]);
    } else {
        for other in &item.paths.also {
            field("Also", &[(short(other), second)]);
        }
    }
    if let Some(earlier) = &item.paths.shadowed_by {
        field("Shadowed", &[(format!("{} comes first on PATH", short(earlier)), second)]);
    }
    if !item.likely.is_empty() {
        field("Likely", &[(format!("{}, not confirmed. muster has not run it.", item.likely.join(" or ")), second)]);
    }
    // A row with no action has no ACTIONS section. A runnable adoption is
    // not shown under a hint that only says there is no update command.
    let adoptable = item.actions.iter().any(|action| action.how == How::Adopt);
    let shown: Vec<&Action> = item
        .actions
        .iter()
        .filter(|action| !(adoptable && action.verb == Verb::Update && action.how == How::Hint))
        .collect();
    if !shown.is_empty() {
        lines.push(TextLine::default());
        lines.push(heading("ACTIONS", theme, width));
    }
    // Each action starts at the column of the values above it. A key that
    // opens it comes first. A hint only says what to do by hand, and a held
    // row's update or adoption is paused, so both are quieter, with a dot
    // where a key would be.
    let blank = || vec![Span::styled(" ".repeat(LABEL), muted)];
    let quiet = |name: &str| vec![Span::styled("·  ", muted), Span::styled(format!("{name:<9}"), muted)];
    for (verb, name, key) in [(Verb::Update, "Update", "u"), (Verb::Remove, "Remove", "x"), (Verb::Adopt, "Adopt", "a")]
    {
        // Every action of the verb: a program copied by hand can have one
        // adoption for each manager that could take it. The key opens the
        // first, or the chooser.
        let (mut named, mut keyed) = (false, false);
        for action in shown.iter().filter(|action| action.verb == verb) {
            let text = action_text(item, action, home);
            let (lead, pieces) = if action.how == How::Hint {
                (if named { blank() } else { quiet(name) }, vec![(text, muted)])
            } else if held && matches!(verb, Verb::Update | Verb::Adopt) {
                (if named { blank() } else { quiet(name) }, vec![(text, muted), ("  (held)".to_string(), muted)])
            } else if !keyed {
                keyed = true;
                let shown = if named { String::new() } else { name.to_string() };
                let lead = vec![
                    Span::styled(key, theme.strong()),
                    Span::styled("  ", muted),
                    Span::styled(format!("{shown:<9}"), muted),
                ];
                (lead, vec![(text, second)])
            } else {
                (blank(), vec![(text, second)])
            };
            named = true;
            led(&mut lines, lead, blank(), &pieces, width.saturating_sub(LABEL));
        }
    }

    let facts = &item.evidence;
    let pending = item.installed.state == InstalledState::Pending || item.latest.state == LatestState::Pending;
    let stopped = stops(item);
    if facts.is_empty() && !pending && stopped.is_empty() {
        return lines;
    }
    lines.push(TextLine::default());
    lines.push(heading("EVIDENCE", theme, width));
    let room = width.saturating_sub(2);
    let node = |mark: &str, style: Style| vec![Span::styled(format!("{mark} "), style)];
    let line = theme.accent_line();
    for fact in facts {
        let stage = matches!(fact.fact.as_str(), "installed version" | "latest version");
        let first = node(if stage { "■" } else { "□" }, line);
        let (value, source) = (tilde(&fact.value, home), tilde(&fact.source, home));
        let whole = format!("{}: {value}  ({source})", fact.fact);
        if UnicodeWidthStr::width(whole.as_str()) <= room {
            let mut all = first;
            all.push(Span::styled(format!("{}: ", fact.fact), muted));
            all.push(Span::styled(value, second));
            all.push(Span::styled(format!("  ({source})"), muted));
            lines.push(TextLine::from(all));
        } else {
            // Too long for one line: the value wraps under itself, and where
            // it was read from has lines of its own, so no bracket is left
            // alone at the end of a line.
            let pieces = [(format!("{}:", fact.fact), muted), (format!(" {value}"), second)];
            led(&mut lines, first, node("│", line), &pieces, room);
            let under = vec![Span::styled("│   ", line)];
            led(&mut lines, under.clone(), under, &[(source, muted)], room.saturating_sub(2));
        }
    }
    if pending {
        let stub = node("╎", theme.line_strong());
        led(&mut lines, stub.clone(), stub, &[("still being read".to_string(), muted)], room);
    }
    for (text, failed) in stopped {
        let mark = if failed { theme.deny() } else { theme.ask() };
        led(&mut lines, node("━", mark), node(" ", mark), &[(tilde(&text, home), theme.stopped(failed))], room);
    }
    lines
}

/// Text wrapped at `width` and added as lines: the first starts with
/// `first`, and the ones after it with `rest`.
fn led(
    lines: &mut Vec<TextLine<'static>>,
    first: Vec<Span<'static>>,
    rest: Vec<Span<'static>>,
    pieces: &[(String, Style)],
    width: usize,
) {
    for (index, spans) in flow(pieces, width).into_iter().enumerate() {
        let mut all = if index == 0 { first.clone() } else { rest.clone() };
        all.extend(spans);
        lines.push(TextLine::from(all));
    }
}

/// Whether a record line is a section heading (`ACTIONS` or `EVIDENCE`).
fn is_heading(line: &TextLine<'_>) -> bool {
    line.spans.first().is_some_and(|span| matches!(span.content.as_ref(), "ACTIONS" | "EVIDENCE"))
}

/// The record of the selected row: its tab on a mint rule, then its facts.
/// Beside the list it is a panel with an edge. Under the list it is not.
fn record(frame: &mut Frame, area: Rect, item: Option<&Item>, screen: &mut Screen, theme: &Theme, beside: bool) {
    if area.width < 8 || area.height == 0 {
        return;
    }
    // The wheel scrolls the full record while it is in sight and nothing is
    // over the screen. The compact preview is not scrollable: its keys
    // open the full record first.
    if item.is_some() && screen.expanded && matches!(screen.overlay, Overlay::None) && !screen.typing {
        screen.mouse.detail = Some(area);
    }
    let ground = if beside { theme.panel() } else { theme.base() };
    let buf = frame.buffer_mut();
    buf.set_style(area, ground);
    let mut inner = area;
    if beside {
        for y in area.y..area.bottom() {
            put(buf, area.x, y, 1, "│", ground.patch(theme.line_strong()));
        }
        inner = Rect { x: area.x + 1, width: area.width - 1, ..area };
    } else if !screen.expanded && area.height >= 5 {
        // Under the list: a blank line keeps the tab off the last row.
        inner = Rect { y: area.y + 1, height: area.height - 1, ..area };
    }
    let rule = "─".repeat(usize::from(inner.width));
    let Some(item) = item else {
        put(buf, inner.x, inner.y, inner.width, &rule, ground.patch(theme.line_strong()));
        return;
    };
    let text = Rect {
        x: inner.x + 2,
        y: inner.y + 2,
        width: inner.width.saturating_sub(4),
        height: inner.height.saturating_sub(2),
    };
    let shown = usize::from(text.height);
    let lines = if text.width == 0 || shown == 0 {
        Vec::new()
    } else if screen.expanded {
        record_lines(item, theme, usize::from(text.width), screen.home.as_deref())
    } else {
        preview(item, theme, usize::from(text.width), screen, beside)
    };
    // The last line of the record can be brought up to the last line of the window, and no further.
    screen.detail_top = screen.detail_top.min(lines.len().saturating_sub(shown));
    screen.detail_page = shown.saturating_sub(1).max(1);
    // Avoid leaving a section heading (`ACTIONS`, `EVIDENCE`) orphaned on the
    // last visible line of a clipped preview with none of its rows in sight.
    let mut visible_end = (screen.detail_top + shown).min(lines.len());
    if !screen.expanded && visible_end < lines.len() {
        while visible_end > screen.detail_top {
            let last = &lines[visible_end - 1];
            if last.spans.is_empty() || is_heading(last) {
                visible_end -= 1;
            } else {
                break;
            }
        }
    }
    // When the record is longer than its room the tab line says how much
    // more there is, or which lines are in sight.
    let mut cues = Vec::new();
    if shown > 0 && lines.len() > shown {
        let (start, end, all) = (screen.detail_top + 1, visible_end, lines.len());
        if screen.expanded {
            cues.push(format!("{start}-{end} of {all}"));
        } else if screen.detail_top == 0 {
            let hidden =
                lines[visible_end..].iter().filter(|line| !line.spans.is_empty() && !is_heading(line)).count().max(1);
            cues.push(format!("+{hidden} more · enter"));
            cues.push(format!("+{hidden} · enter"));
        } else {
            cues.push(format!("{start}-{end} of {all} · enter"));
            cues.push(format!("{start}-{end} of {all}"));
        }
    } else if shown > 0 && !screen.expanded {
        // The record fits, and its evidence is in the full record.
        cues.push("enter for details".to_string());
    }

    // The tab is square: a terminal's fonts draw a slanted edge at half height.
    let name = if screen.expanded { item.name.clone() } else { display_name(item) };
    let x = inner.x + put(buf, inner.x, inner.y, inner.width, &format!(" {name} "), theme.tab());
    let kind = format!("{} on {}", item.kind.as_str(), item.system.label());
    let mut room = inner.right().saturating_sub(x + 3);
    let kind_wide = UnicodeWidthStr::width(kind.as_str()) as u16;
    // Keep the action hint legible. The system is already in the header
    // or list, so omit it here when the full label would be clipped.
    if let Some(cue) =
        cues.iter().find(|cue| UnicodeWidthStr::width(cue.as_str()) as u16 + 2 + kind_wide.min(8) <= room)
    {
        let wide = UnicodeWidthStr::width(cue.as_str()) as u16;
        put(buf, inner.right() - 1 - wide, inner.y, wide, cue, ground.patch(theme.muted()));
        room -= wide + 2;
    }
    let kind = if kind_wide <= room { &kind } else { item.kind.as_str() };
    if kind.width() <= usize::from(room) {
        put(buf, x + 2, inner.y, room, kind, ground.patch(theme.muted()));
    }
    if inner.height < 2 {
        return;
    }
    put(buf, inner.x, inner.y + 1, inner.width, &rule, ground.patch(theme.accent_line()));
    if lines.is_empty() {
        return;
    }
    let visible: Vec<TextLine<'static>> = lines[screen.detail_top..visible_end].to_vec();
    frame.render_widget(Paragraph::new(visible).style(ground), text);
}

/// The state of the reading as a square and a word, then the counts. A
/// count is coloured only when rows need the user or failed.
fn status_bar(buf: &mut Buffer, area: Rect, screen: &Screen, theme: &Theme, inventory: &[usize]) {
    let loading = screen.loading();
    let (dot, word) = match (&loading, screen.offline) {
        _ if matches!(screen.overlay, Overlay::Running { .. }) => (theme.ask(), "Running"),
        (Some(_), _) => (theme.ask(), "Reading"),
        (None, true) => (theme.ask(), "Offline"),
        (None, false) => (theme.accent_line(), "Ready"),
    };
    let mut x = area.x + 1;
    let right = area.right().saturating_sub(1);
    x += put(buf, x, area.y, right.saturating_sub(x), "■", dot) + 1;
    x += put(buf, x, area.y, right.saturating_sub(x), word, theme.strong()) + 2;
    if let Some(what) = loading {
        let text = format!("{} rows so far, {what}...", screen.items.len());
        put(buf, x, area.y, right.saturating_sub(x), &text, theme.muted());
        return;
    }
    let summary = screen.summary();
    let mut count = |value: usize, label: &str, style: Style| {
        let text = format!("{value} {label}");
        if text.len() <= usize::from(right.saturating_sub(x)) {
            x += put(buf, x, area.y, right - x, &text, style) + 3;
        }
    };
    count(inventory.len(), if inventory.len() == 1 { "item" } else { "items" }, theme.second());
    let active = |word| {
        inventory
            .iter()
            .map(|&i| &screen.items[i])
            .filter(|item| item.status.word == word && screen.requires_attention(item))
            .count()
    };
    let updates = active(StatusWord::UpdateAvailable);
    if updates > 0 {
        count(updates, if updates == 1 { "update" } else { "updates" }, theme.ask());
    }
    let broken = active(StatusWord::Broken);
    if broken > 0 {
        count(broken, "broken", theme.deny());
    }
    let unknown = active(StatusWord::NotChecked) + active(StatusWord::CannotTell);
    if unknown > 0 {
        count(unknown, "unchecked", theme.muted());
    }
    if summary.held > 0 {
        count(summary.held, "held", theme.muted());
    }
    if !screen.notes.is_empty() {
        let notes = format!("{} {}", screen.notes.len(), if screen.notes.len() == 1 { "note" } else { "notes" });
        if notes.len() <= usize::from(right.saturating_sub(x)) {
            put(buf, right - notes.len() as u16, area.y, notes.len() as u16, &notes, theme.muted());
        }
    }
}

fn keys_line(frame: &mut Frame, area: Rect, screen: &Screen, theme: &Theme) {
    if !matches!(screen.overlay, Overlay::None) {
        return;
    }
    let buf = frame.buffer_mut();
    if screen.typing {
        let mut x = area.x + 1;
        x += put(buf, x, area.y, area.width, "Filter: ", theme.ask().add_modifier(Modifier::BOLD));
        x += put(buf, x, area.y, area.right().saturating_sub(x + 1), &screen.filter, theme.base());
        let hint = "enter keeps it   esc clears it";
        let found = screen.visible().len();
        let count = format!("{found} {}", if found == 1 { "match" } else { "matches" });
        let (hint_wide, count_wide) = (hint.len() as u16, count.len() as u16);
        let room = area.right().saturating_sub(x);
        if room > hint_wide + count_wide + 7 {
            let at = area.right() - hint_wide - 1;
            put(buf, at, area.y, hint_wide, hint, theme.muted());
            put(buf, at - count_wide - 3, area.y, count_wide, &count, theme.second());
        } else if room > count_wide + 4 {
            put(buf, area.right() - count_wide - 1, area.y, count_wide, &count, theme.second());
        }
        frame.set_cursor_position((x.min(area.right() - 1), area.y));
        return;
    }
    if let Some(message) = &screen.message {
        put(buf, area.x + 1, area.y, area.width.saturating_sub(2), message, theme.strong());
        return;
    }
    // Show only keys that make sense for the selected row.
    let item = screen.selected();
    let local = item.is_some_and(|item| screen.system.as_ref().is_some_and(|system| system.kind == item.system.kind));
    let held = item.is_some_and(Item::is_held);
    let usable =
        |verb: Verb| local && item.and_then(|item| item.action(verb)).is_some_and(|action| action.how != How::Hint);
    let can_update = !screen.offline
        && item.and_then(|i| screen.node_parent(i)).is_none()
        && !held
        && usable(Verb::Update)
        && item.is_some_and(|item| item.status.word != StatusWord::Current);
    let can_remove = usable(Verb::Remove);
    let can_adopt = !screen.offline && !held && usable(Verb::Adopt);
    let can_hold = local && item.is_some_and(|item| item.is_held() || item.installed.version.is_some());
    let hold = if held { "unhold" } else { "hold" };
    // Higher ranks disappear first in a narrow window.
    let normal = (theme.strong(), theme.muted());
    let mut keys = Vec::with_capacity(9);
    if item.is_some_and(|i| i.kind == Kind::Skill) {
        keys.push(("s", "compare", 0, normal));
        if screen.selected_index().is_some_and(|i| screen.skill_sets(true).values().any(|set| set.contains(&i))) {
            keys.push(("v", "copies", 0, normal));
        }
    }
    if let Some(node) = item.filter(|i| screen.node_count(i) > 1) {
        keys.push(("v", "versions", 0, normal));
        if local
            && !held
            && !screen.offline
            && node.system.kind == crate::platform::SystemKind::Linux
            && screen.node_parent(node).is_some()
        {
            keys.push(("p", "packages", 0, normal));
        }
    }
    if screen.expanded {
        keys.push(("↑↓", "scroll", 2, normal));
        keys.push(("enter", "list", 0, normal));
    }
    if can_update {
        keys.push(("u", "update", 1, normal));
    }
    if can_remove {
        keys.push(("x", "remove", 1, normal));
    }
    let secondary = if screen.expanded { 2 } else { 3 };
    if can_adopt {
        keys.push(("a", "adopt", secondary, normal));
    }
    if can_hold {
        keys.push(("h", hold, secondary, normal));
    }
    if !screen.expanded {
        keys.push(("/", "filter", 2, normal));
        if screen.attention_only {
            keys.push(("!", "all", 2, (theme.ask().add_modifier(Modifier::BOLD), theme.second())));
        } else {
            keys.push(("!", "attention", 2, normal));
        }
        keys.push(("enter", "detail", 1, normal));
    }
    keys.push(("t", "colours", 3, normal));
    keys.push(("?", "help", 0, normal));
    keys.push(("q", "quit", 0, normal));

    let width = |key: &str, label: &str| UnicodeWidthStr::width(key) + label.len() + 3;
    for rank in (1..=3).rev() {
        // The last key needs no gap after it.
        if keys.iter().map(|(key, label, ..)| width(key, label)).sum::<usize>() <= usize::from(area.width) + 2 {
            break;
        }
        keys.retain(|entry| entry.2 < rank);
    }
    let mut x = area.x + 1;
    for (key, label, _, (key_style, label_style)) in keys {
        let wide = width(key, label) as u16;
        if x + wide > area.right() + 2 {
            break;
        }
        x += put(buf, x, area.y, wide, key, key_style);
        x += put(buf, x + 1, area.y, wide, label, label_style) + 3;
    }
}

/// The keys in the help, and what each does.
const HELP_KEYS: [(&str, &str); 21] = [
    ("↑ ↓  j k", "move, pgup pgdn g G go further"),
    ("tab  shift+tab", "next or previous group"),
    ("1–7", "jump to a group"),
    ("mouse", "click a group or row, wheel to move"),
    ("]  [", "next or previous attention row"),
    ("!", "only rows needing attention"),
    ("/", "filter by any word"),
    ("enter", "open or close the detail"),
    ("J  K", "scroll the detail"),
    ("s", "compare and share skills"),
    ("u", "update, after a yes"),
    ("v / p", "skill copies or Node.js versions / packages"),
    ("d / r", "action details / recovery"),
    ("x", "remove, after a yes"),
    ("a", "adopt into winget or mise"),
    ("h", "hold or unhold the version"),
    ("r", "read everything again"),
    ("m", "list managed programs"),
    ("n", "show the notes"),
    ("t", "preview and save colours"),
    ("q", "quit"),
];

/// The status words in the help, as the list shows them: none is the word
/// "held". A row with no version shows no word.
const HELP_WORDS: [(Option<StatusWord>, &str, &str); 6] = [
    (Some(StatusWord::UpdateAvailable), "update", "a newer version is published"),
    (Some(StatusWord::Current), "current", "matches the published version"),
    (Some(StatusWord::NotChecked), "not checked", "latest version not reached"),
    (Some(StatusWord::CannotTell), "cannot tell", "versions cannot be compared"),
    (Some(StatusWord::Broken), "broken", "does not start, or a broken link"),
    (None, "held", "kept at its version by you"),
];

/// The width of the first column of the help.
const HELP_COLUMN: usize = 20;

/// The help: the keys, then the status words in the colours the list gives
/// them, so that it is also the key to the colours.
fn help_lines(inside: usize, theme: &Theme) -> Vec<TextLine<'static>> {
    let mut lines = vec![TextLine::from(Span::styled("KEYS", theme.label()))];
    let row = |lines: &mut Vec<TextLine<'static>>, lead: Vec<Span<'static>>, what: &str| {
        let used: usize = lead.iter().map(Span::width).sum();
        let pad = Span::raw(" ".repeat(HELP_COLUMN.saturating_sub(used)));
        let pieces = [(what.to_string(), theme.second())];
        for (index, spans) in flow(&pieces, inside.saturating_sub(HELP_COLUMN)).into_iter().enumerate() {
            let mut all = if index == 0 {
                let mut first = lead.clone();
                first.push(pad.clone());
                first
            } else {
                vec![Span::raw(" ".repeat(HELP_COLUMN))]
            };
            all.extend(spans);
            lines.push(TextLine::from(all));
        }
    };
    for (key, what) in HELP_KEYS {
        row(&mut lines, vec![Span::raw("  "), Span::styled(key, theme.strong())], what);
    }
    lines.push(TextLine::default());
    lines.push(TextLine::from(Span::styled("STATUS", theme.label())));
    for (word, shown, what) in HELP_WORDS {
        let lead = match word {
            // A loud word is a chip where the terminal can fill one, as in the list.
            Some(word) => match theme.chip(word) {
                Some(chip) => vec![Span::raw(" "), Span::styled(format!(" {shown} "), chip)],
                None => vec![Span::raw("  "), Span::styled(shown, theme.status(word))],
            },
            None => vec![Span::raw("  "), Span::styled(shown, theme.muted())],
        };
        row(&mut lines, lead, what);
    }
    lines.push(TextLine::default());
    let last = "Nothing changes without your yes.";
    lines.extend(wrap(last, inside).into_iter().map(|line| TextLine::from(Span::styled(line, theme.muted()))));
    lines
}

/// The width of the names in the confirmation.
const CONFIRM_LABEL: usize = 10;

/// The title of the confirmation: what is done to what, and the versions.
pub fn confirm_title(plan: &Plan) -> String {
    let item = &plan.item;
    let name = &item.name;
    let installed = item.installed.version.as_deref();
    if plan.action.how == How::Delete {
        return format!("Delete {name} ({})", table::human_size(item.file.size));
    }
    let verb = match plan.verb {
        Verb::Update => "Update",
        Verb::Remove => "Remove",
        Verb::Adopt => "Adopt",
        Verb::Migrate => return "Migrate global npm packages".to_string(),
    };
    let latest = item.latest.version.as_deref().filter(|latest| Some(*latest) != installed);
    match (installed, latest, plan.verb) {
        (Some(installed), Some(latest), Verb::Update) => format!("{verb} {name}  {installed} → {latest}"),
        (Some(installed), _, _) => format!("{verb} {name}  {installed}"),
        (None, _, _) => format!("{verb} {name}"),
    }
}

/// The question at the foot of the confirmation.
fn confirm_question(plan: &Plan) -> &'static str {
    match (plan.action.how, plan.verb) {
        (How::MoveAside, _) => "Move to restore?",
        (How::Delete, _) => "Delete?",
        (How::Adopt, _) => "Adopt?",
        (_, Verb::Remove) => "Run remove?",
        (_, Verb::Migrate) => "Install packages?",
        _ => "Run update?",
    }
}

/// The package a planned adoption installs, read from its command:
/// `gh` from `mise use --global gh@latest`, the id from `winget install --id`.
fn adopted_package(plan: &Plan) -> Option<String> {
    let command = &plan.action.command;
    match AdopterKind::of(&plan.action)? {
        AdopterKind::Mise => command.last()?.rsplit_once('@').map(|(package, _)| package.to_string()),
        AdopterKind::Winget => {
            command.iter().position(|part| part == "--id").and_then(|at| command.get(at + 1)).cloned()
        }
    }
}

/// The confirmation: a few lines, each a name and its value. The command
/// stands out; a warning is amber. Paths in the home folder start with `~`.
fn confirm_lines(
    plan: &Plan,
    home: Option<&str>,
    inside: usize,
    theme: &Theme,
    details: bool,
) -> Vec<TextLine<'static>> {
    let mut lines: Vec<TextLine<'static>> = Vec::new();
    let mut field = |name: &str, name_style: Style, value: String, value_style: Style| {
        for (index, spans) in
            flow(&[(value, value_style)], inside.saturating_sub(CONFIRM_LABEL)).into_iter().enumerate()
        {
            let lead = if index == 0 { format!("{name:<CONFIRM_LABEL$}") } else { " ".repeat(CONFIRM_LABEL) };
            let mut all = vec![Span::styled(lead, name_style)];
            all.extend(spans);
            lines.push(TextLine::from(all));
        }
    };
    let (muted, second) = (theme.muted(), theme.second());
    let item = &plan.item;
    let short = |path: &str| short_path(path, home);
    let command = plan.action.short_command().unwrap_or_default();
    if details {
        field("System", muted, item.system.label(), second);
        field("Target", muted, short(&item.paths.found), second);
    }
    match plan.action.how {
        How::Run => {
            field("Command", muted, command.clone(), theme.strong());
            // A command run through a shell shows what it runs, not the shell.
            if details
                && let Some(program) = plan.action.command.first()
                && plan.action.display.is_none()
                && command.split_whitespace().next() != Some(program.as_str())
            {
                field("Program", muted, short(program), second);
            }
            if plan.is_winget() {
                field("Note", muted, "Windows will prompt for admin (UAC).".to_string(), second);
            } else if let Some(note) = &plan.action.text {
                // What the catalog says about this program's update.
                field("Note", muted, tilde(note, home), second);
            }
            if details && plan.is_own() {
                field(
                    "Checks",
                    muted,
                    "Verifies SHA256SUMS and tests the new file before replacing.".to_string(),
                    second,
                );
            }
            for change in &plan.changes {
                if !change.starts_with("Settings are left in place: ") && plan.action.text.as_ref() != Some(change) {
                    field("Change", muted, tilde(change, home), second);
                }
            }
            if let Some(next) = plan.follow_up() {
                let then = Action { verb: Verb::Remove, how: How::Run, command: next, text: None, display: None };
                field("Then", muted, then.short_command().unwrap_or_default(), second);
            }
        }
        How::Adopt => {
            field("Command", muted, command, theme.strong());
            if AdopterKind::of(&plan.action) == Some(AdopterKind::Mise)
                && let Some(install) = plan.changes.first()
            {
                field("Change", muted, tilde(install, home), second);
            }
            if let Some(target) = &plan.path_setup {
                field("PATH", muted, format!("Adds mise shims to {target}"), second);
            }
            field("Moves", muted, format!("{} → restore folder (after verify)", short(&item.paths.found)), second);
            for change in &plan.changes {
                if change.contains("will stop working") || change.contains("is a link to") {
                    field("Change", muted, tilde(change, home), second);
                }
            }
            let kind = AdopterKind::of(&plan.action);
            if kind == Some(AdopterKind::Winget) {
                field("Note", muted, "Windows may prompt for admin (UAC).".to_string(), second);
            }
            if let (Some(kind), Some(package)) = (kind, adopted_package(plan)) {
                let undo = kind.adopter().undo_command(&package);
                field("Undo", muted, format!("muster restore, then {undo}"), muted);
            }
        }
        How::MoveAside => {
            field("Moves", muted, format!("{} → restore folder", short(&item.paths.found)), second);
            field("Undo", muted, "muster restore".to_string(), muted);
            if !item.paths.also.is_empty() {
                let also: Vec<String> = item.paths.also.iter().map(|path| short(path)).collect();
                field("Also", muted, also.join(", "), second);
            }
        }
        How::Delete => {
            field("File", muted, short(&item.paths.found), second);
            let effect = format!("Permanent delete ({} freed)", table::human_size(item.file.size));
            field("Effect", muted, effect, theme.ask());
        }
        How::Hint => {}
    }
    // Settings a removal leaves in place.
    let kept = plan.changes.iter().find_map(|change| change.strip_prefix("Settings are left in place: "));
    if let Some(kept) = kept {
        let kept: Vec<String> = kept.trim_end_matches('.').split(", ").map(short).collect();
        field("Kept", muted, kept.join(", "), muted);
    }
    for warning in &plan.warnings {
        field("Warning", theme.ask().add_modifier(Modifier::BOLD), tilde(warning, home), theme.ask());
    }
    lines
}

/// The managers that can take a program, one under the other: its number
/// and name stand out, then what sets it apart, the exact command, and why it
/// cannot run here when it cannot.
fn choice_lines(choices: &[Plan], inside: usize, theme: &Theme) -> Vec<TextLine<'static>> {
    let mut lines: Vec<TextLine<'static>> = Vec::new();
    // The text under a choice starts under its name.
    let indent = "   ";
    let room = inside.saturating_sub(indent.len());
    for (index, plan) in choices.iter().enumerate() {
        if index > 0 {
            lines.push(TextLine::default());
        }
        let kind = AdopterKind::of(&plan.action);
        let name = kind.map_or("?", AdopterKind::name);
        let summary = kind.map(|kind| kind.adopter().summary()).unwrap_or_default();
        lines.push(TextLine::from(vec![
            Span::styled(format!("{}", index + 1), theme.strong()),
            Span::styled("  ", theme.second()),
            Span::styled(name.to_string(), theme.strong()),
            Span::styled(format!(" — {summary}"), theme.second()),
        ]));
        let command = plan.action.short_command().unwrap_or_default();
        for piece in wrap(&command, room) {
            lines.push(TextLine::from(vec![Span::raw(indent), Span::styled(piece, theme.second())]));
        }
        if let Some(blocked) = &plan.blocked {
            for piece in wrap(&format!("(blocked: {blocked})"), room) {
                lines.push(TextLine::from(vec![Span::raw(indent), Span::styled(piece, theme.muted())]));
            }
        }
    }
    lines
}

/// Text as lines of one style, wrapped, with a run of empty lines shown as one.
fn text_lines(text: &str, inside: usize) -> Vec<TextLine<'static>> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() && lines.last().is_none_or(|last| last.is_empty()) {
            continue;
        }
        lines.extend(wrap(line.trim_end(), inside));
    }
    lines.into_iter().map(TextLine::from).collect()
}

/// Breaks a line into pieces no wider than `width`, at spaces where it can.
/// A word longer than a line is cut. Later pieces keep the line's indent,
/// and stay under the text of a line that starts with a bullet.
fn wrap(line: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    if UnicodeWidthStr::width(line) <= width {
        return vec![line.to_string()];
    }
    let lead = line.chars().take_while(|letter| *letter == ' ').count();
    let hang = if line[lead..].starts_with("• ") { 2 } else { 0 };
    let (first, indent) = if lead + hang + 8 > width {
        (String::new(), String::new())
    } else {
        (" ".repeat(lead), " ".repeat(lead + hang))
    };
    let mut out = Vec::new();
    let mut current = first.clone();
    let mut used = first.len();
    // True while the current piece holds nothing but its indent.
    let mut fresh = true;
    for word in line.trim_start().split(' ') {
        let mut word = word.to_string();
        loop {
            let wide = UnicodeWidthStr::width(word.as_str());
            let gap = usize::from(!fresh);
            if used + gap + wide <= width {
                if !fresh {
                    current.push(' ');
                }
                current.push_str(&word);
                used += gap + wide;
                fresh = false;
                break;
            }
            if fresh {
                // The word alone is longer than a line: cut it.
                let mut room = width - used;
                let mut cut = 0;
                for (at, letter) in word.char_indices() {
                    let wide = UnicodeWidthChar::width(letter).unwrap_or(0);
                    if wide > room && at > 0 {
                        break;
                    }
                    room = room.saturating_sub(wide);
                    cut = at + letter.len_utf8();
                }
                current.push_str(&word[..cut]);
                word = word[cut..].to_string();
            }
            out.push(std::mem::replace(&mut current, indent.clone()));
            used = indent.len();
            fresh = true;
            if word.is_empty() {
                break;
            }
        }
    }
    if !fresh {
        out.push(current);
    }
    out
}

/// The edge of a box that waits: dashed, with square corners.
const DASHED: border::Set = border::Set {
    top_left: "┌",
    top_right: "┐",
    bottom_left: "└",
    bottom_right: "┘",
    vertical_left: "╎",
    vertical_right: "╎",
    horizontal_top: "╌",
    horizontal_bottom: "╌",
};

/// The widest a panel is in this window.
fn panel_most(area: Rect) -> u16 {
    area.width.saturating_sub(4).min(92)
}

/// How wide the text inside a panel can be in this window: the widest panel
/// less its edges and its margins.
fn panel_inside(area: Rect) -> usize {
    usize::from(panel_most(area).saturating_sub(6))
}

/// A panel over the middle of the screen, as wide as its text needs. The
/// foot is part of its lower edge, so it stays in sight when the text is
/// longer than the window. A gate is the panel that waits for the user's
/// answer: amber, with a dashed edge.
fn panel(
    frame: &mut Frame,
    scroll: &mut super::PanelScroll,
    title: &str,
    lines: Vec<TextLine<'static>>,
    foot: Option<TextLine<'static>>,
    gate: bool,
    theme: &Theme,
) {
    let area = frame.area();
    let most = panel_most(area);
    if most < 12 || area.height < 5 {
        return;
    }
    let widest = lines
        .iter()
        .map(TextLine::width)
        .max()
        .unwrap_or(0)
        .max(UnicodeWidthStr::width(title) + 4)
        .max(foot.as_ref().map_or(0, |foot| foot.width() + 4));
    let width = u16::try_from(widest + 6).unwrap_or(u16::MAX).clamp(52, 92).min(most);
    // With room, a line of margin above and below the text.
    let roomy = area.height >= 16 && lines.len() + 4 <= usize::from(area.height - 2);
    let (height, padding) = if roomy {
        (lines.len() + 4, Padding::new(2, 2, 1, 1))
    } else {
        ((lines.len() + 2).min(usize::from(area.height - 2)), Padding::horizontal(1))
    };
    let height = u16::try_from(height).unwrap_or(u16::MAX);
    let rect = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    frame.render_widget(Clear, rect);
    let mut block = if gate {
        Block::bordered()
            .border_set(DASHED)
            .title(Span::styled(format!(" {title} "), theme.strong()))
            .border_style(theme.gate_line())
            .style(theme.panel())
    } else {
        Block::bordered()
            .title(Span::styled(format!(" {title} "), theme.strong()))
            .border_style(theme.line_strong())
            .style(theme.panel())
    };
    block = block.padding(padding);
    let page = usize::from(block.inner(rect).height);
    scroll.page = page.saturating_sub(1).max(1);
    scroll.last = lines.len().saturating_sub(page);
    scroll.top = scroll.top.min(scroll.last);
    if scroll.last > 0 {
        let progress = format!(" ↑↓ scroll {}/{} ", scroll.top + page, lines.len());
        let mut footer = Vec::new();
        if gate {
            let hint = if scroll.top < scroll.last { " more below · esc cancel " } else { " y yes  n no " };
            footer.push(Span::styled(hint, theme.strong()));
        } else if let Some(foot) = foot {
            footer.extend(foot.spans);
        }
        let room = usize::from(width).saturating_sub(2 + footer.iter().map(Span::width).sum::<usize>());
        if room >= progress.width() {
            footer.insert(0, Span::styled(progress, theme.second()));
        } else if room >= 4 {
            footer.insert(0, Span::styled(" ↑↓ ", theme.second()));
        } else {
            block = block.title_top(TextLine::styled(" ↑↓ ", theme.second()).right_aligned());
        }
        block = block.title_bottom(TextLine::from(footer));
    } else if let Some(foot) = foot {
        block = block.title_bottom(foot);
    }
    let visible: Vec<_> = lines.into_iter().skip(scroll.top).take(page).collect();
    frame.render_widget(Paragraph::new(visible).block(block), rect);
}

/// A track with a lit run that moves from side to side: something is going
/// on, and how much is left is not known.
fn moving_bar(width: usize, elapsed: Duration, theme: &Theme) -> TextLine<'static> {
    let run = (width / 5).clamp(3, 10).min(width);
    let room = width - run;
    let step = usize::try_from(elapsed.as_millis() / 60).unwrap_or(0);
    let at = match room {
        0 => 0,
        room => {
            let turn = step % (2 * room);
            if turn <= room { turn } else { 2 * room - turn }
        }
    };
    TextLine::from(vec![
        Span::styled("─".repeat(at), theme.line()),
        Span::styled("━".repeat(run), theme.ask()),
        Span::styled("─".repeat(room - at), theme.line()),
    ])
}

/// Minutes and seconds, as a clock shows them.
fn clock(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn result_panel(
    frame: &mut Frame,
    scroll: &mut super::PanelScroll,
    result: &super::result::ActionResult,
    theme: &Theme,
) {
    use super::result::{Page, Tone};
    let inside = panel_inside(frame.area());
    let mut lines = Vec::new();
    let mut gate = false;
    let (suffix, foot) = match result.page {
        Page::Summary => {
            let (mark, style) = match result.tone {
                Tone::Success => ("✓", theme.success()),
                Tone::Attention => ("!", theme.ask()),
                Tone::Failure => ("×", theme.deny()),
            };
            for line in wrap(&format!("{mark}  {}", result.headline), inside) {
                lines.push(TextLine::styled(line, style.add_modifier(Modifier::BOLD)));
            }
            lines.push(TextLine::default());
            let label = result.fields.iter().map(|(name, _)| name.len()).max().unwrap_or(0) + 3;
            for (name, value) in &result.fields {
                for (i, line) in wrap(value, inside.saturating_sub(label)).into_iter().enumerate() {
                    let key = if i == 0 { *name } else { "" };
                    lines.push(TextLine::from(vec![
                        Span::styled(format!("{key:<label$}"), theme.muted()),
                        Span::styled(line, if *name == "Time" { theme.second() } else { theme.strong() }),
                    ]));
                }
            }
            (
                "",
                if result.recovery.is_some() {
                    " Enter close   d details   r recovery "
                } else {
                    " Enter close   d details "
                },
            )
        }
        Page::Details => {
            lines = text_lines(&result.details, inside);
            (" · Details", " d back   Esc back ")
        }
        Page::Recovery | Page::ConfirmRestore => {
            let Some(entry) = &result.recovery else { return };
            gate = result.page == Page::ConfirmRestore;
            if gate {
                lines.extend(text_lines(
                    &format!(
                        "Restore the original {} to\n{}\n\nExisting files will not be overwritten.",
                        entry.moved.name, entry.moved.origin
                    ),
                    inside,
                ));
                if entry.undo.is_some() {
                    lines.extend(text_lines("The managed copy will remain installed.", inside));
                }
                (" · Restore", " Restore original?   y yes   n no ")
            } else {
                lines.extend(text_lines(
                    &format!("Restore the original copy here or run\nmuster restore {}", entry.moved.id),
                    inside,
                ));
                if let Some(undo) = &entry.undo {
                    lines.push(TextLine::default());
                    lines.extend(text_lines(
                        &format!("After restoring, undo the manager change separately\n{undo}"),
                        inside,
                    ));
                }
                (" · Recovery", " Enter review restore   Esc back ")
            }
        }
    };
    let footer = TextLine::styled(foot, if gate { theme.ask() } else { theme.second() });
    panel(frame, scroll, &format!("{}{suffix}", result.title), lines, Some(footer), gate, theme);
}

/// A short, neutral sheet. Only warnings need attention colour. A selected
/// option follows the cursor even when the terminal has just been resized.
fn sheet(frame: &mut Frame, scroll: &mut super::PanelScroll, page: super::sheet::Sheet, review: bool, theme: &Theme) {
    use super::sheet::Row;
    let area = frame.area();
    let width = panel_inside(area);
    let label = page
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Pair(key, _) => Some(key.width()),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .min(width / 3)
        + 2;
    let mut lines = Vec::new();
    let mut focus = None;
    for row in page.rows {
        match row {
            Row::Text(s) => lines.extend(text_lines(&s, width)),
            Row::Risk(s) => {
                for (i, line) in wrap(&s, width - 2).into_iter().enumerate() {
                    lines.push(TextLine::from(vec![
                        Span::styled(if i == 0 { "! " } else { "  " }, theme.ask()),
                        Span::styled(line, theme.second()),
                    ]));
                }
            }
            Row::Pair(key, value) => {
                let (key, indent) = if key.width() + 2 > label {
                    for line in wrap(&key, width) {
                        lines.push(TextLine::styled(line, theme.muted()));
                    }
                    (String::new(), 2)
                } else {
                    (key, label)
                };
                for (i, part) in wrap(&value, width - indent).into_iter().enumerate() {
                    let head = if i == 0 { key.as_str() } else { "" };
                    let pad = " ".repeat(indent.saturating_sub(head.width()));
                    lines.push(TextLine::from(vec![
                        Span::styled(format!("{head}{pad}"), theme.muted()),
                        Span::styled(part, theme.strong()),
                    ]));
                }
            }
            Row::Swatches => lines.push(TextLine::from(vec![
                Span::styled(" Selected ", theme.tab()),
                Span::styled("   ! Update", theme.ask()),
                Span::styled("   × Error", theme.deny()),
            ])),
            Row::Choice(option, active) => {
                if active {
                    focus = Some(lines.len());
                }
                let style = if active { theme.selected() } else { theme.second() };
                let mark = if active { "› " } else { "  " };
                lines.push(TextLine::styled(format!("{mark}{option}"), style));
            }
        }
    }
    let height = usize::from(area.height.saturating_sub(4));
    if let Some(row) = focus {
        scroll.top = scroll.top.min(row).max((row + 1).saturating_sub(height));
    }
    let more = lines.len() > height && scroll.top < lines.len() - height;
    let keys = if review && more { " end review  n cancel  d details " } else { page.keys };
    let footer = TextLine::from(
        keys.split_whitespace()
            .enumerate()
            .map(|(i, word)| {
                let style = if i % 2 == 0 { theme.strong() } else { theme.muted() };
                let text = if i % 2 == 0 { format!(" {word}") } else { format!(" {word} ") };
                Span::styled(text, style)
            })
            .collect::<Vec<_>>(),
    );
    let title = fit(&page.title, width);
    panel(frame, scroll, &title, lines, Some(footer), false, theme);
    scroll.reviewed = review && scroll.top == scroll.last;
}

fn overlay(frame: &mut Frame, area: Rect, screen: &mut Screen, theme: &Theme) {
    if theme.fills() && !matches!(screen.overlay, Overlay::None | Overlay::Colours(_)) {
        let quiet = theme.base().patch(theme.line_strong()).remove_modifier(Modifier::BOLD | Modifier::REVERSED);
        frame.buffer_mut().set_style(area, quiet);
    }
    match &screen.overlay {
        Overlay::None => screen.panel = super::PanelScroll::default(),
        Overlay::Colours(picker) => sheet(frame, &mut screen.panel, picker.content(theme), false, theme),
        Overlay::Skills(panel) => {
            let update = screen.selected().is_some_and(|i| i.status.word == StatusWord::UpdateAvailable);
            sheet(frame, &mut screen.panel, panel.content(update), false, theme);
        }
        Overlay::SkillConfirm { plan, details } => {
            let content = super::sheet::Sheet::review(plan, *details, screen.selected());
            sheet(frame, &mut screen.panel, content, !details, theme);
        }
        Overlay::SkillDone { name, result, text, details } => {
            let (body, foot) =
                if *details { (text.as_str(), " d back  esc back ") } else { (*result, " d details  esc close ") };
            panel(
                frame,
                &mut screen.panel,
                &format!("{name} · Done"),
                text_lines(body, panel_inside(area)),
                Some(TextLine::styled(foot, theme.second())),
                false,
                theme,
            );
        }
        Overlay::SavingSkill => {
            panel(
                frame,
                &mut screen.panel,
                "Skill change",
                vec![TextLine::from("Applying and verifying…")],
                None,
                false,
                theme,
            );
        }
        Overlay::Checking { title } => {
            let foot = TextLine::from(" esc cancel  q quit ");
            panel(
                frame,
                &mut screen.panel,
                title,
                vec![TextLine::from("Checking installation…")],
                Some(foot),
                false,
                theme,
            );
        }
        Overlay::Confirm(plan) => {
            let details = screen.panel.program_details;
            let mut lines = confirm_lines(plan, screen.home.as_deref(), panel_inside(area), theme, details);
            if details {
                let foot = TextLine::styled(" d back  esc back ", theme.second());
                return panel(frame, &mut screen.panel, "Action details", lines, Some(foot), false, theme);
            }
            // The question starts one column in from the corner.
            let foot = TextLine::from(vec![
                Span::styled("╌", theme.gate_line()),
                Span::styled(format!(" {} ", confirm_question(plan)), theme.ask().add_modifier(Modifier::BOLD)),
                Span::styled(" y", theme.strong()),
                Span::styled(" yes  ", theme.muted()),
                Span::styled("n", theme.strong()),
                Span::styled(" no  ", theme.muted()),
                Span::styled("d", theme.strong()),
                Span::styled(" details ", theme.muted()),
            ]);
            if plan.can_review_globals() && !screen.offline {
                lines.push(TextLine::styled("p  Review global packages first", theme.strong()));
            }
            panel(frame, &mut screen.panel, &confirm_title(plan), lines, Some(foot), true, theme);
        }
        Overlay::Choose { title, choices } => {
            let foot = TextLine::from(Span::styled(
                format!(" Press 1–{} to choose, esc to cancel. ", choices.len()),
                theme.muted(),
            ));
            panel(
                frame,
                &mut screen.panel,
                title,
                choice_lines(choices, panel_inside(area), theme),
                Some(foot),
                false,
                theme,
            );
        }
        Overlay::Result(result) => result_panel(frame, &mut screen.panel, result, theme),
        Overlay::AdoptHint { title, managers, .. } => {
            let lines = text_lines(
                &format!(
                    "This copy has no direct updater.\n\nAdopt it with {managers} to enable future updates. Muster checks the new copy before saving the original for recovery."
                ),
                panel_inside(area),
            );
            let foot = TextLine::styled(" a review adoption   d details   Esc close ", theme.strong());
            panel(frame, &mut screen.panel, title, lines, Some(foot), false, theme)
        }
        Overlay::Notice { title, text } => {
            let foot = TextLine::from(Span::styled(" Press any key. ", theme.muted()));
            panel(frame, &mut screen.panel, title, text_lines(text, panel_inside(area)), Some(foot), false, theme);
        }
        Overlay::Running { details: true, .. } => super::popup::draw(frame, &screen.overlay, theme),
        Overlay::Running { title, what, note, elapsed, versions, console, has_command, .. } => {
            let inside = panel_inside(area);
            let mut lines: Vec<TextLine<'static>> = Vec::new();
            let summary = versions.as_deref().unwrap_or(what);
            lines.extend(
                wrap(summary, inside).into_iter().map(|line| TextLine::from(Span::styled(line, theme.strong()))),
            );
            lines.push(TextLine::default());
            if let Some(progress) = console.progress() {
                lines.push(TextLine::styled(progress, theme.ask()));
            } else {
                lines.push(moving_bar(inside.min(48), *elapsed, theme));
            }
            lines.push(TextLine::default());
            let status = if console.is_refreshing() {
                "Refreshing inventory…".to_string()
            } else if console.interactive() {
                "Open the terminal to see and answer prompts.".to_string()
            } else {
                format!("Running...  {note}")
            };
            let pieces = [(clock(*elapsed), theme.strong()), (format!(" · {status}"), theme.second())];
            lines.extend(flow(&pieces, inside).into_iter().map(TextLine::from));
            let hint = if !has_command {
                " Wait for it to end. "
            } else if console.interactive() {
                " d open terminal "
            } else {
                " d details "
            };
            let foot = TextLine::from(Span::styled(hint, theme.second()));
            panel(frame, &mut screen.panel, title, lines, Some(foot), false, theme);
        }
        Overlay::Help => {
            let foot = TextLine::from(Span::styled(" Press any key. ", theme.muted()));
            panel(frame, &mut screen.panel, "Help", help_lines(panel_inside(area), theme), Some(foot), false, theme);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_at_spaces_and_cuts_words_that_are_too_long() {
        assert_eq!(wrap("short", 20), ["short"]);
        assert_eq!(wrap("one two three four", 9), ["one two", "three", "four"]);
        // Later pieces keep the indent, and a long path is cut to the width.
        let line = r"  Changes:  npm removes the package from C:\Users\sam\AppData\Local\Temp\0123456789\npm.";
        let pieces = wrap(line, 30);
        assert!(pieces.iter().all(|piece| UnicodeWidthStr::width(piece.as_str()) <= 30), "{pieces:?}");
        assert!(pieces.iter().all(|piece| piece.starts_with("  ")), "{pieces:?}");
        let joined: String = pieces.iter().map(|piece| piece.trim()).collect::<Vec<_>>().join("");
        assert_eq!(joined.replace(' ', ""), line.replace(' ', ""), "nothing is lost");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("abc", 4), "abc");
    }

    #[test]
    fn the_home_folder_is_written_as_a_tilde_on_the_screen_only() {
        let linux = Some("/home/sam");
        assert_eq!(short_path("/home/sam/.local/bin/gh", linux), "~/.local/bin/gh");
        assert_eq!(short_path("/home/sam", linux), "~");
        assert_eq!(short_path("/home/samuel/bin/gh", linux), "/home/samuel/bin/gh", "only at a folder's edge");
        assert_eq!(short_path("/usr/bin/gh", linux), "/usr/bin/gh");
        assert_eq!(short_path("/home/sam/bin", None), "/home/sam/bin");
        assert_eq!(short_path("/HOME/sam/bin", linux), "/HOME/sam/bin", "Linux names have case");
        // Windows compares without case, and keeps its own separator.
        let windows = Some(r"C:\Users\sam");
        assert_eq!(short_path(r"c:\users\SAM\tools\helm.exe", windows), r"~\tools\helm.exe");
        assert_eq!(short_path(r"C:\Users\sam2\x.exe", windows), r"C:\Users\sam2\x.exe");
        assert_eq!(short_path(r"C:\Users\sam\", Some(r"C:\Users\sam\")), r"~\");
        // In text, a path is shortened where it starts.
        let text = "Moved /home/sam/.local/bin/gh to (/home/sam/x), not /tmp/home/sam/y or /home/samuel.";
        assert_eq!(tilde(text, linux), "Moved ~/.local/bin/gh to (~/x), not /tmp/home/sam/y or /home/samuel.");
        assert_eq!(tilde(r"You cannot write to C:\Users\sam\tools.", windows), r"You cannot write to ~\tools.");
        assert_eq!(tilde("nothing here", None), "nothing here");
    }

    #[test]
    fn the_screen_s_status_words_are_short_and_a_missing_version_says_nothing() {
        use crate::model::{Hold, Owner, SystemRef};
        use crate::platform::SystemKind;
        let mut item = Item {
            id: "linux:program:x:/x".to_string(),
            kind: Kind::Program,
            name: "x".to_string(),
            catalog: None,
            likely: Vec::new(),
            system: SystemRef { kind: SystemKind::Linux, wsl: None },
            paths: Default::default(),
            file: Default::default(),
            install: Default::default(),
            owner: Owner::Nobody,
            installed: Default::default(),
            latest: Default::default(),
            status: Default::default(),
            evidence: Vec::new(),
            actions: Vec::new(),
            held: None,
            skill: None,
        };
        for (word, shown) in [
            (StatusWord::UpdateAvailable, "update"),
            (StatusWord::Current, "current"),
            (StatusWord::NotChecked, "not checked"),
            (StatusWord::CannotTell, "cannot tell"),
            (StatusWord::Broken, "broken"),
            (StatusWord::NoVersion, ""),
        ] {
            item.status.word = word;
            assert_eq!(tui_status(&item), shown);
            assert!(shown.len() <= 11);
        }
        item.held = Some(Hold { reason: None, version: None, since: None });
        assert_eq!(tui_status(&item), "held");
        // The JSON and the table keep their words.
        assert_eq!(StatusWord::UpdateAvailable.as_str(), "update available");
        assert_eq!(StatusWord::NoVersion.as_str(), "no version");
    }
}
