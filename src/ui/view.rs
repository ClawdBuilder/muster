//! Drawing the screen: the list, the detail pane, the summary line and the
//! confirmation.

use std::collections::BTreeSet;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line as TextLine, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph, Wrap};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::theme::{Depth, Theme};
use super::{Line, MANAGED, Overlay, Screen};
use crate::actions;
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
    let [head, body, summary, keys] =
        Layout::vertical([Constraint::Length(2), Constraint::Min(1), Constraint::Length(1), Constraint::Length(1)])
            .areas(area);
    header(frame.buffer_mut(), head, screen, theme);
    let item = screen.selected().cloned();
    if screen.expanded && item.is_some() {
        detail(frame, body, item.as_ref(), screen, theme);
    } else {
        screen.expanded = false;
        let pane = if body.height >= 16 { (body.height * 2 / 5).clamp(7, 14) } else { 0 };
        let [rows, below] = Layout::vertical([Constraint::Min(1), Constraint::Length(pane)]).areas(body);
        list(frame.buffer_mut(), rows, screen, theme);
        if pane > 0 {
            detail(frame, below, item.as_ref(), screen, theme);
        }
    }
    summary_line(frame.buffer_mut(), summary, screen, theme);
    keys_line(frame, keys, screen, theme);
    overlay(frame, area, screen, theme);
}

/// The label tab on its thin accent line, and the system on the right.
fn header(buf: &mut Buffer, area: Rect, screen: &Screen, theme: &Theme) {
    let tab = " muster ";
    let mut x = area.x + put(buf, area.x, area.y, area.width, tab, theme.tab());
    if theme.depth == Depth::Full {
        // The tab's slanted edge.
        x += put(buf, x, area.y, 1, "◣", theme.rule());
    }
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
    put(buf, area.x, area.y + 1, area.width, &"─".repeat(usize::from(area.width)), theme.rule());
}

/// The widths of the list's columns. The last column takes what is left.
struct Columns {
    name: u16,
    system: u16,
    installed: u16,
    latest: u16,
    status: u16,
}

fn columns(screen: &Screen, rows: &[usize]) -> Columns {
    let widest = |cell: &dyn Fn(&Item) -> String, low: usize, high: usize| {
        let most =
            rows.iter().map(|&index| UnicodeWidthStr::width(cell(&screen.items[index]).as_str())).max().unwrap_or(0);
        most.clamp(low, high) as u16
    };
    let systems: BTreeSet<String> = screen.items.iter().map(|item| item.system.label()).collect();
    Columns {
        name: widest(&|item| item.name.clone(), 12, 30),
        // One system: it is named in the header and needs no column.
        system: if systems.len() > 1 { widest(&|item| item.system.label(), 6, 18) } else { 0 },
        installed: widest(&table::installed_cell, 9, 14),
        latest: widest(&table::latest_cell, 6, 18),
        status: 16,
    }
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

/// Writes the cells of one line. A width of 0 leaves a column out.
fn cells(buf: &mut Buffer, area: Rect, cells: &[(String, u16, Style)]) {
    let mut x = area.x + 2;
    for (index, (text, width, style)) in cells.iter().enumerate() {
        if *width == 0 {
            continue;
        }
        let left = area.right().saturating_sub(x);
        if left == 0 {
            break;
        }
        let width = if index == cells.len() - 1 { left } else { (*width).min(left) };
        put(buf, x, area.y, width, text, *style);
        x = x.saturating_add(width + 2);
    }
}

fn list(buf: &mut Buffer, area: Rect, screen: &mut Screen, theme: &Theme) {
    let lines = screen.lines();
    let visible = screen.visible();
    let position = screen.position();
    let selected = position.and_then(|position| visible.get(position).copied());
    let widths = columns(screen, &visible);

    let top_line = Rect { height: 1, ..area };
    let muted = theme.muted();
    cells(
        buf,
        top_line,
        &[
            ("NAME".to_string(), widths.name, muted),
            ("SYSTEM".to_string(), widths.system, muted),
            ("INSTALLED".to_string(), widths.installed, muted),
            ("LATEST".to_string(), widths.latest, muted),
            ("STATUS".to_string(), widths.status, muted),
            ("MANAGED BY".to_string(), 1, muted),
        ],
    );
    if let Some(position) = position {
        let place = format!("{} of {}", position + 1, visible.len());
        let wide = place.len() as u16;
        if area.width > wide + 40 {
            put(buf, area.right() - wide - 1, area.y, wide, &place, muted);
        }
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
        put(buf, rows.x + 2, rows.y + rows.height.min(2) - 1, rows.width.saturating_sub(2), &text, theme.second());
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
                let text = format!("{title} ({count})");
                let used = put(buf, here.x, here.y, here.width, &text, theme.heading());
                if title == MANAGED && !screen.managed_listed() {
                    put(buf, here.x + used + 2, here.y, here.width.saturating_sub(used + 2), "m lists them", muted);
                }
            }
            Line::Row(index) => {
                let item = &screen.items[*index];
                let chosen = Some(*index) == selected;
                let base = if chosen { theme.selected() } else { theme.base() };
                if chosen {
                    buf.set_style(here, base);
                    put(buf, here.x, here.y, 1, ">", base.patch(theme.rule()));
                }
                let quiet = if item.status.word == StatusWord::NoVersion { theme.muted() } else { theme.second() };
                cells(
                    buf,
                    here,
                    &[
                        (item.name.clone(), widths.name, base),
                        (item.system.label(), widths.system, base.patch(quiet)),
                        (table::installed_cell(item), widths.installed, base),
                        (table::latest_cell(item), widths.latest, base),
                        (
                            item.status.word.as_str().to_string(),
                            widths.status,
                            base.patch(theme.status(item.status.word)),
                        ),
                        (about(item), 1, base.patch(quiet)),
                    ],
                );
            }
        }
    }
}

/// What an action will run or do, in full.
fn action_text(action: &Action) -> String {
    match action.how {
        How::Run => action.full_command().unwrap_or_default(),
        How::MoveAside | How::Hint => action.text.clone().unwrap_or_default(),
    }
}

fn detail_lines(item: &Item, theme: &Theme) -> Vec<TextLine<'static>> {
    let label = |text: &str| Span::styled(format!("{text:<11}"), theme.muted());
    let pair = |name: &str, value: String| TextLine::from(vec![label(name), Span::styled(value, theme.second())]);
    let mut lines = Vec::new();

    let mut status = vec![label("Status"), Span::styled(item.status.word.as_str(), theme.status(item.status.word))];
    if !item.status.reason.is_empty() {
        status.push(Span::styled(format!("  {}", item.status.reason), theme.second()));
    }
    lines.push(TextLine::from(status));
    if item.installed.state != InstalledState::None || item.latest.state != LatestState::None {
        let from = item.latest.source.as_deref().map(|source| format!(" from {source}")).unwrap_or_default();
        lines.push(TextLine::from(vec![
            label("Installed"),
            Span::styled(format!("{:<14}", table::installed_cell(item)), theme.second()),
            Span::styled("Latest  ", theme.muted()),
            Span::styled(format!("{}{from}", table::latest_cell(item)), theme.second()),
        ]));
    }
    lines.push(pair("Managed by", format!("{} (install: {})", item.owner.label(), item.install.kind.label())));
    lines.push(pair("Path", item.paths.found.clone()));
    if item.paths.real != item.paths.found {
        lines.push(pair("Real file", item.paths.real.clone()));
    }
    for other in &item.paths.also {
        lines.push(pair("Also", other.clone()));
    }
    if let Some(earlier) = &item.paths.shadowed_by {
        lines.push(pair("Shadowed", format!("{earlier} comes first on PATH")));
    }
    if item.file.size > 0 {
        let changed = item
            .file
            .modified
            .as_deref()
            .map(|time| format!(", changed {}", &time[..time.len().min(10)]))
            .unwrap_or_default();
        lines.push(pair("File", format!("{}{changed}", table::human_size(item.file.size))));
    }
    if !item.likely.is_empty() {
        lines.push(pair("Likely", format!("{}, not confirmed. muster has not run it.", item.likely.join(" or "))));
    }
    for (verb, name, key) in [(Verb::Update, "Update", "u"), (Verb::Remove, "Remove", "x")] {
        if let Some(action) = item.action(verb) {
            let mut spans = vec![label(name), Span::styled(action_text(action), theme.second())];
            if action.how != How::Hint {
                spans.push(Span::styled(format!("  ({key})"), theme.rule()));
            }
            lines.push(TextLine::from(spans));
        }
    }
    if item.actions.is_empty() {
        lines.push(pair("Actions", "none: muster only reads this row".to_string()));
    }
    lines.push(TextLine::from(Span::styled("Evidence", theme.muted())));
    for fact in &item.evidence {
        lines.push(TextLine::from(vec![
            Span::styled(format!("  {}: ", fact.fact), theme.muted()),
            Span::styled(fact.value.clone(), theme.second()),
            Span::styled(format!("  ({})", fact.source), theme.muted()),
        ]));
    }
    lines
}

fn detail(frame: &mut Frame, area: Rect, item: Option<&Item>, screen: &Screen, theme: &Theme) {
    let Some(item) = item else {
        let block = Block::new().borders(Borders::TOP).border_style(theme.line()).style(theme.base());
        frame.render_widget(block, area);
        return;
    };
    let kind = format!(" {} on {} ", item.kind.as_str(), item.system.label());
    let block = Block::new()
        .borders(Borders::TOP)
        .border_style(theme.line())
        .title(Span::styled(format!(" {} ", item.name), theme.accent()))
        .title(TextLine::from(Span::styled(kind, theme.muted())).right_aligned())
        .padding(Padding::horizontal(2))
        .style(theme.base());
    let scroll = if screen.expanded { u16::try_from(screen.detail_top).unwrap_or(u16::MAX) } else { 0 };
    frame.render_widget(
        Paragraph::new(detail_lines(item, theme)).wrap(Wrap { trim: false }).scroll((scroll, 0)).block(block),
        area,
    );
}

fn summary_line(buf: &mut Buffer, area: Rect, screen: &Screen, theme: &Theme) {
    // While readings are still to come the counts would be claims, so the
    // line says what is being read.
    let text = match screen.loading() {
        Some(what) => format!("{} rows so far, {what}...", screen.items.len()),
        None => screen.summary().line(),
    };
    let used = put(buf, area.x + 1, area.y, area.width.saturating_sub(2), &text, theme.second());
    if !screen.notes.is_empty() {
        let notes =
            if screen.notes.len() == 1 { "1 note".to_string() } else { format!("{} notes", screen.notes.len()) };
        let wide = notes.len() as u16;
        if used + wide + 6 < area.width {
            put(buf, area.right() - wide - 1, area.y, wide, &notes, theme.muted());
        }
    }
}

fn keys_line(frame: &mut Frame, area: Rect, screen: &Screen, theme: &Theme) {
    let buf = frame.buffer_mut();
    if screen.typing {
        let mut x = area.x + 1;
        x += put(buf, x, area.y, area.width, "Filter: ", theme.rule());
        x += put(buf, x, area.y, area.right().saturating_sub(x + 1), &screen.filter, theme.base());
        let hint = "enter keeps it   esc clears it";
        if area.right().saturating_sub(x) > hint.len() as u16 + 4 {
            put(buf, area.right() - hint.len() as u16 - 1, area.y, hint.len() as u16, hint, theme.muted());
        }
        frame.set_cursor_position((x.min(area.right() - 1), area.y));
        return;
    }
    if let Some(message) = &screen.message {
        put(buf, area.x + 1, area.y, area.width.saturating_sub(2), message, theme.accent());
        return;
    }
    let keys: &[(&str, &str)] = if screen.expanded {
        &[
            ("↑↓", "scroll"),
            ("enter", "back to the list"),
            ("u", "update"),
            ("x", "remove"),
            ("?", "help"),
            ("q", "quit"),
        ]
    } else {
        &[
            ("↑↓", "move"),
            ("/", "filter"),
            ("enter", "detail"),
            ("u", "update"),
            ("x", "remove"),
            ("r", "refresh"),
            ("m", "managed"),
            ("n", "notes"),
            ("?", "help"),
            ("q", "quit"),
        ]
    };
    let mut x = area.x + 1;
    for (key, what) in keys {
        let wide = (UnicodeWidthStr::width(*key) + what.len() + 3) as u16;
        if x + wide > area.right() {
            break;
        }
        x += put(buf, x, area.y, wide, key, theme.rule());
        x += put(buf, x + 1, area.y, wide, what, theme.muted()) + 3;
    }
}

const HELP: &str = "\
Keys
  up, down, k, j    move. page up, page down, home and end move further
  /                 filter by name, status, owner, system or path
  enter             open or close the detail of the row
  u                 update the row: shows the command and asks first
  x                 remove the row: shows what will happen and asks first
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

/// A panel over the middle of the screen. The foot is part of its lower
/// edge, so it stays in sight when the text is longer than the window.
fn popup(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    text: &str,
    foot: Option<TextLine<'static>>,
    border: Style,
    theme: &Theme,
) {
    let width = area.width.saturating_sub(4).min(96);
    if width < 12 || area.height < 5 {
        return;
    }
    let inside = usize::from(width - 4);
    // A run of empty lines is shown as one.
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() && lines.last().is_none_or(|last| last.is_empty()) {
            continue;
        }
        lines.extend(wrap(line.trim_end(), inside));
    }
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).min(area.height - 2);
    let rect = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    frame.render_widget(Clear, rect);
    let mut block = Block::bordered()
        .title(Span::styled(format!(" {title} "), theme.accent()))
        .border_style(border)
        .padding(Padding::horizontal(1))
        .style(theme.surface());
    if let Some(foot) = foot {
        block = block.title_bottom(foot);
    }
    let lines: Vec<TextLine<'static>> = lines.into_iter().map(TextLine::from).collect();
    frame.render_widget(Paragraph::new(lines).block(block), rect);
}

fn overlay(frame: &mut Frame, area: Rect, screen: &Screen, theme: &Theme) {
    match &screen.overlay {
        Overlay::None => {}
        Overlay::Confirm(plan) => {
            let question = if plan.action.how == How::MoveAside { " Move it? " } else { " Run this command? " };
            let foot = TextLine::from(vec![
                Span::styled(question, theme.accent()),
                Span::styled(" y", theme.rule()),
                Span::styled(" yes  ", theme.muted()),
                Span::styled("n", theme.rule()),
                Span::styled(" no ", theme.muted()),
            ]);
            let border = theme.status(StatusWord::UpdateAvailable);
            popup(frame, area, "Confirm", &actions::describe(plan), Some(foot), border, theme);
        }
        Overlay::Notice { title, text } => {
            let foot = TextLine::from(Span::styled(" Press any key. ", theme.muted()));
            popup(frame, area, title, text, Some(foot), theme.line(), theme);
        }
        Overlay::Help => {
            let foot = TextLine::from(Span::styled(" Press any key. ", theme.muted()));
            popup(frame, area, "Help", HELP, Some(foot), theme.line(), theme);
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
