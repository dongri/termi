//! Built-in color themes.

use alacritty_terminal::vte::ansi::{NamedColor, Rgb};

use crate::config::{Config, ThemeChoice};

pub struct Theme {
    pub background: Rgb,
    pub foreground: Rgb,
    /// Cursor and active-pane border.
    pub accent: Rgb,
    /// Background of selected text.
    pub selection: Rgb,
    /// Lines between panes.
    pub divider: Rgb,
    /// Secondary text (inactive tabs, the `zoom` note).
    pub muted: Rgb,
    /// Background of the active tab.
    pub tab_active: Rgb,
    /// Title of the active tab.
    pub tab_active_text: Rgb,
    /// Background of the highlighted row of an overlay.
    pub overlay_selected: Rgb,
    /// Background of text that matches the search.
    pub search_match: Rgb,
    /// Background of the match the search is at.
    pub search_current: Rgb,
    /// Text of the match the search is at.
    pub search_current_text: Rgb,
    /// ANSI colors 0-7 followed by their bright variants 8-15.
    pub ansi: [Rgb; 16],
}

const fn rgb(hex: u32) -> Rgb {
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

pub const TERMI_DARK: Theme = Theme {
    background: rgb(0x16181D),
    foreground: rgb(0xF0F0F0),
    accent: rgb(0x5DCAA5),
    selection: rgb(0x3A5A4E),
    divider: rgb(0x31343A),
    muted: rgb(0x878787),
    tab_active: rgb(0x2C2F35),
    tab_active_text: rgb(0xF7F7F7),
    overlay_selected: rgb(0x36393F),
    search_match: rgb(0x5A4A1A),
    search_current: rgb(0xE8B95A),
    search_current_text: rgb(0x16181D),
    ansi: [
        rgb(0x2C2F35),
        rgb(0xE5736B),
        rgb(0x97C459),
        rgb(0xE8B95A),
        rgb(0x6FA8E8),
        rgb(0xC38FE0),
        rgb(0x5DCAA5),
        rgb(0xF0F0F0),
        rgb(0x565A62),
        rgb(0xF09590),
        rgb(0xB4DB82),
        rgb(0xF2CE85),
        rgb(0x96C2F2),
        rgb(0xD7B0EE),
        rgb(0x8FDDC2),
        rgb(0xFFFFFF),
    ],
};

pub const TERMI_LIGHT: Theme = Theme {
    background: rgb(0xFAFAF8),
    foreground: rgb(0x2C2C2C),
    accent: rgb(0x0F6E56),
    selection: rgb(0xCDEBDF),
    divider: rgb(0xE2E2DE),
    muted: rgb(0x7A7A7A),
    tab_active: rgb(0xECECE8),
    tab_active_text: rgb(0x2C2C2C),
    overlay_selected: rgb(0xDFDFDA),
    search_match: rgb(0xF5E6B8),
    search_current: rgb(0xE8B95A),
    search_current_text: rgb(0x2C2C2C),
    ansi: [
        rgb(0x2C2C2C),
        rgb(0xC0392B),
        rgb(0x3B6D11),
        rgb(0x8A5A00),
        rgb(0x185FA5),
        rgb(0x7B3FA0),
        rgb(0x0F6E56),
        rgb(0xD1D1D1),
        rgb(0x5E5E5E),
        rgb(0xE5736B),
        rgb(0x639922),
        rgb(0xBA7517),
        rgb(0x378ADD),
        rgb(0xA066C8),
        rgb(0x1D9E75),
        rgb(0xEFEFEF),
    ],
};

/// The theme the settings ask for, with the background color they give it.
/// `dark` is what the OS is set to, for `Auto`.
pub fn choose(config: &Config, dark: bool) -> Theme {
    let dark = match config.theme {
        ThemeChoice::Dark => true,
        ThemeChoice::Light => false,
        ThemeChoice::Auto => dark,
    };
    if dark {
        Theme {
            background: config.background_dark,
            ..TERMI_DARK
        }
    } else {
        Theme {
            background: config.background_light,
            ..TERMI_LIGHT
        }
    }
}

/// Mix `a` toward `b` by `t` (0.0 = `a`, 1.0 = `b`).
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Rgb {
        r: lerp(a.r, b.r),
        g: lerp(a.g, b.g),
        b: lerp(a.b, b.b),
    }
}

impl Theme {
    /// How far dim (SGR 2) text is faded toward the background.
    const DIM: f32 = 0.4;

    pub fn named(&self, color: NamedColor) -> Rgb {
        let index = color as usize;
        match color {
            NamedColor::Foreground | NamedColor::BrightForeground => self.foreground,
            NamedColor::Background => self.background,
            NamedColor::Cursor => self.accent,
            NamedColor::DimForeground => mix(self.foreground, self.background, Self::DIM),
            _ if index < 16 => self.ansi[index],
            // DimBlack..=DimWhite follow each other in the same order as Black..=White.
            _ => {
                let base = self.ansi[index - NamedColor::DimBlack as usize];
                mix(base, self.background, Self::DIM)
            }
        }
    }

    /// Color for an index into `alacritty_terminal`'s color table: the 256-color
    /// palette followed by the named colors (foreground, background, cursor, ...).
    pub fn color(&self, index: usize) -> Rgb {
        match u8::try_from(index) {
            Ok(index) => self.indexed(index),
            Err(_) if index == NamedColor::Background as usize => self.background,
            Err(_) if index == NamedColor::Cursor as usize => self.accent,
            Err(_) => self.foreground,
        }
    }

    /// Color for an entry of the 256-color palette.
    pub fn indexed(&self, index: u8) -> Rgb {
        match index {
            0..=15 => self.ansi[usize::from(index)],
            16..=231 => {
                let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
                let n = index - 16;
                Rgb {
                    r: level(n / 36),
                    g: level(n / 6 % 6),
                    b: level(n % 6),
                }
            }
            232..=255 => {
                let gray = 8 + 10 * (index - 232);
                Rgb {
                    r: gray,
                    g: gray,
                    b: gray,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_256() {
        let theme = &TERMI_DARK;
        assert_eq!(theme.indexed(1), theme.ansi[1]);
        assert_eq!(theme.indexed(16), Rgb { r: 0, g: 0, b: 0 });
        assert_eq!(theme.indexed(196), Rgb { r: 255, g: 0, b: 0 });
        assert_eq!(
            theme.indexed(231),
            Rgb {
                r: 255,
                g: 255,
                b: 255
            }
        );
        assert_eq!(theme.indexed(232), Rgb { r: 8, g: 8, b: 8 });
        assert_eq!(
            theme.indexed(255),
            Rgb {
                r: 238,
                g: 238,
                b: 238
            }
        );
    }

    #[test]
    fn auto_follows_the_system_and_a_named_theme_does_not() {
        let background = |theme, dark| {
            let config = Config {
                theme,
                ..Config::default()
            };
            choose(&config, dark).background
        };
        assert_eq!(background(ThemeChoice::Auto, true), TERMI_DARK.background);
        assert_eq!(background(ThemeChoice::Auto, false), TERMI_LIGHT.background);
        assert_eq!(background(ThemeChoice::Dark, false), TERMI_DARK.background);
        assert_eq!(background(ThemeChoice::Light, true), TERMI_LIGHT.background);
    }

    #[test]
    fn each_theme_takes_its_own_background_from_the_settings() {
        let config = Config {
            background_dark: rgb(0x000000),
            background_light: rgb(0xFFFFFF),
            ..Config::default()
        };
        let dark = choose(&config, true);
        assert_eq!(dark.background, rgb(0x000000));
        assert_eq!(dark.named(NamedColor::Background), rgb(0x000000));
        assert_eq!(dark.foreground, TERMI_DARK.foreground);
        assert_eq!(choose(&config, false).background, rgb(0xFFFFFF));
    }

    #[test]
    fn named_colors() {
        let theme = &TERMI_DARK;
        assert_eq!(theme.named(NamedColor::Red), theme.ansi[1]);
        assert_eq!(theme.named(NamedColor::BrightWhite), theme.ansi[15]);
        assert_eq!(theme.named(NamedColor::Background), theme.background);
        // Dim colors sit between the base color and the background.
        let dim = theme.named(NamedColor::DimWhite);
        assert!(dim.r < theme.ansi[7].r && dim.r > theme.background.r);
    }
}
