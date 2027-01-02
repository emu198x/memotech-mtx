//! Runtime wrapper for the Memotech MTX.

use emu198x_machine_memotech_mtx::{Mtx, MtxModel};
use emu198x_shell::{
    AudioPacket, CapabilitySet, ControlCommand, FirmwareSet, FramePacket, HostIo, InputEvent,
    MachineCore, MachineError, MachineProfile, MachineTime, MediaKind, MediaSet, PixelFormat,
    ResetKind, RunResult, StopReason,
};

use crate::input::{apply_input_event, is_shift};
use crate::profiles::{Model, ROM_FIRMWARE_ID, RUN_SLOT, TAPE_SLOT, profile_for};
use crate::snapshot;
use emu198x_shell::display::Display;
use emu198x_zilog_z80::Z80Stepper;
use format198x_memotech_mtx_mtx::{RunProgram, TapeImage};

const ROM_SIZE: usize = 16 * 1024;
const AUDIO_SAMPLE_RATE: u32 = 48_000;

/// This machine's keyboard for the shared `press_key` / `type_string` tools:
/// the standard layout, backed by this machine's own key-name resolver so a
/// character it cannot type is refused rather than silently dropped (#1196).
/// Characters the MTX puts on a shifted legend, paired with the keycap that
/// carries them. Without this the machine could type only its unshifted
/// keycaps, so `+`, `*`, `<`, `>`, `?` and `}` were all refused (#1206) —
/// which meant `PRINT 2+3` could not be typed at all.
///
/// Read off the machine: every key pressed with and without shift on the real
/// OS+BASIC+ASSEM ROM, taking the echoed character out of TMS9918 VRAM. Every
/// value agrees with MAME's `memotech/mtx.cpp`.
///
/// `0` and `_` are deliberately absent — shift leaves both unchanged on this
/// keyboard, and MAME gives neither a second `PORT_CHAR`.
///
/// SHIFT has to go down before the key or the ROM reports the unshifted
/// character: see [`SHIFT_LEAD_TSTATES`].
const SHIFTED_LEGENDS: &[(char, &str)] = &[
    ('!', "1"),
    ('"', "2"),
    ('#', "3"),
    ('$', "4"),
    ('%', "5"),
    ('&', "6"),
    ('\'', "7"),
    ('(', "8"),
    (')', "9"),
    ('=', "-"),
    ('|', "\\"),
    ('~', "^"),
    ('`', "@"),
    ('+', ";"),
    ('*', ":"),
    ('{', "["),
    ('}', "]"),
    ('<', ","),
    ('>', "."),
    ('?', "/"),
];

static KEYBOARD: emu198x_shell::StandardKeyboard = emu198x_shell::StandardKeyboard::with_legends(
    emu198x_shell::STANDARD_KEY_TIMING,
    crate::input::knows_key_name,
    "shift",
    SHIFTED_LEGENDS,
);

/// How long SHIFT goes down before a key pressed with it, in 4 MHz T-states.
///
/// The ROM reads SHIFT and the other keys at different moments of one scan, so
/// a chord that lands between them types the plain key. `type_string` sends a
/// chord all at once. With the stock ROM, 20 shifted characters from 60
/// starting moments lost a shift in all 60 with no lead, 3 with 1,000 T-states
/// and none with 2,000. This is four times that.
const SHIFT_LEAD_TSTATES: u64 = 8_000;

pub struct MtxRuntime {
    profile: MachineProfile,
    model: Model,
    machine: Option<Mtx>,
    rom_bytes: Option<Vec<u8>>,
    time: MachineTime,
    rgba_framebuffer: Vec<u8>,
    rgba_width: u32,
    rgba_height: u32,
    controller_cache: crate::input::ControllerCache,
}

impl MtxRuntime {
    #[must_use]
    pub fn blank(model: Model) -> Self {
        Self {
            profile: profile_for(model),
            model,
            machine: None,
            rom_bytes: None,
            time: MachineTime::default(),
            rgba_framebuffer: Vec::new(),
            rgba_width: 0,
            rgba_height: 0,
            controller_cache: crate::input::ControllerCache::default(),
        }
    }

    /// Build directly from an OS + paged-ROM image (8 KB OS followed by 8 KB
    /// BASIC, ASSEM, …).
    ///
    /// # Errors
    ///
    /// Returns `MachineError::InvalidFirmware` if the size is not the 8 KB OS
    /// plus a whole number of 8 KB paged ROMs.
    pub fn new(model: Model, rom: Vec<u8>) -> Result<Self, MachineError> {
        let mut runtime = Self::blank(model);
        runtime.set_rom(rom)?;
        Ok(runtime)
    }

    /// Build from a firmware set.
    ///
    /// # Errors
    ///
    /// Returns an error if validation fails or ROM is missing.
    pub fn from_firmware(model: Model, firmware: &FirmwareSet<'_>) -> Result<Self, MachineError> {
        let profile = profile_for(model);
        firmware.validate_for_profile(&profile)?;
        let bytes =
            firmware
                .bytes(ROM_FIRMWARE_ID)
                .ok_or_else(|| MachineError::MissingFirmware {
                    id: ROM_FIRMWARE_ID.to_owned(),
                })?;
        Self::new(model, bytes.to_vec())
    }

    /// Replace the ROM and rebuild.
    ///
    /// # Errors
    ///
    /// Returns `MachineError::InvalidFirmware` if the size is wrong.
    pub fn set_rom(&mut self, rom: Vec<u8>) -> Result<(), MachineError> {
        // 8 KB OS plus one or more 8 KB paged ROMs (BASIC, ASSEM, …).
        if rom.len() < ROM_SIZE || !rom.len().is_multiple_of(0x2000) {
            return Err(MachineError::InvalidFirmware {
                id: ROM_FIRMWARE_ID.to_owned(),
                reason: format!(
                    "ROM is {} bytes; expected the 8 KB OS plus 8 KB paged ROMs \
                     (a multiple of 8192, ≥ {ROM_SIZE})",
                    rom.len()
                ),
            });
        }
        self.rom_bytes = Some(rom);
        self.rebuild_machine()
    }

    #[must_use]
    pub fn machine(&self) -> Option<&Mtx> {
        self.machine.as_ref()
    }

    pub fn machine_mut(&mut self) -> Option<&mut Mtx> {
        self.machine.as_mut()
    }

    #[must_use]
    pub fn model(&self) -> Model {
        self.model
    }

    pub(crate) fn set_time(&mut self, time: MachineTime) {
        self.time = time;
    }

    /// Install a machine restored from a snapshot, re-deriving the host RGBA
    /// framebuffer from its live state. Replaces the cold-boot rebuild on the
    /// restore path so the resumed machine keeps its CPU/VDP/PSG/CTC/RAM state.
    pub(crate) fn set_machine(&mut self, machine: Option<Mtx>) {
        if let Some(machine) = &machine {
            let width = machine.framebuffer_width();
            let height = machine.framebuffer_height();
            self.rgba_width = width;
            self.rgba_height = height;
            self.rgba_framebuffer = vec![0; (width * height * 4) as usize];
        }
        self.machine = machine;
        self.update_rgba_framebuffer();
    }

    fn rebuild_machine(&mut self) -> Result<(), MachineError> {
        let Some(rom) = self.rom_bytes.clone() else {
            self.machine = None;
            return Ok(());
        };
        let machine =
            Mtx::new(rom, self.board_model()).map_err(|reason| MachineError::InvalidFirmware {
                id: ROM_FIRMWARE_ID.to_owned(),
                reason,
            })?;
        let width = machine.framebuffer_width();
        let height = machine.framebuffer_height();
        self.rgba_width = width;
        self.rgba_height = height;
        self.rgba_framebuffer = vec![0; (width * height * 4) as usize];
        self.machine = Some(machine);
        self.update_rgba_framebuffer();
        Ok(())
    }

    fn board_model(&self) -> MtxModel {
        match self.model {
            Model::Mtx500 => MtxModel::Mtx500,
            Model::Mtx512 => MtxModel::Mtx512,
        }
    }

    fn update_rgba_framebuffer(&mut self) {
        let Some(machine) = self.machine.as_ref() else {
            self.rgba_framebuffer.fill(0);
            return;
        };
        // ARGB words to RGBA bytes.
        let (rgba, _) = self.rgba_framebuffer.as_chunks_mut::<4>();
        for (&pixel, bytes) in machine.framebuffer().iter().zip(rgba) {
            *bytes = pixel.rotate_left(8).to_be_bytes();
        }
    }
}

impl emu198x_shell::FamilyRuntime for MtxRuntime {
    type Model = Model;

    fn variant_ids() -> &'static [&'static str] {
        &Model::VARIANT_IDS
    }

    fn model_from_id(id: &str) -> Option<Model> {
        Model::from_variant_id(id)
    }

    fn variant_id(model: Model) -> &'static str {
        model.variant_id()
    }

    fn profile_for(model: Model) -> MachineProfile {
        profile_for(model)
    }

    fn known_firmware(model: Model) -> &'static [emu198x_shell::KnownFirmware] {
        crate::known_firmware::known_firmware(model)
    }

    fn rom_convention() -> emu198x_shell::RomConvention {
        emu198x_shell::RomConvention {
            env_var: Some("EMU198X_MTX_ROM_DIR"),
            dirs: &["memotech-mtx"],
        }
    }

    fn firmware_sources(model: Model) -> Vec<emu198x_shell::FirmwareSource> {
        model.firmware_sources()
    }

    fn from_firmware(model: Model, firmware: &FirmwareSet<'_>) -> Result<Self, MachineError> {
        Self::from_firmware(model, firmware)
    }

    fn native_frame_ticks(&self) -> u64 {
        self.model.frame_ticks()
    }
}

impl MtxRuntime {
    fn run_window(
        &mut self,
        target: MachineTime,
        one_frame: bool,
        host: &mut HostIo<'_>,
    ) -> Result<RunResult, MachineError> {
        if self.machine.is_none() {
            return Ok(RunResult::new(self.time, StopReason::WaitingForInput));
        }
        let mut shift_just_pressed = false;
        for event in host.input_events {
            if let Some(machine) = self.machine.as_mut() {
                if let InputEvent::Key {
                    name,
                    pressed: true,
                } = event
                {
                    if is_shift(name) {
                        shift_just_pressed = true;
                    } else if std::mem::take(&mut shift_just_pressed) {
                        for _ in 0..SHIFT_LEAD_TSTATES {
                            machine.step_tick();
                        }
                        self.time = self.time.saturating_add(SHIFT_LEAD_TSTATES);
                    }
                }
                apply_input_event(machine, &mut self.controller_cache, event);
            }
        }
        while self.time < target {
            let ticks = self
                .machine
                .as_mut()
                .expect("machine checked above")
                .run_frame();
            self.time = self.time.saturating_add(ticks);
            self.update_rgba_framebuffer();
            host.frame_sink.push_frame(FramePacket {
                signal: None,
                timestamp: self.time,
                format: PixelFormat::Rgba8888,
                width: self.rgba_width,
                height: self.rgba_height,
                palette: None,
                pixels: &self.rgba_framebuffer,
            })?;
            let audio = self
                .machine
                .as_mut()
                .expect("machine checked above")
                .take_audio_buffer();
            host.audio_sink.push_audio(AudioPacket {
                timestamp: self.time,
                sample_rate: AUDIO_SAMPLE_RATE,
                channels: 1,
                samples: &audio,
            })?;
            if one_frame {
                break;
            }
        }
        Ok(RunResult::new(self.time, StopReason::ReachedTarget))
    }
}

impl MachineCore for MtxRuntime {
    fn set_machine<Q: emu198x_shell::SessionQueryProvider<Self>>(
        session: &mut emu198x_shell::HeadlessSession<Self, Q>,
        machine: &str,
    ) -> Result<emu198x_shell::VariantSwitched, emu198x_shell::LoaderError> {
        emu198x_shell::swap_variant(session, machine)
    }

    fn profile(&self) -> &MachineProfile {
        &self.profile
    }
    fn time(&self) -> MachineTime {
        self.time
    }
    fn reset(&mut self, _kind: ResetKind) {
        let _ = self.rebuild_machine();
        self.time = MachineTime::default();
    }
    fn load_media(&mut self, media: &MediaSet<'_>) -> Result<(), MachineError> {
        let Some((image, additional)) = media.images.split_first() else {
            return Ok(());
        };
        let slot = match image.kind {
            MediaKind::Program => RUN_SLOT,
            MediaKind::Tape => TAPE_SLOT,
            kind => return Err(MachineError::UnsupportedMediaKind { kind }),
        };
        if image.slot != slot {
            return Err(MachineError::UnknownMediaSlot {
                slot: image.slot.to_string(),
            });
        }
        let invalid = |reason| MachineError::InvalidMedia {
            slot: slot.to_owned(),
            reason,
        };
        if !additional.is_empty() {
            return Err(invalid(
                "supply one RUN program or cassette at a time".to_owned(),
            ));
        }
        if image.kind == MediaKind::Tape {
            let mut tape = TapeImage::parse(image.bytes).map_err(|err| invalid(err.to_string()))?;
            // A headerless dump still needs a name block on the wire for
            // stock BASIC's LOAD "". Preserve the bytes of any existing header.
            let bytes = if tape.name.is_none() {
                tape.name = Some(String::new());
                tape.encode().map_err(|err| invalid(err.to_string()))?
            } else {
                image.bytes.to_vec()
            };
            let machine = self
                .machine
                .as_mut()
                .ok_or_else(|| MachineError::MissingFirmware {
                    id: ROM_FIRMWARE_ID.to_owned(),
                })?;
            machine.insert_tape(bytes);
            return Ok(());
        }
        let program = RunProgram::parse(image.bytes).map_err(|err| invalid(err.to_string()))?;
        let rom = self
            .rom_bytes
            .as_ref()
            .ok_or_else(|| MachineError::MissingFirmware {
                id: ROM_FIRMWARE_ID.to_owned(),
            })?;
        let machine = Mtx::with_run_program(
            rom.clone(),
            self.board_model(),
            program.code_base,
            &program.code,
        )
        .map_err(invalid)?;
        self.time = MachineTime::new(machine.master_clock());
        self.controller_cache = crate::input::ControllerCache::default();
        self.set_machine(Some(machine));
        Ok(())
    }
    fn export_media(&self, slot: &str, format: &str) -> Result<Vec<u8>, MachineError> {
        if slot != TAPE_SLOT {
            return Err(MachineError::UnknownMediaSlot {
                slot: slot.to_owned(),
            });
        }
        let invalid = |reason: &str| MachineError::InvalidMedia {
            slot: slot.to_owned(),
            reason: reason.to_owned(),
        };
        if format != "mtx" {
            return Err(invalid("cassette recordings export as mtx"));
        }
        let [header, system, program, trailer] = self
            .machine
            .as_ref()
            .and_then(Mtx::recorded_tape_blocks)
            .ok_or_else(|| invalid("no complete cassette recording"))?;
        if header.len() != 20 || trailer.as_slice() != [0xff] {
            return Err(invalid("recording is not a stock BASIC cassette"));
        }
        // A stock cassette name block ends in two padding bytes. The
        // interchange image carries the first 18 bytes of the block.
        let bytes = [&header[..18], system, program, trailer].concat();
        let tape = TapeImage::parse(&bytes).map_err(|err| invalid(&err.to_string()))?;
        if tape.system_variables.len() != system.len() {
            return Err(invalid(
                "recorded system-variable block has the wrong length",
            ));
        }
        Ok(bytes)
    }
    fn run_frame(&mut self, host: &mut HostIo<'_>) -> Result<RunResult, MachineError> {
        self.run_window(MachineTime::new(u64::MAX), true, host)
    }

    fn run_until(
        &mut self,
        target: MachineTime,
        host: &mut HostIo<'_>,
    ) -> Result<RunResult, MachineError> {
        self.run_window(target, false, host)
    }

    fn snapshot(&self) -> Result<Vec<u8>, MachineError> {
        snapshot::encode(self)
    }
    fn restore(&mut self, bytes: &[u8]) -> Result<(), MachineError> {
        snapshot::decode(self, bytes)
    }
    fn command(&mut self, command: &ControlCommand) -> Result<(), MachineError> {
        Err(MachineError::UnsupportedOperation {
            operation: command.operation_name(),
        })
    }
    /// The TMS9918 family drove a television through a colour-subcarrier
    /// crystal, so its dots are not square: 8:7 on the NTSC parts, about
    /// 1.382 on the PAL TMS9929A. Presenting the 288x240 framebuffer unstretched
    /// claimed otherwise.
    fn display(&self) -> Option<Display> {
        Display::television_for_region(
            self.profile().region,
            emu198x_ti_tms9918::PAL_DOT_CLOCK_HZ,
            emu198x_ti_tms9918::NTSC_DOT_CLOCK_HZ,
        )
    }

    fn capabilities(&self) -> CapabilitySet {
        self.profile.capabilities.clone()
    }
    emu198x_shell::debug_target_hooks!();
    fn keyboard_target(&self) -> Option<&dyn emu198x_shell::KeyboardTarget> {
        self.machine
            .is_some()
            .then_some(&KEYBOARD as &dyn emu198x_shell::KeyboardTarget)
    }
}

emu198x_shell::impl_z80_debug_primitives!(MtxRuntime);

#[cfg(test)]
mod tests {
    use super::SHIFTED_LEGENDS;
    use crate::input::knows_key_name;

    /// A legend naming a key the layout does not have is refused rather than
    /// typed, so a typo here costs a character and reports nothing.
    #[test]
    fn every_legend_names_a_key_this_machine_has() {
        assert!(knows_key_name("shift"), "the shift chord needs a shift key");
        for (legend, key) in SHIFTED_LEGENDS {
            assert!(
                knows_key_name(key),
                "legend {legend:?} names {key:?}, which the layout does not have"
            );
        }
    }

    /// Two legends on one keycap would mean the second is unreachable, and
    /// two keycaps for one character means one of them is wrong.
    #[test]
    fn legends_are_one_to_one() {
        let mut chars: Vec<char> = SHIFTED_LEGENDS.iter().map(|(c, _)| *c).collect();
        chars.sort_unstable();
        let before = chars.len();
        chars.dedup();
        assert_eq!(before, chars.len(), "a character is listed twice");

        let mut keys: Vec<&str> = SHIFTED_LEGENDS.iter().map(|(_, k)| *k).collect();
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len(), "a keycap carries two legends");
    }

    /// The six that #1206 was about: none of them has an unshifted keycap, so
    /// before the legend table the MTX could not be asked to do arithmetic.
    #[test]
    fn the_operators_that_were_unreachable_are_reachable() {
        for ch in ['+', '*', '<', '>', '?', '}'] {
            assert!(
                SHIFTED_LEGENDS.iter().any(|(c, _)| *c == ch),
                "{ch:?} is still unreachable"
            );
        }
    }

    /// Shift leaves these two alone on the MTX — MAME gives neither a second
    /// `PORT_CHAR`, and the machine agrees. Listing either would map a
    /// character onto a chord that does not produce it.
    #[test]
    fn keys_shift_does_not_change_are_not_legends() {
        for key in ["0", "_"] {
            assert!(
                !SHIFTED_LEGENDS.iter().any(|(_, k)| *k == key),
                "{key:?} is listed as carrying a shifted legend, but shift does \
                 not change it"
            );
        }
    }
}
