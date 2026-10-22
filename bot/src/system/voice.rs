//! Voice connection lifecycle metadata.

use dashmap::DashMap;
use songbird::Songbird;

use crate::utils::now_ms;

#[derive(Clone, Debug)]
pub struct VoiceStateDocument {
    pub guild_id: String,
    pub voice_channel_id: String,
    pub is_voice_connection_locked: bool,
    pub last_voice_activity_timestamp_ms: i64,
    pub voice_connection_created_timestamp_ms: i64,
}

#[derive(Default)]
pub struct VoiceStateManager {
    states: DashMap<String, VoiceStateDocument>,
}

impl VoiceStateManager {
    const INACTIVITY_TIMEOUT_MS: i64 = 60_000;

    pub fn create_voice_connection_state(
        &self,
        guild_id: &str,
        voice_channel_id: &str,
    ) -> VoiceStateDocument {
        let now = now_ms();
        let state = VoiceStateDocument {
            guild_id: guild_id.to_owned(),
            voice_channel_id: voice_channel_id.to_owned(),
            is_voice_connection_locked: false,
            last_voice_activity_timestamp_ms: now,
            voice_connection_created_timestamp_ms: now,
        };
        self.states
            .entry(guild_id.to_owned())
            .or_insert(state)
            .clone()
    }

    pub fn get_voice_connection_state(&self, guild_id: &str) -> Option<VoiceStateDocument> {
        self.states.get(guild_id).map(|value| value.clone())
    }

    pub fn update_voice_connection_last_activity_timestamp(&self, guild_id: &str) -> bool {
        let Some(mut state) = self.states.get_mut(guild_id) else {
            return false;
        };
        if state.is_voice_connection_locked {
            return false;
        }
        state.last_voice_activity_timestamp_ms = now_ms();
        true
    }

    pub fn is_voice_connection_inactive(&self, guild_id: &str) -> bool {
        self.states
            .get(guild_id)
            .map(|state| {
                now_ms().saturating_sub(state.last_voice_activity_timestamp_ms)
                    > Self::INACTIVITY_TIMEOUT_MS
            })
            .unwrap_or(false)
    }

    pub fn try_lock_voice_connection_state(&self, guild_id: &str) -> bool {
        let Some(mut state) = self.states.get_mut(guild_id) else {
            return false;
        };
        if state.is_voice_connection_locked {
            return false;
        }
        state.is_voice_connection_locked = true;
        true
    }

    pub fn unlock_voice_connection_state(&self, guild_id: &str) -> bool {
        let Some(mut state) = self.states.get_mut(guild_id) else {
            return false;
        };
        state.is_voice_connection_locked = false;
        true
    }

    pub fn destroy_voice_connection_state(&self, guild_id: &str) -> bool {
        self.states.remove(guild_id).is_some()
    }

    pub async fn sweep_inactive_voice_connections(&self, songbird: &Songbird) {
        let candidates = self
            .states
            .iter()
            .filter(|state| {
                !state.is_voice_connection_locked
                    && now_ms().saturating_sub(state.last_voice_activity_timestamp_ms)
                        > Self::INACTIVITY_TIMEOUT_MS
            })
            .map(|state| state.guild_id.clone())
            .collect::<Vec<_>>();
        for guild_id in candidates {
            let created_at = {
                let Some(mut state) = self.states.get_mut(&guild_id) else {
                    continue;
                };
                if state.is_voice_connection_locked
                    || now_ms().saturating_sub(state.last_voice_activity_timestamp_ms)
                        <= Self::INACTIVITY_TIMEOUT_MS
                {
                    continue;
                }
                state.is_voice_connection_locked = true;
                state.voice_connection_created_timestamp_ms
            };
            let Some(id) = guild_id.parse::<u64>().ok().filter(|id| *id != 0) else {
                self.states.remove(&guild_id);
                continue;
            };
            let removed = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                songbird.remove(serenity::model::id::GuildId::new(id)),
            )
            .await;
            match removed {
                Ok(Ok(())) => {
                    self.states.remove_if(&guild_id, |_, state| {
                        state.voice_connection_created_timestamp_ms == created_at
                    });
                }
                result => {
                    tracing::warn!(?result, %guild_id, "Voice cleanup failed; retaining state for retry");
                    if let Some(mut state) = self.states.get_mut(&guild_id)
                        && state.voice_connection_created_timestamp_ms == created_at
                    {
                        state.is_voice_connection_locked = false;
                    }
                }
            }
        }
    }

    pub fn get_all_voice_connection_states(&self) -> Vec<VoiceStateDocument> {
        self.states.iter().map(|value| value.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locked_connections_reject_activity_and_recreation_does_not_reset_state() {
        let states = VoiceStateManager::default();
        states.create_voice_connection_state("1", "2");
        assert!(states.try_lock_voice_connection_state("1"));
        assert!(!states.update_voice_connection_last_activity_timestamp("1"));
        assert_eq!(
            states
                .create_voice_connection_state("1", "3")
                .voice_channel_id,
            "2"
        );
        assert!(states.unlock_voice_connection_state("1"));
        assert!(states.update_voice_connection_last_activity_timestamp("1"));
    }
}
