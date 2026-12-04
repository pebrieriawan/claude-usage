//! Model colours.
//!
//! The colour follows the model family. Among the models shown, the newest
//! version of a family gets the full colour; older versions are mixed with the card colour (60 %, then
//! 38 %), so they read as the same family but quieter.

use crate::format;
use std::collections::BTreeSet;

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

/// Family colours. Which shade a model gets depends on what it is shown with
/// (`shades`).
#[derive(Debug, Default)]
pub struct Palette {
    /// Families without their own colour, in order of first use.
    spare: Vec<String>,
}

fn family_and_version(id: &str) -> (String, Vec<u32>) {
    match format::parse_model(id) {
        Some(m) => (m.family, m.version),
        None => (id.to_string(), Vec::new()),
    }
}

impl Palette {
    /// `models`: every model id known, in order of first use (new families
    /// take the spare colours in that order). Built from all days, not one
    /// range, so a family keeps its colour when the range changes.
    pub fn new<'a>(models: impl IntoIterator<Item = &'a str>) -> Palette {
        let mut spare: Vec<String> = Vec::new();
        for id in models {
            let (family, _) = family_and_version(id);
            if !FAMILIES.iter().any(|(f, _)| *f == family) && !spare.contains(&family) {
                spare.push(family);
            }
        }
        Palette { spare }
    }

    fn family(&self, family: &str) -> ThemeColor {
        match FAMILIES.iter().find(|(f, _)| *f == family) {
            Some((_, c)) => *c,
            None => {
                let i = self.spare.iter().position(|f| f == family).unwrap_or(0);
                SPARE[i % SPARE.len()]
            }
        }
    }

    /// Full colour of a model's family.
    pub fn full(&self, id: &str) -> ThemeColor {
        self.family(&family_and_version(id).0)
    }

    /// Colours of models shown together, in the same order. The newest version
    /// of a family among them gets the full colour, so two versions never look
    /// the same (the list shows 3 models, as many as there are shades).
    pub fn shades(&self, shown: &[&str]) -> Vec<ThemeColor> {
        let shown: Vec<_> = shown.iter().map(|id| family_and_version(id)).collect();
        shown
            .iter()
            .map(|(family, version)| {
                // Distinct newer versions in the same family.
                let newer: BTreeSet<&Vec<u32>> = shown
                    .iter()
                    .filter(|(f, v)| f == family && v > version)
                    .map(|(_, v)| v)
                    .collect();
                let shade = SHADES[newer.len().min(SHADES.len() - 1)];
                let base = self.family(family);
                ThemeColor {
                    light: mix(base.light, CARD.light, shade),
                    dark: mix(base.dark, CARD.dark, shade),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPUS: Rgb = [0xD9, 0x77, 0x57];

    fn light(p: &Palette, shown: &[&str]) -> Vec<Rgb> {
        p.shades(shown).iter().map(|c| c.light).collect()
    }

    #[test]
    fn families_and_older_versions() {
        let p = Palette::default();
        let c = p.shades(&["claude-opus-5", "claude-opus-5-5", "claude-opus-4-5"]);
        assert_eq!((c[1].light, c[1].dark), (OPUS, [0xE8, 0x90, 0x6F]));
        // One version older: 60 % of the colour over the card; two: 38 %.
        assert_eq!(c[0].light, mix(OPUS, CARD.light, 0.6));
        assert_eq!(c[2].dark, mix([0xE8, 0x90, 0x6F], CARD.dark, 0.38));
        let c = p.shades(&["claude-sonnet-5", "claude-fable-5-2", "claude-haiku-6"]);
        assert_eq!(c[0].light, [0x7C, 0x6C, 0xF0]);
        assert_eq!(c[1].dark, [0x4C, 0xC3, 0xB5]);
        assert_eq!(c[2].light, [0xD6, 0x40, 0x9F]);
    }

    #[test]
    fn shades_count_only_the_models_shown() {
        // Opus 5.6 and 5.5 are in the data, but not in the list.
        let p = Palette::new([
            "claude-opus-5-6",
            "claude-opus-5-5",
            "claude-opus-5",
            "claude-opus-4-5",
            "claude-sonnet-5",
        ]);
        assert_eq!(
            light(&p, &["claude-opus-5", "claude-opus-4-5", "claude-sonnet-5"]),
            [OPUS, mix(OPUS, CARD.light, 0.6), [0x7C, 0x6C, 0xF0]]
        );
    }

    #[test]
    fn new_families_take_spare_colours_in_order() {
        let p = Palette::new([
            "claude-lyric-1",
            "claude-opus-5",
            "claude-verse-2",
            "claude-lyric-2",
        ]);
        // The spare colour does not depend on what is shown.
        assert_eq!(light(&p, &["claude-verse-2"]), [SPARE[1].light]);
        assert_eq!(
            light(&p, &["claude-lyric-1", "claude-lyric-2"]),
            [mix(SPARE[0].light, CARD.light, 0.6), SPARE[0].light]
        );
        assert_eq!(p.full("claude-lyric-1"), SPARE[0]);
        assert_eq!(p.full("unknown"), SPARE[0]);
    }
}
