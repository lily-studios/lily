//! Lily's application-level sortable snowflake generator.

use anyhow::Result;
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use crate::utils::now_ms;

const EPOCH: i64 = 1_700_000_000_000;
const WORKER_BITS: u32 = 5;
const PROCESS_BITS: u32 = 5;
const SEQUENCE_BITS: u32 = 12;
const MAX_WORKER_ID: u16 = (1_u16 << WORKER_BITS) - 1;
const MAX_PROCESS_ID: u16 = (1_u16 << PROCESS_BITS) - 1;
const MAX_SEQUENCE: u16 = (1_u16 << SEQUENCE_BITS) - 1;

#[derive(Debug)]
struct SnowflakeState {
    last_timestamp: i64,
    sequence: u16,
    worker_id: u16,
    process_id: u16,
}

static STATE: Lazy<Mutex<SnowflakeState>> = Lazy::new(|| {
    Mutex::new(SnowflakeState {
        last_timestamp: 0,
        sequence: 0,
        worker_id: 1,
        process_id: 1,
    })
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodedSnowflake {
    pub timestamp: i64,
    pub worker_id: u16,
    pub process_id: u16,
    pub sequence: u16,
}

pub struct Snowflake;

impl Snowflake {
    pub fn init(worker_id: u16, process_id: u16) -> Result<()> {
        if worker_id > MAX_WORKER_ID {
            anyhow::bail!("WorkerId exceeds limit");
        }
        if process_id > MAX_PROCESS_ID {
            anyhow::bail!("ProcessId exceeds limit");
        }

        let mut state = STATE.lock();
        anyhow::ensure!(
            state.last_timestamp == 0
                || (state.worker_id == worker_id && state.process_id == process_id),
            "Worker and process IDs cannot change after IDs have been generated."
        );
        state.worker_id = worker_id;
        state.process_id = process_id;
        Ok(())
    }

    pub fn next_id() -> Result<String> {
        let mut state = STATE.lock();
        let value = state.allocate(now_ms())?;

        Ok(value.to_string())
    }

    pub fn decode(id: &str) -> Result<DecodedSnowflake> {
        let value = id.parse::<u64>()?;
        let sequence = (value & u64::from(MAX_SEQUENCE)) as u16;
        let process_id = ((value >> SEQUENCE_BITS) & u64::from(MAX_PROCESS_ID)) as u16;
        let worker_id =
            ((value >> (SEQUENCE_BITS + PROCESS_BITS)) & u64::from(MAX_WORKER_ID)) as u16;
        let timestamp = (value >> (SEQUENCE_BITS + PROCESS_BITS + WORKER_BITS)) as i64 + EPOCH;

        Ok(DecodedSnowflake {
            timestamp,
            worker_id,
            process_id,
            sequence,
        })
    }
}

impl SnowflakeState {
    fn allocate(&mut self, now: i64) -> Result<u64> {
        anyhow::ensure!(now >= EPOCH, "Clock predates the snowflake epoch.");
        let mut timestamp = now.max(self.last_timestamp);
        let sequence = if timestamp == self.last_timestamp {
            if self.sequence == MAX_SEQUENCE {
                timestamp = timestamp
                    .checked_add(1)
                    .ok_or_else(|| anyhow::anyhow!("Snowflake timestamp overflow."))?;
                0
            } else {
                self.sequence + 1
            }
        } else {
            0
        };
        let elapsed = u64::try_from(timestamp - EPOCH)?;
        let shift = WORKER_BITS + PROCESS_BITS + SEQUENCE_BITS;
        anyhow::ensure!(
            elapsed <= (u64::MAX >> shift),
            "Snowflake timestamp exceeds the supported range."
        );
        self.last_timestamp = timestamp;
        self.sequence = sequence;
        Ok((elapsed << shift)
            | (u64::from(self.worker_id) << (PROCESS_BITS + SEQUENCE_BITS))
            | (u64::from(self.process_id) << SEQUENCE_BITS)
            | u64::from(sequence))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sequence_exhaustion_and_clock_rollback_remain_unique_without_spinning() {
        let mut state = SnowflakeState {
            last_timestamp: 0,
            sequence: 0,
            worker_id: 1,
            process_id: 1,
        };
        let mut previous = 0;
        for _ in 0..10_000 {
            let value = state.allocate(EPOCH + 1_000).expect("snowflake");
            assert!(value > previous);
            previous = value;
        }
        assert!(state.allocate(EPOCH + 999).expect("rollback") > previous);
        let decoded = Snowflake::decode(&previous.to_string()).expect("decode");
        assert_eq!(decoded.worker_id, 1);
        assert_eq!(decoded.process_id, 1);
        assert!(state.allocate(EPOCH - 1).is_err());
    }
}
