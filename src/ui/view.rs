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
use super::{Line, MANAGED, Overlay, Screen};
use crate::actions;
use crate::holds;
use crate::model::{Action, How, InstalledState, Item, Kind, LatestState, StatusWord, Verb};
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
    let [head, body, status, keys] =
        Layout::vertical([Constraint::Length(2), Constraint::Min(1), Constraint::Length(1), Constraint::Length(1)])
            .areas(area);
    header(frame.buffer_mut(), head, screen, theme);
    let side = if body.width >= SIDEBAR_FROM && body.height >= 8 { SIDEBAR } else { 0 };
    let [left, main] = Layout::horizontal([Constraint::Length(side), Constraint::Min(1)]).areas(body);
    if side > 0 {
        sidebar(frame.buffer_mut(), left, screen, theme);
    }
    let item = screen.selected().cloned();
    if screen.expanded && item.is_some() {
        record(frame, main, item.as_ref(), screen, theme, false);
    } else {
        screen.expanded = false;
        if main.width >= RECORD_FROM && main.height >= 8 {
            let wide = (main.width - LIST_KEEPS).clamp(60, 78);
            let [rows, beside] = Layout::horizontal([Constraint::Min(1), Constraint::Length(wide)]).areas(main);
            list(frame.buffer_mut(), rows, screen, theme);
            record(frame, beside, item.as_ref(), screen, theme, true);
        } else {
            let pane = if main.height >= 16 { (main.height * 2 / 5).clamp(7, 14) } else { 0 };
            let [rows, below] = Layout::vertical([Constraint::Min(1), Constraint::Length(pane)]).areas(main);
            list(frame.buffer_mut(), rows, screen, theme);
            if pane > 0 {
                record(frame, below, item.as_ref(), screen, theme, false);
            }
        }
    }
    status_bar(frame.buffer_mut(), status, screen, theme);
    keys_line(frame, keys, screen, theme);
    overlay(frame, area, screen, theme);
}

/// The name on its rule, and on the right the filter and the system.
fn header(buf: &mut Buffer, area: Rect, screen: &Screen, theme: &Theme) {
    let x = area.x + 1 + put(buf, area.x + 1, area.y, area.width.saturating_sub(1), "muster", theme.strong());
    let mut parts = Vec::new();
    if !screen.filter.is_empty() && !screen.typing {
        parts.push(format!("filter: {}", screen.filter));
    }
    if screen.offline {
        parts.push("offline".to_string());
    }
    if let Some(system) = &screen.system {
        parts.push(system.label());
    }
    let right = parts.join("  ");
    let wide = UnicodeWidthStr::width(right.as_str()) as u16;
    if wide + 2 < area.right().saturating_sub(x) {
        put(buf, area.right() - wide - 1, area.y, wide, &right, theme.muted());
    }
    put(buf, area.x, area.y + 1, area.width, &"─".repeat(usize::from(area.width)), theme.line_strong());
}

/// The groups with their counts, and under a group what needs the user in
/// it. The group of the selected row is marked.
fn sidebar(buf: &mut Buffer, area: Rect, screen: &Screen, theme: &Theme) {
    let panel = theme.panel();
    buf.set_style(area, panel);
    if area.width < 8 {
        return;
    }
    for y in area.y..area.bottom() {
        put(buf, area.right() - 1, y, 1, "│", panel.patch(theme.line_strong()));
    }
    let inner = Rect { width: area.width - 1, ..area };
    let entry = |buf: &mut Buffer, y: u16, name: &str, count: usize, style: Style| {
        let count = format!(" {count} ");
        let wide = count.len() as u16;
        put(buf, inner.x + 2, y, inner.width.saturating_sub(wide + 4), name, style);
        if inner.width > wide + 4 {
            put(buf, inner.right() - wide - 1, y, wide, &count, theme.count());
        }
    };
    let chosen = screen.selected_index();
    let mut y = inner.y;
    put(buf, inner.x + 2, y, inner.width.saturating_sub(3), "GROUPS", panel.patch(theme.label()));
    y += 1;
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
        entry(buf, y, name, group.rows.len(), style);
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
            entry(buf, y, &name, count, panel.patch(theme.second()));
            y += 1;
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
    let mut columns = Columns {
        name: widest(&|item| item.name.clone(), 12, 30),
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

fn list(buf: &mut Buffer, area: Rect, screen: &mut Screen, theme: &Theme) {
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
    // "STATUS" is 6 wide and "MANAGED BY" is 10.
    let place_fits = !place.is_empty() && place_at >= (last + 6).saturating_sub(widths.status);
    let about_fits = !place_fits || last + 12 <= place_at;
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

    let rows = Rect { y: area.y + 1, height: area.height.saturating_sub(1), ..area };
    let height = usize::from(rows.height);
    screen.page = height.saturating_sub(2).max(1);
    if height == 0 {
        return;
    }
    if lines.is_empty() {
        let text = if screen.scanning {
            "Reading the folders on PATH...".to_string()
        } else if !screen.filter.trim().is_empty() {
            format!("No row matches \"{}\".", screen.filter.trim())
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
        return;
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

    for (offset, line) in lines.iter().skip(top).take(height).enumerate() {
        let here = Rect { y: rows.y + offset as u16, height: 1, ..rows };
        match line {
            Line::Gap => {}
            Line::Heading { title, count } => {
                // A label names the group below it, with its count.
                let room = |x: u16| here.right().saturating_sub(x);
                let mut x = here.x + 2;
                x += put(buf, x, here.y, room(x), &title.to_uppercase(), label) + 2;
                x += put(buf, x, here.y, room(x), &count.to_string(), theme.muted()) + 2;
                if title == MANAGED && !screen.managed_listed() {
                    put(buf, x, here.y, room(x), "m lists them", theme.muted());
                }
            }
            Line::Row(index) => {
                let item = &screen.items[*index];
                let chosen = Some(*index) == selected;
                let base = if chosen { theme.selected() } else { theme.base() };
                if chosen {
                    buf.set_style(here, base);
                    put(buf, here.x, here.y, 1, marker(theme), base.patch(theme.accent_line()));
                }
                let word = item.status.word;
                let quiet = if word == StatusWord::NoVersion { theme.muted() } else { theme.second() };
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
                        cell(table::installed_cell(item), widths.installed, base),
                        cell(table::latest_cell(item), widths.latest, base),
                        Cell { text: table::status_cell(item), width: widths.status, style: status_style, chip },
                        cell(about(item), 1, base.patch(quiet)),
                    ],
                );
            }
        }
    }
}

/// What an action will run or do, in full.
fn action_text(action: &Action) -> String {
    match action.how {
        How::Run | How::Adopt => action.full_command().unwrap_or_default(),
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

/// The width of the names in a record.
const LABEL: usize = 11;

/// The record of one row. Its evidence is drawn as a line with a node for
/// each fact, in the order the facts were learned: a filled node for the two
/// versions, which are what a row is read for, and an open one for what led
/// to them. A reading that stopped is a bar across the line, and one that has
/// not arrived is a dashed stub.
fn record_lines(item: &Item, theme: &Theme, width: usize) -> Vec<TextLine<'static>> {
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
        field(
            "Installed",
            &[
                (format!("{:<14}", table::installed_cell(item)), second),
                ("Latest".to_string(), muted),
                (format!("  {}{from}", table::latest_cell(item)), second),
            ],
        );
    }
    field("Managed by", &[(format!("{} (install: {})", item.owner.label(), item.install.kind.label()), second)]);
    field("Path", &[(item.paths.found.clone(), second)]);
    if item.paths.real != item.paths.found {
        field("Real file", &[(item.paths.real.clone(), second)]);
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
    for (verb, name, key) in [(Verb::Update, "Update", "u"), (Verb::Remove, "Remove", "x"), (Verb::Adopt, "Adopt", "a")]
    {
        if let Some(action) = item.action(verb) {
            let mut pieces = vec![(action_text(action), second)];
            if action.how != How::Hint {
                pieces.push((format!("  ({key})"), theme.strong()));
            }
            field(name, &pieces);
        }
    }
    if item.actions.is_empty() {
        field("Actions", &[("none: muster only reads this row".to_string(), second)]);
    }

    lines.push(TextLine::from(Span::styled("EVIDENCE", theme.label())));
    let room = width.saturating_sub(2);
    let node = |mark: &str, style: Style| Span::styled(format!("{mark} "), style);
    let mut noded = |first: Span<'static>, rest: &str, rest_style: Style, pieces: &[(String, Style)]| {
        for (index, spans) in flow(pieces, room).into_iter().enumerate() {
            let mut all = vec![if index == 0 { first.clone() } else { node(rest, rest_style) }];
            all.extend(spans);
            lines.push(TextLine::from(all));
        }
    };
    for fact in &item.evidence {
        let stage = matches!(fact.fact.as_str(), "installed version" | "latest version");
        noded(
            node(if stage { "■" } else { "□" }, theme.accent_line()),
            "│",
            theme.accent_line(),
            &[
                (format!("{}:", fact.fact), muted),
                (format!(" {}", fact.value), second),
                (format!("  ({})", fact.source), muted),
            ],
        );
    }
    if item.installed.state == InstalledState::Pending || item.latest.state == LatestState::Pending {
        noded(node("╎", theme.line_strong()), "╎", theme.line_strong(), &[("still being read".to_string(), muted)]);
    }
    for (text, failed) in stops(item) {
        let mark = if failed { theme.deny() } else { theme.ask() };
        noded(node("━", mark), " ", mark, &[(text, theme.stopped(failed))]);
    }
    lines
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
    }
    let rule = "─".repeat(usize::from(inner.width));
    let Some(item) = item else {
        put(buf, inner.x, inner.y, inner.width, &rule, ground.patch(theme.line_strong()));
        return;
    };
    let mut x = inner.x + put(buf, inner.x, inner.y, inner.width, &format!(" {} ", item.name), theme.tab());
    if theme.depth == Depth::Full {
        // The tab's slanted edge.
        x += put(buf, x, inner.y, 1, "◣", ground.patch(theme.accent_line()));
    }
    let kind = format!("{} on {}", item.kind.as_str(), item.system.label());
    put(buf, x + 2, inner.y, inner.right().saturating_sub(x + 3), &kind, ground.patch(theme.muted()));
    if inner.height < 2 {
        return;
    }
    put(buf, inner.x, inner.y + 1, inner.width, &rule, ground.patch(theme.accent_line()));
    let text = Rect {
        x: inner.x + 2,
        y: inner.y + 2,
        width: inner.width.saturating_sub(4),
        height: inner.height.saturating_sub(2),
    };
    if text.width == 0 || text.height == 0 {
        return;
    }
    let lines = record_lines(item, theme, usize::from(text.width));
    // The last line of the record can be brought up to the last line of the window, and no further.
    screen.detail_top = screen.detail_top.min(lines.len().saturating_sub(usize::from(text.height)));
    let scroll = if screen.expanded { u16::try_from(screen.detail_top).unwrap_or(u16::MAX) } else { 0 };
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
        x += put(buf, x, area.y, area.width, "Filter: ", theme.strong());
        x += put(buf, x, area.y, area.right().saturating_sub(x + 1), &screen.filter, theme.base());
        let hint = "enter keeps it   esc clears it";
        if area.right().saturating_sub(x) > hint.len() as u16 + 4 {
            put(buf, area.right() - hint.len() as u16 - 1, area.y, hint.len() as u16, hint, theme.muted());
        }
        frame.set_cursor_position((x.min(area.right() - 1), area.y));
        return;
    }
    if let Some(message) = &screen.message {
        put(buf, area.x + 1, area.y, area.width.saturating_sub(2), message, theme.strong());
        return;
    }
    // Each key, and how early it leaves a narrow window: the highest first.
    let keys: &[(&str, &str, u8)] = if screen.expanded {
        &[
            ("↑↓", "scroll", 2),
            ("enter", "back to the list", 0),
            ("u", "update", 1),
            ("x", "remove", 1),
            ("h", "hold", 2),
            ("a", "adopt", 2),
            ("?", "help", 0),
            ("q", "quit", 0),
        ]
    } else {
        &[
            ("↑↓", "move", 5),
            ("tab", "group", 7),
            ("/", "filter", 3),
            ("enter", "detail", 2),
            ("u", "update", 1),
            ("x", "remove", 1),
            ("h", "hold", 5),
            ("a", "adopt", 5),
            ("r", "refresh", 4),
            ("m", "managed", 6),
            ("n", "notes", 6),
            ("?", "help", 0),
            ("q", "quit", 0),
        ]
    };
    let wide = |entry: &(&str, &str, u8)| UnicodeWidthStr::width(entry.0) + entry.1.len() + 3;
    let mut rank = 7;
    while rank > 0 && keys.iter().filter(|entry| entry.2 <= rank).map(wide).sum::<usize>() > usize::from(area.width) {
        rank -= 1;
    }
    let mut x = area.x + 1;
    for entry in keys.iter().filter(|entry| entry.2 <= rank) {
        let (key, what, _) = entry;
        let wide = wide(entry) as u16;
        if x + wide > area.right() + 2 {
            break;
        }
        x += put(buf, x, area.y, wide, key, theme.strong());
        x += put(buf, x + 1, area.y, wide, what, theme.muted()) + 3;
    }
}

const HELP: &str = "\
Keys
  up, down, k, j    move. page up, page down, home and end move further
  tab, shift+tab    go to the next group, or the one before
  /                 filter by name, status, owner, system or path
  enter             open or close the detail of the row
  u                 update the row: shows the command and asks first
  x                 remove the row: shows what will happen and asks first
  h                 hold the row at its version, or release the hold
  a                 adopt the row: hand a copy made by hand to mise
  r                 read everything again
  m                 list the programs that something else manages
  n                 show the notes
  q                 quit

Status words
  current           the installed version is the published one
  update available  the published version is a different one
  not checked       the latest version could not be asked for
  cannot tell       muster cannot compare the two versions
  broken            the file does not start, or its link leads nowhere
  no version        muster reads no version for this row
  held              you hold the row at its version; it is not updated

muster runs only programs it has identified, and asks before every action.";

/// Breaks a line into pieces no wider than `width`, at spaces where it can.
/// A word longer than a line is cut. Later pieces keep the line's indent.
fn wrap(line: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    if UnicodeWidthStr::width(line) <= width {
        return vec![line.to_string()];
    }
    let indent: String = line.chars().take_while(|letter| *letter == ' ').collect();
    let indent = if indent.len() + 8 > width { String::new() } else { indent };
    let mut out = Vec::new();
    let mut current = indent.clone();
    let mut used = indent.len();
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

/// A panel over the middle of the screen. The foot is part of its lower
/// edge, so it stays in sight when the text is longer than the window. A
/// gate is the panel that waits for the user's answer: amber, with a dashed
/// edge.
fn popup(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    text: &str,
    foot: Option<TextLine<'static>>,
    gate: bool,
    theme: &Theme,
) {
    let inside = panel_inside(area);
    // A run of empty lines is shown as one.
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() && lines.last().is_none_or(|last| last.is_empty()) {
            continue;
        }
        lines.extend(wrap(line.trim_end(), inside));
    }
    let lines: Vec<TextLine<'static>> = lines.into_iter().map(TextLine::from).collect();
    panel(frame, area, title, lines, foot, gate, theme);
}

/// How wide the text inside a panel can be in this window.
fn panel_inside(area: Rect) -> usize {
    usize::from(area.width.saturating_sub(4).min(96).saturating_sub(4))
}

/// The panel itself, around lines that already fit.
fn panel(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    lines: Vec<TextLine<'static>>,
    foot: Option<TextLine<'static>>,
    gate: bool,
    theme: &Theme,
) {
    let width = area.width.saturating_sub(4).min(96);
    if width < 12 || area.height < 5 {
        return;
    }
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).min(area.height - 2);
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
    block = block.padding(Padding::horizontal(1));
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
            let foot = TextLine::from(vec![
                Span::styled(question, theme.ask().add_modifier(Modifier::BOLD)),
                Span::styled(" y", theme.strong()),
                Span::styled(" yes  ", theme.muted()),
                Span::styled("n", theme.strong()),
                Span::styled(" no ", theme.muted()),
            ]);
            popup(frame, area, "Confirm", &actions::describe(plan), Some(foot), true, theme);
        }
        Overlay::Notice { title, text } => {
            let foot = TextLine::from(Span::styled(" Press any key. ", theme.muted()));
            popup(frame, area, title, text, Some(foot), false, theme);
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
            popup(frame, area, "Help", HELP, Some(foot), false, theme);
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
