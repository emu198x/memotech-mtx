# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.49.3](https://github.com/emu198x/memotech-mtx/compare/emu198x-machine-memotech-mtx-v0.49.2...emu198x-machine-memotech-mtx-v0.49.3) - 2026-12-31

### Fixed

- play noise at the right speed on the Memotech MTX

## [0.49.2](https://github.com/emu198x/memotech-mtx/compare/emu198x-machine-memotech-mtx-v0.49.1...emu198x-machine-memotech-mtx-v0.49.2) - 2026-12-30

### Performance

- run the Memotech MTX with 57% less processor time

## [0.49.1](https://github.com/emu198x/memotech-mtx/compare/emu198x-machine-memotech-mtx-v0.49.0...emu198x-machine-memotech-mtx-v0.49.1) - 2026-12-29

### Performance

- run the Memotech MTX with 45% less processor time

## [0.49.0](https://github.com/emu198x/memotech-mtx/compare/emu198x-machine-memotech-mtx-v0.48.12...emu198x-machine-memotech-mtx-v0.49.0) - 2026-12-22

### Added

- [**breaking**] recognise ROMs by checksum and move to shell 0.45

## [0.48.12](https://github.com/emu198x/memotech-mtx/compare/emu198x-machine-memotech-mtx-v0.48.11...emu198x-machine-memotech-mtx-v0.48.12) - 2026-12-05

### Fixed

- *(mtx)* deliver PSG bytes on the sound strobe

## [0.48.11](https://github.com/emu198x/memotech-mtx/compare/emu198x-machine-memotech-mtx-v0.48.10...emu198x-machine-memotech-mtx-v0.48.11) - 2026-12-05

### Added

- *(mtx)* record stock BASIC cassette saves

## [0.48.10](https://github.com/emu198x/memotech-mtx/compare/emu198x-machine-memotech-mtx-v0.48.9...emu198x-machine-memotech-mtx-v0.48.10) - 2026-12-05

### Added

- *(mtx)* load cassette images through the CTC

## [0.48.9](https://github.com/emu198x/memotech-mtx/compare/emu198x-machine-memotech-mtx-v0.48.8...emu198x-machine-memotech-mtx-v0.48.9) - 2026-12-05

### Added

- *(mtx)* quick-load RUN programs after BASIC starts

### Changed

- First release under the `emu198x-machine-memotech-mtx` name. Until now the crate was
  `machine-memotech-mtx`, versioned with the Emu198x suite and unpublished.

### Fixed

- End `run_frame` at the TMS9918A raster wrap instead of its earlier VBlank
  interrupt, eliminating the short power-on frame.

## [0.2.0](https://github.com/emu198x/emu198x/releases/tag/machine-memotech-mtx-v0.2.0) - 2026-06-04

### Added

- *(mtx)* route the VDP interrupt through the Z80 CTC
- *(mtx)* boot to BASIC Ready — support paged ROMs (OS + BASIC + ASSEM)
- Z80 group on the shared debug tools (9 machines + Sord M5)
- extract Memotech MTX from donor codebase

### Fixed

- *(z80)* reliable single-instruction stepping via a retirement counter
- *(mtx)* correct port-$00 paging and I/O map so boot completes hardware init

### Other

- *(release)* independent per-machine versioning, baseline 0.2.0
- *(z80)* collapse per-machine stepping into a shared Z80Stepper trait
- rustfmt the workspace clean
