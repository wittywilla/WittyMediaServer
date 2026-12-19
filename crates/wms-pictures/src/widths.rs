// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

/// The widths a picture can be asked for, in pixels along the longer side. A fixed list keeps the cache from
/// filling with a copy for every width someone could type.
pub const THUMB_WIDTHS: [u32; 7] = [160, 320, 480, 640, 1280, 1920, 2560];

/// The widest copy there is. A wider ask gets this one, never the original.
pub const MAX_WIDTH: u32 = 2560;

/// Which way an in-between width goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    /// To the largest listed width that is no bigger than the ask, so a small device never gets more than it asked
    /// for (the 0.10 design). Below the smallest, the smallest.
    Down,
    /// To the smallest listed width that covers the ask (the 0.9 server's way).
    Up,
}

/// Puts a width on the list. Zero, or anything wider than the widest, is the widest for [`Rounding::Up`] and
/// the widest for [`Rounding::Down`] too: an ask beyond the list gets the widest copy.
pub fn snap_width(width: u32, rounding: Rounding) -> u32 {
    match rounding {
        Rounding::Up => THUMB_WIDTHS.iter().copied().find(|&t| width <= t).unwrap_or(MAX_WIDTH),
        Rounding::Down => THUMB_WIDTHS.iter().rev().copied().find(|&t| t <= width).unwrap_or(THUMB_WIDTHS[0]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_up_as_the_old_server_did() {
        for (ask, want) in [(1, 160), (160, 160), (161, 320), (640, 640), (641, 1280), (2560, 2560), (3840, 2560)] {
            assert_eq!(snap_width(ask, Rounding::Up), want, "ask {ask}");
        }
    }

    #[test]
    fn rounds_down_for_the_new_design() {
        for (ask, want) in [(1, 160), (159, 160), (160, 160), (319, 160), (700, 640), (2559, 1920), (3840, 2560)] {
            assert_eq!(snap_width(ask, Rounding::Down), want, "ask {ask}");
        }
    }
}
