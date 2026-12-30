//! Memotech MTX500 / MTX512 (1983) — Z80A + TMS9918A + SN76489.
//!
//! Fresh-write against the workspace pin-driven bus pattern (RULES.md
//! rule 6). Donor at `Emu198x-Oldest/crates/emu198x-machine-memotech-mtx/`
//! used the deprecated `emu_core::Bus` callback; the wiring here goes
//! through [`emu198x_zilog_z80::Z80`]'s public pin fields and `bus_request()`
//! collapse.
//!
//! # The Memotech MTX
//!
//! UK-built Z80A home computer from Memotech (1983) — aluminium case,
//! pro-grade keyboard, MTX BASIC + Noddy + SuperPascal ROMs.
//! Critically respected; commercially overshadowed by the cheaper
//! Spectrum.
//!
//! - **CPU:** Zilog Z80A at 4 MHz
//! - **VDP:** TI TMS9918A (PAL), interrupt drives Z80 INT
//! - **PSG:** TI SN76489 at 4 MHz (internal ÷16 to 250 kHz)
//! - **RAM:** 32 KB (MTX500) or 64 KB (MTX512)
//! - **ROM:** 8 KB OS plus paged 8 KB ROMs at `$2000-$3FFF` — a stock
//!   machine has BASIC (subpage 0) and ASSEM (subpage 1); the cold-start
//!   path calls into ASSEM, so OS+BASIC alone stops at the first such call.
//!
//! # Memory paging (port `$00`)
//!
//! The paging byte is `RELCPMH(b7) | ROM-subpage(b4-6) | RAM-page P(b0-3)`.
//! In **normal mode** (`RELCPMH=0`) the OS ROM is fixed at `$0000-$1FFF` and
//! BASIC at `$2000-$3FFF` (ROM subpage 0); 16 KB RAM blocks page through
//! `$4000-$7FFF` (block `2P+2`) and `$8000-$BFFF` (block `2P+1`), with
//! `$C000-$FFFF` fixed to block 0. In **CP/M mode** (`RELCPMH=1`) the whole
//! space is RAM. Modelled on MEMU's `mem_set_iobyte` (`src/memu/mem.c`);
//! see [`Mtx::resolve`]. The donor emulator's "bit 0 = page 0 RAM" reading
//! was wrong — it paged the executing OS ROM out during the boot RAM test.
//!
//! # I/O ports
//!
//! | Port      | Direction  | Function                                     |
//! |-----------|------------|----------------------------------------------|
//! | `$00`     | read/write | Paging byte (W) / printer STROBE low (R) |
//! | `$01`     | read/write | VDP data                                     |
//! | `$02`     | read/write | VDP status (R) / register (W)                |
//! | `$03`     | read/write | `PSG write strobe, returns `0x03` (R) / cassette out (W) |
//! | `$04`     | read/write | Printer status and STROBE high (R) / printer data (W) |
//! | `$05`     | read/write | Keyboard column drive (W) / sense low (R)    |
//! | `$06`     | read/write | SN76489 PSG (W) / keyboard sense high + country code (R) |
//! | `$08-$0B` | read/write | Z80 CTC (VDP `/INT` → channel 0)             |
//!
//! On hardware, the printer status bits D0–D3 are BUSY, active-low ERROR,
//! paper empty and SELECT, respectively.
//!
//! The printer interface is unmodelled. Reads of `$00` and `$04` return
//! `$FF` in this implementation. For the hardware port map, see Memotech’s
//! [*MTX Series Operators Manual*](https://archive.org/details/memotech-mtx-operators-manual),
//! §9, pp. 248–249.

pub mod input;
mod keyboard;

pub use emu198x_ti_tms9918::Tms9918;
pub use input::MtxKey;
pub use keyboard::KeyboardState;

mod cassette;
mod cassette_output;

use emu198x_ti_sn76489::{NoiseLfsr, Sn76489};
use emu198x_ti_tms9918::VdpRegion;
use emu198x_z80_cadence::Z80Machine;
use emu198x_zilog_z80::z80::{BusOp, Z80};
use emu198x_zilog_z80_ctc::Ctc;
use serde::{Deserialize, Serialize};

const VDP_CLOCK_HZ: u64 = 5_369_318;
const CPU_CLOCK_HZ: u64 = 4_000_000;

/// CTC channel whose `CLK/TRG` input the TMS9918A `/INT` line feeds. MEMU's
/// `memu.c` routes the VDP frame interrupt through `ctc_trigger(0)` — channel 0 —
/// and the OS programs that channel (and the rest) at ports `$08-$0B`.
const VDP_INT_CTC_CHANNEL: u8 = 0;
const CASSETTE_CTC_CHANNEL: u8 = 3;

/// The clock on CTC channels 1 and 2: 4 MHz / 13, high for the first six.
const DIVIDED_CLOCK_TSTATES: u64 = 13;
const DIVIDED_CLOCK_HIGH: u64 = 6;

/// MTX model selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MtxModel {
    /// 32 KB RAM.
    Mtx500,
    /// 64 KB RAM.
    Mtx512,
}

impl MtxModel {
    /// Number of 16 KB RAM blocks. MEMU calls these "blocks"; the MTX512's
    /// four are the RAM pages α–δ. MTX500 has two.
    fn blocks(self) -> usize {
        match self {
            Self::Mtx500 => 2,
            Self::Mtx512 => 4,
        }
    }

    fn ram_size(self) -> usize {
        self.blocks() * 0x4000
    }
}

/// Memotech MTX machine.
#[derive(Serialize, Deserialize)]
pub struct Mtx {
    cpu: Z80,
    rom: Vec<u8>,
    /// Number of 8 KB paged-ROM subpages at `$2000-$3FFF` after the OS:
    /// 1 = BASIC only, 2 = BASIC + ASSEM, …
    rom_subpages: usize,
    ram: Vec<u8>,
    blocks: usize,
    page_reg: u8,
    vdp: Tms9918,
    psg: Sn76489,
    /// Z80 CTC at ports `$08-$0B`. The VDP `/INT` line drives channel
    /// [`VDP_INT_CTC_CHANNEL`]'s `CLK/TRG`; the CTC's own INT output (not the raw
    /// VDP line) is what reaches the Z80 IRQ pin.
    ctc: Ctc,
    keyboard: KeyboardState,
    kbd_drive: u8,
    vdp_accum: i64,
    master_clock: u64,
    /// The cadence driver's half-cycle phase; a restore lands on a T-state
    /// boundary, so it is not part of the snapshot.
    #[serde(skip)]
    cadence_hc: u64,
    /// Latched by `before_tstate` when the VDP raster wraps during the
    /// current T-state, and read back by `tick_cpu` once the CPU has
    /// ticked. Cleared at the start of every T-state, so it is not part of
    /// the snapshot.
    #[serde(skip)]
    raster_wrapped: bool,
    frame_count: u64,
    /// Tracks whether the previous opcode-fetch byte was the `$ED` prefix, so a
    /// following `$4D` (RETI) can release the CTC daisy chain's in-service channel.
    prev_opcode_ed: bool,
    /// When `Some`, every I/O port access is appended here (debug trace).
    #[serde(skip)]
    io_trace: Option<Vec<IoEvent>>,
    cassette: Option<cassette::CassetteInput>,
    cassette_output: Option<cassette_output::CassetteOutput>,
    /// OUT ($06) clocks the latch; IN ($03) strobes its byte into the PSG.
    sound_latch: u8,
}

/// Where a Z80 address resolves under the current paging byte.
#[derive(Debug, Clone, Copy)]
enum Cell {
    /// OS ROM byte (`rom[i]`, `i` in `$0000-$1FFF`).
    RomOs(u16),
    /// Paged ROM byte at this flat index into the ROM (an `$2000-$3FFF`
    /// subpage — BASIC, ASSEM, …).
    RomPaged(usize),
    /// RAM byte at this flat index into the block array.
    Ram(usize),
    /// No chip selected — reads float high (`$FF`), writes drop.
    Unmapped,
}

impl Mtx {
    /// Create a new MTX. `rom` is the 8 KB OS followed by one or more 8 KB
    /// paged ROMs for `$2000-$3FFF` (subpage 0 = BASIC, 1 = ASSEM, …). A
    /// stock machine is OS + BASIC + ASSEM (24 KB); OS + BASIC (16 KB) boots
    /// only as far as the first ASSEM system call.
    pub fn new(rom: Vec<u8>, model: MtxModel) -> Result<Self, String> {
        if rom.len() < 0x4000 || !rom.len().is_multiple_of(0x2000) {
            return Err(format!(
                "MTX ROM must be the 8 KB OS plus at least one 8 KB paged ROM \
                 (a multiple of 8192, ≥ 16384 bytes); got {}",
                rom.len()
            ));
        }
        let rom_subpages = rom.len() / 0x2000 - 1;
        Ok(Self {
            cpu: Z80::new(),
            rom,
            rom_subpages,
            ram: vec![0; model.ram_size()],
            blocks: model.blocks(),
            page_reg: 0,
            vdp: Tms9918::new(VdpRegion::Pal),
            psg: Sn76489::new(4_000_000, NoiseLfsr::Tms15),
            ctc: Ctc::new(),
            keyboard: KeyboardState::new(),
            kbd_drive: 0,
            vdp_accum: 0,
            master_clock: 0,
            cadence_hc: 0,
            raster_wrapped: false,
            frame_count: 0,
            prev_opcode_ed: false,
            io_trace: None,
            cassette: None,
            cassette_output: None,
            sound_latch: 0,
        })
    }

    /// Boot the OS and BASIC, then quick-load a direct machine-code program.
    /// The caller supplies the load address and bytes from the RUN container.
    ///
    /// # Errors
    /// Rejects invalid firmware, unmapped or empty destinations, and firmware
    /// that does not reach the stock BASIC keyboard input routine.
    pub fn with_run_program(
        rom: Vec<u8>,
        model: MtxModel,
        base: u16,
        code: &[u8],
    ) -> Result<Self, String> {
        const BASIC_INPUT: u16 = 0x3627;
        let mut machine = Self::new(rom, model)?;
        let start = usize::from(base);
        let end = start
            .checked_add(code.len())
            .filter(|&end| end <= 0x10000 && end > start)
            .ok_or_else(|| {
                "RUN needs a nonempty destination within the 16-bit address space".to_owned()
            })?;
        let addresses = start..end;
        if addresses
            .clone()
            .any(|address| !matches!(machine.resolve(address as u16), Cell::Ram(_)))
        {
            return Err("RUN destination is outside fitted RAM in the startup map".to_owned());
        }
        // The stock BASIC entry is OUT ($05),A. Check the ROM before using
        // its instruction boundary as the host handoff.
        if machine.mem_read(BASIC_INPUT) != 0xd3 || machine.mem_read(BASIC_INPUT + 1) != 0x05 {
            return Err(
                "RUN quick-load requires the stock BASIC input routine at $3627".to_owned(),
            );
        }
        for _ in 0..CPU_CLOCK_HZ {
            if machine.page_reg == 0
                && machine.cpu.at_execution_boundary()
                && machine.cpu.regs.pc == BASIC_INPUT
            {
                for (address, &byte) in addresses.zip(code) {
                    machine.mem_write(address as u16, byte);
                }
                machine.cpu.regs.pc = base;
                machine.cpu.restart_at_instruction_boundary();
                // The host did not request the audio from the boot interval.
                machine.take_audio_buffer();
                return Ok(machine);
            }
            if machine.tick_cpu() {
                machine.frame_count += 1;
            }
        }
        Err("BASIC did not reach its input routine within one emulated second".to_owned())
    }

    pub fn run_frame(&mut self) -> u64 {
        let start = self.master_clock;
        while !self.run_ahead() {
            // The TMS9918A asserts VBlank after active line 192 but does not
            // finish the raster until line 313. A machine frame ends at that
            // raster wrap, not at the earlier interrupt edge.
        }
        self.frame_count += 1;
        self.master_clock - start
    }

    /// Advance the Z80 alone until a chip could interrupt it or finish the
    /// frame, or until it uses a port, then bring the chips up to it. At
    /// least one T-state passes. The result is the same as that many
    /// [`Self::tick_cpu`]s, including whether the VDP raster wrapped.
    fn run_ahead(&mut self) -> bool {
        let quiet = self.quiet_tstates();
        if quiet == 0 {
            return self.tick_cpu();
        }
        // The CTC's output cannot change before the chips catch up.
        self.feed_interrupt_pins();
        let end = 2 * quiet;
        let mut ran = 0;
        while ran < end {
            let left = u32::try_from(end - ran).unwrap_or(u32::MAX);
            let (half_cycles, request) = self.cpu.run_to_bus(left);
            ran += u64::from(half_cycles);
            let reaches_a_chip = match request {
                None | Some(BusOp::MemWrite) => false,
                // Only the RETI that `handle_bus` watches for.
                Some(BusOp::MemRead) => {
                    self.cpu.m1 && self.prev_opcode_ed && self.mem_read(self.cpu.addr) == 0x4D
                }
                Some(BusOp::IoRead | BusOp::IoWrite | BusOp::IntAck) => true,
            };
            if reaches_a_chip {
                let half_cycle = ran - 1;
                // The chips tick ahead of the Z80 in each T-state.
                self.catch_up(half_cycle / 2 + 1);
                self.handle_bus(request);
                self.cadence_hc += half_cycle + 1;
                if half_cycle % 2 == 0 {
                    self.advance_halfcycles(1);
                }
                return false;
            }
            self.handle_bus(request);
        }
        self.catch_up(quiet);
        self.cadence_hc += 2 * quiet;
        false
    }

    /// How many T-states can pass before one in which the VDP or the CTC
    /// could interrupt the Z80 or the frame could end.
    fn quiet_tstates(&self) -> u64 {
        if self.cadence_hc % 2 != 0
            // An edge is on its way into the CTC.
            || self.ctc.sampled_trg(VDP_INT_CTC_CHANNEL) == self.vdp.interrupt
            || (self.cassette.is_some() && !self.ctc.sampled_trg(CASSETTE_CTC_CHANNEL))
        {
            return 0;
        }
        let dots = u64::from(self.vdp.quiet_dots());
        let vdp = ((dots + 1) * CPU_CLOCK_HZ - 1 - self.vdp_accum as u64) / VDP_CLOCK_HZ;
        // Channels 1 and 2 see one active edge every 13 T-states.
        let divided = [1, 2]
            .into_iter()
            .filter_map(|channel| self.ctc.quiet_edges(channel))
            .map(|edges| u64::from(edges) * DIVIDED_CLOCK_TSTATES)
            .min()
            .unwrap_or(u64::MAX);
        let tape = self
            .cassette
            .as_ref()
            .map_or(u64::MAX, |tape| tape.quiet_tstates());
        vdp.min(divided)
            .min(tape)
            .min(u64::from(self.ctc.quiet_clocks()))
    }

    /// Bring the chips `tstates` forward, to where the Z80 is.
    fn catch_up(&mut self, tstates: u64) {
        self.psg.run(tstates as u32);
        if let Some(tape) = &mut self.cassette {
            tape.run(tstates);
        }
        let clocks = self.vdp_accum as u64 + tstates * VDP_CLOCK_HZ;
        self.vdp_accum = (clocks % CPU_CLOCK_HZ) as i64;
        self.vdp.run((clocks / CPU_CLOCK_HZ) as u32);

        let end = self.master_clock + tstates;
        if self.ctc.quiet_edges(1).is_some() || self.ctc.quiet_edges(2).is_some() {
            // Something counts the divided clock, so give it every edge.
            while self.master_clock < end {
                let phase = (self.master_clock + 1) % DIVIDED_CLOCK_TSTATES;
                let high = phase < DIVIDED_CLOCK_HIGH;
                let level_ends = if high {
                    DIVIDED_CLOCK_HIGH
                } else {
                    DIVIDED_CLOCK_TSTATES
                };
                let run = (level_ends - phase).min(end - self.master_clock);
                self.set_divided_clock(high);
                self.ctc.run(run as u32);
                self.master_clock += run;
            }
        } else {
            self.master_clock = end;
            self.set_divided_clock(end % DIVIDED_CLOCK_TSTATES < DIVIDED_CLOCK_HIGH);
            self.ctc.run(tstates as u32);
        }
    }

    fn set_divided_clock(&mut self, high: bool) {
        self.ctc.set_trg(1, high);
        self.ctc.set_trg(2, high);
    }

    /// Advance one Z80 T-state and report whether the VDP raster wrapped.
    /// The cadence — two CPU half-cycles, the interrupt pin fed before each
    /// — is `emu198x-z80-cadence`'s; the PSG, VDP and CTC tick once per
    /// T-state ahead of the CPU, as the hand-rolled loop always had them.
    fn tick_cpu(&mut self) -> bool {
        self.raster_wrapped = false;
        self.advance_tstates(1);
        self.raster_wrapped
    }

    fn handle_bus(&mut self, request: Option<BusOp>) {
        match request {
            Some(BusOp::MemRead) => {
                let byte = self.mem_read(self.cpu.addr);
                self.cpu.data_in = byte;
                // Watch the opcode stream for RETI (`ED 4D`) so the CTC daisy
                // chain releases its in-service channel. M1 marks an opcode
                // fetch; the `ED` prefix and its `4D` second byte are
                // consecutive M1 fetches.
                if self.cpu.m1 {
                    if self.prev_opcode_ed && byte == 0x4D {
                        self.ctc.reti();
                    }
                    self.prev_opcode_ed = byte == 0xED;
                }
            }
            Some(BusOp::MemWrite) => {
                self.mem_write(self.cpu.addr, self.cpu.data);
            }
            Some(BusOp::IoRead) => {
                let io_port = (self.cpu.addr & 0xFF) as u8;
                let io_pc = self.cpu.regs.pc;
                let io_val = self.io_read(self.cpu.addr);
                self.cpu.data_in = io_val;
                if let Some(trace) = &mut self.io_trace {
                    trace.push(IoEvent {
                        pc: io_pc,
                        port: io_port,
                        value: io_val,
                        write: false,
                    });
                }
            }
            Some(BusOp::IoWrite) => {
                if let Some(trace) = &mut self.io_trace {
                    trace.push(IoEvent {
                        pc: self.cpu.regs.pc,
                        port: (self.cpu.addr & 0xFF) as u8,
                        value: self.cpu.data,
                        write: true,
                    });
                }
                self.io_write(self.cpu.addr, self.cpu.data);
            }
            Some(BusOp::IntAck) => {
                // Acknowledge to the CTC: it supplies the low vector byte for
                // the requesting channel (used in IM 2; ignored by the Z80 in
                // IM 1, where it RST-38s) and clears its pending INT / marks the
                // channel in-service for the daisy chain.
                self.cpu.data_in = self.ctc.acknowledge();
            }
            None => {}
        }
    }

    /// Resolve a Z80 address through the paging byte (port `$00`) into a
    /// concrete storage cell. Models MEMU's `mem_set_iobyte` decode
    /// (`src/memu/mem.c`): the paging byte is `RELCPMH(b7) | ROM(b4-6) |
    /// RAM-page P(b0-3)`, and 16 KB RAM blocks page through three windows.
    fn resolve(&self, addr: u16) -> Cell {
        let p = (self.page_reg & 0x0F) as usize;

        // Common page: $C000-$FFFF is always RAM block 0 in both modes.
        if (0xC000..=0xFFFF).contains(&addr) {
            return self.ram_cell(0, addr);
        }

        if self.page_reg & 0x80 != 0 {
            // RELCPMH=1 — all-RAM (CP/M) mode. ipage 0/1/2 cover
            // $0000-$3FFF / $4000-$7FFF / $8000-$BFFF.
            let ipage = (addr >> 14) as usize; // 0,1,2 for the three windows
            let block = if p != 0 {
                3 * p + 1 + ipage
            } else {
                // P=0 fills the windows in descending order: ipage0←3,1←2,2←1.
                [3, 2, 1][ipage]
            };
            return self.ram_cell(block, addr);
        }

        // RELCPMH=0 — normal / ROM mode.
        match addr {
            0x0000..=0x1FFF => Cell::RomOs(addr),
            0x2000..=0x3FFF => {
                let irom = ((self.page_reg >> 4) & 0x07) as usize;
                if irom < self.rom_subpages {
                    // OS occupies the first 8 KB; subpage `irom` follows.
                    Cell::RomPaged((1 + irom) * 0x2000 + (addr as usize & 0x1FFF))
                } else {
                    Cell::Unmapped // that paged ROM is not fitted
                }
            }
            // P=$0F with RELCPMH=0 unmaps this window (MEMU's $8F mask quirk).
            0x4000..=0x7FFF if self.page_reg & 0x8F == 0x0F => Cell::Unmapped,
            0x4000..=0x7FFF => self.ram_cell(2 * p + 2, addr),
            0x8000..=0xBFFF => self.ram_cell(2 * p + 1, addr),
            _ => unreachable!("$C000+ handled above"),
        }
    }

    /// A 16 KB RAM block at the window containing `addr`, or `Unmapped` when
    /// the block is past the fitted RAM (reads float high, writes drop).
    fn ram_cell(&self, block: usize, addr: u16) -> Cell {
        if block < self.blocks {
            Cell::Ram(block * 0x4000 + (addr as usize & 0x3FFF))
        } else {
            Cell::Unmapped
        }
    }

    fn mem_read(&self, addr: u16) -> u8 {
        match self.resolve(addr) {
            Cell::RomOs(i) => self.rom[i as usize],
            Cell::RomPaged(idx) => self.rom[idx],
            Cell::Ram(idx) => self.ram[idx],
            Cell::Unmapped => 0xFF,
        }
    }

    fn mem_write(&mut self, addr: u16, value: u8) {
        // ROM and unmapped writes drop. The ROM subpage is chosen by bits
        // 4-6 of the paging byte (port $00, see `resolve`), not by a write
        // to $0000-$1FFF.
        if let Cell::Ram(idx) = self.resolve(addr) {
            self.ram[idx] = value;
        }
    }

    fn io_read(&mut self, port: u16) -> u8 {
        match (port & 0xFF) as u8 {
            0x00 => 0xFF, // Printer STROBE low on hardware (unmodelled)
            0x01 => self.vdp.read_data(),
            0x02 => self.vdp.read_status(),
            0x03 => {
                self.psg.write(self.sound_latch);
                0x03
            }
            0x05 => self.keyboard.in5(self.kbd_drive), // keyboard sense low
            0x06 => self.keyboard.in6(self.kbd_drive), // keyboard sense high + country
            0x08..=0x0B => self.ctc.read((port & 0x03) as u8), // Z80 CTC
            _ => 0xFF,                                 // PIO/DART reads: open bus for now
        }
    }

    /// Insert the bytes carried by an MTX cassette. Playback begins when
    /// the guest enables its remote cassette control.
    pub fn insert_tape(&mut self, bytes: Vec<u8>) {
        self.cassette = Some(cassette::CassetteInput::new(bytes));
    }

    /// The four wire blocks from the last complete stock BASIC cassette SAVE.
    #[must_use]
    pub fn recorded_tape_blocks(&self) -> Option<&[Vec<u8>; 4]> {
        self.cassette_output.as_ref()?.completed()
    }

    fn io_write(&mut self, port: u16, value: u8) {
        match (port & 0xFF) as u8 {
            0x00 => self.page_reg = value,
            0x01 => self.vdp.write_data(value),
            0x02 => self.vdp.write_control(value),
            0x03 => {
                if let Some(output) = &mut self.cassette_output {
                    output.write(self.master_clock, value & 1 != 0);
                }
            }
            0x05 => self.kbd_drive = value, // keyboard column drive
            0x06 => self.sound_latch = value,
            0x08..=0x0B => self.ctc.write((port & 0x03) as u8, value), // Z80 CTC
            0x1F => match value {
                0xAA => {
                    self.cassette_output
                        .get_or_insert_with(Default::default)
                        .start();
                    if let Some(cassette) = &mut self.cassette {
                        cassette.start();
                    }
                }
                0x55 => {
                    if let Some(output) = &mut self.cassette_output {
                        output.stop();
                    }
                    if let Some(cassette) = &mut self.cassette {
                        cassette.stop();
                    }
                }
                _ => {}
            },
            _ => {} // PIO/DART writes: ignore for now
        }
    }

    #[must_use]
    pub fn framebuffer(&self) -> &[u32] {
        self.vdp.framebuffer()
    }

    #[must_use]
    pub fn framebuffer_width(&self) -> u32 {
        self.vdp.framebuffer_width()
    }

    #[must_use]
    pub fn framebuffer_height(&self) -> u32 {
        self.vdp.framebuffer_height()
    }

    pub fn take_audio_buffer(&mut self) -> Vec<f32> {
        self.psg.take_buffer()
    }

    pub fn press_key(&mut self, key: MtxKey) {
        let (row, bit) = key.matrix();
        self.keyboard.set_key(row, bit, true);
    }

    pub fn release_key(&mut self, key: MtxKey) {
        let (row, bit) = key.matrix();
        self.keyboard.set_key(row, bit, false);
    }

    pub fn release_all_keys(&mut self) {
        self.keyboard.release_all();
    }

    /// Read the keyboard/joystick sense lines for a `drive` byte (a zero bit
    /// drives that column): returns `(port $05 low byte, port $06 high byte)`.
    /// For inspection and host-side input wiring.
    #[must_use]
    pub fn sense(&self, drive: u8) -> (u8, u8) {
        (self.keyboard.in5(drive), self.keyboard.in6(drive))
    }

    /// Set the digital joystick state for `port` (1 or 2). The MTX joysticks
    /// share the keyboard matrix sense lines, so each control maps to a fixed
    /// `(column, sense bit)` position read back through `$05`/`$06`:
    /// player 1 (the "Right" port) on columns 2-6 sense bit 7, player 2 (the
    /// "Left" port) on column 7. Active low. Out-of-range ports clamp to the
    /// pair. (MAME `mtx` `JOY2`-`JOY7` matrix positions.)
    #[allow(clippy::fn_params_excessive_bools)]
    pub fn set_joystick(
        &mut self,
        port: u8,
        up: bool,
        down: bool,
        left: bool,
        right: bool,
        fire: bool,
    ) {
        if port.clamp(1, 2) == 1 {
            self.keyboard.set_joystick_bit(2, 7, up);
            self.keyboard.set_joystick_bit(3, 7, left);
            self.keyboard.set_joystick_bit(4, 7, right);
            self.keyboard.set_joystick_bit(5, 7, fire);
            self.keyboard.set_joystick_bit(6, 7, down);
        } else {
            self.keyboard.set_joystick_bit(7, 0, left);
            self.keyboard.set_joystick_bit(7, 1, right);
            self.keyboard.set_joystick_bit(7, 2, up);
            self.keyboard.set_joystick_bit(7, 3, down);
            self.keyboard.set_joystick_bit(7, 8, fire);
        }
    }

    #[must_use]
    pub fn peek_memory(&self, addr: u16) -> u8 {
        self.mem_read(addr)
    }

    #[must_use]
    pub fn cpu(&self) -> &Z80 {
        &self.cpu
    }

    pub fn cpu_mut(&mut self) -> &mut Z80 {
        &mut self.cpu
    }

    #[must_use]
    pub fn vdp(&self) -> &Tms9918 {
        &self.vdp
    }

    /// The Z80 CTC at ports `$08-$0B`.
    #[must_use]
    pub fn ctc(&self) -> &Ctc {
        &self.ctc
    }

    #[must_use]
    pub fn master_clock(&self) -> u64 {
        self.master_clock
    }

    #[must_use]
    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }
}

impl Z80Machine for Mtx {
    fn hc(&self) -> u64 {
        self.cadence_hc
    }

    fn hc_mut(&mut self) -> &mut u64 {
        &mut self.cadence_hc
    }

    // The VDP is not re-denominated to half-cycles, because it does not
    // reach the CPU directly — the CTC stands between them and ticks once
    // per T-state, so a finer VDP interleave could not change when the
    // interrupt arrives.
    fn before_tstate(&mut self) {
        self.master_clock += 1;
        self.psg.tick();

        self.vdp_accum += VDP_CLOCK_HZ as i64;
        while self.vdp_accum >= CPU_CLOCK_HZ as i64 {
            self.vdp_accum -= CPU_CLOCK_HZ as i64;
            self.raster_wrapped |= self.vdp.tick();
        }

        // VDP /INT feeds CTC channel 0's CLK/TRG input; the CTC edge-counts
        // those frame interrupts and its own INT output — vectored through the
        // OS's interrupt mode — is what drives the Z80 IRQ pin, not the raw VDP
        // line. (MEMU `memu.c` `LoopZ80` → `ctc_trigger(0)`.)
        // `interrupt` is an asserted flag; CLK/TRG needs the electrical
        // level of the active-low /INT pin. MAME's MTX driver likewise
        // inverts the VDP callback before feeding CTC TRG0.
        self.ctc.set_trg(VDP_INT_CTC_CHANNEL, !self.vdp.interrupt);
        // The MTX Operator's Manual, appendix 10, gives both inputs
        // the same 4 MHz / 13 clock. Stock SAVE counts it on channel 1.
        self.set_divided_clock(self.master_clock % DIVIDED_CLOCK_TSTATES < DIVIDED_CLOCK_HIGH);
        if let Some(cassette) = &mut self.cassette {
            self.ctc.set_trg(CASSETTE_CTC_CHANNEL, !cassette.tick());
        }
        self.ctc.tick();
    }

    fn feed_interrupt_pins(&mut self) {
        self.cpu.irq = self.ctc.interrupt();
    }

    fn tick_cpu_and_bus(&mut self) {
        self.cpu.tick();
        let request = self.cpu.bus_request();
        self.handle_bus(request);
    }
}

impl emu198x_zilog_z80::Z80Stepper for Mtx {
    fn z80_instructions_retired(&self) -> u64 {
        self.cpu.instructions_retired()
    }

    fn step_tick(&mut self) {
        self.advance_tstates(1);
    }
}

/// One captured I/O port access, for the debug trace.
#[derive(Debug, Clone, Copy)]
pub struct IoEvent {
    /// CPU program counter at the time of the access.
    pub pc: u16,
    /// I/O port (low 8 bits of the address bus).
    pub port: u8,
    /// Byte written, or byte returned on a read.
    pub value: u8,
    /// `true` for `OUT`, `false` for `IN`.
    pub write: bool,
}

impl Mtx {
    /// Observe one byte on the bus without side effects.
    #[must_use]
    pub fn peek(&self, addr: u16) -> u8 {
        self.mem_read(addr)
    }

    /// Write one byte through the bus (RAM accepts it; ROM ignores it).
    pub fn poke(&mut self, addr: u16, value: u8) {
        self.mem_write(addr, value);
    }

    /// Start (or restart) the I/O port-access trace.
    pub fn start_io_trace(&mut self) {
        self.io_trace = Some(Vec::new());
    }

    /// Stop tracing and return the captured I/O events.
    pub fn take_io_trace(&mut self) -> Vec<IoEvent> {
        self.io_trace.take().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trap_rom() -> Vec<u8> {
        let mut rom = vec![0xEAu8; 0x4000];
        rom[0] = 0xF3;
        rom[1] = 0x76;
        rom
    }

    #[test]
    fn rom_size_validated() {
        assert!(Mtx::new(vec![0u8; 1024], MtxModel::Mtx500).is_err());
    }

    #[test]
    fn guest_strobes_the_last_sound_byte_on_both_models() {
        let operations = [
            (Some(0x85), (0, 0, 15)),
            (Some(0xa7), (0, 0, 15)),
            (None, (0, 7, 15)),
            (None, (0, 7, 15)),
            (Some(0x12), (0, 7, 15)),
            (None, (0, 0x127, 15)),
            (Some(0x93), (0, 0x127, 15)),
            (None, (0, 0x127, 3)),
        ];
        for model in [MtxModel::Mtx500, MtxModel::Mtx512] {
            let mut guest = vec![0xf3]; // DI
            for (value, _) in operations {
                if let Some(value) = value {
                    guest.extend([0x3e, value, 0xd3, 0x06]); // LD A,n; OUT ($06),A
                } else {
                    guest.extend([0xdb, 0x03]); // IN A,($03)
                }
                guest.extend([0; 16]); // Leave the PSG READY interval clear.
            }
            guest.push(0x76); // HALT
            let mut rom = vec![0; 0x4000];
            rom[..guest.len()].copy_from_slice(&guest);
            let mut machine = Mtx::new(rom, model).expect("guest ROM");
            machine.start_io_trace();
            let mut observed = Vec::new();
            for _ in 0..1_000 {
                machine.advance_tstates(1);
                let trace = machine.io_trace.as_ref().expect("trace enabled");
                if trace.len() > observed.len() {
                    let event = &trace[observed.len()];
                    assert_eq!(trace.len(), observed.len() + 1);
                    let (value, _) = operations[observed.len()];
                    assert_eq!(event.write, value.is_some());
                    assert_eq!(event.value, value.unwrap_or(0x03));
                    let mut state = Vec::new();
                    machine.psg.save_state(&mut state);
                    observed.push((
                        u16::from_le_bytes([state[0], state[1]]),
                        u16::from_le_bytes([state[2], state[3]]),
                        state[15],
                    ));
                    if observed.len() == operations.len() {
                        break;
                    }
                }
            }
            assert_eq!(
                observed,
                operations.map(|(_, expected)| expected),
                "{model:?}"
            );
        }
    }

    #[test]
    fn snapshot_preserves_a_pending_sound_byte_and_its_audio_continuation() {
        for model in [MtxModel::Mtx500, MtxModel::Mtx512] {
            let mut live = Mtx::new(trap_rom(), model).expect("guest ROM");
            live.io_write(0x8506, 0x85);
            live.io_write(0x8706, 0x87);
            let saved = postcard::to_allocvec(&live).expect("save before the strobe");
            let mut restored: Mtx = postcard::from_bytes(&saved).expect("restore pending latch");

            // Compare the complete board's audio to the chip driven at 4 MHz
            // with exactly one input clock per elapsed Z80 T-state.
            let mut chip = Sn76489::new(4_000_000, NoiseLfsr::Tms15);
            chip.write(0x87);
            chip.write(0x00);
            chip.write(0x90);
            for machine in [&mut live, &mut restored] {
                assert_eq!(machine.io_read(0xab03), 0x03);
                machine.io_write(0x06, 0x00);
                machine.io_read(0x03);
                machine.io_write(0x06, 0x90);
                machine.io_read(0x03);
                machine.advance_tstates(40_000);
            }
            for _ in 0..40_000 {
                chip.tick();
            }
            let expected = chip.take_buffer();
            assert_eq!(expected.len(), 480);
            assert!(expected.iter().any(|sample| sample.abs() > 0.01));
            assert_eq!(live.take_audio_buffer(), expected);
            assert_eq!(restored.take_audio_buffer(), expected);
        }
    }

    /// Save-state must capture LIVE machine state (Z80 + TMS9918 VDP + SN76489
    /// PSG + Z80 CTC + RAM + keyboard), not cold-boot from the ROM. Serialise,
    /// advance (so the state differs), then deserialise the first snapshot and
    /// confirm re-serialising it is byte-identical — every stateful field across
    /// all chips round-trips, including the VDP's 16 KB VRAM and the CTC channels.
    #[test]
    fn snapshot_round_trips_live_state() {
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx500).expect("init");
        sys.run_frame();
        // $C000-$FFFF is always RAM block 0 (the common page) in every paging
        // mode, so this byte is guaranteed to land in RAM and carry across.
        sys.poke(0xC000, 0xA5);
        sys.run_frame();
        let s1 = postcard::to_allocvec(&sys).expect("encode snapshot");

        sys.run_frame(); // advance past the snapshot point
        let s2 = postcard::to_allocvec(&sys).expect("encode again");
        assert_ne!(s1, s2, "running a frame should change the serialised state");

        let restored: Mtx = postcard::from_bytes(&s1).expect("decode snapshot");
        let s3 = postcard::to_allocvec(&restored).expect("re-encode restored");
        assert_eq!(
            s1, s3,
            "restore should reproduce the snapshot state exactly"
        );
    }

    #[test]
    fn snapshot_preserves_ti_zero_and_slaved_noise_continuation() {
        for slaved_noise in [false, true] {
            for elapsed in [16, 17, 31, 257, 16_384, 16_400] {
                let mut live = Mtx::new(trap_rom(), MtxModel::Mtx500).expect("init");
                live.psg.write(0x80);
                live.psg.write(0x00);
                live.psg.write(0x90);
                if slaved_noise {
                    live.psg.write(0xC7);
                    live.psg.write(0x00);
                    live.psg.write(0xE7);
                    live.psg.write(0xF0);
                }
                live.advance_tstates(elapsed);
                let snapshot = postcard::to_allocvec(&live).expect("snapshot");
                let mut restored: Mtx = postcard::from_bytes(&snapshot).expect("restore");
                // Include buffered audio, partial sample/filter history and divider
                // phase. Every checkpoint runs beyond two complete TI zero periods.
                for _ in 0..70_000 {
                    live.advance_tstates(1);
                    restored.advance_tstates(1);
                }
                let actual = restored.take_audio_buffer();
                let expected = live.take_audio_buffer();
                assert!(expected.len() > 800, "exercise emitted audio");
                assert!(expected.iter().any(|v| v.abs() > 0.01));
                assert_eq!(actual, expected, "audio after snapshot at {elapsed}");
                assert_eq!(
                    postcard::to_allocvec(&restored).expect("continued restored state"),
                    postcard::to_allocvec(&live).expect("continued live state"),
                    "machine continuation after snapshot at {elapsed}"
                );
            }
        }
    }

    #[test]
    fn each_pal_frame_runs_one_complete_vdp_raster() {
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx500).expect("init");
        let first = sys.run_frame();
        let second = sys.run_frame();
        let expected = 342u64 * 313 * CPU_CLOCK_HZ / VDP_CLOCK_HZ;

        assert_eq!(sys.frame_count(), 2);
        for ticks in [first, second] {
            assert!(
                ticks.abs_diff(expected) <= 1,
                "got {ticks} T-states, expected {expected} or {}",
                expected + 1
            );
        }
    }

    #[test]
    fn normal_mode_keeps_os_rom_under_paging() {
        // The boot RAM test writes RAM-page numbers to port $00. In normal
        // mode (RELCPMH=0) that must never page the OS ROM out of $0000 —
        // the donor's bug, which derailed the boot.
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx512).expect("init");
        assert_eq!(sys.mem_read(0x0000), 0xF3);
        for page in 0u8..=7 {
            sys.page_reg = page; // RELCPMH=0, RAM page = `page`
            assert_eq!(sys.mem_read(0x0000), 0xF3, "OS ROM at page {page}");
            sys.mem_write(0x0000, 0x99); // write to ROM drops
            assert_eq!(sys.mem_read(0x0000), 0xF3, "ROM unwritable at page {page}");
        }
    }

    #[test]
    fn relcpmh_maps_ram_over_low_memory() {
        // CP/M mode (bit 7) replaces the low ROM with RAM.
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx512).expect("init");
        sys.page_reg = 0x80; // RELCPMH=1, P=0
        sys.mem_write(0x0000, 0x42);
        assert_eq!(sys.mem_read(0x0000), 0x42);
    }

    #[test]
    fn ram_page_selects_distinct_blocks_at_4000() {
        // $4000-$7FFF pages block 2P+2: page 0 → block 2, and on an MTX512
        // page 1 → block 4 which is absent, so it floats high. That absence
        // is exactly how the boot ROM sizes RAM.
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx512).expect("init");
        sys.page_reg = 0x00;
        sys.mem_write(0x4000, 0x11); // block 2
        sys.page_reg = 0x01;
        assert_eq!(sys.mem_read(0x4000), 0xFF, "block 4 absent on MTX512");
        sys.page_reg = 0x00;
        assert_eq!(sys.mem_read(0x4000), 0x11, "block 2 retained");
    }

    #[test]
    fn common_page_is_block_zero() {
        // $C000-$FFFF is fixed to RAM block 0 regardless of page register —
        // the OS workspace lives here.
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx512).expect("init");
        sys.page_reg = 0x00;
        sys.mem_write(0xC000, 0x55);
        sys.page_reg = 0x03;
        assert_eq!(sys.mem_read(0xC000), 0x55);
    }

    #[test]
    fn keyboard_via_io() {
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx500).expect("init");
        // Drive only column 3 (active low) and read sense low.
        sys.io_write(0x05, !(1 << 3));
        assert_eq!(sys.io_read(0x05), 0xFF); // nothing held
        sys.keyboard.set_key(3, 1, true);
        assert_eq!(sys.io_read(0x05) & 0x02, 0x00); // key on column 3 sensed
        // Port $06 reports the country code (English = 0) with no keys.
        assert_eq!(sys.io_read(0x06) & 0x0C, 0x00);
    }

    #[test]
    fn sound_writes_go_to_port_6() {
        // Regression: the donor wired the SN76489 to $03; it is $06.
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx500).expect("init");
        sys.io_write(0x06, 0x9F); // SN76489 latch/volume — must not touch paging
        assert_eq!(sys.page_reg, 0x00);
    }

    #[test]
    fn joystick_reads_through_the_keyboard_matrix() {
        let mut sys = Mtx::new(trap_rom(), MtxModel::Mtx500).expect("init");

        // Player 1 up sits at column 2, sense bit 7. Drive column 2, read $05.
        sys.set_joystick(1, true, false, false, false, false);
        sys.io_write(0x05, !(1 << 2));
        assert_eq!(sys.io_read(0x05) & 0x80, 0x00, "P1 up → col 2 bit 7 low");

        // Player 1 fire is column 5, bit 7.
        sys.set_joystick(1, false, false, false, false, true);
        sys.io_write(0x05, !(1 << 5));
        assert_eq!(sys.io_read(0x05) & 0x80, 0x00, "P1 fire → col 5 bit 7 low");

        // Player 2 right is column 7, sense bit 1 (low byte via $05).
        sys.set_joystick(2, false, false, false, true, false);
        sys.io_write(0x05, !(1 << 7));
        assert_eq!(sys.io_read(0x05) & 0x02, 0x00, "P2 right → col 7 bit 1 low");

        // Player 2 fire is column 7, sense bit 8 (high byte via $06).
        sys.set_joystick(2, false, false, false, false, true);
        sys.io_write(0x05, !(1 << 7));
        assert_eq!(sys.io_read(0x06) & 0x01, 0x00, "P2 fire → col 7 bit 8 low");
    }

    /// Letting the Z80 run ahead must never show. Each random program is raced
    /// against the same machine stepped one T-state at a time.
    #[test]
    fn running_ahead_matches_stepping_every_chip() {
        let (mut frames, mut interrupts) = (0, 0);
        for seed in 1..=12_u64 {
            let mut state = 0x5EED_3713 * seed;
            let mut rng = move |n: u64| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 20) % n
            };
            let rom = random_rom(&mut rng);
            let make = || {
                let mut mtx = Mtx::new(rom.clone(), MtxModel::Mtx512).expect("a ROM");
                if seed % 4 == 0 {
                    mtx.insert_tape((0..=255).collect());
                }
                mtx
            };
            let (mut ahead, mut stepped) = (make(), make());
            for turn in 0..900 {
                let turns = [1 + rng(3), 1 + rng(60), 1 + rng(400)][rng(3) as usize];
                let mut wraps = [0, 0];
                for _ in 0..turns {
                    wraps[0] += u32::from(ahead.run_ahead());
                }
                while stepped.master_clock < ahead.master_clock {
                    wraps[1] += u32::from(stepped.tick_cpu());
                    interrupts += u32::from(stepped.cpu.irq);
                }
                assert_eq!(wraps[0], wraps[1], "seed {seed}, turn {turn}: frame ends");
                frames += wraps[0];
                assert!(
                    postcard::to_allocvec(&ahead).expect("saves")
                        == postcard::to_allocvec(&stepped).expect("saves"),
                    "seed {seed}, turn {turn}: saved state"
                );
                assert!(
                    ahead.framebuffer() == stepped.framebuffer(),
                    "seed {seed}, turn {turn}: picture"
                );
                assert_eq!(ahead.take_audio_buffer(), stepped.take_audio_buffer());
            }
            assert!(stepped.cpu.regs.pc < 0x2000, "seed {seed} left its program");
        }
        assert!(
            frames > 60 && interrupts > 100_000,
            "the programs did too little: {frames} frames, {interrupts} interrupts"
        );
    }

    /// Random use of the VDP, CTC and sound ports, with delays and HALTs, under
    /// interrupts whose handler reads the VDP status and returns with RETI.
    fn random_rom(rng: &mut impl FnMut(u64) -> u64) -> Vec<u8> {
        fn out(code: &mut Vec<u8>, port: u8, value: u8) {
            code.extend([0x3E, value, 0xD3, port]); // LD A,value : OUT (port),A
        }
        let mut rom = vec![0; 0x4000];
        rom[..3].copy_from_slice(&[0xC3, 0x40, 0x00]); // JP $0040
        // LD SP,$F000 : LD A,$1E : LD I,A : IM 2
        let mut code = vec![0x31, 0x00, 0xF0, 0x3E, 0x1E, 0xED, 0x47, 0xED, 0x5E];
        out(&mut code, 0x08, 0x00); // CTC vector base
        for value in [0xC5, 1] {
            out(&mut code, 0x08, value); // Count VDP interrupts
        }
        for value in [0xE0, 0x81] {
            out(&mut code, 0x02, value); // Display and VDP interrupt on
        }
        code.push(0xFB); // EI
        let start = 0x40 + code.len() as u16;
        while code.len() < 0x1A00 {
            match rng(16) {
                0..=2 => out(&mut code, 0x01, rng(256) as u8), // VRAM
                3 | 4 => {
                    // A VDP register or address
                    let register = rng(8) as u8;
                    let value = if register == 1 {
                        0x60 | rng(4) as u8
                    } else {
                        rng(256) as u8
                    };
                    let command = [0x80 | register, rng(0x80) as u8][rng(2) as usize];
                    out(&mut code, 0x02, value);
                    out(&mut code, 0x02, command);
                }
                5 | 6 => {
                    // A CTC channel: control word, then its constant
                    let port = 0x09 + rng(3) as u8;
                    out(&mut code, port, rng(256) as u8 | 0x05);
                    out(&mut code, port, rng(256) as u8);
                }
                7 => code.extend([0xDB, 0x08 + rng(4) as u8, 0x32, rng(256) as u8, 0xE0]),
                8 => code.extend([0xDB, 1 + rng(2) as u8, 0x32, rng(256) as u8, 0xE1]),
                9 => {
                    out(&mut code, 0x06, rng(256) as u8); // Sound latch
                    code.extend([0xDB, 0x03]); // Strobe
                }
                10 => out(&mut code, 0x1F, [0xAA, 0x55][rng(2) as usize]), // Tape
                11 => code.push(0xFB),                                     // EI
                12 if rng(4) == 0 => {
                    // Interrupt on, clear any still raised, EI : HALT
                    out(&mut code, 0x02, 0x60);
                    out(&mut code, 0x02, 0x81);
                    code.extend([0xDB, 0x02, 0xFB, 0x76]);
                }
                13 => code.extend([0xED, 0x44]), // NEG
                // LD B,n : DJNZ
                _ => code.extend([0x06, 1 + rng(255) as u8, 0x10, 0xFE]),
            }
        }
        let [lo, hi] = start.to_le_bytes();
        code.extend([0xC3, lo, hi]);
        rom[0x40..0x40 + code.len()].copy_from_slice(&code);
        // PUSH AF : IN A,($02) : POP AF : EI : RETI
        rom[0x1D00..0x1D07].copy_from_slice(&[0xF5, 0xDB, 0x02, 0xF1, 0xFB, 0xED, 0x4D]);
        for entry in rom[0x1E00..0x1F00].as_chunks_mut::<2>().0 {
            *entry = [0x00, 0x1D];
        }
        rom
    }
}
