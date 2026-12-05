use emu198x_runtime_memotech_mtx::{Model, MtxRuntime};
use emu198x_shell::{
    HeadlessSession, InputEvent, MachineCore, MediaImage, MediaKind, MediaSet, ScriptStep,
};

fn type_keys(session: &mut HeadlessSession<MtxRuntime>, text: &str) {
    ScriptStep::TypeString {
        text: text.to_owned(),
        hold_frames: Some(3),
        settle_frames: Some(8),
    }
    .execute_collect(session)
    .expect("type BASIC command");
}

fn key(session: &mut HeadlessSession<MtxRuntime>, name: &'static str, pressed: bool, frames: u32) {
    session.queue_input(InputEvent::Key {
        name: name.into(),
        pressed,
    });
    session.run_frames(frames).expect("scan key");
}

fn screen_has_marker(runtime: &MtxRuntime) -> bool {
    let vdp = runtime.machine().expect("booted machine").vdp();
    let name_table = usize::from(vdp.registers()[2] & 0x0f) * 1024;
    vdp.vram()[name_table..name_table + 960]
        .windows(5)
        .any(|bytes| bytes == b"31415")
}

#[test]
#[ignore = "FIXTURE: needs stock MTX ROM and an MTX512 cassette with 10 PRINT 31415"]
fn stock_basic_loads_and_runs_cassette_after_snapshot_restore() {
    let rom = std::fs::read(std::env::var_os("EMU198X_MTX_ROM").expect("set EMU198X_MTX_ROM"))
        .expect("read stock ROM");
    let image = std::fs::read(
        std::env::var_os("EMU198X_MTX_TAPE").expect("set EMU198X_MTX_TAPE to the named cassette"),
    )
    .expect("read cassette");
    assert_eq!(image.first(), Some(&0xff), "fixture needs a named header");

    let model = Model::Mtx512;
    for bytes in [&image[..], &image[16..]] {
        let mut runtime = MtxRuntime::new(model, rom.clone()).expect("runtime");
        let mut media = MediaSet::new();
        media.push(MediaImage::new("tape-1", MediaKind::Tape, bytes));
        runtime.load_media(&media).expect("mount cassette");

        let mut session = HeadlessSession::new(runtime, model.frame_ticks());
        session.run_frames(60).expect("boot BASIC");
        type_keys(&mut session, "LOAD ");
        for _ in 0..2 {
            key(&mut session, "shift", true, 5);
            key(&mut session, "2", true, 5);
            key(&mut session, "2", false, 5);
            key(&mut session, "shift", false, 5);
        }
        type_keys(&mut session, "\n");
        session
            .run_frames(60)
            .expect("reach the system-variable block");
        let snapshot = session
            .machine_mut()
            .snapshot()
            .expect("snapshot during LOAD");

        let mut runtime = MtxRuntime::blank(model);
        runtime.restore(&snapshot).expect("restore during LOAD");
        let mut session = HeadlessSession::new(runtime, model.frame_ticks());
        session.run_frames(240).expect("finish loading");
        assert!(!screen_has_marker(session.machine_mut()));
        type_keys(&mut session, "RUN");
        key(&mut session, "enter", true, 10);
        key(&mut session, "enter", false, 10);
        assert!(
            screen_has_marker(session.machine_mut()),
            "BASIC did not print marker"
        );
    }
}
