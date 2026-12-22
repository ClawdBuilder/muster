//! A live command inside the inventory. An interactive child owns normal
//! keystrokes, including d, q, Esc and Ctrl+C. F2 belongs to the popup.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Padding};

use super::Overlay;
use super::theme::{Depth, Theme};
use crate::system::console::Console;

pub(super) fn key(console: &Console, details: &mut bool, key: KeyEvent) {
    let input = console.interactive() && !console.is_refreshing();
    match key.code {
        KeyCode::F(2) => *details = !*details,
        KeyCode::Char('d') if !input || !*details => *details = !*details,
        KeyCode::Esc if !input => *details = false,
        KeyCode::PageUp | KeyCode::PageDown if *details && (!input || key.modifiers.contains(KeyModifiers::SHIFT)) => {
            console.scroll(key.code == KeyCode::PageUp);
        }
        _ if input && *details => {
            let application = console.with_screen(|s| s.application_cursor());
            if let Some(bytes) = encode(key, application) {
                console.send(bytes);
            }
        }
        _ => {}
    }
}

fn encode(key: KeyEvent, application: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    if key.modifiers.contains(KeyModifiers::ALT) {
        out.push(27);
    }
    let seq = match key.code {
        KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::CONTROL) => {
            let byte = match c.to_ascii_uppercase() {
                ' ' | '@' => 0,
                letter @ 'A'..='_' => letter as u8 & 31,
                '?' => 127,
                _ => return None,
            };
            out.push(byte);
            return Some(out);
        }
        KeyCode::Char(c) => {
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            return Some(out);
        }
        KeyCode::Enter => "\r",
        KeyCode::Esc => "\x1b",
        KeyCode::Tab => "\t",
        KeyCode::BackTab => "\x1b[Z",
        KeyCode::Backspace => "\x7f",
        KeyCode::Delete => "\x1b[3~",
        KeyCode::Insert => "\x1b[2~",
        KeyCode::PageUp => "\x1b[5~",
        KeyCode::PageDown => "\x1b[6~",
        KeyCode::Up => {
            if application {
                "\x1bOA"
            } else {
                "\x1b[A"
            }
        }
        KeyCode::Down => {
            if application {
                "\x1bOB"
            } else {
                "\x1b[B"
            }
        }
        KeyCode::Right => {
            if application {
                "\x1bOC"
            } else {
                "\x1b[C"
            }
        }
        KeyCode::Left => {
            if application {
                "\x1bOD"
            } else {
                "\x1b[D"
            }
        }
        KeyCode::Home => "\x1b[H",
        KeyCode::End => "\x1b[F",
        _ => return None,
    };
    out.extend_from_slice(seq.as_bytes());
    Some(out)
}

fn bounds(area: Rect) -> Rect {
    let width = area.width.saturating_sub(if area.width >= 88 { 10 } else { 4 }).min(96);
    let height = area.height.saturating_sub(if area.height >= 18 { 6 } else { 2 }).min(20);
    Rect::new(area.x + (area.width - width) / 2, area.y + (area.height - height) / 2, width, height)
}

pub(super) fn size(area: Rect) -> (u16, u16) {
    let rect = bounds(area);
    // Borders, a column of padding either side and a header above the PTY.
    (rect.height.saturating_sub(4).max(1), rect.width.saturating_sub(4).max(1))
}

fn color(color: vt100::Color) -> Option<Color> {
    match color {
        vt100::Color::Default => None,
        vt100::Color::Idx(i) => Some(Color::Indexed(i)),
        vt100::Color::Rgb(r, g, b) => Some(Color::Rgb(r, g, b)),
    }
}

fn style(cell: &vt100::Cell, theme: &Theme) -> Style {
    let mut style = theme.panel();
    if theme.depth != Depth::None {
        if let Some(fg) = color(cell.fgcolor()) {
            style = style.fg(fg);
        }
        if let Some(bg) = color(cell.bgcolor()) {
            style = style.bg(bg);
        }
    }
    for (active, modifier) in [
        (cell.bold(), Modifier::BOLD),
        (cell.dim(), Modifier::DIM),
        (cell.inverse(), Modifier::REVERSED),
        (cell.italic(), Modifier::ITALIC),
        (cell.underline(), Modifier::UNDERLINED),
    ] {
        if active {
            style = style.add_modifier(modifier);
        }
    }
    style
}

// Crop empty space below a short prompt without resizing the child as
// it prints. Full-screen programs and history use the whole viewport.
fn visible_rows(screen: &vt100::Screen) -> u16 {
    let (height, width) = screen.size();
    let (height, width) = (height.get(), width.get());
    if screen.alternate_screen() || screen.scrollback() > 0 {
        return height;
    }
    let required = (screen.cursor_position().0 + 1).max(4).min(height);
    for row in (required..height).rev() {
        if (0..width)
            .any(|col| screen.cell(row, col).is_some_and(|c| c.has_contents() || c.bgcolor() != vt100::Color::Default))
        {
            return row + 1;
        }
    }
    required
}

pub(super) fn draw(frame: &mut Frame, overlay: &Overlay, theme: &Theme) {
    let Overlay::Running { title, what, versions, console, elapsed, .. } = overlay else { return };
    let mut rect = bounds(frame.area());
    let (rows, scroll) = console.with_screen(|s| (visible_rows(s), s.scrollback()));
    let hidden = rect.height.saturating_sub(rows + 4);
    rect.y += hidden / 2;
    rect.height -= hidden;
    let refreshing = console.is_refreshing();
    let interactive = console.interactive() && !refreshing;
    let hint = if scroll > 0 && interactive {
        " Shift+PgDn newer · type to return to live "
    } else if interactive {
        " Type here · Shift+PgUp history · F2 hide "
    } else {
        " PgUp/PgDn scroll · d hide "
    };
    let seconds = elapsed.as_secs();
    let time = format!(" {}:{:02} ", seconds / 60, seconds % 60);
    let title = format!(" {title} ");
    let mut heading = vec![Span::styled(title, theme.strong())];
    if let Some(version) = versions {
        heading.push(Span::styled(format!(" {version} "), theme.second()));
    }
    let block = Block::bordered()
        .padding(Padding::horizontal(1))
        .style(theme.panel())
        .border_style(theme.line_strong())
        .title(Line::from(heading))
        .title_bottom(Span::styled(hint, theme.second()))
        .title_bottom(Line::styled(time, theme.strong()).right_aligned());
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    let phase = if refreshing { format!("Refreshing inventory…  ·  {what}") } else { what.clone() };
    let buf = frame.buffer_mut();
    let dots = ["◐", "◓", "◑", "◒"];
    let dot = dots[(elapsed.as_millis() / 160 % 4) as usize];
    buf.set_string(inner.x, inner.y, dot, theme.ask());
    buf.set_stringn(inner.x + 2, inner.y, phase, usize::from(inner.width - 2), theme.second());
    buf.set_string(inner.x, inner.y + 1, "─".repeat(usize::from(inner.width)), theme.line());
    let top = inner.y + 2;
    let mut cursor = None;
    console.with_screen(|screen| {
        let (rows, cols) = screen.size();
        let rows = rows.get().min(inner.height - 2);
        let cols = cols.get().min(inner.width);
        for row in 0..rows {
            for col in 0..cols {
                let Some(cell) = screen.cell(row, col) else { continue };
                if cell.is_wide_continuation() {
                    continue;
                }
                let text = cell.contents();
                let symbol = if text.is_empty() { " " } else { text };
                buf.set_stringn(inner.x + col, top + row, symbol, usize::from(cols - col), style(cell, theme));
            }
        }
        if interactive && !screen.hide_cursor() && screen.scrollback() == 0 {
            let (row, col) = screen.cursor_position();
            cursor = Some((inner.x + col.min(cols - 1), top + row.min(rows - 1)));
        }
    });
    if let Some(pos) = cursor {
        frame.set_cursor_position(pos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_prompts_grow_to_show_output_and_scrollback() {
        let console = Console::new(true, 10, 56);
        console.pipe(b"Continue? ");
        assert_eq!(console.with_screen(visible_rows), 4);
        console.pipe(b"\x1b[7;1Hlast line\x1b[H");
        assert_eq!(console.with_screen(visible_rows), 7);
        console.pipe(b"\x1b[10;1H\n\x1b[2J\x1b[H");
        console.scroll(true);
        assert_eq!(console.with_screen(visible_rows), 10);
        console.scroll(false);
        assert_eq!(console.with_screen(visible_rows), 4);
    }

    #[test]
    fn keys_for_a_terminal_include_unicode_control_and_arrows() {
        let bytes = |code, mode| encode(KeyEvent::new(code, KeyModifiers::NONE), mode).unwrap();
        assert_eq!(bytes(KeyCode::Char('é'), false), "é".as_bytes());
        assert_eq!(bytes(KeyCode::Up, false), b"\x1b[A");
        assert_eq!(bytes(KeyCode::Left, true), b"\x1bOD");
        assert_eq!(bytes(KeyCode::Enter, false), b"\r");
        assert_eq!(encode(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL), false).unwrap(), [3]);
    }
}
