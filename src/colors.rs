//! Model colours.
//!
//! The colour follows the model family. The newest version of a family gets
//! the full colour; older versions are mixed with the card colour (60 %, then
//! 38 %), so they read as the same family but quieter.

use crate::format;
use std::collections::HashMap;

/// `[r, g, b]`.
pub type Rgb = [u8; 3];

/// One colour per theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColor {
    pub light: Rgb,
    pub dark: Rgb,
}

/// Card background: older versions fade towards it.
const CARD: ThemeColor = ThemeColor {
    light: [0xF7, 0xF7, 0xF5],
    dark: [0x23, 0x23, 0x26],
};

const FAMILIES: [(&str, ThemeColor); 4] = [
    (
        "Opus",
        ThemeColor {
            light: [0xD9, 0x77, 0x57],
            dark: [0xE8, 0x90, 0x6F],
        },
    ),
    (
        "Sonnet",
        ThemeColor {
            light: [0x7C, 0x6C, 0xF0],
            dark: [0xA7, 0x9B, 0xFA],
        },
    ),
    (
        "Haiku",
        ThemeColor {
            light: [0xD6, 0x40, 0x9F],
            dark: [0xF4, 0x72, 0xB6],
        },
    ),
    (
        "Fable",
        ThemeColor {
            light: [0x1F, 0x9E, 0x8F],
            dark: [0x4C, 0xC3, 0xB5],
        },
    ),
];

/// For families not listed above, in order of first use.
const SPARE: [ThemeColor; 2] = [
    ThemeColor {
        light: [0x5B, 0x6C, 0xE0],
        dark: [0x8B, 0x96, 0xF0],
    },
    ThemeColor {
        light: [0x8A, 0x8A, 0x3D],
        dark: [0xB5, 0xB5, 0x6A],
    },
];

/// Strength of the family colour by age: newest, one version older, older still.
const SHADES: [f32; 3] = [1.0, 0.6, 0.38];

fn mix(c: Rgb, base: Rgb, amount: f32) -> Rgb {
    let mut out = [0; 3];
    for i in 0..3 {
        out[i] = (c[i] as f32 * amount + base[i] as f32 * (1.0 - amount)).round() as u8;
    }
    out
}

/// Colours for every model id in use.
#[derive(Debug, Default)]
pub struct Palette {
    colors: HashMap<String, ThemeColor>,
}

impl Palette {
    /// `models`: every model id known, in order of first use (new families
    /// take the spare colours in that order). Built from all days, not one
    /// range, so a model keeps its colour when the range changes.
    pub fn new<'a>(models: impl IntoIterator<Item = &'a str>) -> Palette {
        // (id, family, version) in order of first use, without repeats.
        let mut seen: Vec<(String, String, Vec<u32>)> = Vec::new();
        for id in models {
            if seen.iter().any(|(s, _, _)| s == id) {
                continue;
            }
            let (family, version) = match format::parse_model(id) {
                Some(m) => (m.family, m.version),
                None => (id.to_string(), Vec::new()),
            };
            seen.push((id.to_string(), family, version));
        }

        let mut spare: Vec<String> = Vec::new();
        let mut colors = HashMap::new();
        for (id, family, version) in &seen {
            let base = match FAMILIES.iter().find(|(f, _)| f == family) {
                Some((_, c)) => *c,
                None => {
                    let i = spare.iter().position(|f| f == family).unwrap_or_else(|| {
                        spare.push(family.clone());
                        spare.len() - 1
                    });
                    SPARE[i % SPARE.len()]
                }
            };
            // Distinct newer versions in the same family.
            let mut newer: Vec<&Vec<u32>> = seen
                .iter()
                .filter(|(_, f, v)| f == family && v > version)
                .map(|(_, _, v)| v)
                .collect();
            newer.sort();
            newer.dedup();
            let shade = SHADES[newer.len().min(SHADES.len() - 1)];
            colors.insert(
                id.clone(),
                ThemeColor {
                    light: mix(base.light, CARD.light, shade),
                    dark: mix(base.dark, CARD.dark, shade),
                },
            );
        }
        Palette { colors }
    }

    /// Colour of a model id; unknown ids get the first spare colour.
    pub fn get(&self, id: &str) -> ThemeColor {
        self.colors.get(id).copied().unwrap_or(SPARE[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_and_older_versions() {
        let p = Palette::new([
            "claude-opus-5",
            "claude-opus-5-5",
            "claude-sonnet-5",
            "claude-opus-4-5",
            "claude-fable-5-2",
            "claude-opus-5-5[1m]",
        ]);
        let opus = p.get("claude-opus-5-5");
        assert_eq!(opus.light, [0xD9, 0x77, 0x57]);
        assert_eq!(opus.dark, [0xE8, 0x90, 0x6F]);
        // Same version, other id: same colour.
        assert_eq!(p.get("claude-opus-5-5[1m]"), opus);
        // One version older: 60 % of the colour over the card.
        assert_eq!(
            p.get("claude-opus-5").light,
            mix([0xD9, 0x77, 0x57], CARD.light, 0.6)
        );
        // Two older: 38 %.
        assert_eq!(
            p.get("claude-opus-4-5").dark,
            mix([0xE8, 0x90, 0x6F], CARD.dark, 0.38)
        );
        assert_eq!(p.get("claude-sonnet-5").light, [0x7C, 0x6C, 0xF0]);
        assert_eq!(p.get("claude-fable-5-2").dark, [0x4C, 0xC3, 0xB5]);
    }

    #[test]
    fn new_families_take_spare_colours_in_order() {
        let p = Palette::new([
            "claude-lyric-1",
            "claude-opus-5",
            "claude-verse-2",
            "claude-lyric-2",
        ]);
        assert_eq!(p.get("claude-lyric-2").light, SPARE[0].light);
        assert_eq!(
            p.get("claude-lyric-1").light,
            mix(SPARE[0].light, CARD.light, 0.6)
        );
        assert_eq!(p.get("claude-verse-2").light, SPARE[1].light);
        assert_eq!(p.get("unknown"), SPARE[0]);
    }
}
