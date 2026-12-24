//! Preferences are local to this environment. The picker works on a copy
//! so that Esc never writes a file or changes the current session.
use super::{
    Overlay, Request,
    sheet::{Row, Sheet},
    theme::Theme,
};
use crate::{
    platform::Dirs,
    system::{FileKind, System},
};
use ratatui::crossterm::event::KeyCode;
use serde::{Deserialize, Serialize};

const BASES: [&str; 4] = ["auto", "dark", "black", "light"];
const FIELDS: [&str; 4] = ["Background", "Accent", "Warning", "Error"];
const COLOURS: [&str; 7] = ["", "#79DFCA", "#B9ED78", "#87BFFF", "#C4A3FF", "#FFC16E", "#FF9898"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    base: String,
    accent: String,
    warning: String,
    error: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { base: "auto".into(), accent: String::new(), warning: String::new(), error: String::new() }
    }
}

fn rgb(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
}

impl Settings {
    fn colours(&self) -> [&str; 3] {
        [&self.accent, &self.warning, &self.error]
    }

    pub(super) fn apply(&self, theme: &Theme) -> Theme {
        theme.custom(&self.base, self.colours().map(rgb))
    }

    pub(super) fn load(sys: &dyn System) -> Result<Self, String> {
        let dirs = Dirs::read(sys);
        let Some(dir) = dirs.settings else { return Ok(Self::default()) };
        let path = sys.kind().join(&dir, "theme.toml");
        match sys.info(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Ok(info) if info.kind == FileKind::File && info.size <= 8192 => {}
            _ => return Err(format!("Check {path}. Expected a small, readable file.")),
        }
        let error = || format!("Check {path}. Use auto, dark, black or light and #RRGGBB colours.");
        let bytes = sys.read(&path, 8193).map_err(|_| error())?;
        let text = std::str::from_utf8(&bytes).map_err(|_| error())?;
        let settings: Self = toml::from_str(text).map_err(|_| error())?;
        if !BASES.contains(&settings.base.as_str())
            || settings.colours().iter().any(|s| !s.is_empty() && rgb(s).is_none())
        {
            return Err(error());
        }
        Ok(settings)
    }

    pub(super) fn save(&self, sys: &dyn System, previous: &Self) -> Result<(), String> {
        let dir = Dirs::read(sys).settings.ok_or("No settings folder.")?;
        let path = sys.kind().join(&dir, "theme.toml");
        let data = toml::to_string(self).map_err(|err| err.to_string())?;
        if Self::load(sys)? != *previous {
            return Err("Colours changed on disk. Reopen Muster before saving.".into());
        }
        sys.create_folder(&dir).map_err(|e| e.to_string())?;
        let tmp = sys.kind().join(&dir, &format!(".theme-{}-{}.tmp", std::process::id(), sys.now()));
        sys.write_new(&tmp, data.as_bytes()).map_err(|e| e.to_string())?;
        if let Err(e) = sys.move_file(&tmp, &path) {
            let _ = sys.remove_file(&tmp);
            return Err(format!("Cannot save {path}. {e}"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Picker {
    pub(super) draft: Settings,
    index: usize,
    input: Option<String>,
}

impl Picker {
    pub(super) fn new(draft: Settings) -> Self {
        Self { draft, index: 0, input: None }
    }

    fn field(&mut self) -> &mut String {
        match self.index {
            0 => &mut self.draft.base,
            1 => &mut self.draft.accent,
            2 => &mut self.draft.warning,
            _ => &mut self.draft.error,
        }
    }

    pub(super) fn content(&self, theme: &Theme) -> Sheet {
        let keys = if self.input.is_some() {
            " enter preview  esc cancel "
        } else {
            " ↑↓ move  ←→ change  r reset  enter save  esc back "
        };
        let mut page = Sheet::new("Colours".into(), keys);
        for (i, value) in std::iter::once(self.draft.base.as_str()).chain(self.draft.colours()).enumerate() {
            let active = i == self.index;
            let value = if active { self.input.as_deref().unwrap_or(value) } else { value };
            let value = if value.is_empty() { "default" } else { value };
            page.rows.push(Row::Choice(format!("{:<14} {value}", FIELDS[i]), active));
        }
        if theme.fills() {
            page.rows.push(Row::Swatches);
        }
        if !theme.fills() {
            page.rows.push(Row::Text("Terminal colours are in use. Preview unavailable.".into()));
        } else if self.input.is_some() {
            page.rows.push(Row::Text("Enter six hex digits after #.".into()));
        } else {
            page.rows.push(Row::Text("Press # on a colour for a custom value.".into()));
        }
        page
    }

    pub(super) fn key(mut self: Box<Self>, overlay: &mut Overlay, key: KeyCode) -> Option<Request> {
        if let Some(value) = &mut self.input {
            match key {
                KeyCode::Esc => self.input = None,
                KeyCode::Backspace if value.len() > 1 => {
                    value.pop();
                }
                KeyCode::Char(c) if c.is_ascii_hexdigit() && value.len() < 7 => value.push(c.to_ascii_uppercase()),
                KeyCode::Enter if rgb(value).is_some() => {
                    let colour = value.clone();
                    *self.field() = colour;
                    self.input = None;
                }
                _ => {}
            }
        } else {
            match key {
                KeyCode::Esc | KeyCode::Char('q') => return None,
                KeyCode::Enter => return Some(Request::SaveColours(self.draft)),
                KeyCode::Char('r') => self.draft = Settings::default(),
                KeyCode::Up | KeyCode::Char('k') => self.index = (self.index + 3) % 4,
                KeyCode::Down | KeyCode::Char('j') => self.index = (self.index + 1) % 4,
                KeyCode::Char('#') if self.index > 0 => self.input = Some("#".into()),
                KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l' | ' ') => {
                    let values: &[&str] = if self.index == 0 { &BASES } else { &COLOURS };
                    let field = self.field();
                    let current = values.iter().position(|s| s.eq_ignore_ascii_case(field)).unwrap_or(0);
                    let step = if matches!(key, KeyCode::Left | KeyCode::Char('h')) { values.len() - 1 } else { 1 };
                    *field = values[(current + step) % values.len()].into();
                }
                _ => {}
            }
        }
        *overlay = Overlay::Colours(self);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::{Depth, Ground};
    use super::*;
    use crate::platform::SystemKind;
    use crate::system::fake::FakeSystem;
    use ratatui::style::Color;

    #[test]
    fn colour_file_round_trips_and_protects_other_edits() {
        let mut sys = FakeSystem::new(SystemKind::Linux);
        sys.set_env("HOME", "/home/sam");
        let path = "/home/sam/.config/muster/theme.toml";
        let before = Settings::load(&sys).unwrap();
        let draft = Settings {
            base: "black".into(),
            accent: "#7099BB".into(),
            warning: "#222222".into(),
            error: "#010101".into(),
        };
        draft.save(&sys, &before).unwrap();
        assert_eq!(Settings::load(&sys).unwrap(), draft);
        assert!(before.save(&sys, &before).is_err());
        let dark = Theme { depth: Depth::Full, ground: Ground::Dark };
        let preview = draft.apply(&dark);
        assert_eq!(preview.tab().bg, Some(Color::Rgb(112, 153, 187)));
        assert_ne!(preview.ask().fg, Some(Color::Rgb(34, 34, 34)));
        assert_ne!(preview.deny().fg, Some(Color::Rgb(1, 1, 1)));
        for depth in [Depth::None, Depth::Sixteen] {
            let theme = Theme { depth, ..dark };
            assert_eq!(draft.apply(&theme), theme);
        }
        before.save(&sys, &draft).unwrap();
        assert_eq!(Settings::load(&sys).unwrap(), before);
        sys.add_file(path, "accent = 'bad'");
        assert!(draft.save(&sys, &before).is_err());
        assert_eq!(sys.text_of(path).as_deref(), Some("accent = 'bad'"));
        sys.add_link(path, "/home/sam/.other");
        assert!(draft.save(&sys, &before).is_err());
        sys.assert_clean();
    }
}
