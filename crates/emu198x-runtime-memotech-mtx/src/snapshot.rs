//! Postcard-encoded snapshot envelope for the MTX runtime.
//!
//! Serialises the **live machine** (Z80, TMS9918 VDP, SN76489 PSG, Z80 CTC,
//! RAM, paging register, and keyboard) so a restore resumes exactly, rather
//! than the old bootstrap envelope that cold-booted from the ROM. Mirrors the
//! Sord M5 shape: a borrowing envelope for encode (no clone), an owning
//! envelope for decode.

use emu198x_machine_memotech_mtx::Mtx;
use emu198x_shell::{MachineCore, MachineError, MachineTime};
use serde::{Deserialize, Serialize};

use crate::runtime::MtxRuntime;

/// Version 9 marks saves whose SN76489 holds its noise clock's level
/// (emu198x/emu198x#211), in a bit that version 8 left clear. An earlier
/// release may not be able to read it. The layout is the same, and an older
/// save loads with the clock low.
/// Version 8 appends the PSG data latch.
/// Version 7 appends the recorder and its live output state.
/// Version 6 appends the mounted cassette and its live playback position.
///
/// Bumped to 5 when the TMS9918 began holding a CPU access until its VRAM
/// access window. The live chip now carries that pending access, so an older
/// payload decodes the fields after it at the wrong offsets.
///
/// Bumped to 4 when the VDP framebuffer became region-sized. A snapshot
/// carries the live chip, framebuffer included, so a version-3 PAL snapshot
/// holds a 240-line buffer that a version-4 PAL machine would never allocate.
/// Restoring it would resume into a geometry the machine disagrees with, and
/// silently — so the version check rejects it instead.
const SNAPSHOT_VERSION: u16 = 9;

/// Borrowing envelope used during encode — avoids cloning the live machine.
#[derive(Serialize)]
struct MtxRuntimeSnapshotRef<'a> {
    version: u16,
    time: u64,
    model_id: &'a str,
    machine: Option<&'a Mtx>,
}

/// Owning envelope used during decode.
#[derive(Deserialize)]
struct MtxRuntimeSnapshot {
    #[serde(rename = "version")]
    _version: u16,
    time: u64,
    model_id: String,
    machine: Option<Mtx>,
}

pub(crate) fn encode(runtime: &MtxRuntime) -> Result<Vec<u8>, MachineError> {
    let snapshot = MtxRuntimeSnapshotRef {
        version: SNAPSHOT_VERSION,
        time: runtime.time().get(),
        model_id: runtime.model().model_id(),
        machine: runtime.machine(),
    };
    postcard::to_allocvec(&snapshot).map_err(|reason| MachineError::InvalidSnapshot {
        reason: format!("encode failed: {reason}"),
    })
}

pub(crate) fn decode(runtime: &mut MtxRuntime, bytes: &[u8]) -> Result<(), MachineError> {
    let (version, _) = postcard::take_from_bytes::<u16>(bytes).map_err(|reason| {
        MachineError::InvalidSnapshot {
            reason: format!("decode failed: {reason}"),
        }
    })?;
    let invalid = |reason: postcard::Error| MachineError::InvalidSnapshot {
        reason: format!("decode failed: {reason}"),
    };
    let snapshot: MtxRuntimeSnapshot = match version {
        8 | SNAPSHOT_VERSION => postcard::from_bytes(bytes).map_err(invalid)?,
        5..=7 => {
            // The machine is the last envelope field. Append fields that
            // did not exist in the saved version.
            let ((_, _, _, has_machine), _) =
                postcard::take_from_bytes::<(u16, u64, &str, bool)>(bytes).map_err(invalid)?;
            if has_machine {
                let mut migrated = bytes.to_vec();
                if version == 5 {
                    migrated.push(0); // No mounted cassette.
                }
                if version < 7 {
                    migrated.push(0); // No recorder.
                }
                migrated.push(0); // Initial PSG latch value.
                postcard::from_bytes(&migrated).map_err(invalid)?
            } else {
                postcard::from_bytes(bytes).map_err(invalid)?
            }
        }
        _ => {
            return Err(MachineError::InvalidSnapshot {
                reason: format!(
                    "unsupported snapshot version {version}; expected 5 to {SNAPSHOT_VERSION}"
                ),
            });
        }
    };
    if snapshot.model_id != runtime.model().model_id() {
        return Err(MachineError::InvalidSnapshot {
            reason: format!(
                "snapshot model {} does not match runtime model {}",
                snapshot.model_id,
                runtime.model().model_id()
            ),
        });
    }
    runtime.set_time(MachineTime::new(snapshot.time));
    let mut machine = snapshot.machine;
    if let Some(machine) = &mut machine {
        machine.cpu_mut().rehydrate_walker_sequence();
    }
    runtime.set_machine(machine);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{SNAPSHOT_VERSION, decode};
    use crate::profiles::Model;
    use crate::runtime::MtxRuntime;
    use emu198x_shell::MachineError;

    #[test]
    fn decode_rejects_future_version_before_payload_decode() {
        let mut runtime = MtxRuntime::blank(Model::Mtx500);
        let future_version = SNAPSHOT_VERSION + 1;
        let bytes = postcard::to_allocvec(&future_version).expect("future version should encode");

        let err = decode(&mut runtime, &bytes).expect_err("future version should reject");
        match err {
            MachineError::InvalidSnapshot { reason } => {
                assert!(
                    reason.contains(&format!("unsupported snapshot version {future_version}")),
                    "unexpected reason: {reason}"
                );
            }
            other => panic!("expected InvalidSnapshot, got {other:?}"),
        }
    }

    /// Version 2 cannot preserve the accepted Z80 interrupt sequence identity.
    #[test]
    fn decode_rejects_version_2_before_payload_decode() {
        let mut runtime = MtxRuntime::blank(Model::Mtx500);
        let bytes = postcard::to_allocvec(&2_u16).expect("legacy version should encode");

        let err = decode(&mut runtime, &bytes).expect_err("version 2 should reject");
        match err {
            MachineError::InvalidSnapshot { reason } => {
                assert!(
                    reason.contains("unsupported snapshot version 2"),
                    "unexpected reason: {reason}"
                );
            }
            other => panic!("expected InvalidSnapshot, got {other:?}"),
        }
    }
}
