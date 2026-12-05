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

fn type_quote(session: &mut HeadlessSession<MtxRuntime>) {
    key(session, "shift", true, 5);
    key(session, "2", true, 5);
    key(session, "2", false, 5);
    key(session, "shift", false, 5);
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

#[test]
#[ignore = "FIXTURE: needs stock MTX OS+BASIC+ASSEM ROM"]
fn stock_basic_save_exports_a_cassette_that_loads_in_a_fresh_machine() {
    let rom = std::fs::read(std::env::var_os("EMU198X_MTX_ROM").expect("set EMU198X_MTX_ROM"))
        .expect("read stock ROM");
    let model = Model::Mtx512;
    let mut session = HeadlessSession::new(
        MtxRuntime::new(model, rom.clone()).expect("runtime"),
        model.frame_ticks(),
    );
    session.run_frames(60).expect("boot BASIC");
    type_keys(&mut session, "10 PRINT 31415\n");
    session.run_frames(60).expect("return to BASIC prompt");
    type_keys(&mut session, "SAVE ");
    type_quote(&mut session);
    type_keys(&mut session, "MARKER");
    type_quote(&mut session);
    key(&mut session, "enter", true, 10);
    key(&mut session, "enter", false, 10);
    session.run_frames(100).expect("save in progress");
    assert!(session.machine().export_media("tape-1", "mtx").is_err());
    let snapshot = session.machine().snapshot().expect("snapshot during SAVE");

    let mut runtime = MtxRuntime::blank(model);
    runtime.restore(&snapshot).expect("restore during SAVE");
    let mut restored = HeadlessSession::new(runtime, model.frame_ticks());
    restored.run_frames(280).expect("complete restored SAVE");
    let image = restored
        .machine()
        .export_media("tape-1", "mtx")
        .expect("export recording");
    session.run_frames(280).expect("complete original SAVE");
    assert_eq!(
        session
            .machine()
            .export_media("tape-1", "mtx")
            .expect("export without restore"),
        image
    );
    let tape = format198x_memotech_mtx_mtx::TapeImage::parse(&image).expect("parse recording");
    assert_eq!(tape.name.as_deref(), Some("MARKER"));

    let mut runtime = MtxRuntime::new(model, rom).expect("fresh runtime");
    let mut media = MediaSet::new();
    media.push(MediaImage::new("tape-1", MediaKind::Tape, &image));
    runtime.load_media(&media).expect("mount recording");
    let mut replay = HeadlessSession::new(runtime, model.frame_ticks());
    replay.run_frames(60).expect("boot BASIC");
    type_keys(&mut replay, "LOAD ");
    for _ in 0..2 {
        type_quote(&mut replay);
    }
    type_keys(&mut replay, "\n");
    replay.run_frames(300).expect("load recording");
    assert!(!screen_has_marker(replay.machine()));
    type_keys(&mut replay, "RUN");
    key(&mut replay, "enter", true, 10);
    key(&mut replay, "enter", false, 10);
    assert!(
        screen_has_marker(replay.machine()),
        "BASIC did not print marker"
    );
}
