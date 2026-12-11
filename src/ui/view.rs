//! Drawing the screen: the groups, the list, the record of the selected row,
//! the status bar and the confirmation.
//!
//! The look follows the Jig workbench (`docs/design-reference.md`). Normal
//! states are quiet and only what needs the user is coloured. The lime tab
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
use super::{Line, MANAGED, Overlay, Screen, needs_attention};
use crate::actions::{self, Plan};
use crate::holds;
use crate::managers::AdopterKind;
use crate::model::{Action, Evidence, How, InstalledState, Item, Kind, LatestState, StatusWord, Verb};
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
const RECORD_FROM: u16 = 164;
/// What the list keeps when the record is beside it.
const LIST_KEEPS: u16 = 104;

/// The states that are counted under a group in the sidebar. A held row is
/// not counted: the user chose its version.
const NEEDS_YOU: [StatusWord; 4] =
    [StatusWord::UpdateAvailable, StatusWord::Broken, StatusWord::NotChecked, StatusWord::CannotTell];

/// The mark of the selected row and of its group.
fn marker(theme: &Theme) -> &'static str {
    if theme.depth == Depth::None { ">" } else { "■" }
}

/// Draws everything.
pub fn draw(frame: &mut Frame, screen: &mut Screen, theme: &Theme) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    frame.buffer_mut().set_style(area, theme.base());
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let text = format!(
            "muster needs a window of at least {MIN_WIDTH} by {MIN_HEIGHT}. This one is {} by {}.",
            area.width, area.height
        );
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }).style(theme.base()), area);
        return;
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
    let item = screen.selected().cloned();
    if screen.expanded && item.is_some() {
        record(frame, main, item.as_ref(), screen, theme, false);
        (ruled, place) = (main.height >= 2, None);
    } else {
        screen.expanded = false;
        if main.width >= RECORD_FROM && main.height >= 8 {
            let wide = (main.width - LIST_KEEPS).clamp(60, 78);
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
            let pane = if main.height >= 16 { (main.height * 2 / 5).clamp(8, 14) } else { 0 };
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
        sidebar(buf, left, screen, theme, ruled);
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
    status_bar(buf, status, screen, theme);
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

/// The groups with their counts, and under a group what needs the user in
/// it. The group of the selected row is marked. Below them the views and the
/// notes, where there is room. `ruled`: the main view has a rule on its
/// second line, which the rule under `GROUPS` meets.
fn sidebar(buf: &mut Buffer, area: Rect, screen: &Screen, theme: &Theme, ruled: bool) {
    let panel = theme.panel();
    buf.set_style(area, panel);
    if area.width < 8 {
        return;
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
    for group in screen.groups() {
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
        entry(buf, y, name, group.rows.len(), style, theme.count());
        y += 1;
        for word in NEEDS_YOU {
            let count = group
                .rows
                .iter()
                .map(|&index| &screen.items[index])
                .filter(|item| item.status.word == word && !item.is_held())
                .count();
            if count > 0 && y < inner.bottom() {
                let text = format!("{count} {}", word.as_str());
                put(buf, inner.x + 4, y, inner.width.saturating_sub(5), &text, panel.patch(theme.status(word)));
                y += 1;
            }
        }
    }
    // With two systems on the screen: how many rows each has.
    let mut systems: Vec<(String, usize)> = Vec::new();
    for item in &screen.items {
        let label = item.system.label();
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
    // The two views of the list: every row, or only what needs the user.
    if y + 4 < inner.bottom() {
        y += 1;
        put(buf, inner.x + 2, y, inner.width.saturating_sub(3), "VIEWS", panel.patch(theme.label()));
        y += 1;
        let all = if screen.attention_only { panel.patch(theme.muted()) } else { panel.patch(theme.strong()) };
        entry(buf, y, "All rows", screen.items.len(), all, theme.count());
        y += 1;
        let needing = screen.items.iter().filter(|item| needs_attention(item)).count();
        let name = if inner.width >= 24 { "Needs attention" } else { "Attention" };
        if screen.attention_only {
            let style = theme.selected();
            buf.set_style(Rect { y, height: 1, ..inner }, style);
            put(buf, inner.x, y, 1, marker(theme), style.patch(theme.accent_line()));
            entry(buf, y, name, needing, style, theme.count());
        } else {
            let boxed = if needing > 0 { theme.count_ask() } else { theme.count() };
            entry(buf, y, name, needing, panel.patch(theme.second()), boxed);
        }
        y += 1;
        if y + 1 < inner.bottom() {
            put(buf, inner.x + 2, y, inner.width.saturating_sub(3), "! toggles   ] next", panel.patch(theme.muted()));
            y += 1;
        }
    }
    if !screen.notes.is_empty() && y + 3 < inner.bottom() {
        y += 1;
        entry(buf, y, "NOTES", screen.notes.len(), panel.patch(theme.label()), theme.count());
        y += 1;
        put(buf, inner.x + 2, y, inner.width.saturating_sub(3), "n shows them", panel.patch(theme.muted()));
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
        name: widest(&|item| item.name.clone(), 12, most),
        // One system: it is named in the header and needs no column.
        system: if systems.len() > 1 { widest(&|item| item.system.label(), 6, 18) } else { 0 },
        installed: widest(&table::installed_cell, 9, 14),
        latest: widest(&table::latest_cell, 6, 18),
        status: 16,
    };
    // In a narrow window the names give way, so that the status stays in sight.
    let others: u16 = [columns.system, columns.installed, columns.latest, columns.status]
        .iter()
        .filter(|wide| **wide > 0)
        .map(|wide| wide + 2)
        .sum();
    columns.name = columns.name.min(width.saturating_sub(others + 4).max(12));
    columns
}

/// What the last column says: who manages the row, or what the row is.
fn about(item: &Item) -> String {
    if let Some(more) = table::detail_line(item) {
        return more;
    }
    if item.status.word != StatusWord::NoVersion {
        return item.owner.label();
    }
    match item.kind {
        Kind::Leftover | Kind::Unknown => format!("{}, {}", table::human_size(item.file.size), item.status.reason),
        _ => item.status.reason.clone(),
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
    let visible = screen.visible();
    let position = screen.position();
    let selected = screen.selected_index();
    let widths = columns(screen, &visible, area.width);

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
            cell("INSTALLED", widths.installed, label),
            cell("LATEST", widths.latest, label),
            cell("STATUS", widths.status, label),
            cell(if about_fits { "MANAGED BY" } else { "" }, 1, label),
        ],
    );
    if place_fits {
        put(buf, place_at, area.y, place.len() as u16, &place, theme.muted());
    }
    let listed = Listed { ruled: area.height >= 10, place: (!place_fits && !place.is_empty()).then_some(place) };
    // A rule sets the names of the columns apart from the first heading.
    if listed.ruled {
        put(buf, area.x, area.y + 1, area.width, &"─".repeat(usize::from(area.width)), theme.line());
    }

    let skip = 1 + u16::from(listed.ruled);
    let rows = Rect { y: area.y + skip, height: area.height.saturating_sub(skip), ..area };
    let height = usize::from(rows.height);
    screen.page = height.saturating_sub(2).max(1);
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

    // Keep the selected row in sight, with its heading when it is the first of its group.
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

    // A list longer than the window has a track on its right with a thumb
    // for the part in sight. Without colour the rows stay plain text.
    let bar = lines.len() > height && theme.depth != Depth::None && rows.width >= 20;
    let (content, tint) = if bar { (rows.width - 2, rows.width - 1) } else { (rows.width, rows.width) };
    for (offset, line) in lines.iter().skip(top).take(height).enumerate() {
        let here = Rect { y: rows.y + offset as u16, height: 1, width: content, ..rows };
        match line {
            Line::Gap => {}
            Line::Heading { title, count } => {
                // A label names the group below it, with its count, then a
                // hairline to the edge.
                let room = |x: u16| here.right().saturating_sub(x);
                let mut x = here.x + 2;
                x += put(buf, x, here.y, room(x), &title.to_uppercase(), label) + 2;
                x += put(buf, x, here.y, room(x), &count.to_string(), theme.muted()) + 2;
                if title == MANAGED && !screen.managed_listed() {
                    x += put(buf, x, here.y, room(x), "m lists them", theme.muted()) + 2;
                }
                let end = here.right().saturating_sub(1);
                if end.saturating_sub(x) >= 4 {
                    let wide = end - x;
                    put(buf, x, here.y, wide, &"─".repeat(usize::from(wide)), theme.line());
                }
            }
            Line::Row(index) => {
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
                let installed = table::installed_cell(item);
                let installed_style = if installed == "-" {
                    base.patch(theme.muted())
                } else if installed == "?" && word == StatusWord::Broken {
                    base.patch(theme.deny())
                } else {
                    plain
                };
                let latest = table::latest_cell(item);
                // The version an update would bring stands out beside the installed one.
                let latest_style = if latest == "-" {
                    base.patch(theme.muted())
                } else if word == StatusWord::UpdateAvailable && !item.is_held() {
                    base.patch(theme.ask())
                } else {
                    plain
                };
                // A held row is quiet whatever its versions say.
                let (status_style, chip) = if item.is_held() {
                    (base.patch(theme.muted()), None)
                } else {
                    (base.patch(theme.status(word)), theme.chip(word))
                };
                cells(
                    buf,
                    here,
                    &[
                        cell(item.name.clone(), widths.name, base),
                        cell(item.system.label(), widths.system, base.patch(quiet)),
                        cell(installed, widths.installed, installed_style),
                        cell(latest, widths.latest, latest_style),
                        Cell { text: table::status_cell(item), width: widths.status, style: status_style, chip },
                        cell(about(item), 1, base.patch(quiet)),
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

/// What an action will run or do, as the record shows it: a command by the
/// program's name. The confirmation shows the program's full path before
/// anything runs.
fn action_text(action: &Action) -> String {
    match action.how {
        How::Run | How::Adopt => action.short_command().or_else(|| action.full_command()).unwrap_or_default(),
        How::MoveAside | How::Delete | How::Hint => action.text.clone().unwrap_or_default(),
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

/// Whether a fact comes from the Go build information of an unknown file.
fn go_fact(fact: &str) -> bool {
    fact.starts_with("go ") || matches!(fact, "embedded version" | "adopt hint")
}

/// A label that names a group, with a quiet rule after it to the right edge.
fn heading(name: &str, theme: &Theme, width: usize) -> TextLine<'static> {
    let wide = UnicodeWidthStr::width(name);
    let mut spans = vec![Span::styled(name.to_string(), theme.label())];
    if width > 12 && width > wide + 1 {
        spans.push(Span::styled(format!(" {}", "─".repeat(width - wide - 1)), theme.line()));
    }
    TextLine::from(spans)
}

/// The record of one row: what muster knows of it, then what it offers.
///
/// Opened in full, the record ends with its evidence, drawn as a line with a
/// node for each fact, in the order the facts were learned: a filled node for
/// the two versions, which are what a row is read for, and an open one for
/// what led to them. A reading that stopped is a bar across the line, and one
/// that has not arrived is a dashed stub. Beside or under the list most facts
/// would repeat the fields above them, so only the Go build information of an
/// unknown file, the stub and the bars are drawn there.
fn record_lines(item: &Item, theme: &Theme, width: usize, expanded: bool) -> Vec<TextLine<'static>> {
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

    let word_style = if item.is_held() { muted } else { theme.status(item.status.word) };
    let mut status = vec![(item.status.word.as_str().to_string(), word_style)];
    if !item.status.reason.is_empty() {
        status.push((format!("  {}", item.status.reason), second));
    }
    field("Status", &status);
    if let Some(hold) = &item.held {
        field("Held", &[(holds::describe(hold), second), ("  (h to unhold)".to_string(), theme.strong())]);
    }
    if item.installed.state != InstalledState::None || item.latest.state != LatestState::None {
        let from = item.latest.source.as_deref().map(|source| format!(" from {source}")).unwrap_or_default();
        let (installed, latest) = (table::installed_cell(item), table::latest_cell(item));
        let installed_style = if installed == "-" { muted } else { second };
        let latest_style = if latest == "-" {
            muted
        } else if item.status.word == StatusWord::UpdateAvailable && !item.is_held() {
            theme.ask()
        } else {
            second
        };
        // Both versions on one line where it fits, and one under the other
        // where it would wrap.
        let compact = format!("{installed:<14}Latest  {latest}{from}");
        if UnicodeWidthStr::width(compact.as_str()) <= width.saturating_sub(LABEL) {
            field(
                "Installed",
                &[
                    (format!("{installed:<14}"), installed_style),
                    ("Latest".to_string(), muted),
                    (format!("  {latest}"), latest_style),
                    (from, muted),
                ],
            );
        } else {
            field("Installed", &[(installed, installed_style)]);
            field("Latest", &[(latest, latest_style), (from, muted)]);
        }
    }
    field("Managed by", &[(item.owner.label(), second), (format!("  ({})", item.install.kind.label()), muted)]);
    field("Path", &[(item.paths.found.clone(), second)]);
    if item.paths.real != item.paths.found {
        field("Real file", &[(item.paths.real.clone(), muted)]);
    }
    for other in &item.paths.also {
        field("Also", &[(other.clone(), second)]);
    }
    if let Some(earlier) = &item.paths.shadowed_by {
        field("Shadowed", &[(format!("{earlier} comes first on PATH"), second)]);
    }
    if item.file.size > 0 {
        let changed = item
            .file
            .modified
            .as_deref()
            .map(|time| format!(", changed {}", &time[..time.len().min(10)]))
            .unwrap_or_default();
        field("File", &[(format!("{}{changed}", table::human_size(item.file.size)), second)]);
    }
    if !item.likely.is_empty() {
        field("Likely", &[(format!("{}, not confirmed. muster has not run it.", item.likely.join(" or ")), second)]);
    }
    lines.push(TextLine::default());
    lines.push(heading("ACTIONS", theme, width));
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
        for action in item.actions.iter().filter(|action| action.verb == verb) {
            let text = action_text(action);
            let (lead, pieces) = if action.how == How::Hint {
                (if named { blank() } else { quiet(name) }, vec![(text, muted)])
            } else if item.is_held() && matches!(verb, Verb::Update | Verb::Adopt) {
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
    if item.actions.is_empty() {
        let none = [("none — muster only reads this row".to_string(), muted)];
        led(&mut lines, Vec::new(), Vec::new(), &none, width);
    }

    let facts: Vec<&Evidence> = if expanded {
        item.evidence.iter().collect()
    } else if item.kind == Kind::Unknown {
        item.evidence.iter().filter(|fact| go_fact(&fact.fact)).collect()
    } else {
        Vec::new()
    };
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
        let whole = format!("{}: {}  ({})", fact.fact, fact.value, fact.source);
        if UnicodeWidthStr::width(whole.as_str()) <= room {
            let mut all = first;
            all.push(Span::styled(format!("{}: ", fact.fact), muted));
            all.push(Span::styled(fact.value.clone(), second));
            all.push(Span::styled(format!("  ({})", fact.source), muted));
            lines.push(TextLine::from(all));
        } else {
            // Too long for one line: the value wraps under itself, and where
            // it was read from has lines of its own, so no bracket is left
            // alone at the end of a line.
            let pieces = [(format!("{}:", fact.fact), muted), (format!(" {}", fact.value), second)];
            led(&mut lines, first, node("│", line), &pieces, room);
            let under = vec![Span::styled("│   ", line)];
            led(&mut lines, under.clone(), under, &[(fact.source.clone(), muted)], room.saturating_sub(2));
        }
    }
    if pending {
        let stub = node("╎", theme.line_strong());
        led(&mut lines, stub.clone(), stub, &[("still being read".to_string(), muted)], room);
    }
    for (text, failed) in stopped {
        let mark = if failed { theme.deny() } else { theme.ask() };
        led(&mut lines, node("━", mark), node(" ", mark), &[(text, theme.stopped(failed))], room);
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

/// The record of the selected row: its tab on a lime rule, then its facts.
/// Beside the list it is a panel with an edge. Under the list it is not.
fn record(frame: &mut Frame, area: Rect, item: Option<&Item>, screen: &mut Screen, theme: &Theme, beside: bool) {
    if area.width < 8 || area.height == 0 {
        return;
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
    } else if !screen.expanded && area.height >= 8 {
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
    } else {
        record_lines(item, theme, usize::from(text.width), screen.expanded)
    };
    // The last line of the record can be brought up to the last line of the window, and no further.
    screen.detail_top = screen.detail_top.min(lines.len().saturating_sub(shown));
    screen.detail_page = shown.saturating_sub(1).max(1);
    // When the record is longer than its room the tab line says how much
    // more there is, or which lines are in sight.
    let mut cues = Vec::new();
    if shown > 0 && lines.len() > shown {
        let (start, end, all) = (screen.detail_top + 1, (screen.detail_top + shown).min(lines.len()), lines.len());
        if screen.expanded {
            cues.push(format!("{start}-{end} of {all}"));
        } else if screen.detail_top == 0 {
            cues.push(format!("+{} more · enter", all - shown));
            cues.push(format!("+{} · enter", all - shown));
        } else {
            cues.push(format!("{start}-{end} of {all} · enter"));
            cues.push(format!("{start}-{end} of {all}"));
        }
    } else if shown > 0 && !screen.expanded && !item.evidence.is_empty() {
        // The record fits, and its evidence is in the full record.
        cues.push("enter for evidence".to_string());
        cues.push("enter · evidence".to_string());
    }

    // The tab is square: a terminal's fonts draw a slanted edge at half height.
    let x = inner.x + put(buf, inner.x, inner.y, inner.width, &format!(" {} ", item.name), theme.tab());
    let kind = format!("{} on {}", item.kind.as_str(), item.system.label());
    let mut room = inner.right().saturating_sub(x + 3);
    let kind_wide = UnicodeWidthStr::width(kind.as_str()) as u16;
    // The cue goes at the right edge. What the row is gives way to it, down
    // to a few letters.
    if let Some(cue) =
        cues.iter().find(|cue| UnicodeWidthStr::width(cue.as_str()) as u16 + 2 + kind_wide.min(8) <= room)
    {
        let wide = UnicodeWidthStr::width(cue.as_str()) as u16;
        put(buf, inner.right() - 1 - wide, inner.y, wide, cue, ground.patch(theme.muted()));
        room -= wide + 2;
    }
    put(buf, x + 2, inner.y, room, &kind, ground.patch(theme.muted()));
    if inner.height < 2 {
        return;
    }
    put(buf, inner.x, inner.y + 1, inner.width, &rule, ground.patch(theme.accent_line()));
    if lines.is_empty() {
        return;
    }
    let scroll = u16::try_from(screen.detail_top).unwrap_or(u16::MAX);
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)).style(ground), text);
}

/// The state of the reading as a square and a word, then the counts. A
/// count is coloured only when rows need the user or failed.
fn status_bar(buf: &mut Buffer, area: Rect, screen: &Screen, theme: &Theme) {
    let loading = screen.loading();
    let (dot, word) = match (&loading, screen.offline) {
        (Some(_), _) => (theme.ask(), "Reading"),
        (None, true) => (theme.ask(), "Offline"),
        (None, false) => (theme.accent_line(), "Ready"),
    };
    let notes = match screen.notes.len() {
        0 => String::new(),
        1 => "1 note  ".to_string(),
        count => format!("{count} notes  "),
    };
    let version = format!("v{}", env!("CARGO_PKG_VERSION"));
    let text = match &loading {
        Some(what) => format!("{} rows so far, {what}...", screen.items.len()),
        None => screen.summary().line(),
    };
    // The counts come before the notes and the version: in a narrow window
    // the right side gives way first.
    let needed = 4 + word.len() + 2 + UnicodeWidthStr::width(text.as_str());
    let right = [format!("{notes}{version}"), version, String::new()]
        .into_iter()
        .find(|right| right.is_empty() || needed + right.len() + 3 <= usize::from(area.width))
        .unwrap_or_default();
    let right_wide = right.len() as u16;
    // The text on the left stops before the text on the right.
    let end = area.right().saturating_sub(if right.is_empty() { 1 } else { right_wide + 3 });
    let room = |x: u16| end.saturating_sub(x);
    let mut x = area.x + 1;
    x += put(buf, x, area.y, room(x), "■", dot) + 1;
    x += put(buf, x, area.y, room(x), word, theme.strong()) + 2;
    match loading {
        // While readings are still to come the counts would be claims, so
        // the line says what is being read.
        Some(_) => {
            put(buf, x, area.y, room(x), &text, theme.muted());
        }
        None => {
            match text.strip_suffix('.').and_then(|line| line.split_once(": ")) {
                Some((rows, counts)) => {
                    x += put(buf, x, area.y, room(x), &format!("{rows}: "), theme.second());
                    let mut whole = true;
                    for (index, part) in counts.split(", ").enumerate() {
                        let lead = if index > 0 { ", " } else { "" };
                        // A count is shown whole or not at all.
                        if usize::from(room(x)) < lead.len() + part.len() + 1 {
                            put(buf, x, area.y, room(x), "…", theme.muted());
                            whole = false;
                            break;
                        }
                        x += put(buf, x, area.y, room(x), lead, theme.muted());
                        let (number, rest) = part.split_once(' ').unwrap_or((part, ""));
                        let style = StatusWord::ALL
                            .iter()
                            .find(|word| word.as_str() == rest && NEEDS_YOU.contains(word))
                            .map(|word| theme.status(*word));
                        x += put(buf, x, area.y, room(x), number, style.unwrap_or(theme.strong()));
                        x += put(buf, x, area.y, room(x), &format!(" {rest}"), style.unwrap_or(theme.muted()));
                    }
                    if whole {
                        put(buf, x, area.y, room(x), ".", theme.muted());
                    }
                }
                None => {
                    put(buf, x, area.y, room(x), &text, theme.second());
                }
            }
        }
    }
    if !right.is_empty() {
        put(buf, area.right().saturating_sub(right_wide + 1), area.y, right_wide, &right, theme.muted());
    }
}

fn keys_line(frame: &mut Frame, area: Rect, screen: &Screen, theme: &Theme) {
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
    // What the selected row allows. A key it does not allow stays in its
    // place, dimmed, so that no key moves when the selection does.
    let item = screen.selected();
    let local = item.is_some_and(|item| screen.system.as_ref().is_some_and(|system| system.kind == item.system.kind));
    let held = item.is_some_and(Item::is_held);
    let usable =
        |verb: Verb| local && item.and_then(|item| item.action(verb)).is_some_and(|action| action.how != How::Hint);
    let can_update = !held && usable(Verb::Update);
    let can_remove = usable(Verb::Remove);
    let can_adopt = !held && usable(Verb::Adopt);
    let can_hold = local && item.is_some_and(|item| item.is_held() || item.installed.version.is_some());
    let hold = if held { "unhold" } else { "hold" };
    // Each key, how early it leaves a narrow window (the highest first), and
    // how it looks.
    let keys: Vec<(&str, &str, u8, Look)> = if screen.expanded {
        vec![
            ("↑↓", "scroll", 2, Look::On),
            ("enter", "back to the list", 0, Look::On),
            ("u", "update", 1, Look::when(can_update)),
            ("x", "remove", 1, Look::when(can_remove)),
            ("h", hold, 2, Look::when(can_hold)),
            ("a", "adopt", 2, Look::when(can_adopt)),
            ("?", "help", 0, Look::On),
            ("q", "quit", 0, Look::On),
        ]
    } else {
        let (attention, attention_look) =
            if screen.attention_only { ("all", Look::Ask) } else { ("attention", Look::On) };
        vec![
            ("↑↓", "move", 5, Look::On),
            ("tab", "group", 5, Look::On),
            ("/", "filter", 2, Look::On),
            ("!", attention, 2, attention_look),
            ("enter", "detail", 1, Look::On),
            ("u", "update", 1, Look::when(can_update)),
            ("x", "remove", 1, Look::when(can_remove)),
            ("h", hold, 4, Look::when(can_hold)),
            ("a", "adopt", 4, Look::when(can_adopt)),
            ("r", "refresh", 3, Look::On),
            ("m", "managed", 6, if screen.show_managed { Look::Active } else { Look::On }),
            ("n", "notes", 6, Look::On),
            ("?", "help", 0, Look::On),
            ("q", "quit", 0, Look::On),
        ]
    };
    let wide = |entry: &(&str, &str, u8, Look)| UnicodeWidthStr::width(entry.0) + entry.1.len() + 3;
    let mut rank = 7;
    // The last key needs no gap after it.
    while rank > 0 && keys.iter().filter(|entry| entry.2 <= rank).map(wide).sum::<usize>() > usize::from(area.width) + 2
    {
        rank -= 1;
    }
    let mut x = area.x + 1;
    for entry in keys.iter().filter(|entry| entry.2 <= rank) {
        let (key, what, _, look) = entry;
        let wide = wide(entry) as u16;
        if x + wide > area.right() + 2 {
            break;
        }
        let (key_style, what_style) = match look {
            Look::On => (theme.strong(), theme.muted()),
            Look::Off => (theme.line_strong(), theme.line_strong()),
            Look::Active => (theme.strong(), theme.second()),
            Look::Ask => (theme.ask().add_modifier(Modifier::BOLD), theme.second()),
        };
        x += put(buf, x, area.y, wide, key, key_style);
        x += put(buf, x + 1, area.y, wide, what, what_style) + 3;
    }
}

/// How a key looks on the keys line.
#[derive(Clone, Copy)]
enum Look {
    On,
    /// The selected row does not allow it.
    Off,
    /// A view it turns on is on.
    Active,
    /// The view of what needs the user is on.
    Ask,
}

impl Look {
    fn when(allowed: bool) -> Look {
        if allowed { Look::On } else { Look::Off }
    }
}

/// The keys in the help, and what each does.
const HELP_KEYS: [(&str, &str); 15] = [
    ("up, down, k, j", "move (page up/down, home/g, end/G move further)"),
    ("tab, shift+tab", "go to the next group, or the one before"),
    ("1–6", "jump straight to a group"),
    ("] / [", "jump to the next or previous row needing attention"),
    ("!", "toggle needs-attention view (updates, broken, unread)"),
    ("/", "filter by name, status, owner, system or path"),
    ("enter", "open or close the detail of the row (J/K scrolls in place)"),
    ("u", "update the row: shows the command and asks first"),
    ("x", "remove the row: shows what will happen and asks first"),
    ("h", "hold the row at its version, or release the hold"),
    ("a", "adopt the row: hand a copy made by hand to winget or mise"),
    ("r", "read everything again"),
    ("m", "list the programs that something else manages"),
    ("n", "show the notes"),
    ("q", "quit"),
];

/// The status words in the help: none is the word "held".
const HELP_WORDS: [(Option<StatusWord>, &str); 7] = [
    (Some(StatusWord::Current), "the installed version is the published one"),
    (Some(StatusWord::UpdateAvailable), "the published version is a different one"),
    (Some(StatusWord::NotChecked), "the latest version could not be asked for"),
    (Some(StatusWord::CannotTell), "muster cannot compare the two versions"),
    (Some(StatusWord::Broken), "the file does not start, or its link leads nowhere"),
    (Some(StatusWord::NoVersion), "muster reads no version for this row"),
    (None, "you hold the row at its version; it is not updated"),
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
    lines.push(TextLine::from(Span::styled("STATUS WORDS", theme.label())));
    for (word, what) in HELP_WORDS {
        let lead = match word {
            // A loud word is a chip where the terminal can fill one, as in the list.
            Some(word) => match theme.chip(word) {
                Some(chip) => vec![Span::raw(" "), Span::styled(format!(" {} ", word.as_str()), chip)],
                None => vec![Span::raw("  "), Span::styled(word.as_str(), theme.status(word))],
            },
            None => vec![Span::raw("  "), Span::styled("held", theme.muted())],
        };
        row(&mut lines, lead, what);
    }
    lines.push(TextLine::default());
    let last = "muster runs only programs it has identified, and asks before every action.";
    lines.extend(wrap(last, inside).into_iter().map(|line| TextLine::from(Span::styled(line, theme.muted()))));
    lines
}

/// The field names of a description of an action, as `actions::describe`
/// writes them.
const FIELDS: [&str; 8] = [
    "  Program:  ",
    "  File:     ",
    "  Changes:  ",
    "  Backup:   ",
    "  Note:     ",
    "  Running:  ",
    "  Blocked:  ",
    "  Details:  ",
];

/// The description of an action in the confirmation, its words as they are:
/// the title and the command stand out, a warning is amber, the names of the
/// fields are muted. A wrapped line keeps the style of its value.
fn confirm_lines(text: &str, inside: usize, theme: &Theme) -> Vec<TextLine<'static>> {
    let mut lines: Vec<TextLine<'static>> = Vec::new();
    let mut titled = false;
    let mut blank = true;
    for line in text.lines() {
        if line.trim().is_empty() {
            // A run of empty lines is shown as one.
            if !blank {
                lines.push(TextLine::default());
            }
            blank = true;
            continue;
        }
        blank = false;
        let (name, name_style, value_style) = if !titled {
            titled = true;
            ("", theme.strong(), theme.strong())
        } else if line.starts_with("  Command:  ") {
            ("  Command:  ", theme.muted(), theme.strong())
        } else if line.starts_with("  Warning:  ") {
            ("  Warning:  ", theme.ask().add_modifier(Modifier::BOLD), theme.ask())
        } else {
            let name = FIELDS.iter().find(|name| line.starts_with(**name)).copied().unwrap_or("");
            (name, theme.muted(), theme.second())
        };
        for (index, piece) in wrap(line.trim_end(), inside).into_iter().enumerate() {
            let spans = match piece.strip_prefix(name) {
                Some(value) if index == 0 && !name.is_empty() => {
                    vec![Span::styled(name, name_style), Span::styled(value.to_string(), value_style)]
                }
                _ => vec![Span::styled(piece, value_style)],
            };
            lines.push(TextLine::from(spans));
        }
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
    area: Rect,
    title: &str,
    lines: Vec<TextLine<'static>>,
    foot: Option<TextLine<'static>>,
    gate: bool,
    theme: &Theme,
) {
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
            .title(Span::styled(format!(" {title} "), theme.ask().add_modifier(Modifier::BOLD)))
            .border_style(theme.gate_line())
            .style(theme.gate())
    } else {
        Block::bordered()
            .title(Span::styled(format!(" {title} "), theme.strong()))
            .border_style(theme.line_strong())
            .style(theme.panel())
    };
    block = block.padding(padding);
    if let Some(foot) = foot {
        block = block.title_bottom(foot);
    }
    frame.render_widget(Paragraph::new(lines).block(block), rect);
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

fn overlay(frame: &mut Frame, area: Rect, screen: &Screen, theme: &Theme) {
    match &screen.overlay {
        Overlay::None => {}
        Overlay::Confirm(plan) => {
            let question = match plan.action.how {
                How::MoveAside => " Move it? ",
                How::Delete => " Delete it? ",
                How::Adopt => " Adopt it? ",
                _ => " Run this command? ",
            };
            // The question starts one column in from the corner.
            let foot = TextLine::from(vec![
                Span::styled("╌", theme.gate_line()),
                Span::styled(question, theme.ask().add_modifier(Modifier::BOLD)),
                Span::styled(" y", theme.strong()),
                Span::styled(" yes  ", theme.muted()),
                Span::styled("n", theme.strong()),
                Span::styled(" no ", theme.muted()),
            ]);
            let lines = confirm_lines(&actions::describe(plan), panel_inside(area), theme);
            panel(frame, area, "Confirm", lines, Some(foot), true, theme);
        }
        Overlay::Choose { title, choices } => {
            let foot = TextLine::from(Span::styled(
                format!(" Press 1–{} to choose, esc to cancel. ", choices.len()),
                theme.muted(),
            ));
            panel(frame, area, title, choice_lines(choices, panel_inside(area), theme), Some(foot), false, theme);
        }
        Overlay::Notice { title, text } => {
            let foot = TextLine::from(Span::styled(" Press any key. ", theme.muted()));
            panel(frame, area, title, text_lines(text, panel_inside(area)), Some(foot), false, theme);
        }
        Overlay::Running { title, what, note, elapsed } => {
            let inside = panel_inside(area);
            let mut lines: Vec<TextLine<'static>> = Vec::new();
            lines.extend(wrap(what, inside).into_iter().map(|line| TextLine::from(Span::styled(line, theme.strong()))));
            lines.push(TextLine::default());
            lines.push(moving_bar(inside.min(48), *elapsed, theme));
            lines.push(TextLine::default());
            let said = format!("Running for {}. {note}", clock(*elapsed));
            lines.extend(wrap(&said, inside).into_iter().map(TextLine::from));
            let foot = TextLine::from(Span::styled(" Wait for it to end. ", theme.muted()));
            panel(frame, area, title, lines, Some(foot), false, theme);
        }
        Overlay::Help => {
            let foot = TextLine::from(Span::styled(" Press any key. ", theme.muted()));
            panel(frame, area, "Help", help_lines(panel_inside(area), theme), Some(foot), false, theme);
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
}
