// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! As much of the computer as a SID tune uses: the processor (`mos6510`), 64 KiB, the two timer chips'
//! timers, the picture chip's raster line, and the sound chips (`resid-rs`).
//!
//! No ROMs: in their place stand only the few instructions that enter and leave an interrupt, written
//! here. A tune that runs anything else there is refused.

use mos6510::{Cpu, Model};
use resid::{ChipModel, SamplingMethod};

use crate::{Error, SAMPLE_RATE};

/// Where the processor waits between calls: a jump to itself, seen only while it is there.
const IDLE: u16 = 0x0002;
/// The most cycles a tune's set-up takes before it is left to run on.
const INIT_CYCLES: u64 = 2_000_000;

const KERNAL: u16 = 0xe000;
/// Cycles of an emulated second are never more than this, so a step is bounded.
const PAL_CLOCK: u32 = 985_248;
const NTSC_CLOCK: u32 = 1_022_727;

/// How a file's songs are set up.
#[derive(Debug)]
pub(super) struct Setup {
    pub rsid: bool,
    pub load: u16,
    pub init: u16,
    /// 0: the tune sets its own interrupts.
    pub play: u16,
    /// A bit a song: called by the timer, not once a picture.
    pub speed: u32,
    pub ntsc: bool,
    /// Each sound chip's address, and whether it is the later model.
    pub chips: Vec<(u16, bool)>,
    pub data: Vec<u8>,
}

impl Setup {
    pub(super) fn clock_hz(&self) -> u32 {
        if self.ntsc { NTSC_CLOCK } else { PAL_CLOCK }
    }
}

#[derive(Debug, Default)]
struct Timer {
    latch: u16,
    /// The count while stopped.
    held: u16,
    running: bool,
    once: bool,
    /// The cycle it next runs out at, while running.
    next: u64,
}

impl Timer {
    fn period(&self) -> u64 {
        u64::from(self.latch) + 1
    }

    fn value(&self, now: u64) -> u16 {
        if self.running { self.next.saturating_sub(now).min(0xffff) as u16 } else { self.held }
    }

    /// Whether it ran out up to `now`.
    fn run(&mut self, now: u64) -> bool {
        if !self.running || now < self.next {
            return false;
        }
        if self.once {
            self.running = false;
            self.held = self.latch;
        } else {
            self.next += ((now - self.next) / self.period() + 1) * self.period();
        }
        true
    }

    fn control(&mut self, value: u8, now: u64) {
        if self.running {
            self.held = self.value(now);
        }
        if value & 0x10 != 0 {
            self.held = self.latch;
        }
        self.once = value & 0x08 != 0;
        // Only the processor's own clock is counted.
        self.running = value & 0x01 != 0;
        if self.running {
            self.next = now + u64::from(self.held) + 1;
        }
    }
}

/// One of the two timer chips.
#[derive(Debug, Default)]
struct Cia {
    timers: [Timer; 2],
    control: [u8; 2],
    flags: u8,
    mask: u8,
    other: [u8; 16],
}

impl Cia {
    fn run(&mut self, now: u64) {
        for (bit, timer) in self.timers.iter_mut().enumerate() {
            if timer.run(now) {
                self.flags |= 1 << bit;
            }
        }
    }

    fn line(&self) -> bool {
        self.flags & self.mask != 0
    }

    /// The next cycle it could raise its line at.
    fn next(&self) -> u64 {
        let of = |(bit, t): (usize, &Timer)| (t.running && self.mask & (1 << bit) != 0).then_some(t.next);
        self.timers.iter().enumerate().filter_map(of).min().unwrap_or(u64::MAX)
    }

    fn read(&mut self, register: u8, now: u64) -> u8 {
        self.run(now);
        match register {
            4 => self.timers[0].value(now) as u8,
            5 => (self.timers[0].value(now) >> 8) as u8,
            6 => self.timers[1].value(now) as u8,
            7 => (self.timers[1].value(now) >> 8) as u8,
            13 => {
                let line = if self.line() { 0x80 } else { 0 };
                std::mem::take(&mut self.flags) | line
            }
            14 | 15 => {
                let i = usize::from(register - 14);
                self.control[i] & !0x11 | u8::from(self.timers[i].running)
            }
            // No key or stick is pressed.
            0 | 1 => 0xff,
            _ => self.other[usize::from(register)],
        }
    }

    fn write(&mut self, register: u8, value: u8, now: u64) {
        self.run(now);
        match register {
            4..=7 => {
                let timer = &mut self.timers[usize::from((register - 4) / 2)];
                if register & 1 == 0 {
                    timer.latch = timer.latch & 0xff00 | u16::from(value);
                } else {
                    timer.latch = timer.latch & 0x00ff | u16::from(value) << 8;
                    if !timer.running {
                        timer.held = timer.latch;
                    }
                }
            }
            13 if value & 0x80 != 0 => self.mask |= value & 0x1f,
            13 => self.mask &= !value,
            14 | 15 => {
                let i = usize::from(register - 14);
                self.control[i] = value;
                self.timers[i].control(value, now);
            }
            _ => self.other[usize::from(register)] = value,
        }
    }
}

/// The picture chip: only which line is being drawn, and the interrupt at one of them.
#[derive(Debug)]
struct Vic {
    registers: [u8; 64],
    per_line: u64,
    lines: u64,
    compare: u64,
    flags: u8,
    next: u64,
}

impl Vic {
    fn new(ntsc: bool) -> Vic {
        let (per_line, lines) = if ntsc { (65, 263) } else { (63, 312) };
        Vic { registers: [0; 64], per_line, lines, compare: 0, flags: 0, next: 0 }
    }

    fn frame(&self) -> u64 {
        self.per_line * self.lines
    }

    fn run(&mut self, now: u64) {
        if now >= self.next {
            self.flags |= 1;
            self.schedule(now);
        }
    }

    fn schedule(&mut self, now: u64) {
        if self.compare >= self.lines {
            self.next = u64::MAX;
            return;
        }
        let at = now - now % self.frame() + self.compare * self.per_line;
        self.next = if at > now { at } else { at + self.frame() };
    }

    fn line(&self) -> bool {
        self.flags & self.registers[0x1a] & 1 != 0
    }

    fn read(&mut self, register: u8, now: u64) -> u8 {
        self.run(now);
        let drawn = now / self.per_line % self.lines;
        match register {
            0x11 => self.registers[0x11] & 0x7f | ((drawn >> 1) & 0x80) as u8,
            0x12 => drawn as u8,
            0x19 => self.flags | 0x70 | if self.line() { 0x80 } else { 0 },
            _ => self.registers[usize::from(register)],
        }
    }

    fn write(&mut self, register: u8, value: u8, now: u64) {
        self.run(now);
        match register {
            0x11 => self.compare = self.compare & 0xff | u64::from(value & 0x80) << 1,
            0x12 => self.compare = self.compare & 0x100 | u64::from(value),
            0x19 => self.flags &= !value,
            _ => {}
        }
        self.registers[usize::from(register)] = value;
        if matches!(register, 0x11 | 0x12) {
            self.schedule(now);
        }
    }
}

struct Chip {
    at: u16,
    registers: [u8; 32],
    /// None while a song is only being measured.
    sound: Option<(Box<resid::Sid>, u64, Vec<i16>)>,
}

impl Chip {
    /// Makes the sound up to `now`.
    fn catch_up(&mut self, now: u64) {
        let Some((sid, made_to, out)) = &mut self.sound else { return };
        let mut left = u32::try_from(now - *made_to).unwrap_or(u32::MAX);
        *made_to = now;
        let mut buffer = [0i16; 1024];
        while left > 0 {
            let (samples, rest) = sid.sample(left, &mut buffer, 1);
            out.extend_from_slice(&buffer[..samples]);
            if samples == 0 && rest == left {
                break;
            }
            left = rest;
        }
    }
}

/// What the processor sees.
struct Board {
    ram: Box<[u8; 0x1_0000]>,
    kernal: Box<[u8; 0x2000]>,
    cias: [Cia; 2],
    vic: Vic,
    chips: Vec<Chip>,
    now: u64,
    /// The next cycle a timer or the raster could raise a line at.
    event: u64,
    idle_here: bool,
    /// The last cycle a voice started or stopped, or the volume moved.
    active: Option<u64>,
}

impl Board {
    /// The banks switched in: bit 0 and 1 the ROMs, bit 2 the chips.
    fn banks(&self) -> u8 {
        (self.ram[1] | !self.ram[0]) & 7
    }

    fn schedule(&mut self) {
        self.event = self.cias[0].next().min(self.cias[1].next());
        if self.vic.registers[0x1a] & 1 != 0 {
            self.event = self.event.min(self.vic.next);
        }
    }

    fn chip_at(&self, addr: u16) -> Option<usize> {
        // The first chip answers all of its page that no other sits in.
        let exact = self.chips.iter().position(|c| addr & 0xffe0 == c.at);
        exact.or_else(|| (0xd400..0xd800).contains(&addr).then_some(0))
    }

    fn io_read(&mut self, addr: u16) -> u8 {
        let now = self.now;
        match addr {
            0xd000..=0xd3ff => self.vic.read((addr & 0x3f) as u8, now),
            0xdc00..=0xdcff => self.cias[0].read((addr & 0x0f) as u8, now),
            0xdd00..=0xddff => self.cias[1].read((addr & 0x0f) as u8, now),
            _ => match self.chip_at(addr) {
                Some(i) => {
                    let chip = &mut self.chips[i];
                    chip.catch_up(now);
                    let register = (addr & 0x1f) as u8;
                    chip.sound.as_ref().map_or(0, |s| s.0.read(register))
                }
                None => self.ram[usize::from(addr)],
            },
        }
    }

    fn io_write(&mut self, addr: u16, value: u8) {
        let now = self.now;
        match addr {
            0xd000..=0xd3ff => self.vic.write((addr & 0x3f) as u8, value, now),
            0xdc00..=0xdcff => self.cias[0].write((addr & 0x0f) as u8, value, now),
            0xdd00..=0xddff => self.cias[1].write((addr & 0x0f) as u8, value, now),
            _ => {
                let Some(i) = self.chip_at(addr) else {
                    self.ram[usize::from(addr)] = value;
                    return;
                };
                let chip = &mut self.chips[i];
                chip.catch_up(now);
                let register = addr & 0x1f;
                let old = std::mem::replace(&mut chip.registers[usize::from(register)], value);
                let gate = register < 0x15 && register % 7 == 4 && (old ^ value) & 1 != 0;
                if gate || (register == 0x18 && (old ^ value) & 0x0f != 0) {
                    self.active = Some(now);
                }
                if register < 0x19
                    && let Some(s) = &mut chip.sound
                {
                    s.0.write(register as u8, value);
                }
                return;
            }
        }
        self.schedule();
    }
}

impl mos6510::Bus for Board {
    fn read(&mut self, addr: u16) -> u8 {
        if self.idle_here && (IDLE..IDLE + 3).contains(&addr) {
            return [0x4c, IDLE as u8, (IDLE >> 8) as u8][usize::from(addr - IDLE)];
        }
        match addr {
            0xa000..=0xbfff if self.banks() & 3 == 3 => 0,
            0xd000..=0xdfff if self.banks() & 3 != 0 => {
                // The letter shapes' ROM, or the chips.
                if self.banks() & 4 == 0 { 0 } else { self.io_read(addr) }
            }
            KERNAL.. if self.banks() & 2 != 0 => self.kernal[usize::from(addr - KERNAL)],
            _ => self.ram[usize::from(addr)],
        }
    }

    fn write(&mut self, addr: u16, value: u8) {
        if (0xd000..=0xdfff).contains(&addr) && self.banks() & 3 != 0 && self.banks() & 4 != 0 {
            self.io_write(addr, value);
        } else {
            self.ram[usize::from(addr)] = value;
        }
    }
}

/// The interrupt entries and exits, each at the address programs expect it: (address, instructions).
const STUBS: [(u16, &[u8]); 6] = [
    // Interrupt: keep A, X and Y, then go where $0314 points.
    (0xff48, &[0x48, 0x8a, 0x48, 0x98, 0x48, 0x6c, 0x14, 0x03]),
    // The usual handler's end: take note of the timer, and give the registers back.
    (0xea31, &[0x4c, 0x7e, 0xea]),
    (0xea7e, &[0xad, 0x0d, 0xdc]),
    (0xea81, &[0x68, 0xa8, 0x68, 0xaa, 0x68, 0x40]),
    // Non-maskable interrupt: go where $0318 points.
    (0xfe43, &[0x78, 0x6c, 0x18, 0x03]),
    (0xfec1, &[0x40]),
];

/// One song running.
pub(super) struct Machine {
    cpu: Cpu,
    board: Board,
    /// The routine called each period; 0 when the tune runs on its own interrupts.
    play: u16,
    /// The bank byte each call of `play` starts with.
    bank: u8,
    by_timer: bool,
    /// The first chip's sound, once a step has made it.
    sound: Vec<i16>,
    ran: u64,
}

fn bank_for(addr: u16) -> u8 {
    match addr {
        0..0xa000 => 0x37,
        0xa000..0xd000 => 0x36,
        0xd000..0xe000 => 0x34,
        0xe000.. => 0x35,
    }
}

impl Machine {
    /// The computer set up, with the song's set-up routine run.
    pub(super) fn start(setup: &Setup, song: u16, audible: bool) -> Result<Machine, Error> {
        let clock = setup.clock_hz();
        let chips = setup.chips.iter().map(|&(at, late)| Chip {
            at,
            registers: [0; 32],
            sound: audible.then(|| {
                let mut sid = resid::Sid::new(if late { ChipModel::Mos8580 } else { ChipModel::Mos6581 });
                sid.set_sampling_parameters(SamplingMethod::Interpolate, clock, SAMPLE_RATE);
                (Box::new(sid), 0, Vec::new())
            }),
        });
        let mut board = Board {
            ram: vec![0; 0x1_0000].into_boxed_slice().try_into().map_err(|_| Error::Damaged)?,
            kernal: vec![0; 0x2000].into_boxed_slice().try_into().map_err(|_| Error::Damaged)?,
            cias: Default::default(),
            vic: Vic::new(setup.ntsc),
            chips: chips.collect(),
            now: 0,
            event: u64::MAX,
            idle_here: false,
            active: None,
        };
        for (at, code) in STUBS {
            let at = usize::from(at - KERNAL);
            board.kernal[at..at + code.len()].copy_from_slice(code);
        }
        for (at, to) in [(0xfffa_u16, 0xfe43_u16), (0xfffc, IDLE), (0xfffe, 0xff48)] {
            let at = usize::from(at - KERNAL);
            board.kernal[at..at + 2].copy_from_slice(&to.to_le_bytes());
        }
        board.ram[0x0314..0x0316].copy_from_slice(&0xea31_u16.to_le_bytes());
        board.ram[0x0318..0x031a].copy_from_slice(&0xfec1_u16.to_le_bytes());
        board.ram[0x02a6] = u8::from(!setup.ntsc);
        board.ram[0] = 0x2f;
        board.ram[1] = 0x37;
        let load = usize::from(setup.load);
        board.ram.get_mut(load..load + setup.data.len()).ok_or(Error::Damaged)?.copy_from_slice(&setup.data);

        // The computer's timer interrupt, sixty times a second, as it is found running.
        let timer: u16 = if setup.ntsc { 0x4295 } else { 0x4025 };
        let [low, high] = timer.to_le_bytes();
        let cia = &mut board.cias[0];
        cia.write(4, low, 0);
        cia.write(5, high, 0);
        if setup.play == 0 {
            cia.write(13, 0x81, 0);
        }
        cia.write(14, 0x01, 0);
        board.cias[1].write(4, 0xff, 0);
        board.cias[1].write(5, 0xff, 0);
        board.vic.compare = 0x137;
        board.vic.registers[0x11] = 0x9b;
        board.vic.registers[0x12] = 0x37;
        board.vic.schedule(0);
        board.schedule();

        let by_timer = setup.speed & (1 << u32::from(song - 1).min(31)) != 0;
        let mut machine = Machine {
            cpu: Cpu::new(Model::Mos6502),
            board,
            play: setup.play,
            bank: bank_for(setup.play),
            by_timer,
            sound: Vec::new(),
            ran: 0,
        };
        if !setup.rsid {
            machine.board.ram[1] = bank_for(setup.init);
        }
        machine.call(setup.init, (song - 1) as u8);
        while machine.cpu.pc != IDLE && machine.board.now < INIT_CYCLES {
            machine.tick()?;
        }
        // Waiting, with interrupts let through.
        if machine.cpu.pc == IDLE {
            machine.cpu.p &= !0x04;
        }
        Ok(machine)
    }

    pub(super) fn now(&self) -> u64 {
        self.board.now
    }

    /// Cycles the processor has really run, waiting not counted.
    pub(super) fn ran(&self) -> u64 {
        self.ran
    }

    /// When the song fell quiet: it made a sound, and now no voice is on or the volume is nothing.
    pub(super) fn quiet_since(&self) -> Option<u64> {
        let quiet = self
            .board
            .chips
            .iter()
            .all(|c| c.registers[0x18] & 0x0f == 0 || [4, 11, 18].iter().all(|&r| c.registers[r] & 1 == 0));
        self.board.active.filter(|_| quiet)
    }

    /// Whether it ever made a sound.
    pub(super) fn heard(&self) -> bool {
        self.board.active.is_some()
    }

    /// Calls a routine that returns to the waiting place.
    fn call(&mut self, routine: u16, a: u8) {
        let [low, high] = (IDLE - 1).to_le_bytes();
        self.board.ram[0x01ff] = high;
        self.board.ram[0x01fe] = low;
        self.cpu.a = a;
        self.cpu.x = 0;
        self.cpu.y = 0;
        self.cpu.s = 0xfd;
        self.cpu.p |= 0x04;
        self.cpu.jump(routine);
    }

    /// One cycle of the processor, or all the waiting until something happens.
    fn tick(&mut self) -> Result<(), Error> {
        let driven = self.play != 0;
        if self.cpu.at_instruction_boundary() && !self.cpu.interrupt_pending() {
            let pc = self.cpu.pc;
            // A routine called each period may end the way an interrupt handler does.
            if driven && self.board.banks() & 2 != 0 && matches!(pc, 0xea31 | 0xea7e | 0xea81) {
                self.cpu.jump(IDLE);
            } else if self.in_rom(pc) {
                return Err(Error::NeedsRom);
            }
        }
        self.board.idle_here = (IDLE..IDLE + 3).contains(&self.cpu.pc);
        self.board.now += 1;
        self.ran += 1;
        if self.board.now >= self.board.event {
            let now = self.board.now;
            self.board.cias[0].run(now);
            self.board.cias[1].run(now);
            self.board.vic.run(now);
            self.board.schedule();
        }
        if !driven {
            self.cpu.set_irq(self.board.cias[0].line() || self.board.vic.line());
            self.cpu.set_nmi(self.board.cias[1].line());
        }
        self.cpu.tick(&mut self.board);
        Ok(())
    }

    /// Whether the processor is about to run a part of the ROMs that isn't there.
    fn in_rom(&self, pc: u16) -> bool {
        let banks = self.board.banks();
        match pc {
            0xa000..=0xbfff => banks & 3 == 3,
            KERNAL.. if banks & 2 != 0 => {
                !STUBS.iter().any(|(at, code)| pc >= *at && usize::from(pc - at) < code.len())
            }
            _ => false,
        }
    }

    /// Runs up to a cycle, skipping the time spent waiting.
    fn run_to(&mut self, until: u64) -> Result<(), Error> {
        while self.board.now < until {
            // Stopped for good, unless a call of the play routine starts it again.
            if self.cpu.jammed() {
                self.board.now = until;
                break;
            }
            let waiting = self.cpu.pc == IDLE && self.cpu.at_instruction_boundary() && !self.cpu.interrupt_pending();
            let asked = self.play == 0
                && (self.board.cias[1].line()
                    || (self.cpu.p & 0x04 == 0 && (self.board.cias[0].line() || self.board.vic.line())));
            if waiting && !asked {
                let next = if self.play == 0 { self.board.event.min(until) } else { until };
                if next > self.board.now + 1 {
                    // The line is let go, so that a later rise is seen.
                    self.cpu.set_nmi(self.board.cias[1].line() && self.play == 0);
                    self.board.now = next - 1;
                }
            }
            self.tick()?;
        }
        Ok(())
    }

    /// Runs one period: a call of the play routine, or a picture's time.
    pub(super) fn step(&mut self) -> Result<(), Error> {
        let period = if self.play != 0 && self.by_timer {
            // A timer set absurdly fast would be all the tune did.
            self.board.cias[0].timers[0].period().max(256)
        } else {
            self.board.vic.frame()
        };
        let until = self.board.now + period;
        if self.play != 0 {
            self.board.ram[1] = self.bank;
            self.call(self.play, 0);
        }
        self.run_to(until)?;
        // Each chip's sound is brought up to now, and the chips are mixed.
        let now = self.board.now;
        let count = self.board.chips.len() as i32;
        for chip in &mut self.board.chips {
            chip.catch_up(now);
        }
        let mut made = self.board.chips.iter_mut().filter_map(|c| c.sound.as_mut()).map(|s| &mut s.2);
        if let Some(first) = made.next() {
            let mut mixed: Vec<i32> = first.drain(..).map(i32::from).collect();
            for other in made {
                for (to, sample) in mixed.iter_mut().zip(other.drain(..)) {
                    *to += i32::from(sample);
                }
            }
            self.sound.extend(mixed.into_iter().map(|s| (s / count) as i16));
        }
        Ok(())
    }

    /// The samples the steps have made and nobody took.
    pub(super) fn sound(&mut self) -> &mut Vec<i16> {
        &mut self.sound
    }
}
