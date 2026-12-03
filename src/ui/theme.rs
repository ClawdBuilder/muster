//! Colours: the palette of `docs/design-reference.md` and its fallbacks.
//!
//! The palette is used as it is on a terminal with 24-bit colour, mapped to
//! the nearest of 256 colours where that is all there is, and replaced by the
//! terminal's own named colours on a 16-colour terminal. With `NO_COLOR` set
//! nothing is coloured: selection and headings use bold and reverse video.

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
}

/// One colour of the palette: its 24-bit value, and the named colour that
/// stands in for it on a 16-colour terminal (none leaves the terminal's own).
#[derive(Clone, Copy)]
struct Tone {
    rgb: (u8, u8, u8),
    basic: Option<Color>,
}

const fn tone(rgb: u32, basic: Option<Color>) -> Tone {
    Tone { rgb: ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8), basic }
}

struct Palette {
    background: Tone,
    surface: Tone,
    line: Tone,
    text: Tone,
    second: Tone,
    muted: Tone,
    /// The accent as a text colour.
    accent: Tone,
    /// The accent as a fill, and the text that goes on it.
    accent_fill: Tone,
    on_accent: Tone,
    selected: Tone,
    ask: Tone,
    deny: Tone,
    allow: Tone,
    info: Tone,
}

/// The dark theme, as measured from the Jig workbench stylesheet.
const DARK: Palette = Palette {
    background: tone(0x131311, None),
    surface: tone(0x1b1b18, None),
    line: tone(0x4a4a43, Some(Color::DarkGray)),
    text: tone(0xf0efe9, None),
    second: tone(0xd9d8d0, None),
    muted: tone(0x9e9d95, Some(Color::DarkGray)),
    accent: tone(0xe6f438, Some(Color::Yellow)),
    accent_fill: tone(0xe6f438, Some(Color::Yellow)),
    on_accent: tone(0x131311, Some(Color::Black)),
    selected: tone(0x23241b, None),
    ask: tone(0xf2dc6d, Some(Color::Yellow)),
    deny: tone(0xf49c92, Some(Color::Red)),
    allow: tone(0x8fe3a8, Some(Color::Green)),
    info: tone(0xd9d8d0, Some(Color::Cyan)),
};

/// The light theme. The stylesheet gives its background, text and accent
/// text. The other values are chosen here to keep the same contrast steps.
const LIGHT: Palette = Palette {
    background: tone(0xefefe9, None),
    surface: tone(0xe5e5dd, None),
    line: tone(0xa9a89f, Some(Color::DarkGray)),
    text: tone(0x131311, None),
    second: tone(0x3a3a35, None),
    muted: tone(0x6a6962, Some(Color::DarkGray)),
    accent: tone(0x4f5500, Some(Color::Blue)),
    accent_fill: tone(0xe6f438, Some(Color::Blue)),
    on_accent: tone(0x131311, Some(Color::White)),
    selected: tone(0xdcdeca, None),
    ask: tone(0x7a5a00, Some(Color::Magenta)),
    deny: tone(0xa32a1e, Some(Color::Red)),
    allow: tone(0x1d6b36, Some(Color::Green)),
    info: tone(0x3a3a35, Some(Color::Cyan)),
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

    fn palette(&self) -> &'static Palette {
        match self.ground {
            Ground::Dark => &DARK,
            Ground::Light => &LIGHT,
        }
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
    fn fills(&self) -> bool {
        matches!(self.depth, Depth::Full | Depth::Indexed)
    }

    /// Text on the screen's background.
    pub fn base(&self) -> Style {
        self.on(self.fg(self.palette().text), self.palette().background)
    }

    /// Text on a raised panel.
    pub fn surface(&self) -> Style {
        self.on(self.fg(self.palette().text), self.palette().surface)
    }

    pub fn second(&self) -> Style {
        self.fg(self.palette().second)
    }

    pub fn muted(&self) -> Style {
        self.fg(self.palette().muted)
    }

    pub fn line(&self) -> Style {
        self.fg(self.palette().line)
    }

    pub fn heading(&self) -> Style {
        self.fg(self.palette().second).add_modifier(Modifier::BOLD)
    }

    /// The accent as text: titles and the selection mark.
    pub fn accent(&self) -> Style {
        self.fg(self.palette().accent).add_modifier(Modifier::BOLD)
    }

    /// The thin accent line under the label tab, and key names.
    pub fn rule(&self) -> Style {
        self.fg(self.palette().accent)
    }

    /// The label tab: dark text on the accent.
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

    /// A status word: fine, needs you, refused, or neither.
    pub fn status(&self, word: StatusWord) -> Style {
        let palette = self.palette();
        match word {
            StatusWord::Current => self.fg(palette.allow),
            StatusWord::UpdateAvailable => self.fg(palette.ask),
            StatusWord::Broken => self.fg(palette.deny),
            StatusWord::NotChecked | StatusWord::CannotTell => self.fg(palette.info),
            StatusWord::NoVersion => self.fg(palette.muted),
        }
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
        assert_eq!(nearest_256((0x13, 0x13, 0x11)), 233);
        // The accent is a yellow-green of the cube.
        assert_eq!(nearest_256((0xe6, 0xf4, 0x38)), 16 + 36 * 4 + 6 * 5 + 1);
    }
}
