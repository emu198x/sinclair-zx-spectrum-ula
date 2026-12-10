# sinclair-zx-spectrum-ula

The video engine every ZX Spectrum-family ULA wraps, as a Rust crate you can
use on its own.

| Crate | Registry |
|---|---|
| [`emu198x-sinclair-zx-spectrum-ula`](https://github.com/emu198x/sinclair-zx-spectrum-ula/tree/main/crates/emu198x-sinclair-zx-spectrum-ula) | [crates.io](https://crates.io/crates/emu198x-sinclair-zx-spectrum-ula) |

Part of [Emu198x](https://emu198x.github.io/), a family of cycle-accurate
retro-computing emulators. The Ferranti 6C001E, Sinclair 7K010E, Amstrad
40077, Timex SCLD, Pentagon and Scorpion ULAs use it.

## What it models

The engine does the work every Spectrum-family ULA shares. Each variant
configures it with its own timing and builds its ULA around it. Contention and
port decoding differ between variants, so they stay in each variant's own
crate. The engine carries the contention delay tables and the latches those
gates read.

- **Screen:** screen and attribute fetch, and the two-stage pixel shifter.
- **Border:** the border latch, sampled every eight pixels.
- **FLASH:** the flash phase and its ink and paper swap.
- **Interrupt:** the interrupt window for each configuration.
- **Floating bus:** the byte the ULA leaves on the bus during a fetch.
- **Snow:** the effect of a refresh colliding with a video fetch.
- **Timex SCLD modes:** the documented screen-area, attribute and hi-res modes,
  including 64-column mode 6.
- **Configurations:** one `UlaConfig` each for the 48K, the 128K, the grey +2,
  the +2A/+2B/+3, the Timex PAL, the TS2068 NTSC and the Pentagon.

The engine renders into a palette-indexed `u8` framebuffer. It reads the
screen through `MemoryBus` from
[`emu198x-bus-sinclair-zx-spectrum`](https://crates.io/crates/emu198x-bus-sinclair-zx-spectrum),
which also defines the `Ula` trait the variants implement.

**Timex 64-column output.** SCLD mode 6 emits all eight pixels of a
primary-file byte followed by all eight pixels of the matching secondary-file
byte. Port `$FF` bits 3 to 5 select ink. Paper is its three-bit complement and
also fixes the border. Flash and bright are off, including ink 0 (black on
white). This follows the Timex Computer Corporation *TS2068 Technical Manual*,
Table 3.2.2-1 and section 5.2.3. Reserved modes 3, 4, 5 and 7 keep the legacy,
unqualified output. They are not four more documented modes.

The engine has one configuration per board, listed above. It does not
distinguish chip revisions within one of them. Where a revision difference is
modelled at all, it lives in the variant's own crate. I have not checked
whether any revision behaves differently.

## Using it

```rust
use emu198x_bus_sinclair_zx_spectrum::MemoryBus;
use emu198x_bus_sinclair_zx_spectrum::timing::{SCREEN_HEIGHT, SCREEN_WIDTH};
use emu198x_sinclair_zx_spectrum_ula::{CONFIG_48K, UlaEngine};

// The machine supplies the memory the engine reads the screen from.
struct Ram(Vec<u8>);

impl MemoryBus for Ram {
    fn read(&self, addr: u16) -> u8 {
        self.0[usize::from(addr)]
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.0[usize::from(addr)] = value;
    }
    fn is_contended(&self, addr: u16) -> bool {
        (0x4000..0x8000).contains(&addr)
    }
}

let memory = Ram(vec![0; 0x10000]);
let mut engine = UlaEngine::new(&CONFIG_48K);
let mut frame = vec![0u8; SCREEN_WIDTH * SCREEN_HEIGHT];

// One ULA tick; `None` means no snow this tick.
engine.tick_rendering(&memory, &mut frame, None);
```

The [API documentation](https://docs.rs/emu198x-sinclair-zx-spectrum-ula) is
on docs.rs.

**Restoring saved state.** After deserializing `UlaEngine`, call `set_config`
with the owning board's timing before calling `config()` or rendering. Both
panic if the timing is absent. The timing reference stays outside the
serialized state.

Version 0.3 adds the snow state (`snow_mode`, `snow_row`, `snow_was_armed`) to
the end of the serialized engine, so its positional layout differs from 0.2.
Version 0.2 kept the video engine's pending fetches, border output latch, VidEN
and falling-edge phase and address in serialized state, and its layout differs
from 0.1. Callers must version their enclosing save format and reject older
payloads before decoding, because the missing pipeline state cannot be
recovered exactly.

The Timex mode-6 correction keeps the positional state layout and the normal
Spectrum rendering paths, but it changes Timex mode-6 output and raises the
frame routing version from 5 to 6. A consumer that promises exact continued
output must version its Timex saves accordingly. Emu198x's own runtime uses
v18.

## How it is checked

Each row is a group of unit tests in the crate's
[source](https://github.com/emu198x/sinclair-zx-spectrum-ula/blob/main/crates/emu198x-sinclair-zx-spectrum-ula/src/lib.rs).
FUSE is an emulator, not a measurement of hardware. *Smith* is Chris Smith's
*The ZX Spectrum ULA*.

| Area | Checked against |
|---|---|
| Floating-bus byte | FUSE's `spectrum_unattached_port`, transcribed into the test and compared at every one of the 69,888 T-states of a 48K frame |
| Border timing | Smith, chapter 14 p. 134, which the tests cite for the `/AOLatch` term |
| Snow: which fetch is hit, and which row it reads | Smith, pp. 246 to 248, which the tests cite; odd-column snow and its duplication into even columns follow a 2022 to 2023 Spectrum Computing forum thread cited in a code comment |
| Timex 64-column mode | Timex *TS2068 Technical Manual*, Table 3.2.2-1 and section 5.2.3 |
| Interrupt pulse lengths, line and frame wrap, FLASH, hi-res and wide framebuffers, serialized state | Expected values in the tests. The tests name no outside source |

The variant crates test the contention gates. No test here compares the engine
with a recording from a real Spectrum. I found none.

## Known accuracy bugs

Every Emu198x chip shares one issue tracker, in the
[emulator's repository](https://github.com/emu198x/emu198x/issues?q=is%3Aissue%20is%3Aopen%20label%3Achip%3Asinclair-zx-spectrum-ula),
where this chip's issues carry the `chip:sinclair-zx-spectrum-ula` label. This
list was last checked against it on 10 December 2026.

- **A committed access does not suppress contention.** The engine has no
  `MREQT23` term, so a memory access that has already committed does not
  suppress contention that would otherwise fire. `UlaEngine::mreq_t23` is
  documented as Smith's gated D-latch, chapter 18, figure 18-15, but the
  contention path does not use it to cancel a re-armed gate in T2 and T3.
  ([emu198x#2658](https://github.com/emu198x/emu198x/issues/2658))

## Uncertainties

These are places where I don't know that the crate is right.

- **Reserved Timex modes.** Reserved modes 3, 4, 5 and 7 are still
  unqualified. The other SCLD modes are not yet verified for contention and
  colour output against board evidence.
  ([emu198x#2519](https://github.com/emu198x/emu198x/issues/2519))
- **Timex mode-6 brightness.** The crate sets bright off, from the TS2068
  manual's explicit statement. Fuse agrees on byte-column order and
  complementary colours, but sets bright in its conversion table. This does
  not claim analogue RGB calibration.
- **Snow on the Amstrad 40077 and the Timex SCLD.** It is not known whether
  either shows a refresh or fetch artefact on its own hardware. The documented
  Ferranti snow mechanism alone does not establish the expected result for
  these chips.
  ([emu198x#2519](https://github.com/emu198x/emu198x/issues/2519))
- **The +2A contention window is fitted.** `DELAY_TABLE_PLUS2A` is measured
  against FUSE, not derived. No primary description of the Amstrad gate array's
  clock-withholding window is held. Deriving the window from the hardware
  remains open.
- **Timex PAL timing.** Measurements of Sinclair ULA phases do not establish the
  SCLD's timing.
- **TS2068 NTSC constants.** They come from Timex documentation, not from
  Smith, who covers a different, unreleased NTSC ULA.
- **128K-family rendering and the catalogue.** The change to two ULA edges per
  five master-clock ticks (routing version 4) was recorded as ahead of the
  Spectrum catalogue manifest until the affected entries were reviewed and
  re-captured. I have not checked whether that has happened.

## Not modelled

- **ULAplus.** There is no ULAplus register device and no port wiring. The
  engine emits standard colour indices and applies normal BRIGHT and FLASH.
  ([emu198x#56](https://github.com/emu198x/emu198x/issues/56))

## Reporting a difference from real hardware

Open an issue on
[emu198x/emu198x](https://github.com/emu198x/emu198x/issues/new/choose),
whether you use this crate on its own or inside the emulator. This
repository takes pull requests but not issues, so that every report is in
one place and nobody has to know which chip is at fault before filing.

The most useful reports name the Spectrum model and ULA revision, include the
program or sequence of port accesses, and say what real hardware does and how
you know: a manual page, a recording, or a test from a published suite.

## Contributing

See the [contributing guide](https://github.com/emu198x/.github/blob/main/CONTRIBUTING.md).
A fix should cite the hardware source it follows and come with a test that
fails without it.

## Releases and licence

The crate is versioned on its own and bumps only when it changes; see the
[changelog](https://github.com/emu198x/sinclair-zx-spectrum-ula/blob/main/crates/emu198x-sinclair-zx-spectrum-ula/CHANGELOG.md).
Releases go through release-plz: merging its release pull request tags the
crate and publishes it.

Licensed GPL-2.0-or-later.
