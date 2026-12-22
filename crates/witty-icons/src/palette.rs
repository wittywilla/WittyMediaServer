// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The family's colours, read from the design tokens (`themes/*/theme.json`, written by `scripts/design-tokens.py` from
//! the CSS), so the icons change when the house theme does.

use crate::art::{Colour, mix};

const DEFAULT_THEME: &str = include_str!("../../../themes/default/theme.json");
const LIGHT_THEME: &str = include_str!("../../../themes/light/theme.json");
const MIDNIGHT_THEME: &str = include_str!("../../../themes/midnight/theme.json");

/// The family's colours.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette {
    /// The house theme's background.
    pub night: Colour,
    /// Its raised surface.
    pub slate: Colour,
    /// The surface above that.
    pub raised: Colour,
    /// Violet.
    pub accent: Colour,
    /// The accent as text: lighter violet.
    pub accent_lite: Colour,
    /// "ok".
    pub mint: Colour,
    /// "warn".
    pub amber: Colour,
    /// "danger".
    pub coral: Colour,
    /// The Midnight theme's accent text.
    pub sky: Colour,
    /// The light theme's background, for light-mode pictures.
    pub paper: Colour,
    /// The house theme's text.
    pub text: Colour,
}

fn theme_colour(theme: &str, name: &str) -> Colour {
    let v: serde_json::Value = serde_json::from_str(theme).unwrap_or_default();
    Colour::hex(v["colors"][name].as_str().unwrap_or("#000000"))
}

impl Palette {
    /// The palette from the built-in themes.
    pub(crate) fn house() -> Palette {
        let d = |n: &str| theme_colour(DEFAULT_THEME, n);
        Palette {
            night: d("bg"),
            slate: d("bg3"),
            raised: d("bg4"),
            accent: d("accent"),
            // The name's own violet, which stays put when the accent as text moves.
            accent_lite: d("brandAccent"),
            mint: d("ok"),
            amber: d("warn"),
            coral: d("danger"),
            sky: theme_colour(MIDNIGHT_THEME, "accentText"),
            paper: theme_colour(LIGHT_THEME, "bg"),
            text: d("fg"),
        }
    }

    /// The dark of every tile, and of the cuts in the marks.
    pub(crate) fn tile_colour(&self) -> Colour {
        mix(self.night, self.slate, 0.45)
    }
}
