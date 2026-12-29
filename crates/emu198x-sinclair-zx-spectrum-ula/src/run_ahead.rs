//! Counting now and drawing later.
//!
//! The counters, interrupt and CPU clock have to be right on every half-cycle.
//! The picture only has to be right when something could change or see it, so
//! a chip may count half-cycles with [`UlaEngine::count_without_drawing`] and
//! draw them together with [`UlaEngine::settle`]. The result is the same as
//! calling [`UlaEngine::tick_rendering`] every time.

use super::{MEM_TABLE, UlaConfig, UlaEngine, attr_flash, attr_to_indices};
use emu198x_bus_sinclair_zx_spectrum::MemoryBus;
use emu198x_bus_sinclair_zx_spectrum::timing::{SCREEN_HEIGHT, SCREEN_WIDTH};

impl UlaEngine {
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
            && self.fb_width == SCREEN_WIDTH
            && framebuffer.len() >= SCREEN_WIDTH * SCREEN_HEIGHT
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
        let row = (usize::from(self.scan) + 48) * SCREEN_WIDTH;
        for (n, pixel) in framebuffer[row + x..row + x + 8].iter_mut().enumerate() {
            *pixel = if bits & (0x80 >> n) != 0 { ink } else { paper };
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

    fn fill_border(&self, cfg: &UlaConfig, framebuffer: &mut [u8], from: u16, to: u16) {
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
        let row = y as usize * SCREEN_WIDTH;
        let mut fill = |from: u16, to: u16, offset: i32| {
            if from < to {
                let x = |p: u16| (i32::from(p) + offset).clamp(0, SCREEN_WIDTH as i32) as usize;
                framebuffer[row + x(from)..row + x(to)].fill(self.border_aolatch);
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
    /// flash and frame ends landing anywhere.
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
            }
        }
    }
}
