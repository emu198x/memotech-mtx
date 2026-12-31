use emu198x_runtime_memotech_mtx::{Model, MtxRuntime};
use emu198x_shell::{MachineCore, MachineError, MediaImage, MediaKind, MediaSet};

fn runtime(model: Model) -> MtxRuntime {
    let mut rom = vec![0; 16 * 1024];
    rom[..2].copy_from_slice(&[0xF3, 0x76]); // DI / HALT, without licensed firmware.
    MtxRuntime::new(model, rom).expect("synthetic firmware should construct")
}

#[test]
fn unsupported_media_does_not_report_success_or_change_live_state() {
    for model in Model::ALL {
        for kind in [
            MediaKind::Disk,
            MediaKind::Cartridge,
            MediaKind::Optical,
            MediaKind::Snapshot,
        ] {
            let mut runtime = runtime(model);
            let before = runtime.snapshot().expect("live machine should snapshot");
            let mut media = MediaSet::new();
            media.push(MediaImage::new("unsupported", kind, &[0x5A, 0xA5]));

            assert!(
                matches!(
                    runtime.load_media(&media),
                    Err(MachineError::UnsupportedMediaKind { kind: actual }) if actual == kind
                ),
                "MTX must not claim that {kind:?} media was loaded on {model:?}"
            );
            assert_eq!(
                runtime
                    .snapshot()
                    .expect("rejected media should leave a valid machine"),
                before,
                "rejection must preserve live state"
            );
        }
    }
}

#[test]
fn an_empty_media_set_preserves_the_live_machine() {
    for model in Model::ALL {
        let mut runtime = runtime(model);
        let before = runtime.snapshot().expect("live machine should snapshot");
        runtime
            .load_media(&MediaSet::new())
            .expect("firmware-only setup should still succeed");
        assert_eq!(
            runtime.snapshot().expect("live machine should snapshot"),
            before
        );
    }
}

fn marker_program(base: u16) -> Vec<u8> {
    // DI; LD A,$5A; LD ($E100),A; HALT.
    let mut image = Vec::from(base.to_le_bytes());
    image.extend([7, 0, 0xf3, 0x3e, 0x5a, 0x32, 0, 0xe1, 0x76]);
    image
}

fn run_marker(runtime: &mut MtxRuntime, base: u16) {
    use emu198x_shell::{HostIo, NullAudioSink, NullFrameSink, NullTraceSink};
    let bytes = marker_program(base);
    let mut media = MediaSet::new();
    media.push(MediaImage::new("program-1", MediaKind::Program, &bytes));
    let slot = runtime
        .profile()
        .media_slots
        .iter()
        .find(|slot| slot.id == "program-1");
    assert!(slot.is_some_and(|slot| slot.kind == MediaKind::Program));

    runtime
        .load_media(&media)
        .expect("load RUN through the runtime");
    let machine = runtime.machine().expect("machine booted");
    assert_eq!(machine.cpu().regs.pc, base);
    assert_eq!(machine.peek(0xe100), 0, "marker code has not run yet");
    let mut host = HostIo {
        input_events: &[],
        audio_sink: &mut NullAudioSink,
        frame_sink: &mut NullFrameSink,
        trace_sink: &mut NullTraceSink,
    };
    runtime.run_frame(&mut host).expect("execute RAM program");
    assert_eq!(runtime.machine().expect("machine").peek(0xe100), 0x5a);
}

fn synthetic_basic() -> Vec<u8> {
    let mut rom = vec![0; 16 * 1024];
    rom[..3].copy_from_slice(&[0xc3, 0x27, 0x36]); // JP $3627.
    rom[0x3627..0x3629].copy_from_slice(&[0xd3, 0x05]); // OUT ($05),A.
    rom
}

#[test]
fn run_executes_from_mapped_ram_on_both_profiles() {
    for (model, base) in [(Model::Mtx500, 0xe000), (Model::Mtx512, 0x4000)] {
        let mut runtime = MtxRuntime::new(model, synthetic_basic()).expect("firmware");
        run_marker(&mut runtime, base);
    }
}

#[test]
#[ignore = "FIXTURE: needs local stock MTX OS+BASIC+ASSEM ROM"]
fn run_executes_after_stock_basic_has_started_on_both_models() {
    let path = std::env::var_os("EMU198X_MTX_ROM")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").expect("home"))
                .join(".emu198x/roms/memotech-mtx/mtx.rom")
        });
    let rom = std::fs::read(path).expect("stock ROM");
    for model in Model::ALL {
        let mut runtime = MtxRuntime::new(model, rom.clone()).expect("firmware");
        run_marker(&mut runtime, 0xe000);
        assert!(runtime.time().get() > 1_000_000, "booted stock BASIC");
    }
}

#[test]
fn rejected_run_media_preserves_the_live_machine() {
    let mut runtime = MtxRuntime::new(Model::Mtx500, synthetic_basic()).expect("firmware");
    let before = runtime.snapshot().expect("initial state");
    for bytes in [
        vec![0; 2],
        vec![0, 0xe0, 0, 0],
        marker_program(0x4000),
        marker_program(0xffff),
    ] {
        let mut media = MediaSet::new();
        media.push(MediaImage::new("program-1", MediaKind::Program, &bytes));
        assert!(matches!(
            runtime.load_media(&media),
            Err(MachineError::InvalidMedia { .. })
        ));
        assert!(runtime.snapshot().expect("rejected state") == before);
    }
    let bytes = marker_program(0xe000);
    let mut media = MediaSet::new();
    media.push(MediaImage::new("wrong", MediaKind::Program, &bytes));
    assert!(matches!(
        runtime.load_media(&media),
        Err(MachineError::UnknownMediaSlot { .. })
    ));
    assert!(runtime.snapshot().expect("rejected state") == before);
}

#[test]
fn firmware_without_the_basic_entry_does_not_replace_the_running_machine() {
    let mut runtime = runtime(Model::Mtx500);
    let before = runtime.snapshot().expect("initial state");
    let bytes = marker_program(0xe000);
    let mut media = MediaSet::new();
    media.push(MediaImage::new("program-1", MediaKind::Program, &bytes));
    assert!(matches!(
        runtime.load_media(&media),
        Err(MachineError::InvalidMedia { .. })
    ));
    assert!(runtime.snapshot().expect("rejected state") == before);
}

#[test]
fn rejected_cassette_media_preserves_the_live_machine() {
    let mut runtime = runtime(Model::Mtx512);
    let before = runtime.snapshot().expect("initial state");
    let mut media = MediaSet::new();
    media.push(MediaImage::new("tape-1", MediaKind::Tape, &[0xff]));
    assert!(matches!(
        runtime.load_media(&media),
        Err(MachineError::InvalidMedia { .. })
    ));
    let mut media = MediaSet::new();
    media.push(MediaImage::new("program-1", MediaKind::Tape, &[0xff]));
    assert!(matches!(
        runtime.load_media(&media),
        Err(MachineError::UnknownMediaSlot { .. })
    ));
    assert_eq!(runtime.snapshot().expect("live state"), before);
}

#[test]
fn old_snapshots_restore_with_defaults_for_missing_fields() {
    let model = Model::Mtx512;
    for old in [runtime(model), MtxRuntime::blank(model)] {
        let current = old.snapshot().expect("current snapshot");
        for version in [5u8, 6, 7, 8] {
            let mut legacy = current.clone();
            legacy[0] = version;
            if old.machine().is_some() {
                for _ in version..8 {
                    assert_eq!(legacy.pop(), Some(0), "new field has its initial value");
                }
            }
            let mut restored = MtxRuntime::blank(model);
            restored.restore(&legacy).expect("old snapshot");
            assert_eq!(restored.snapshot().expect("re-encoded state"), current);
        }
    }
}
