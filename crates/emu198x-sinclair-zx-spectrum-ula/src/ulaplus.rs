//! ULAplus: 64 programmable colours in place of the ULA's fixed fifteen.
//!
//! It is a later add-on, not part of any Sinclair ULA, so an engine has none
//! until [`UlaEngine::set_ulaplus`] fits one. The source is the *ULAplus*
//! specification, version 1.1e (ZX Design and Media). Its Timex screen modes
//! are optional, and hi-res is not covered here: that keeps the ordinary
//! colours.
//!
//! A program may change a colour while the picture is being drawn, and what
//! the beam has passed must keep the old one. So the colour of each pixel is
//! kept as it is drawn, in [`UlaPlus::picture`]. The framebuffer still gets
//! the ordinary ULA's colours.

use super::UlaEngine;

/// Port that selects a register. It can only be written.
pub const ULAPLUS_REGISTER_PORT: u16 = 0xBF3B;
/// Port that writes and reads the selected register.
pub const ULAPLUS_DATA_PORT: u16 = 0xFF3B;

/// Set in a [`UlaPlus::picture`] pixel whose low eight bits are a colour from
/// the ULAplus palette. Without it, they index the ordinary 16 colours.
pub const ULAPLUS_COLOUR: u16 = 0x0100;

const ENTRIES: usize = 64;

/// A ULAplus's registers, and the picture in the colours it showed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "Saved", into = "Saved")]
pub struct UlaPlus {
    /// The palette entry that the data port reaches, or `None` for the mode.
    entry: Option<u8>,
    /// The last byte written to the mode register. Bit 0 turns the palette on.
    mode: u8,
    palette: [u8; ENTRIES],
    picture: Vec<u16>,
}

/// The saved form. Serde has no implementation for a 64-byte array.
#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    entry: Option<u8>,
    mode: u8,
    palette: Vec<u8>,
    picture: Vec<u16>,
}

impl From<UlaPlus> for Saved {
    fn from(plus: UlaPlus) -> Self {
        Self {
            entry: plus.entry,
            mode: plus.mode,
            palette: plus.palette.to_vec(),
            picture: plus.picture,
        }
    }
}

impl TryFrom<Saved> for UlaPlus {
    type Error = &'static str;

    fn try_from(saved: Saved) -> Result<Self, Self::Error> {
        if saved.entry.is_some_and(|n| usize::from(n) >= ENTRIES) {
            return Err("ULAplus palette entry out of range");
        }
        let in_range = |&p: &u16| p < 16 || (ULAPLUS_COLOUR..2 * ULAPLUS_COLOUR).contains(&p);
        if !saved.picture.iter().all(in_range) {
            return Err("ULAplus pixel out of range");
        }
        Ok(Self {
            entry: saved.entry,
            mode: saved.mode,
            palette: saved
                .palette
                .try_into()
                .map_err(|_| "ULAplus palette is not 64 entries")?,
            picture: saved.picture,
        })
    }
}

impl UlaPlus {
    /// A ULAplus as it is at power-on, fitted to a machine showing
    /// `framebuffer`.
    ///
    /// The palette is off, so the picture is the ordinary one. The
    /// specification does not give the entries' first values; they start at 0,
    /// which is black.
    #[must_use]
    pub fn new(framebuffer: &[u8]) -> Self {
        Self {
            entry: Some(0),
            mode: 0,
            palette: [0; ENTRIES],
            picture: framebuffer.iter().map(|&pixel| u16::from(pixel)).collect(),
        }
    }

    /// Whether a write to `port` reaches the ULAplus.
    #[must_use]
    pub const fn claims_write(port: u16) -> bool {
        matches!(port, ULAPLUS_REGISTER_PORT | ULAPLUS_DATA_PORT)
    }

    /// Whether the ULAplus answers a read of `port`. Only the data port does.
    #[must_use]
    pub const fn claims_read(port: u16) -> bool {
        port == ULAPLUS_DATA_PORT
    }

    /// Writes a port, ignoring any the ULAplus does not claim.
    ///
    /// A colour changes from the next pixel drawn, so first call
    /// [`UlaEngine::settle`] for those the beam has already passed.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            ULAPLUS_REGISTER_PORT => match value >> 6 {
                0 => self.entry = Some(value),
                // The mode group's low bits set the optional Timex modes.
                1 => self.entry = None,
                // The other two groups are reserved.
                _ => {}
            },
            ULAPLUS_DATA_PORT => match self.entry {
                Some(entry) => self.palette[usize::from(entry)] = value,
                None => self.mode = value,
            },
            _ => {}
        }
    }

    /// Reads the data port: the last byte written to the selected register.
    #[must_use]
    pub fn read(&self) -> u8 {
        self.entry
            .map_or(self.mode, |entry| self.palette[usize::from(entry)])
    }

    /// Whether the program has turned the 64-colour palette on.
    #[must_use]
    pub const fn palette_on(&self) -> bool {
        self.mode & 1 != 0
    }

    /// The 64 colours, each `GGGRRRBB`: four tables, chosen by the FLASH and
    /// BRIGHT bits, of eight INK colours and then eight PAPER ones.
    #[must_use]
    pub const fn palette(&self) -> &[u8; ENTRIES] {
        &self.palette
    }

    /// Every pixel as it was drawn, laid out like the framebuffer. See
    /// [`ULAPLUS_COLOUR`].
    #[must_use]
    pub fn picture(&self) -> &[u16] {
        &self.picture
    }

    /// The red, green and blue of a `GGGRRRBB` colour.
    ///
    /// Blue's missing low bit is the OR of its other two. Each three bits are
    /// then repeated to fill eight.
    #[must_use]
    pub const fn rgb(colour: u8) -> [u8; 3] {
        const fn widen(bits: u8) -> u8 {
            bits << 5 | bits << 2 | bits >> 1
        }
        let blue = colour & 3;
        let blue = blue << 1 | (blue != 0) as u8;
        [widen(colour >> 2 & 7), widen(colour >> 5), widen(blue)]
    }

    /// What is shown where the ordinary ULA shows `plain`.
    #[inline]
    fn colour(&self, plain: u8, entry: u8) -> u16 {
        if self.palette_on() {
            ULAPLUS_COLOUR | u16::from(self.palette[usize::from(entry)])
        } else {
            u16::from(plain)
        }
    }

    // Most machines have no ULAplus, so the drawing below is kept out of the
    // way of the engine's own.

    /// Keeps a run of framebuffer pixels that have no ULAplus colour.
    #[cold]
    #[inline(never)]
    pub(super) fn draw_plain(&mut self, from: usize, pixels: &[u8]) {
        for (kept, &pixel) in self.picture.iter_mut().skip(from).zip(pixels) {
            *kept = u16::from(pixel);
        }
    }

    /// Keeps a run of border, which takes the PAPER colours of the first table.
    #[cold]
    #[inline(never)]
    pub(super) fn draw_border(&mut self, from: usize, pixels: usize, border: u8) {
        let colour = self.colour(border, 8 + border);
        for kept in self.picture.iter_mut().skip(from).take(pixels) {
            *kept = colour;
        }
    }

    /// Keeps the leading `dots` of `bits`, each `wide` pixels across. FLASH
    /// and BRIGHT choose the colours, so FLASH does not flash.
    #[cold]
    #[inline(never)]
    pub(super) fn draw_dots(
        &mut self,
        from: usize,
        pixels: &[u8],
        wide: usize,
        attr: u8,
        bits: u8,
    ) {
        if !self.palette_on() {
            return self.draw_plain(from, pixels);
        }
        let table = attr >> 6 << 4;
        let ink = self.colour(0, table | attr & 7);
        let paper = self.colour(0, table | 8 | attr >> 3 & 7);
        let kept = self.picture.iter_mut().skip(from).take(pixels.len());
        for (n, kept) in kept.enumerate() {
            *kept = if bits & (0x80 >> (n / wide)) != 0 {
                ink
            } else {
                paper
            };
        }
    }
}

impl UlaEngine {
    /// Fits a ULAplus, or takes it out with `None`. One made by
    /// [`UlaPlus::new`] is fresh; one from [`Self::ulaplus`] carries on.
    ///
    /// The engine does not save it with the rest of its state. A machine that
    /// has one saves it separately, so that other saves stay as they were.
    pub fn set_ulaplus(&mut self, ulaplus: Option<UlaPlus>) {
        self.ulaplus = ulaplus.map(Box::new);
    }

    /// The ULAplus, if one is fitted.
    #[must_use]
    pub fn ulaplus(&self) -> Option<&UlaPlus> {
        self.ulaplus.as_deref()
    }

    /// The ULAplus, to write to. See [`UlaPlus::write`].
    pub fn ulaplus_mut(&mut self) -> Option<&mut UlaPlus> {
        self.ulaplus.as_deref_mut()
    }

    /// Whether `port` is one of a fitted ULAplus's two. The CPU waits for the
    /// ULA to reach them, as it does for the ULA's own even ports: the
    /// ULAplus FAQ (Source Solutions, 2019) gives them "the same contention"
    /// as port `$FE`.
    ///
    /// Ask only during an I/O cycle. It is kept out of line so that the other
    /// ticks of the CPU clock don't pay for it.
    #[cold]
    #[inline(never)]
    #[must_use]
    pub fn is_ulaplus_port(&self, port: u16) -> bool {
        self.ulaplus.is_some() && UlaPlus::claims_write(port)
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::ENTRIES;

    const REGISTER: u16 = ULAPLUS_REGISTER_PORT;
    const DATA: u16 = ULAPLUS_DATA_PORT;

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

    /// An engine with its palette on and entry n holding colour `n * 3 + 1`,
    /// so no two entries match and none is the colour of an empty one.
    fn fitted() -> (UlaEngine, Vec<u8>) {
        let mut ula = UlaEngine::new(&CONFIG_48K);
        let framebuffer = vec![0; SCREEN_WIDTH * SCREEN_HEIGHT];
        let mut plus = UlaPlus::new(&framebuffer);
        for entry in 0..ENTRIES as u8 {
            plus.write(REGISTER, entry);
            plus.write(DATA, entry * 3 + 1);
        }
        plus.write(REGISTER, 0x40);
        plus.write(DATA, 1);
        ula.set_ulaplus(Some(plus));
        (ula, framebuffer)
    }

    fn entry(n: u8) -> u16 {
        ULAPLUS_COLOUR | u16::from(n * 3 + 1)
    }

    fn run(ula: &mut UlaEngine, ram: &Ram, framebuffer: &mut [u8], dots: u32) {
        for _ in 0..dots {
            ula.count_without_drawing();
        }
        ula.settle(ram, framebuffer);
    }

    fn shown(ula: &UlaEngine, x: usize, y: usize) -> u16 {
        ula.ulaplus().expect("fitted").picture()[y * SCREEN_WIDTH + x]
    }

    const FRAME: u32 = 448 * 312;

    #[test]
    fn the_data_port_reads_back_the_selected_register() {
        let mut plus = UlaPlus::new(&[]);
        assert_eq!((plus.read(), plus.palette_on()), (0, false));
        plus.write(REGISTER, 63);
        plus.write(DATA, 0xA5);
        plus.write(REGISTER, 2);
        plus.write(DATA, 0x5A);
        assert_eq!((plus.palette()[63], plus.palette()[2]), (0xA5, 0x5A));
        plus.write(REGISTER, 63);
        assert_eq!(plus.read(), 0xA5);

        // The mode group, whatever its low bits. Bit 0 is the switch.
        plus.write(REGISTER, 0x47);
        for (value, on) in [(1, true), (0xFE, false), (0xFF, true), (0, false)] {
            plus.write(DATA, value);
            assert_eq!((plus.read(), plus.palette_on()), (value, on));
        }

        // A reserved group leaves the selection alone.
        plus.write(REGISTER, 2);
        for reserved in [0x80, 0xC0, 0xFF] {
            plus.write(REGISTER, reserved);
            assert_eq!(plus.read(), 0x5A);
        }
        // Other ports with the same low byte are not ULAplus's.
        for port in [0x003B, 0x7F3B, 0xFD3B, 0xBFFD, 0xFF3A] {
            assert!(!UlaPlus::claims_write(port) && !UlaPlus::claims_read(port));
            plus.write(port, 0x11);
            assert_eq!(plus.read(), 0x5A);
        }
        assert!(UlaPlus::claims_write(REGISTER) && !UlaPlus::claims_read(REGISTER));
        assert!(UlaPlus::claims_write(DATA) && UlaPlus::claims_read(DATA));
    }

    #[test]
    fn its_ports_are_the_ulas_only_when_it_is_fitted() {
        let mut engine = UlaEngine::new(&CONFIG_48K);
        for fitted in [false, true] {
            assert!(!engine.is_ulaplus_port(0xBF3A) && !engine.is_ulaplus_port(0xBFFD));
            assert_eq!(engine.is_ulaplus_port(REGISTER), fitted);
            assert_eq!(engine.is_ulaplus_port(DATA), fitted);
            engine.set_ulaplus(Some(UlaPlus::new(&[0; 16])));
        }
    }

    /// The specification's scaling: bits `hml` become `hmlhmlhm`.
    #[test]
    fn colours_widen_to_eight_bits_as_specified() {
        assert_eq!(UlaPlus::rgb(0x00), [0, 0, 0]);
        assert_eq!(UlaPlus::rgb(0xFF), [255, 255, 255]);
        assert_eq!(UlaPlus::rgb(0xA0), [0, 0b1011_0110, 0]);
        assert_eq!(UlaPlus::rgb(0x18), [0b1101_1011, 0, 0]);
        assert_eq!(UlaPlus::rgb(0x24), [0b0010_0100, 0b0010_0100, 0]);
        // Blue has two bits, and its third is their OR.
        assert_eq!(UlaPlus::rgb(0b01), [0, 0, 0b0110_1101]);
        assert_eq!(UlaPlus::rgb(0b10), [0, 0, 0b1011_0110]);
        // The specification's equivalent of ordinary white.
        assert_eq!(UlaPlus::rgb(0b1011_0110), [0xB6; 3]);
    }

    /// Every attribute, with FLASH in either phase, and every border colour.
    #[test]
    fn attributes_and_border_choose_the_specified_entries() {
        let (mut ula, mut framebuffer) = fitted();
        let mut bare = ula.clone();
        bare.set_ulaplus(None);
        let mut without = framebuffer.clone();
        let mut ram = Ram(vec![0; 65536]);
        for column in 0..0x1800 {
            ram.0[0x4000 + column] = 0xF0;
        }
        for n in 0..256 {
            ram.0[0x5800 + n] = n as u8;
        }
        for flash_active in [false, true] {
            for border in 0..8 {
                ula.write_fe(border);
                ula.flash_active = flash_active;
                run(&mut ula, &ram, &mut framebuffer, FRAME);
                bare.write_fe(border);
                bare.flash_active = flash_active;
                run(&mut bare, &ram, &mut without, FRAME);
                assert!(framebuffer == without, "the ordinary picture changed");
                for attr in 0..=255_u8 {
                    let x = 48 + usize::from(attr % 32) * 8;
                    let y = 48 + usize::from(attr / 32) * 8;
                    let table = (attr >> 7) * 2 + (attr >> 6 & 1);
                    let ink = table * 16 + (attr & 7);
                    let paper = table * 16 + 8 + (attr >> 3 & 7);
                    for row in [y, y + 7] {
                        assert_eq!(shown(&ula, x, row), entry(ink), "{attr:#04x}");
                        assert_eq!(shown(&ula, x + 3, row), entry(ink), "{attr:#04x}");
                        assert_eq!(shown(&ula, x + 4, row), entry(paper), "{attr:#04x}");
                        assert_eq!(shown(&ula, x + 7, row), entry(paper), "{attr:#04x}");
                    }
                }
                for (x, y) in [(0, 0), (0, 100), (351, 100), (175, SCREEN_HEIGHT - 1)] {
                    assert_eq!(shown(&ula, x, y), entry(8 + border));
                }
            }
        }
    }

    /// A change part-way along a line shows from there on, in the picture and
    /// the border, whether it is to a colour or to the palette's switch.
    #[test]
    fn a_change_leaves_what_the_beam_has_drawn() {
        let (mut ula, mut framebuffer) = fitted();
        let mut ram = Ram(vec![0; 65536]);
        ram.0[0x5800..0x5B00].fill(0x38);
        ula.write_fe(7);
        run(&mut ula, &ram, &mut framebuffer, FRAME);

        // Line 100, 100 pixels into the screen.
        run(&mut ula, &ram, &mut framebuffer, 448 * 100 + 12 + 100);
        let plus = ula.ulaplus_mut().expect("fitted");
        plus.write(REGISTER, 15);
        plus.write(DATA, 0xFE);
        let new = ULAPLUS_COLOUR | 0xFE;
        run(&mut ula, &ram, &mut framebuffer, 448 * 10);
        assert_eq!(shown(&ula, 48 + 99, 148), entry(15));
        assert_eq!(shown(&ula, 48 + 100, 148), new);
        assert_eq!(shown(&ula, 0, 147), entry(15));
        assert_eq!(shown(&ula, 351, 148), new);
        assert_eq!(shown(&ula, 48 + 99, 158), new);

        // Ten lines down, turn the palette off; ten more, and on again.
        let plus = ula.ulaplus_mut().expect("fitted");
        plus.write(REGISTER, 0x40);
        plus.write(DATA, 0);
        run(&mut ula, &ram, &mut framebuffer, 448 * 10);
        ula.ulaplus_mut().expect("fitted").write(DATA, 1);
        run(&mut ula, &ram, &mut framebuffer, 448 * 10);
        assert_eq!(shown(&ula, 48 + 99, 158), new);
        assert_eq!(shown(&ula, 48 + 100, 158), 7);
        assert_eq!(shown(&ula, 48 + 99, 168), 7);
        assert_eq!(shown(&ula, 48 + 100, 168), new);
    }

    #[test]
    fn a_save_carries_on_from_the_middle_of_a_frame() {
        let (mut ula, mut framebuffer) = fitted();
        let ram = Ram((0..65536).map(|n| (n * 7) as u8).collect());
        run(&mut ula, &ram, &mut framebuffer, FRAME / 3);
        let saved = postcard::to_allocvec(ula.ulaplus().expect("fitted")).expect("saves");
        let mut restored = ula.clone();
        restored.set_ulaplus(Some(postcard::from_bytes(&saved).expect("loads")));
        let mut again = framebuffer.clone();
        run(&mut ula, &ram, &mut framebuffer, FRAME / 3);
        run(&mut restored, &ram, &mut again, FRAME / 3);
        assert!(ula.ulaplus() == restored.ulaplus());

        // A palette entry past the last one is refused.
        let mut bad = saved.clone();
        bad[..2].copy_from_slice(&[1, 64]);
        assert!(postcard::from_bytes::<UlaPlus>(&bad).is_err());
    }
}
