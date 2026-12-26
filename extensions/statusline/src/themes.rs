//! Named palettes supply tonal surfaces and per-role colors for badges and plain text.

mod tonal;

/// What a segment shows, which picks its color in a theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Path,
    Git,
    Model,
    Thinking,
    Session,
    Tokens,
    Cache,
    Cost,
    ContextOk,
    ContextWarn,
    ContextHigh,
    Time,
    Meta,
    State,
}

const ROLES: usize = 14;

mod descriptions;
pub(crate) use descriptions::description;
mod palettes;
use palettes::THEMES;

/// The theme names, for docs and error messages.
pub fn theme_names() -> impl Iterator<Item = &'static str> {
    THEMES.iter().map(|(name, ..)| *name)
}

/// A theme's colors; `None` for an unknown name (the `terminal` theme uses pi's theme tokens).
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    colors: [[u8; 3]; ROLES],
    base: [u8; 3],
    raised: [u8; 3],
}

impl Palette {
    pub fn named(name: &str) -> Option<Self> {
        let (_, [base, raised], hex) = THEMES.iter().find(|(theme, ..)| *theme == name)?;
        let mut colors = [[0; 3]; ROLES];
        for (slot, value) in colors.iter_mut().zip(hex) {
            *slot = parse_hex(value)?;
        }
        Some(Self {
            colors,
            base: parse_hex(base)?,
            raised: parse_hex(raised)?,
        })
    }

    pub fn rgb(&self, role: Role) -> [u8; 3] {
        self.colors[role as usize]
    }
}

/// `#rrggbb` as bytes.
pub fn parse_hex(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#').filter(|hex| hex.len() == 6)?;
    let channel = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// A badge color: `#rrggbb` or `#rgb`. Theme and segment `color` values keep accepting `#rrggbb` only.
pub fn parse_badge_hex(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 3 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return parse_hex(value);
    }
    let channel = |at: usize| u8::from_str_radix(&hex[at..=at].repeat(2), 16).ok();
    Some([channel(0)?, channel(1)?, channel(2)?])
}

mod contrast;
pub use contrast::ink_for;
pub(crate) use contrast::text_color;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::ColorMode;

    fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
        let (x, y) = (contrast::luminance(a), contrast::luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn palette_text_contrasts_with_both_appearances() {
        for name in theme_names() {
            for rgb in Palette::named(name).unwrap().colors {
                for (light, background) in [(false, [27; 3]), (true, [245; 3])] {
                    for mode in [ColorMode::Truecolor, ColorMode::Ansi256] {
                        let adjusted = text_color(rgb, light, mode);
                        assert!(
                            contrast(mode.displayed(adjusted), background) >= 4.5,
                            "{name} {mode:?}: {adjusted:?}"
                        );
                        if contrast(mode.displayed(rgb), background) >= 4.5 {
                            assert_eq!(adjusted, rgb);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn context_states_stay_distinct_in_every_palette() {
        for name in theme_names() {
            let palette = Palette::named(name).expect("built-in palette");
            let states = [Role::ContextOk, Role::ContextWarn, Role::ContextHigh]
                .map(|role| palette.rgb(role));
            assert!(
                states[0] != states[1] && states[1] != states[2] && states[0] != states[2],
                "{name}"
            );
        }
    }

    #[test]
    fn tonal_surfaces_keep_the_accent_and_alerts_distinct() {
        use super::contrast::ink_in;
        use Role::*;
        for name in theme_names() {
            let palette = Palette::named(name).unwrap();
            for mode in [ColorMode::Truecolor, ColorMode::Ansi256] {
                let fill = |role| mode.displayed(palette.fill(role, false));
                for role in [Path, Git, Thinking, ContextOk, Cost, Tokens, Cache] {
                    let bg = fill(role);
                    let ink = mode.displayed(ink_in(bg, mode));
                    assert!(contrast(bg, ink) >= 4.5, "{name} {mode:?} {role:?}");
                    assert_ne!(bg, fill(Model), "{name} {mode:?} {role:?}");
                    for light in [true, false] {
                        let fg = mode.displayed(palette.text(role, false, light, mode));
                        let surface = if light { [245; 3] } else { [27; 3] };
                        assert!(contrast(fg, surface) >= 4.5, "{name} {mode:?} {role:?}");
                    }
                }
                for (a, b) in [
                    (Path, Git),
                    (ContextOk, Cost),
                    (ContextOk, ContextWarn),
                    (ContextOk, ContextHigh),
                    (Tokens, Cache),
                ] {
                    assert_ne!(fill(a), fill(b), "{name} {mode:?}: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn neighboring_badges_have_distinct_fills() {
        for name in theme_names() {
            let palette = Palette::named(name).unwrap();
            for (a, b) in [
                (Role::Path, Role::Git),
                (Role::Model, Role::Thinking),
                (Role::ContextOk, Role::Cost),
                (Role::ContextWarn, Role::Cost),
                (Role::ContextHigh, Role::Cost),
                (Role::Tokens, Role::Cache),
                (Role::Cost, Role::Time),
            ] {
                for mode in [ColorMode::Truecolor, ColorMode::Ansi256] {
                    assert_ne!(
                        mode.displayed(palette.rgb(a)),
                        mode.displayed(palette.rgb(b)),
                        "{name} {mode:?}: {a:?} and {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn badge_hex_accepts_short_and_long_forms_only() {
        assert_eq!(parse_badge_hex("#f80"), Some([0xFF, 0x88, 0x00]));
        assert_eq!(parse_badge_hex("#FF8800"), Some([0xFF, 0x88, 0x00]));
        for invalid in ["#ff", "#ffff", "f80", "#gg0", "#ff88001", "#\u{1b}[31m"] {
            assert_eq!(parse_badge_hex(invalid), None, "{invalid}");
        }
        assert_eq!(parse_hex("#f80"), None);
    }

    #[test]
    fn palettes_keep_chip_ink_readable_for_every_role() {
        for name in theme_names() {
            let palette = Palette::named(name).expect("built-in palette");
            for (role, rgb) in palette.colors.into_iter().enumerate() {
                for mode in [ColorMode::Truecolor, ColorMode::Ansi256] {
                    let ratio = contrast(
                        mode.displayed(contrast::ink_in(rgb, mode)),
                        mode.displayed(rgb),
                    );
                    assert!(ratio >= 4.5, "{name} role {role} {mode:?}: {ratio}");
                }
            }
        }
    }
}
