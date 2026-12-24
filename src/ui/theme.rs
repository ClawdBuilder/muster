//! Colours: the palette of the Jig workbench (`docs/design-reference.md`) and
//! its fallbacks.
//!
//! The palette is used as it is on a terminal with 24-bit colour, mapped to
//! the nearest of 256 colours where that is all there is, and replaced by the
//! terminal's own named colours on a 16-colour terminal. With `NO_COLOR` set
//! nothing is coloured: selection and tabs use bold and reverse video.
//!
//! Two rules of that design decide where colour goes. Normal states are
//! quiet: a row that is current is plain text, and only a row that needs the
//! user (amber) or fails (coral) is coloured. The mint accent marks the open
//! row and its line, and is never the colour of a state or of a key.

use ratatui::style::{Color, Modifier, Style};

use crate::model::StatusWord;

/// How many colours the terminal shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// No colour: `NO_COLOR` is set, or the terminal is `dumb`.
    None,
    Sixteen,
    Indexed,
    Full,
}

/// Whether the terminal's background is dark or light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Dark,
    Light,
    Custom(Palette),
}

/// One colour of the palette: its 24-bit value, and the named colour that
/// stands in for it on a 16-colour terminal (none leaves the terminal's own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tone {
    rgb: (u8, u8, u8),
    basic: Option<Color>,
}

const fn tone(rgb: u32, basic: Option<Color>) -> Tone {
    Tone { rgb: ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8), basic }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    success: Tone,
    background: Tone,
    /// The sidebar and the panels.
    surface: Tone,
    /// The boxes that hold a count.
    raised: Tone,
    selected: Tone,
    line: Tone,
    line_strong: Tone,
    text: Tone,
    second: Tone,
    muted: Tone,
    /// The accent as a fill, and the text that goes on it.
    accent_fill: Tone,
    on_accent: Tone,
    /// The accent as a thin line and as a small mark.
    accent_line: Tone,
    /// A state that needs the user: its text, its fill and its edge.
    ask: Tone,
    ask_bg: Tone,
    ask_line: Tone,
    /// A state that failed.
    deny: Tone,
    deny_bg: Tone,
}

fn tint(base: Tone, ink: Tone, percent: u16) -> Tone {
    let blend = |a: u8, b: u8| ((u16::from(a) * (100 - percent) + u16::from(b) * percent) / 100) as u8;
    let (r, g, b) = base.rgb;
    let (x, y, z) = ink.rgb;
    Tone { rgb: (blend(r, x), blend(g, y), blend(b, z)), basic: base.basic }
}

fn brightness(t: Tone) -> u32 {
    let (r, g, b) = t.rgb;
    (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114) / 1000
}

// Keep labels legible if a custom ink and the panel are almost the same
// colour. Only foreground ink is adjusted. The tab keeps the requested fill.
fn readable(ink: Tone, palette: &Palette) -> Tone {
    let base = brightness(palette.surface);
    (0..=10)
        .map(|step| tint(ink, palette.text, step * 10))
        .find(|candidate| brightness(*candidate).abs_diff(base) >= 125)
        .unwrap_or(palette.text)
}

/// The dark theme of the Jig workbench.
const DARK: Palette = Palette {
    success: tone(0x88dc99, Some(Color::Green)),
    background: tone(0x10171c, None),
    surface: tone(0x152027, None),
    raised: tone(0x1d2c34, None),
    selected: tone(0x193c3e, None),
    line: tone(0x293841, Some(Color::DarkGray)),
    line_strong: tone(0x51656e, Some(Color::DarkGray)),
    text: tone(0xeef5f6, None),
    second: tone(0xcfdee2, None),
    muted: tone(0xa0b4bd, Some(Color::DarkGray)),
    accent_fill: tone(0x79dfca, Some(Color::LightCyan)),
    on_accent: tone(0x10171c, Some(Color::Black)),
    accent_line: tone(0x79dfca, Some(Color::LightCyan)),
    ask: tone(0xffcf81, Some(Color::Yellow)),
    ask_bg: tone(0x382c1c, None),
    ask_line: tone(0x856032, Some(Color::Yellow)),
    deny: tone(0xff9f99, Some(Color::LightRed)),
    deny_bg: tone(0x41252b, None),
};

/// Its light theme. Mint on paper cannot be read, so there it is a fill only
/// and its lines are teal.
const LIGHT: Palette = Palette {
    success: tone(0x176f36, Some(Color::Green)),
    background: tone(0xf4f8f8, None),
    surface: tone(0xeaf1f2, None),
    raised: tone(0xffffff, None),
    selected: tone(0xccebe5, None),
    line: tone(0xcfdddf, Some(Color::Gray)),
    line_strong: tone(0x9fb2b7, Some(Color::DarkGray)),
    text: tone(0x10171c, None),
    second: tone(0x263c43, None),
    muted: tone(0x486069, Some(Color::DarkGray)),
    accent_fill: tone(0x79dfca, Some(Color::LightCyan)),
    on_accent: tone(0x10171c, Some(Color::Black)),
    accent_line: tone(0x116c60, Some(Color::Cyan)),
    ask: tone(0x804b08, Some(Color::Magenta)),
    ask_bg: tone(0xfff2d8, None),
    ask_line: tone(0xba8944, Some(Color::Magenta)),
    deny: tone(0x982e37, Some(Color::Red)),
    deny_bg: tone(0xffe4e6, None),
};

/// The nearest of the 256 terminal colours: the 6 by 6 by 6 cube or the
/// grey ramp, whichever is closer.
fn nearest_256((r, g, b): (u8, u8, u8)) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let level = |value: u8| (0..6usize).min_by_key(|&index| LEVELS[index].abs_diff(value)).unwrap_or(0);
    let distance = |(x, y, z): (u8, u8, u8)| {
        let square = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
        square(x, r) + square(y, g) + square(z, b)
    };
    let (ri, gi, bi) = (level(r), level(g), level(b));
    let cube = (LEVELS[ri], LEVELS[gi], LEVELS[bi]);
    let average = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let step = ((average.saturating_sub(8) + 5) / 10).min(23) as u8;
    let grey = 8 + 10 * step;
    if distance((grey, grey, grey)) < distance(cube) { 232 + step } else { (16 + 36 * ri + 6 * gi + bi) as u8 }
}

/// The colours of the screen for one terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub depth: Depth,
    pub ground: Ground,
}

impl Theme {
    /// Chooses from the environment. `NO_COLOR` and a `dumb` terminal turn
    /// colour off. `COLORTERM` and `TERM` say how many colours there are.
    /// `MUSTER_THEME=light` or `dark` sets the background, and otherwise
    /// `COLORFGBG` is read where the terminal sets it.
    pub fn detect(env: impl Fn(&str) -> Option<String>, windows: bool) -> Theme {
        let set = |name: &str| env(name).filter(|value| !value.is_empty());
        let term = set("TERM").unwrap_or_default().to_lowercase();
        let colorterm = set("COLORTERM").unwrap_or_default().to_lowercase();
        let depth = if set("NO_COLOR").is_some() || term == "dumb" {
            Depth::None
        } else if colorterm == "truecolor"
            || colorterm == "24bit"
            || term.contains("direct")
            || set("WT_SESSION").is_some()
        {
            Depth::Full
        } else if term.contains("256color") {
            Depth::Indexed
        } else if windows && term.is_empty() {
            // The console of Windows 10 and later draws 24-bit colour.
            Depth::Full
        } else {
            Depth::Sixteen
        };
        let ground = match set("MUSTER_THEME").map(|value| value.to_lowercase()).as_deref() {
            Some("light") => Ground::Light,
            Some("dark") => Ground::Dark,
            _ => {
                // "foreground;background" as colour numbers. 7 and 15 are the whites.
                let background = set("COLORFGBG")
                    .and_then(|value| value.rsplit(';').next().and_then(|last| last.parse::<u8>().ok()));
                if matches!(background, Some(7 | 15)) { Ground::Light } else { Ground::Dark }
            }
        };
        Theme { depth, ground }
    }

    fn palette(&self) -> &Palette {
        match &self.ground {
            Ground::Dark => &DARK,
            Ground::Light => &LIGHT,
            Ground::Custom(p) => p,
        }
    }

    pub(super) fn custom(self, base: &str, colours: [Option<u32>; 3]) -> Self {
        if !self.fills() || (base == "auto" && colours == [None; 3]) {
            return self;
        }
        let mut p = match base {
            "dark" => DARK,
            "light" => LIGHT,
            "black" => Palette {
                background: tone(0x090909, None),
                surface: tone(0x101010, None),
                raised: tone(0x202020, None),
                selected: tone(0x25311e, None),
                line: tone(0x293027, None),
                line_strong: tone(0x55644b, None),
                accent_fill: tone(0xb9ed78, None),
                accent_line: tone(0xb9ed78, None),
                ..DARK
            },
            _ => *self.palette(),
        };
        let [accent, warn, error] = colours;
        if let Some(rgb) = accent {
            p.accent_fill = tone(rgb, None);
            p.on_accent = if brightness(p.accent_fill) > 130 { tone(0x090909, None) } else { tone(0xffffff, None) };
            p.accent_line = readable(p.accent_fill, &p);
            p.selected = tint(p.background, p.accent_line, 22);
        }
        if let Some(rgb) = warn {
            p.ask = readable(tone(rgb, None), &p);
            p.ask_bg = tint(p.background, p.ask, 12);
            p.ask_line = tint(p.background, p.ask, 58);
        }
        if let Some(rgb) = error {
            p.deny = readable(tone(rgb, None), &p);
            p.deny_bg = tint(p.background, p.deny, 12);
        }
        Self { ground: Ground::Custom(p), ..self }
    }

    fn colour(&self, tone: Tone) -> Option<Color> {
        let (r, g, b) = tone.rgb;
        match self.depth {
            Depth::None => None,
            Depth::Sixteen => tone.basic,
            Depth::Indexed => Some(Color::Indexed(nearest_256(tone.rgb))),
            Depth::Full => Some(Color::Rgb(r, g, b)),
        }
    }

    fn fg(&self, tone: Tone) -> Style {
        self.colour(tone).map_or(Style::new(), |colour| Style::new().fg(colour))
    }

    fn on(&self, style: Style, tone: Tone) -> Style {
        self.colour(tone).map_or(style, |colour| style.bg(colour))
    }

    /// True when the terminal has enough colours for the palette's fills.
    pub fn fills(&self) -> bool {
        matches!(self.depth, Depth::Full | Depth::Indexed)
    }

    /// Text on the screen's background.
    pub fn base(&self) -> Style {
        self.on(self.fg(self.palette().text), self.palette().background)
    }

    /// Text on a panel: the sidebar, the record beside the list, a notice.
    pub fn panel(&self) -> Style {
        self.on(self.fg(self.palette().text), self.palette().surface)
    }

    /// Names and key names.
    pub fn strong(&self) -> Style {
        self.fg(self.palette().text).add_modifier(Modifier::BOLD)
    }

    pub fn second(&self) -> Style {
        self.fg(self.palette().second)
    }

    pub fn muted(&self) -> Style {
        self.fg(self.palette().muted)
    }

    /// The name of a group or of a column.
    pub fn label(&self) -> Style {
        self.fg(self.palette().muted).add_modifier(Modifier::BOLD)
    }

    /// A rule between rows.
    pub fn line(&self) -> Style {
        self.fg(self.palette().line)
    }

    /// A rule between parts of the screen, and the edge of a panel.
    pub fn line_strong(&self) -> Style {
        self.fg(self.palette().line_strong)
    }

    /// The accent as a line or a small mark: under the tab, the mark of the
    /// selected row, the nodes of a row's evidence.
    pub fn accent_line(&self) -> Style {
        self.fg(self.palette().accent_line)
    }

    /// The tab of the open row: dark text on the accent.
    pub fn tab(&self) -> Style {
        let palette = self.palette();
        match self.depth {
            Depth::None => Style::new().add_modifier(Modifier::BOLD | Modifier::REVERSED),
            _ => self.on(self.fg(palette.on_accent), palette.accent_fill).add_modifier(Modifier::BOLD),
        }
    }

    /// The selected row.
    pub fn selected(&self) -> Style {
        if self.fills() {
            self.on(self.fg(self.palette().text), self.palette().selected).add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    }

    /// The box that holds a count.
    pub fn count(&self) -> Style {
        self.on(self.fg(self.palette().muted), self.palette().raised)
    }

    /// The box of a count of rows that need the user.
    pub fn count_ask(&self) -> Style {
        self.on(self.fg(self.palette().ask), self.palette().raised)
    }

    /// A word that says the user narrowed what is shown: amber, on the amber
    /// fill where the terminal can fill it.
    pub fn badge(&self) -> Style {
        let style = self.ask().add_modifier(Modifier::BOLD);
        if self.fills() { self.on(style, self.palette().ask_bg) } else { style }
    }

    /// A completed and verified action.
    pub fn success(&self) -> Style {
        self.fg(self.palette().success)
    }

    pub fn ask(&self) -> Style {
        self.fg(self.palette().ask)
    }

    /// Text that says something failed.
    pub fn deny(&self) -> Style {
        self.fg(self.palette().deny)
    }

    /// A status word. A normal state is plain. Only a state that needs the
    /// user or failed has a colour.
    pub fn status(&self, word: StatusWord) -> Style {
        match word {
            StatusWord::Current => self.second(),
            StatusWord::NoVersion => self.muted(),
            StatusWord::Broken => self.deny(),
            StatusWord::UpdateAvailable | StatusWord::NotChecked | StatusWord::CannotTell => self.ask(),
        }
    }

    /// Reserve a filled status for failures so repeated updates stay readable.
    pub fn chip(&self, word: StatusWord) -> Option<Style> {
        (self.fills() && word == StatusWord::Broken).then(|| self.on(self.deny(), self.palette().deny_bg))
    }

    /// The dashed edge of a gate.
    pub fn gate_line(&self) -> Style {
        self.fg(self.palette().ask_line)
    }

    /// A reading that stopped, on the line of a row's evidence.
    pub fn stopped(&self, failed: bool) -> Style {
        let palette = self.palette();
        if failed { self.on(self.deny(), palette.deny_bg) } else { self.on(self.ask(), palette.ask_bg) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_colours_to_the_nearest_of_256() {
        assert_eq!(nearest_256((0, 0, 0)), 16);
        assert_eq!(nearest_256((255, 255, 255)), 231);
        assert_eq!(nearest_256((255, 0, 0)), 196);
        // The near-black background is closer to the grey ramp than to the cube.
        assert_eq!(nearest_256((0x10, 0x17, 0x1c)), 233);
        // The accent is a mint of the cube.
        assert_eq!(nearest_256((0x79, 0xdf, 0xca)), 16 + 36 * 2 + 6 * 4 + 4);
    }
}
