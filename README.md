# memotech-mtx

The Memotech MTX500 and MTX512, a Z80A home computer from 1983, as Rust crates
you can use on their own: the machine and a headless runtime.

| Crate | Registry |
|---|---|
| [`emu198x-machine-memotech-mtx`](https://github.com/emu198x/memotech-mtx/tree/main/crates/emu198x-machine-memotech-mtx) | [crates.io](https://crates.io/crates/emu198x-machine-memotech-mtx) |
| [`emu198x-runtime-memotech-mtx`](https://github.com/emu198x/memotech-mtx/tree/main/crates/emu198x-runtime-memotech-mtx) | [crates.io](https://crates.io/crates/emu198x-runtime-memotech-mtx) |

Part of [Emu198x](https://emu198x.github.io/), a family of cycle-accurate
retro-computing emulators. The Emu198x Memotech MTX binary and the browser
fleet use these crates.

## What it models

This is a whole machine, not a chip. The crates split it like this:

- **`emu198x-machine-memotech-mtx`** is the board: a Z80A at 4 MHz, a TMS9918A
  video chip whose interrupt feeds a Z80 CTC, an SN76489 sound chip, the
  keyboard, the memory paging on port `$00`, and cassette input and output.
- **`emu198x-runtime-memotech-mtx`** wraps the board for a host. It holds the
  machine profiles, input, media loading, audio and snapshots.

The MTX500 has 32 KB of RAM and the MTX512 has 64 KB. The memory has an 8 KB OS
ROM and paged 8 KB ROMs at `$2000-$3FFF`. A stock machine has BASIC and ASSEM,
and the boot path calls into ASSEM. In the CP/M mode of the paging byte the
whole address space is RAM.

The crates ship no firmware. The caller supplies the ROM.

The runtime recognises the ROMs in MAME's `mtx512` set by checksum, so it finds
them in the ROM directory as zips or loose files under any name.

The two models are the same board with different amounts of RAM. The source
covers nothing beyond them, and I have not checked whether any board revision
behaves differently.

## Using it

```rust
use emu198x_machine_memotech_mtx::{Mtx, MtxModel};

let rom = vec![0u8; 24 * 1024];
let mut mtx = Mtx::new(rom, MtxModel::Mtx512).expect("a valid ROM size");
let _tstates = mtx.run_frame();
let _pixels = mtx.framebuffer();
```

The [API documentation](https://docs.rs/emu198x-machine-memotech-mtx) is on
docs.rs, and so is the
[runtime's](https://docs.rs/emu198x-runtime-memotech-mtx).

## How it is checked

Each row is a group of tests in the `tests/` folders of the
[machine](https://github.com/emu198x/memotech-mtx/tree/main/crates/emu198x-machine-memotech-mtx/tests)
and
[runtime](https://github.com/emu198x/memotech-mtx/tree/main/crates/emu198x-runtime-memotech-mtx/tests)
crates.

The real ROM cannot be copied to a public runner, so most tests here use
firmware this project wrote. The tests that need the real ROM are marked
`#[ignore]` and run only when it is present locally.

| Area | Checked against |
|---|---|
| The machine starts and runs code from the ROM socket, and a frame reaches the framebuffer | Firmware written for this project. The test says it does not prove the real firmware boots |
| Boot to the BASIC `Ready` prompt, through the ASSEM ROM | The real OS, BASIC and ASSEM ROMs, locally and ignored by default. Nothing is compared with a hardware recording |
| VDP interrupt through the CTC, in IM 2 | Guest code written for this project. The test header says it follows MEMU's CTC setup (channel 0, falling edge, count 1) and notes that MAME inverts the VDP callback before CTC trigger 0 |
| Z80 speed | A `NOP` costing four T-states. The test names no source for the figure |
| Memory paging | The source says it is modelled on MEMU. The tests name no document |
| Cassette load and save, snapshots, media, profiles | The crates' own behaviour; the tests name no outside source |

MEMU and MAME are implementations, not measurements of hardware. The port map
in the source cites Memotech's *MTX Series Operators Manual*, section 9. No
test here compares the crates with a recording from a real MTX.

## Known accuracy bugs

Every Emu198x chip shares one issue tracker, in the
[emulator's repository](https://github.com/emu198x/emu198x/issues?q=is%3Aissue%20is%3Aopen%20label%3Achip%3Amemotech-mtx),
where this machine's issues carry the `chip:memotech-mtx` label. This list was
last checked against it on 10 December 2026.

No accuracy bugs are open against this machine. One open issue, listed under
Uncertainties, tracks verification work.

## Uncertainties

These are places where I don't know that the crates are right.

- **CTC interrupt latency.** The polarity, vector and `RETI` handling of the
  VDP interrupt through the CTC were checked against MEMU. MEMU has no
  pin-level edge selection and schedules its video update coarsely, so it
  cannot establish the exact delay from the VDP edge to the Z80 interrupt.
  ([emu198x#267](https://github.com/emu198x/emu198x/issues/267))
- **Sound chip cadence in the whole machine.** The comparison of the SN76489's
  clocking and delivery against a known program is not finished. MEMU cannot
  settle the native-clock phase.
  ([emu198x#267](https://github.com/emu198x/emu198x/issues/267))

## Not modelled

- **The printer.** Reads of port `$00` return `$FF`, and printer data writes
  are dropped. A sink alone would not establish the hardware's handshake
  timing.
  ([emu198x#264](https://github.com/emu198x/emu198x/issues/264))
- **Disks.** The CP/M paging mode exists, but there is no disk controller
  behind it, so CP/M cannot boot. The FDX, HDX, SDX and CFX interfaces are
  absent.
  ([emu198x#268](https://github.com/emu198x/emu198x/issues/268))
- **The RS128.** There is no 128 KB model with the built-in RS232.
  ([emu198x#269](https://github.com/emu198x/emu198x/issues/269))
- **Optional paged ROMs.** The Noddy and SuperPascal ROMs are not wired in as
  selectable firmware, although the machine pages any number of 8 KB ROMs.
  ([emu198x#269](https://github.com/emu198x/emu198x/issues/269))
- **The Z80 PIO and DART.** Reads of their ports return open bus and writes
  are dropped.
  ([emu198x#269](https://github.com/emu198x/emu198x/issues/269))

## Reporting a difference from real hardware

Open an issue on
[emu198x/emu198x](https://github.com/emu198x/emu198x/issues/new/choose),
whether you use these crates on their own or inside the emulator. This
repository takes pull requests but not issues, so that every report is in
one place and nobody has to know which crate is at fault before filing.

The most useful reports name the MTX model, include the program or register
sequence, and say what real hardware does and how you know: a manual page, a
recording, or a photograph.

## Contributing

See the [contributing guide](https://github.com/emu198x/.github/blob/main/CONTRIBUTING.md).
A fix should cite the hardware source it follows and come with a test that
fails without it.

## Releases and licence

Each crate is versioned on its own and bumps only when it changes; see the
changelog in each crate's folder, such as the
[machine crate's](https://github.com/emu198x/memotech-mtx/blob/main/crates/emu198x-machine-memotech-mtx/CHANGELOG.md).
Releases go through release-plz: merging its release pull request tags the
crates that changed and publishes them.

Licensed GPL-2.0-or-later.
