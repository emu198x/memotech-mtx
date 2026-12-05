//! Capture stock BASIC SAVE from cassette remote and output-port writes.

use serde::{Deserialize, Serialize};

const MAX_BLOCK_BYTES: usize = 65_536;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct CassetteOutput {
    active: Option<Block>,
    pending: Vec<Vec<u8>>,
    completed: Option<[Vec<u8>; 4]>,
}

impl CassetteOutput {
    pub(super) fn start(&mut self) {
        self.active.get_or_insert_with(Block::default);
    }

    pub(super) fn write(&mut self, time: u64, high: bool) {
        if let Some(block) = &mut self.active {
            block.edge(time, high);
        }
    }

    pub(super) fn stop(&mut self) {
        let Some(block) = self.active.take() else {
            return;
        };
        if block.last_edge.is_none() {
            // LOAD also switches the remote. It drives no output.
            return;
        }
        if !block.valid_bytes() {
            self.pending.clear();
            return;
        }
        let bytes = block.bytes;
        if self.pending.is_empty() {
            // Stock BASIC begins a save with its 20-byte name block.
            if bytes.len() == 20 && bytes[0] == 0xff {
                self.pending.push(bytes);
            }
        } else {
            self.pending.push(bytes);
            if self.pending.len() == 4
                && let Ok(blocks) = std::mem::take(&mut self.pending).try_into()
            {
                self.completed = Some(blocks);
            }
        }
    }

    pub(super) fn completed(&self) -> Option<&[Vec<u8>; 4]> {
        if self
            .active
            .as_ref()
            .is_some_and(|block| block.last_edge.is_some())
            || !self.pending.is_empty()
        {
            return None;
        }
        self.completed.as_ref()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Block {
    last_edge: Option<u64>,
    level: bool,
    leader: u16,
    synced: bool,
    rejected: bool,
    first_half: Option<bool>,
    bits: u8,
    byte: u8,
    bytes: Vec<u8>,
}

impl Block {
    fn edge(&mut self, time: u64, high: bool) {
        if self.rejected || (self.last_edge.is_some() && self.level == high) {
            return;
        }
        self.level = high;
        let Some(last) = self.last_edge.replace(time) else {
            return;
        };
        let interval = time.saturating_sub(last);
        if !self.synced {
            match interval {
                650..=1050 => self.leader = self.leader.saturating_add(1),
                2200..=2800 if high && self.leader >= 256 => self.synced = true,
                _ => self.leader = 0,
            }
            return;
        }

        // The stock ROM emits two equal half-waves per bit, nominally
        // 832 or 1664 CPU T-states. The long sync half-wave ends high.
        let bit = match interval {
            650..=1050 => false,
            1350..=1950 => true,
            _ => {
                self.rejected = true;
                return;
            }
        };
        if !high {
            self.first_half = Some(bit);
            return;
        }
        if self.first_half.take() != Some(bit)
            || self.bytes.len() >= MAX_BLOCK_BYTES
            || self.bits >= 8
        {
            self.rejected = true;
            return;
        }
        self.byte |= u8::from(bit) << self.bits;
        self.bits += 1;
        if self.bits == 8 {
            self.bytes.push(self.byte);
            self.bits = 0;
            self.byte = 0;
        }
    }

    fn valid_bytes(&self) -> bool {
        self.synced
            && !self.rejected
            && self.first_half.is_none()
            && self.bits == 0
            && !self.bytes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::Block;

    fn synced_block() -> (Block, u64) {
        let mut block = Block::default();
        let mut tick = 0;
        block.edge(tick, false);
        for half in 1..=256 {
            tick += 832;
            block.edge(tick, half % 2 == 1);
        }
        tick += 2496;
        block.edge(tick, true);
        (block, tick)
    }

    #[test]
    fn reads_bits_lsb_first_after_the_long_sync_pulse() {
        let (mut block, mut tick) = synced_block();
        for bit in 0..8 {
            let half_wave = if 0xa3 & (1 << bit) == 0 { 832 } else { 1664 };
            tick += half_wave;
            block.edge(tick, false);
            tick += half_wave;
            block.edge(tick, true);
        }
        assert!(block.valid_bytes());
        assert_eq!(block.bytes, [0xa3]);
    }

    #[test]
    fn rejects_disagreeing_halves() {
        let (mut block, tick) = synced_block();
        block.edge(tick + 832, false);
        block.edge(tick + 832 + 1664, true);
        assert!(block.rejected);
        assert!(!block.valid_bytes());
    }
}
