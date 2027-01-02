# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.49.4](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.49.3...emu198x-runtime-memotech-mtx-v0.49.4) - 2027-01-02

### Fixed

- keep the shift on characters typed on the Memotech MTX

## [0.49.3](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.49.2...emu198x-runtime-memotech-mtx-v0.49.3) - 2026-12-31

### Fixed

- play noise at the right speed on the Memotech MTX

## [0.49.2](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.49.1...emu198x-runtime-memotech-mtx-v0.49.2) - 2026-12-30

### Performance

- run the Memotech MTX with 57% less processor time

## [0.49.1](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.49.0...emu198x-runtime-memotech-mtx-v0.49.1) - 2026-12-29

### Performance

- run the Memotech MTX with 45% less processor time

## [0.49.0](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.48.12...emu198x-runtime-memotech-mtx-v0.49.0) - 2026-12-22

### Added

- [**breaking**] recognise ROMs by checksum and move to shell 0.45

### Dependencies

- *(deps)* bump format198x-memotech-mtx-mtx from 0.1.0 to 0.2.1

## [0.48.12](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.48.11...emu198x-runtime-memotech-mtx-v0.48.12) - 2026-12-05

### Fixed

- *(mtx)* deliver PSG bytes on the sound strobe

## [0.48.11](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.48.10...emu198x-runtime-memotech-mtx-v0.48.11) - 2026-12-05

### Added

- *(mtx)* record stock BASIC cassette saves

## [0.48.10](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.48.9...emu198x-runtime-memotech-mtx-v0.48.10) - 2026-12-05

### Added

- *(mtx)* load cassette images through the CTC

## [0.48.9](https://github.com/emu198x/memotech-mtx/compare/emu198x-runtime-memotech-mtx-v0.48.8...emu198x-runtime-memotech-mtx-v0.48.9) - 2026-12-05

### Added

- *(mtx)* quick-load RUN programs after BASIC starts

### Changed

- First release under the `emu198x-runtime-memotech-mtx` name. Until now the crate was
  `runtime-memotech-mtx`, versioned with the Emu198x suite and unpublished.
- Advance live-machine snapshots to version 3 and rehydrate the Z80 walker sequence before resumed execution; version 2 cannot preserve accepted interrupt response identity

## [0.2.0](https://github.com/emu198x/emu198x/releases/tag/runtime-memotech-mtx-v0.2.0) - 2026-06-04

### Added

- *(mtx)* boot to BASIC Ready — support paged ROMs (OS + BASIC + ASSEM)
- Z80 group on the shared debug tools (9 machines + Sord M5)
- *(mtx)* operational parity — runtime crate, MCP server, shell-backed script

### Other

- *(release)* independent per-machine versioning, baseline 0.2.0
- rustfmt the workspace clean
- workspace clippy autofix sweep
