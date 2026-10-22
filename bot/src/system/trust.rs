//! In-memory trust and reputation system.

use dashmap::DashMap;

use crate::utils::now_ms;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TrustLevel {
    Dangerous = 0,
    Suspicious = 1,
    Neutral = 2,
    Trusted = 3,
    HighlyTrusted = 4,
}

#[derive(Clone, Debug)]
pub struct TrustProfile {
    pub user_id: String,
    pub score: i32,
    pub level: TrustLevel,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Default)]
pub struct TrustHandler {
    profiles: DashMap<String, TrustProfile>,
}

impl TrustHandler {
    const MIN_SCORE: i32 = -100;
    const MAX_SCORE: i32 = 100;

    pub fn get_or_create(&self, user_id: &str) -> TrustProfile {
        self.profiles
            .entry(user_id.to_owned())
            .or_insert_with(|| Self::new_profile(user_id))
            .clone()
    }

    fn new_profile(user_id: &str) -> TrustProfile {
        let now = now_ms();
        TrustProfile {
            user_id: user_id.to_owned(),
            score: 0,
            level: TrustLevel::Neutral,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn get(&self, user_id: &str) -> Option<TrustProfile> {
        self.profiles.get(user_id).map(|value| value.clone())
    }

    pub fn set(&self, user_id: &str, score: i32) {
        self.update_score(user_id, |_| score);
    }

    pub fn add(&self, user_id: &str, amount: i32) {
        self.update_score(user_id, |score| score.saturating_add(amount));
    }

    pub fn subtract(&self, user_id: &str, amount: i32) {
        self.update_score(user_id, |score| {
            score.saturating_sub(amount.saturating_abs())
        });
    }

    pub fn reset(&self, user_id: &str) {
        self.set(user_id, 0);
    }

    pub fn remove(&self, user_id: &str) {
        self.profiles.remove(user_id);
    }

    pub fn is_trusted(&self, user_id: &str) -> bool {
        self.get_score(user_id) >= 50
    }

    pub fn is_highly_trusted(&self, user_id: &str) -> bool {
        self.get_score(user_id) >= 75
    }

    pub fn is_suspicious(&self, user_id: &str) -> bool {
        self.get_level(user_id) == TrustLevel::Suspicious
    }

    pub fn get_score(&self, user_id: &str) -> i32 {
        self.get(user_id).map_or(0, |profile| profile.score)
    }

    pub fn get_level(&self, user_id: &str) -> TrustLevel {
        self.get(user_id)
            .map_or(TrustLevel::Neutral, |profile| profile.level)
    }

    pub fn list(&self) -> Vec<TrustProfile> {
        self.profiles.iter().map(|value| value.clone()).collect()
    }

    pub fn clear(&self) {
        self.profiles.clear();
    }

    fn update_score(&self, user_id: &str, update: impl FnOnce(i32) -> i32) {
        let mut profile = self
            .profiles
            .entry(user_id.to_owned())
            .or_insert_with(|| Self::new_profile(user_id));
        profile.score = update(profile.score).clamp(Self::MIN_SCORE, Self::MAX_SCORE);
        profile.level = Self::resolve_level(profile.score);
        profile.updated_at = now_ms();
    }

    fn resolve_level(score: i32) -> TrustLevel {
        if score <= -50 {
            return TrustLevel::Dangerous;
        }
        if score < 0 {
            return TrustLevel::Suspicious;
        }
        if score < 50 {
            return TrustLevel::Neutral;
        }
        if score < 75 {
            return TrustLevel::Trusted;
        }
        TrustLevel::HighlyTrusted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn concurrent_updates_are_not_lost() {
        let trust = Arc::new(TrustHandler::default());
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let trust = Arc::clone(&trust);
                std::thread::spawn(move || {
                    for _ in 0..10 {
                        trust.add("user", 1);
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().expect("worker finishes");
        }
        assert_eq!(trust.get_score("user"), 80);
    }

    #[test]
    fn reads_do_not_allocate_and_extreme_subtraction_is_safe() {
        let trust = TrustHandler::default();
        assert_eq!(trust.get_score("unknown"), 0);
        assert!(trust.profiles.is_empty());
        trust.subtract("user", i32::MIN);
        assert_eq!(trust.get_score("user"), -100);
    }
}
