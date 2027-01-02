# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.9](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.8...emu198x-sinclair-zx-spectrum-ula-v0.3.9) - 2027-01-02

### Added

- let a Spectrum ULA show ULAplus's 64 colours

## [0.3.8](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.7...emu198x-sinclair-zx-spectrum-ula-v0.3.8) - 2026-12-30

### Added

- tell a machine how long the ULA leaves the CPU alone

## [0.3.7](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.6...emu198x-sinclair-zx-spectrum-ula-v0.3.7) - 2026-12-29

### Performance

- let a machine leave drawing until something could notice it

## [0.3.6](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.5...emu198x-sinclair-zx-spectrum-ula-v0.3.6) - 2026-12-24

### Added

- offer the crate under MIT or Apache-2.0

## [0.3.5](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.4...emu198x-sinclair-zx-spectrum-ula-v0.3.5) - 2026-12-24

### Fixed

- write the shared video engine's borrowed parts from hardware sources

## [0.3.4](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.3...emu198x-sinclair-zx-spectrum-ula-v0.3.4) - 2026-12-24

### Added

- *(spectrum-ula)* save an engine without its snow state

## [0.3.3](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.2...emu198x-sinclair-zx-spectrum-ula-v0.3.3) - 2026-12-23

### Fixed

- *(spectrum-ula)* keep the TS2068's top border next to its screen

## [0.3.2](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.1...emu198x-sinclair-zx-spectrum-ula-v0.3.2) - 2026-12-23

### Fixed

- *(spectrum-ula)* derive the fetch phases and addresses from Smith's book

## [0.3.1](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.3.0...emu198x-sinclair-zx-spectrum-ula-v0.3.1) - 2026-11-30

### Fixed

- *(ula)* require board timing after snapshot restore
- *(timex)* clock both shifters on narrow hi-res output

## [0.3.0](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.2.1...emu198x-sinclair-zx-spectrum-ula-v0.3.0) - 2026-11-03

### Fixed

- **Breaking:** snow hits one fetch pair, decided where the refresh begins: one beginning at fetch phase 3 gives the first pair (an odd column) the refresh's row; one beginning at phase 7 makes the second pair repeat the first. Three fields are added to the serialized engine, so 0.2 saves must be rejected
- snow corrupts only the video fetch's DRAM row (A0–A6, from `R[6:0]`), keeping the ULA's column, instead of reading the whole refresh address

## [0.2.1](https://github.com/emu198x/sinclair-zx-spectrum-ula/compare/emu198x-sinclair-zx-spectrum-ula-v0.2.0...emu198x-sinclair-zx-spectrum-ula-v0.2.1) - 2026-11-03

### Fixed

- Render Timex mode 6 as complete character columns

## 0.1.0

### Added

- The shared Spectrum-family ULA engine, `UlaEngine`, with its per-variant
  `UlaConfig`s, contention and delay tables, `snow_address`,
  `floating_bus_byte`, `FRAME_ROUTING_VERSION`, and the `attr_to_indices` and
  `attr_flash` attribute decoders. They moved here unchanged from the
  `ula_engine` and `palette` modules of `common-sinclair-zx-spectrum`, the
  family's glue, which re-exports them under those paths.
