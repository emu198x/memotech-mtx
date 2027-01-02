//! Typing every character through the real ROM's keyboard routine.

use emu198x_runtime_memotech_mtx::{Model, MtxRuntime};
use emu198x_shell::{HeadlessSession, MachineCore, ScriptStep};
use emu198x_zilog_z80::Z80Stepper;

const SHIFTED: &str = "!\"#$%&'()=|~`+*{}<>?";

fn screen(runtime: &MtxRuntime) -> String {
    let vdp = runtime.machine().expect("booted machine").vdp();
    let name_table = usize::from(vdp.registers()[2] & 0x0f) * 1024;
    vdp.vram()[name_table..name_table + 960]
        .iter()
        .map(|&byte| char::from(byte))
        .collect()
}

/// The ROM can read SHIFT and the other keys at different moments of one scan,
/// so the starting moment decides whether a shift is lost. Try many.
#[test]
#[ignore = "FIXTURE: needs the stock MTX ROM in EMU198X_MTX_ROM"]
fn a_shifted_character_types_from_any_moment() {
    let rom = std::fs::read(std::env::var_os("EMU198X_MTX_ROM").expect("set EMU198X_MTX_ROM"))
        .expect("read stock ROM");
    let model = Model::Mtx512;
    let mut booted = HeadlessSession::new(
        MtxRuntime::new(model, rom).expect("runtime"),
        model.frame_ticks(),
    );
    booted.run_frames(60).expect("boot BASIC");
    let ready = booted.machine_mut().snapshot().expect("snapshot");

    let wrong: Vec<String> = (0..MOMENTS)
        .filter_map(|moment| {
            let mut runtime = MtxRuntime::blank(model);
            runtime.restore(&ready).expect("restore");
            let machine = runtime.machine_mut().expect("machine");
            for _ in 0..moment * model.frame_ticks() * 2 / MOMENTS {
                machine.step_tick();
            }
            let mut session = HeadlessSession::new(runtime, model.frame_ticks());
            ScriptStep::TypeString {
                text: SHIFTED.to_owned(),
                hold_frames: None,
                settle_frames: None,
            }
            .execute_collect(&mut session)
            .expect("type");
            let screen = screen(session.machine());
            (!screen.contains(SHIFTED)).then(|| {
                let typed = screen.split_whitespace().last().unwrap_or_default();
                format!("moment {moment}: {typed}")
            })
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {MOMENTS} moments lost a shift:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

const MOMENTS: u64 = 60;
