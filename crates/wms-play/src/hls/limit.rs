// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How many conversions run at once, when nobody said (LIB2-035). A tiny or small computer takes one or two, whatever they
//! are of. A larger one takes as many as its processors, memory and graphics chip carry, and counts each by its size.

use wms_media::hw::{Class, Machine};

/// What never needs more than the usual: a computer above the small classes always takes this many.
const LEAST: usize = 4;
/// And never more than this many, however large.
const MOST: usize = 16;

/// What a conversion is of, for how much of the computer it takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Load {
    /// The source's lines; 0 when that isn't known.
    pub lines: u32,
    /// HDR is mapped on the way.
    pub tone_map: bool,
    /// A still picture, sound alone or a copied picture.
    pub light: bool,
    /// The most jobs at once of the chip that encodes it (`usize::MAX` when the chip says none); None on the processor.
    pub chip: Option<usize>,
}

impl Load {
    /// In halves of one HD conversion: a still or standard definition 1, HD 2, above HD 4, and 2 more to map HDR.
    pub(crate) fn halves(self) -> usize {
        let size = match self.lines {
            _ if self.light => return 1,
            1..=576 => 1,
            0 | 577..=1200 => 2,
            _ => 4,
        };
        size + if self.tone_map { 2 } else { 0 }
    }
}

/// How many HD conversions `machine` carries at once, when `load`'s chip is the one that encodes.
pub fn places(machine: &Machine, chip: Option<usize>) -> usize {
    match machine.class {
        Class::Tiny => 1,
        Class::Small => 2,
        Class::Roomy => {
            let memory = usize::try_from(machine.memory_mb).unwrap_or(0);
            // On the processor a conversion takes about four threads, and at most a gigabyte.
            let processor = (machine.cores / 4).min(if memory == 0 { LEAST } else { memory / 1024 });
            // A chip leaves the processor the reading and filtering, a thread and half a gigabyte each.
            let chip = chip.map_or(0, |jobs| jobs.min(machine.cores).min(memory / 512));
            processor.max(chip).clamp(LEAST, MOST)
        }
    }
}

/// What `load` takes of [`capacity`], in halves of a place. On a small computer every conversion takes a whole one.
pub(crate) fn need(machine: &Machine, load: Load) -> usize {
    if machine.class.is_small() { 2 } else { load.halves() }
}

/// What `machine` has for conversions, in halves of a place, as `load` asks for one.
pub(crate) fn capacity(machine: &Machine, load: Load) -> usize {
    places(machine, load.chip) * 2
}

/// Whether `more` fits beside `used`. One always fits an idle computer, however large it is.
pub(crate) fn fits(used: usize, more: usize, capacity: usize) -> bool {
    used == 0 || used + more <= capacity
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many like `load` run at once.
    fn at_once(machine: &Machine, load: Load) -> usize {
        let one = need(machine, load);
        (0..100).take_while(|n| fits(n * one, one, capacity(machine, load))).count()
    }

    #[test]
    fn how_many_run_at_once() {
        let pc = |class, cores, memory_mb| Machine { class, cores, host_cores: cores, memory_mb };
        let big = |cores, memory_mb| pc(Class::Roomy, cores, memory_mb);
        let hd = Load { lines: 1080, ..Load::default() };
        let sd = Load { lines: 576, ..hd };
        let uhd = Load { lines: 2160, ..hd };
        let hdr = Load { tone_map: true, ..uhd };
        let still = Load { light: true, ..Load::default() };
        let nvenc = Some(8);
        let any = Some(usize::MAX);
        // computer, chip, [HD, SD, 4K, 4K mapped, still]
        let table = [
            (pc(Class::Tiny, 4, 1024), None, [1, 1, 1, 1, 1]),
            (pc(Class::Small, 4, 4096), None, [2, 2, 2, 2, 2]),
            (big(8, 16_384), None, [4, 8, 2, 1, 8]),
            (big(8, 8192), nvenc, [8, 16, 4, 2, 16]),
            (big(12, 16_384), any, [12, 24, 6, 4, 24]),
            (big(24, 5120), None, [5, 10, 2, 1, 10]),
            (big(32, 65_536), None, [8, 16, 4, 2, 16]),
            (big(32, 65_536), nvenc, [8, 16, 4, 2, 16]),
            (big(128, 262_144), any, [16, 32, 8, 5, 32]),
        ];
        for (machine, chip, want) in table {
            let got = [hd, sd, uhd, hdr, still].map(|load| at_once(&machine, Load { chip, ..load }));
            assert_eq!(got, want, "{machine:?} {chip:?}");
        }
    }
}
