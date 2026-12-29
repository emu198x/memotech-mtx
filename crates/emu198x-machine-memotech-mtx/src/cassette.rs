//! Digital cassette input at the CTC's clock/trigger pin.

use serde::{Deserialize, Serialize};

// Stock ROM SAVE emits a leader, a long synchronising interval and then
// eight least-significant-bit-first cycles per byte. Each cycle has two
// equal halves. As in MEMU, use a shortened leader and nominal half-wave
// lengths in 4 MHz CPU T-states.
const LEADER_PULSES: u16 = 1500;
const SHORT: u16 = 840;
const LONG: u16 = 1680;

#[derive(Serialize, Deserialize)]
enum Phase {
    Paused,
    Leader(u16),
    Sync,
    Data(u8),
}

#[derive(Serialize, Deserialize)]
pub(super) struct CassetteInput {
    bytes: Vec<u8>,
    cursor: usize,
    countdown: u16,
    phase: Phase,
}

impl CassetteInput {
    pub(super) fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            cursor: 0,
            countdown: 0,
            phase: Phase::Paused,
        }
    }

    pub(super) fn start(&mut self) {
        if matches!(self.phase, Phase::Paused) && self.cursor < self.bytes.len() {
            self.phase = Phase::Leader(LEADER_PULSES);
            self.countdown = SHORT;
        }
    }

    pub(super) fn stop(&mut self) {
        // Stock LOAD switches the remote off after sampling the last bit,
        // before its second half-wave ends. Resume at the next block.
        if matches!(self.phase, Phase::Data(16)) {
            self.cursor += 1;
        }
        self.phase = Phase::Paused;
    }

    /// How many T-states are sure to pass before the next falling edge.
    pub(super) fn quiet_tstates(&self) -> u64 {
        match self.phase {
            Phase::Paused => u64::MAX,
            _ => u64::from(self.countdown.saturating_sub(1)),
        }
    }

    /// Play `tstates` T-states, no more than [`Self::quiet_tstates`].
    pub(super) fn run(&mut self, tstates: u64) {
        if !matches!(self.phase, Phase::Paused) {
            self.countdown -= tstates as u16;
        }
    }

    /// A completed half-wave gives the cassette pulse shaper one falling
    /// edge at CTC channel 3. All other T-states leave the trigger high.
    pub(super) fn tick(&mut self) -> bool {
        if matches!(self.phase, Phase::Paused) {
            return false;
        }
        self.countdown = self.countdown.saturating_sub(1);
        if self.countdown != 0 {
            return false;
        }
        match self.phase {
            Phase::Paused => unreachable!("paused playback does not advance"),
            Phase::Leader(0 | 1) => {
                self.phase = Phase::Sync;
                self.countdown = LONG;
            }
            Phase::Leader(remaining) => {
                self.phase = Phase::Leader(remaining - 1);
                self.countdown = SHORT;
            }
            Phase::Sync => {
                self.phase = Phase::Data(0);
                self.countdown = SHORT;
            }
            Phase::Data(half) => {
                let offset = half % 16;
                if half != 0 && offset == 0 {
                    self.cursor += 1;
                }
                if let Some(&byte) = self.bytes.get(self.cursor) {
                    self.countdown = if byte & (1 << (offset / 2)) == 0 {
                        SHORT
                    } else {
                        LONG
                    };
                    self.phase = Phase::Data(offset + 1);
                } else {
                    self.phase = Phase::Paused;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expect_pulse(tape: &mut CassetteInput, after: u16) {
        for _ in 1..after {
            assert!(!tape.tick(), "early cassette edge");
        }
        assert!(tape.tick(), "missing cassette edge");
    }

    #[test]
    fn remote_restarts_at_the_next_byte_after_the_last_bit_is_sampled() {
        let mut tape = CassetteInput::new(vec![0x01, 0x00]);
        assert!(!tape.tick());
        tape.start();
        for _ in 0..LEADER_PULSES {
            expect_pulse(&mut tape, SHORT);
        }
        expect_pulse(&mut tape, LONG);
        expect_pulse(&mut tape, SHORT);
        for _ in 0..2 {
            expect_pulse(&mut tape, LONG); // Least-significant bit is set.
        }
        for _ in 0..13 {
            expect_pulse(&mut tape, SHORT);
        }
        tape.stop();
        assert!(!tape.tick());

        tape.start();
        for _ in 0..LEADER_PULSES {
            expect_pulse(&mut tape, SHORT);
        }
        expect_pulse(&mut tape, LONG);
        expect_pulse(&mut tape, SHORT);
        for _ in 0..16 {
            expect_pulse(&mut tape, SHORT);
        }
        assert!(!tape.tick(), "playback stops at the end of the image");
    }
}
