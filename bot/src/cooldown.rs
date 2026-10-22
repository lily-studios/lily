//! Atomic cooldown reservations measured with a monotonic clock.

use dashmap::{DashMap, mapref::entry::Entry};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct CooldownManager {
    cooldowns: DashMap<String, Instant>,
}

impl CooldownManager {
    pub fn key(user_id: &str, command_id: &str, guild_id: Option<&str>) -> anyhow::Result<String> {
        if user_id.trim().is_empty()
            || command_id.trim().is_empty()
            || [Some(user_id), Some(command_id), guild_id]
                .into_iter()
                .flatten()
                .any(|part| part.contains(':'))
        {
            anyhow::bail!("Invalid cooldown key input");
        }
        Ok(format!(
            "{}:{user_id}:{command_id}",
            guild_id.filter(|id| !id.is_empty()).unwrap_or("dm")
        ))
    }

    /// Exactly one concurrent caller can reserve an active cooldown.
    #[must_use]
    pub fn check(&self, key: &str, duration_ms: u64) -> bool {
        if duration_ms == 0 {
            return true;
        }
        let now = Instant::now();
        let Some(deadline) = now.checked_add(Duration::from_millis(duration_ms)) else {
            return false;
        };
        match self.cooldowns.entry(key.to_owned()) {
            Entry::Occupied(mut entry) => {
                if *entry.get() > now {
                    return false;
                }
                entry.insert(deadline);
            }
            Entry::Vacant(entry) => {
                entry.insert(deadline);
            }
        }
        true
    }

    #[must_use]
    pub fn remaining(&self, key: &str) -> u64 {
        self.cooldowns.get(key).map_or(0, |deadline| {
            let milliseconds = deadline
                .saturating_duration_since(Instant::now())
                .as_millis();
            u64::try_from(milliseconds).unwrap_or(u64::MAX)
        })
    }

    pub fn clear(&self, key: &str) {
        self.cooldowns.remove(key);
    }

    pub fn cleanup(&self) {
        let now = Instant::now();
        self.cooldowns.retain(|_, deadline| *deadline > now);
    }

    pub fn clear_all(&self) {
        self.cooldowns.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    #[test]
    fn concurrent_reservations_have_one_winner() {
        let manager = Arc::new(CooldownManager::default());
        let barrier = Arc::new(Barrier::new(16));
        let handles: Vec<_> = (0..16)
            .map(|_| {
                let manager = Arc::clone(&manager);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    manager.check("shared", 60_000)
                })
            })
            .collect();
        let winners = handles
            .into_iter()
            .map(|handle| handle.join().expect("worker finishes"))
            .filter(|won| *won)
            .count();
        assert_eq!(winners, 1);
        assert!(manager.remaining("shared") > 0);
    }

    #[test]
    fn expired_entries_and_zero_duration_do_not_linger() {
        let manager = CooldownManager::default();
        manager.cooldowns.insert("expired".into(), Instant::now());
        manager.cleanup();
        assert!(manager.cooldowns.is_empty());
        assert!(manager.check("zero", 0));
        assert!(manager.cooldowns.is_empty());
        assert!(CooldownManager::key("u:x", "y", Some("g")).is_err());
    }
}
