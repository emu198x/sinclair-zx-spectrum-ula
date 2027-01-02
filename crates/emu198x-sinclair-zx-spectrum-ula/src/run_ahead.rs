//! Counting now and drawing later.
//!
//! The counters, interrupt and CPU clock have to be right on every half-cycle.
//! The picture only has to be right when something could change or see it, so
//! a chip may count half-cycles with [`UlaEngine::count_without_drawing`] and
//! draw them together with [`UlaEngine::settle`]. The result is the same as
//! calling [`UlaEngine::tick_rendering`] every time.

use super::{MEM_TABLE, UlaConfig, UlaEngine, attr_flash, attr_to_indices};
use emu198x_bus_sinclair_zx_spectrum::MemoryBus;
use emu198x_bus_sinclair_zx_spectrum::timing::{SCREEN_HEIGHT, SCREEN_WIDTH, SCREEN_WIDTH_HIRES};

/// How far a CPU may run before the ULA could act on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreeRun {
    /// Half-cycles that leave the interrupt line as it is and stay on one
    /// side of the edge of the contention window.
    pub half_cycles: u32,
    /// Whether they are inside the window, where a contended address or a
    /// port can still hold the CPU up.
    pub contended: bool,
}

impl UlaEngine {
    /// The stretch ahead of the beam in which only a contended access could
    /// hold the CPU up. `lead` is how many half-cycles before a display line
    /// its contention starts.
    #[must_use]
    pub fn free_run(&self, lead: u16) -> FreeRun {
        let cfg = self.config();
        let line = u32::from(cfg.pixels_per_line);
        let lines = u32::from(cfg.lines_per_frame);
        let (pixel, scan) = (u32::from(self.pixel), u32::from(self.scan));
        let opens = line - u32::from(lead);
        let (to_edge, contended) = if scan < 192 && pixel < 256 {
            (256 - pixel, true)
        } else if scan < 191 || scan + 1 == lines {
            if pixel < opens {
                (opens - pixel, false)
            } else {
                (line - pixel + 256, true)
            }
        } else {
            ((lines - scan) * line - pixel - u32::from(lead), false)
        };
        FreeRun {
            half_cycles: to_edge.min(self.interrupt_holds_for()),
            contended,
        }
    }

    /// Half-cycles to go before the one that changes the interrupt line. For
    /// a chip that never holds the CPU up, that is the whole of its free run.
    #[must_use]
    pub fn interrupt_holds_for(&self) -> u32 {
        let cfg = self.config();
        let line = u32::from(cfg.pixels_per_line);
        let frame = line * u32::from(cfg.lines_per_frame);
        // The counters at which `count_dot` will next look.
        let ahead = u32::from(cfg.fetch_start != 8);
        let next = (u32::from(self.scan) * line + u32::from(self.pixel) + ahead) % frame;
        let first = u32::from(cfg.int_scan) * line;
        let starts = first + u32::from(cfg.int_start_pixel);
        let ends = first + u32::from(cfg.int_end_pixel);
        match (self.int_active, (starts..ends).contains(&next)) {
            (true, true) => ends - next,
            (false, false) => (starts + frame - next) % frame,
            _ => 0,
        }
    }

    /// Lets half-cycles pass in which the CPU was not held up, leaving their
    /// drawing owed as [`Self::count_without_drawing`] does. There must be no
    /// more of them than [`Self::interrupt_holds_for`] allows.
    ///
    /// The strobes are those before the CPU's last half-cycle, which the next
    /// contention decision looks back at. The latches kept only for
    /// diagnosis go stale until the ULA has been ticked through the rest of
    /// a bus cycle.
    pub fn pass_unheld(&mut self, half_cycles: u32, cpu_mreq: bool, cpu_iorq: bool) {
        if half_cycles == 0 {
            return;
        }
        let cfg = self.config();
        debug_assert!(half_cycles <= self.interrupt_holds_for());
        self.owed += half_cycles;
        let line = u32::from(cfg.pixels_per_line);
        let mut pixel = u32::from(self.pixel) + half_cycles;
        while pixel >= line {
            pixel -= line;
            self.scan += 1;
            if self.scan >= cfg.lines_per_frame {
                self.scan = 0;
            }
        }
        self.pixel = pixel as u16;
        self.cpu_clock = true;
        self.z80_clock_high ^= half_cycles & 1 != 0;
        self.z80_mreq_prev = cpu_mreq;
        self.z80_iorq_prev = cpu_iorq;
    }

    /// Advances the counters and interrupt by one half-cycle and leaves its
    /// drawing owed.
    ///
    /// The caller must call [`Self::settle`] before anything changes screen
    /// memory, the screen shown, `border`, `flash_active` or the SCLD mode;
    /// before anything reads the framebuffer, `bus_data`, `idle`, `video` or
    /// the fetch registers; and before [`Self::end_frame`] or saving a state.
    ///
    /// Snow depends on the CPU's pins on each half-cycle, so use
    /// [`Self::tick_rendering`] when [`Self::must_draw_now`] says so.
    #[inline]
    pub fn count_without_drawing(&mut self) {
        self.owed += 1;
        self.count_dot();
    }

    /// Whether this half-cycle can't be left owed, given its snow address.
    #[inline]
    #[must_use]
    pub fn must_draw_now(&self, snow: Option<u16>) -> bool {
        snow.is_some() || self.snow_was_armed || self.snow_mode != 0
    }

    /// Draws every half-cycle still owed.
    #[inline]
    pub fn settle(&mut self, memory: &dyn MemoryBus, framebuffer: &mut [u8]) {
        if self.owed > 0 {
            self.draw_owed(memory, framebuffer);
        }
    }

    fn draw_owed(&mut self, memory: &dyn MemoryBus, framebuffer: &mut [u8]) {
        let cfg = self.config();
        let mut left = std::mem::take(&mut self.owed);
        let now = (self.pixel, self.scan);

        // Put the counters back to the first half-cycle owed.
        let line = u32::from(cfg.pixels_per_line);
        let frame = line * u32::from(cfg.lines_per_frame);
        let at = u32::from(self.scan) * line + u32::from(self.pixel);
        let first = (at + frame - left % frame) % frame;
        self.scan = (first / line) as u16;
        self.pixel = (first % line) as u16;

        let plain = self.scld_mode == 0
            && (self.fb_width == SCREEN_WIDTH || self.fb_width == SCREEN_WIDTH_HIRES)
            && framebuffer.len() >= self.fb_width * SCREEN_HEIGHT
            && self.snow_mode == 0;
        while left > 0 {
            let drawn = if !plain {
                1
            } else if self.scan >= 192 || self.pixel >= cfg.screen_end.max(cfg.fetch_end) {
                (cfg.pixels_per_line - self.pixel).min(left.min(u32::from(u16::MAX)) as u16)
            } else if left >= 8
                && self.pixel & 7 == 4
                && self.pixel >= cfg.screen_start.max(cfg.fetch_start + 1)
                && self.pixel + 8 <= cfg.screen_end
            {
                8
            } else {
                1
            };
            match drawn {
                8 if self.scan < 192 && self.pixel < cfg.screen_end => {
                    self.draw_cell(cfg, memory, framebuffer);
                }
                1 => self.draw_dot(memory, framebuffer, None),
                _ => self.draw_border_run(cfg, framebuffer, drawn),
            }
            left -= u32::from(drawn);
            self.pixel += drawn;
            if self.pixel >= cfg.pixels_per_line {
                self.pixel = 0;
                self.scan += 1;
                if self.scan >= cfg.lines_per_frame {
                    self.scan = 0;
                }
            }
        }
        debug_assert_eq!((self.pixel, self.scan), now);
        // `end_frame` can rewind the counters early, so trust the live ones.
        (self.pixel, self.scan) = now;
    }

    /// Eight pixels of the display, from the half-cycle that loads the shifter.
    fn draw_cell(&mut self, cfg: &UlaConfig, memory: &dyn MemoryBus, framebuffer: &mut [u8]) {
        let start = self.pixel;
        let transfer = (cfg.fetch_start + 4) & 7;
        self.border_aolatch = self.border;
        // Latches and fetches only happen on even counts.
        for p in (start..start + 8).step_by(2) {
            if p & 7 == transfer {
                self.data_latch = self.data_latch_pending;
                self.data_latch2 = self.data_latch_pending2;
                self.attr_latch = self.attr_latch_pending;
            }
            if p == start {
                self.data_reg = self.data_latch;
                self.data_reg2 = self.data_latch2;
                self.attr_reg = self.attr_latch;
            }
            let fetch_phase = usize::from((p & 15) + 8 - cfg.fetch_start) & 15;
            if p < cfg.fetch_end && !MEM_TABLE[fetch_phase] {
                if p & 2 == 0 {
                    self.bus_data = memory.read_screen(0x4000 | (self.data_addr & 0x1FFF));
                    self.data_addr = self.data_addr.wrapping_add(1);
                    self.data_latch_pending = self.bus_data;
                } else {
                    self.bus_data = memory.read_screen(0x4000 | (self.attr_addr & 0x1FFF));
                    self.attr_addr = self.attr_addr.wrapping_add(1);
                    self.attr_latch_pending = self.bus_data;
                }
            }
        }

        let (ink, paper) = attr_to_indices(self.attr_reg);
        let flash = attr_flash(self.attr_reg) && self.flash_active;
        let bits = if flash { !self.data_reg } else { self.data_reg };
        let x = (i32::from(start) + cfg.fb_x_offset) as usize;
        // A picture wide enough for the Timex modes has two pixels to a dot.
        let wide = if self.fb_width == SCREEN_WIDTH { 1 } else { 2 };
        let first = (usize::from(self.scan) + 48) * self.fb_width + x * wide;
        let cell = &mut framebuffer[first..first + 8 * wide];
        let colour = |n: usize| if bits & (0x80 >> n) != 0 { ink } else { paper };
        if wide == 1 {
            for (n, pixel) in cell.iter_mut().enumerate() {
                *pixel = colour(n);
            }
        } else {
            for (n, pixel) in cell.iter_mut().enumerate() {
                *pixel = colour(n / 2);
            }
        }
        if let Some(plus) = &mut self.ulaplus {
            plus.draw_dots(first, cell, wide, self.attr_reg, self.data_reg);
        }
        self.data_reg = 0;
        self.finish_run(cfg, start + 7);
    }

    /// Any stretch of one line with neither fetches nor display pixels.
    fn draw_border_run(&mut self, cfg: &UlaConfig, framebuffer: &mut [u8], dots: u16) {
        let (start, end) = (self.pixel, self.pixel + dots);
        if self.scan < 192 {
            // The latches keep clocking, but settle within two cells.
            let transfer = (cfg.fetch_start + 4) & 7;
            for p in start..end.min(start + 16) {
                if p & 7 == transfer {
                    self.data_latch = self.data_latch_pending;
                    self.data_latch2 = self.data_latch_pending2;
                    self.attr_latch = self.attr_latch_pending;
                }
                if p & 7 == 4 {
                    self.data_reg = self.data_latch;
                    self.data_reg2 = self.data_latch2;
                    self.attr_reg = self.attr_latch;
                }
            }
        }
        // The border colour changes when AOLatch next opens.
        let opens = (start + ((12 - (start & 7)) & 7)).min(end);
        self.fill_border(cfg, framebuffer, start, opens);
        if opens < end {
            self.border_aolatch = self.border;
            self.fill_border(cfg, framebuffer, opens, end);
        }
        self.finish_run(cfg, end - 1);
    }

    fn fill_border(&mut self, cfg: &UlaConfig, framebuffer: &mut [u8], from: u16, to: u16) {
        let y = if self.scan < cfg.vsync_start {
            i32::from(self.scan) + 48
        } else if self.scan < cfg.vsync_end {
            return;
        } else {
            i32::from(self.scan) - i32::from(cfg.lines_per_frame) + 48
        };
        if !(0..SCREEN_HEIGHT as i32).contains(&y) {
            return;
        }
        let wide = if self.fb_width == SCREEN_WIDTH { 1 } else { 2 };
        let row = y as usize * self.fb_width;
        let mut fill = |from: u16, to: u16, offset: i32| {
            if from < to {
                let x = |p: u16| (i32::from(p) + offset).clamp(0, SCREEN_WIDTH as i32) as usize;
                let run = row + x(from) * wide..row + x(to) * wide;
                framebuffer[run.clone()].fill(self.border_aolatch);
                if let Some(plus) = &mut self.ulaplus {
                    plus.draw_border(run.start, run.len(), self.border_aolatch);
                }
            }
        };
        fill(from, to.min(cfg.fb_x_hblank_start), cfg.fb_x_offset);
        fill(from.max(cfg.fb_x_wrap_start), to, -cfg.fb_x_wrap_offset);
    }

    /// Leaves the fetch signals as they stand after the last count of a run.
    fn finish_run(&mut self, cfg: &UlaConfig, last: u16) {
        let display_line = self.scan < 192;
        self.border_active = !(display_line && last < 256);
        self.video = display_line && (cfg.fetch_start..cfg.fetch_end).contains(&last);
        if self.video {
            self.idle = super::IDLE_TABLE[usize::from((last & 15) + 8 - cfg.fetch_start) & 15];
        } else {
            self.idle = true;
            self.bus_data = 0xFF;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;

    struct Ram(Vec<u8>);
    impl MemoryBus for Ram {
        fn read(&self, addr: u16) -> u8 {
            self.0[usize::from(addr)]
        }
        fn write(&mut self, addr: u16, value: u8) {
            self.0[usize::from(addr)] = value;
        }
        fn is_contended(&self, _: u16) -> bool {
            false
        }
        fn read_screen(&self, addr: u16) -> u8 {
            self.read(addr)
        }
    }

    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) % n
        }
    }

    /// Every configuration, with screen and border writes, snow, SCLD modes,
    /// flash, frame ends and ULAplus writes landing anywhere.
    #[test]
    fn owed_drawing_equals_drawing_every_half_cycle() {
        let configs: [&'static UlaConfig; 7] = [
            &CONFIG_48K,
            &CONFIG_128K,
            &CONFIG_PLUS2,
            &CONFIG_PLUS2A,
            &CONFIG_TIMEX_PAL,
            &CONFIG_TS2068,
            &CONFIG_PENTAGON,
        ];
        for (which, &cfg) in configs.iter().enumerate() {
            for wide in [false, true] {
                let mut rng = Rng(0x9E37_79B9 + which as u64 * 2 + u64::from(wide));
                let mut ram = Ram((0..65536).map(|_| rng.below(256) as u8).collect());
                let make = || {
                    if wide {
                        UlaEngine::new_hires(cfg)
                    } else {
                        UlaEngine::new(cfg)
                    }
                };
                let (mut stepped, mut owing) = (make(), make());
                let size = stepped.fb_width * SCREEN_HEIGHT;
                let (mut a, mut b) = (vec![0; size], vec![0; size]);
                stepped.set_ulaplus(Some(UlaPlus::new(&a)));
                owing.set_ulaplus(Some(UlaPlus::new(&b)));
                let frame = u64::from(cfg.pixels_per_line) * u64::from(cfg.lines_per_frame);
                let mut dots = 0;
                while dots < 5 * frame {
                    // Mostly short runs, with the odd one over several lines.
                    let run = match rng.below(8) {
                        0 => rng.below(3000),
                        _ => rng.below(60),
                    };
                    let snowy = rng.below(6) == 0;
                    for n in 0..run {
                        let snow =
                            (snowy && n % 16 < 4).then_some(0x4000 | rng.below(0x4000) as u16);
                        stepped.tick_rendering(&ram, &mut a, snow);
                        if owing.must_draw_now(snow) {
                            owing.tick_rendering(&ram, &mut b, snow);
                        } else {
                            owing.count_without_drawing();
                        }
                        assert_eq!(
                            (stepped.pixel, stepped.scan, stepped.int_active),
                            (owing.pixel, owing.scan, owing.int_active),
                        );
                    }
                    dots += run;
                    owing.settle(&ram, &mut b);
                    assert_eq!(
                        postcard::to_allocvec(&stepped).expect("saves"),
                        postcard::to_allocvec(&owing).expect("saves"),
                        "config {which}, wide {wide}, line {} count {}",
                        stepped.scan,
                        stepped.pixel,
                    );
                    match rng.below(8) {
                        0 => {
                            let value = rng.below(256) as u8;
                            stepped.write_fe(value);
                            owing.write_fe(value);
                        }
                        1 if which == 4 => {
                            let mode = [0, 0, 1, 2, 6][rng.below(5) as usize];
                            stepped.scld_mode = mode;
                            owing.scld_mode = mode;
                        }
                        3 => {
                            let port = [ULAPLUS_REGISTER_PORT, ULAPLUS_DATA_PORT];
                            let port = port[rng.below(2) as usize];
                            let value = rng.below(256) as u8;
                            for engine in [&mut stepped, &mut owing] {
                                engine.ulaplus_mut().expect("fitted").write(port, value);
                            }
                        }
                        2 if rng.below(40) == 0 => {
                            stepped.end_frame();
                            owing.end_frame();
                        }
                        _ => {
                            for _ in 0..rng.below(4) {
                                ram.write(0x4000 + rng.below(0x1B00) as u16, rng.below(256) as u8);
                            }
                        }
                    }
                }
                assert!(a == b, "config {which}, wide {wide}: pictures differ");
                let (a, b) = (stepped.ulaplus(), owing.ulaplus());
                assert!(a == b, "config {which}, wide {wide}: ULAplus differs");
            }
        }
    }

    /// A free run ends exactly where the interrupt or the window changes, and
    /// passing it gives the counters, interrupt and picture of ticking it.
    #[test]
    fn a_free_run_equals_ticking_it() {
        let configs: [&'static UlaConfig; 5] = [
            &CONFIG_48K,
            &CONFIG_128K,
            &CONFIG_PLUS2A,
            &CONFIG_TS2068,
            &CONFIG_PENTAGON,
        ];
        for (which, &cfg) in configs.iter().enumerate() {
            for lead in 0..3 {
                let mut rng = Rng(0xF00D + which as u64 * 3 + u64::from(lead));
                let ram = Ram((0..65536).map(|_| rng.below(256) as u8).collect());
                let (mut stepped, mut passed) = (UlaEngine::new(cfg), UlaEngine::new(cfg));
                let size = SCREEN_WIDTH * SCREEN_HEIGHT;
                let (mut a, mut b) = (vec![0; size], vec![0; size]);
                let in_window = |e: &UlaEngine| {
                    let before = cfg.pixels_per_line - e.pixel <= lead;
                    let line = (e.scan + u16::from(before)) % cfg.lines_per_frame;
                    line < 192 && (before || e.pixel < 256)
                };
                let (mut ended_by_interrupt, mut ended_by_window) = (0, 0);
                for _ in 0..12_000 {
                    let free = passed.free_run(lead);
                    let whole = rng.below(3) != 0;
                    let run = if whole {
                        free.half_cycles
                    } else {
                        rng.below(u64::from(free.half_cycles) + 1) as u32
                    };
                    let interrupt = stepped.int_active;
                    for _ in 0..run {
                        assert_eq!(in_window(&stepped), free.contended);
                        stepped.tick_rendering(&ram, &mut a, None);
                        stepped.cpu_clock = true;
                        stepped.track_z80_clock(false, true, false);
                        assert_eq!(stepped.int_active, interrupt);
                    }
                    // As it is after a wait.
                    passed.cpu_clock = run == 0;
                    passed.pass_unheld(run, true, false);
                    assert!(passed.cpu_clock);
                    assert_eq!(
                        (stepped.pixel, stepped.scan, stepped.z80_clock_high),
                        (passed.pixel, passed.scan, passed.z80_clock_high),
                    );
                    let left_window = in_window(&stepped) != free.contended;
                    // One tick more must change something after a whole run.
                    stepped.tick_rendering(&ram, &mut a, None);
                    passed.tick_rendering(&ram, &mut b, None);
                    for engine in [&mut stepped, &mut passed] {
                        engine.track_z80_clock(false, true, false);
                    }
                    assert_eq!(stepped.int_active, passed.int_active);
                    if whole {
                        let interrupted = stepped.int_active != interrupt;
                        assert!(left_window || interrupted, "config {which}: ended early");
                        ended_by_window += u32::from(left_window);
                        ended_by_interrupt += u32::from(interrupted);
                    }
                }
                passed.settle(&ram, &mut b);
                assert!(a == b, "config {which}: pictures differ");
                assert!(ended_by_window > 1_000 && ended_by_interrupt > 10);
            }
        }
    }
}
