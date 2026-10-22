//! In-memory moderation notes, matching Lily's original runtime behavior.

use dashmap::{DashMap, mapref::entry::Entry};
use serde::{Deserialize, Serialize};

use crate::utils::{Snowflake, now_ms, validation::non_empty_text};

/// One moderation note attached to a Discord user.
///
/// Field names serialize as camelCase to preserve Lily's original document/API
/// representation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserNote {
    pub id: String,
    pub content: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub moderator_id: String,
}

/// Concurrent notes scoped to a guild and user. Notes remain in memory until restart.
#[derive(Default)]
pub struct NoteHandler {
    notes: DashMap<(String, String), Vec<UserNote>>,
}

impl NoteHandler {
    /// Creates a note and returns its generated Snowflake ID.
    pub fn add(
        &self,
        guild_id: &str,
        user_id: &str,
        moderator_id: &str,
        content: &str,
    ) -> anyhow::Result<String> {
        crate::utils::validation::discord_id(guild_id, "Guild ID")?;
        crate::utils::validation::discord_id(user_id, "User ID")?;
        crate::utils::validation::discord_id(moderator_id, "Moderator ID")?;
        let content = non_empty_text(content, "Note", 2_000)?;
        let id = Snowflake::next_id()?;
        let now = now_ms();
        let note = UserNote {
            id: id.clone(),
            content: content.to_owned(),
            moderator_id: moderator_id.to_owned(),
            created_at: now,
            updated_at: now,
        };
        self.notes
            .entry((guild_id.to_owned(), user_id.to_owned()))
            .or_default()
            .push(note);
        Ok(id)
    }

    /// Returns an owned snapshot of all notes for one user.
    #[must_use]
    pub fn get(&self, guild_id: &str, user_id: &str) -> Vec<UserNote> {
        self.notes
            .get(&(guild_id.to_owned(), user_id.to_owned()))
            .map_or_else(Vec::new, |notes| notes.clone())
    }

    /// Copies only the requested page rather than the full user's note history.
    pub fn page(&self, guild_id: &str, user_id: &str, page: usize, size: usize) -> Vec<UserNote> {
        let Some(offset) = page.checked_sub(1).and_then(|page| page.checked_mul(size)) else {
            return Vec::new();
        };
        self.notes
            .get(&(guild_id.to_owned(), user_id.to_owned()))
            .map_or_else(Vec::new, |notes| {
                notes
                    .iter()
                    .rev()
                    .skip(offset)
                    .take(size.min(100))
                    .cloned()
                    .collect()
            })
    }

    /// Finds one note by user and note ID.
    #[must_use]
    pub fn find(&self, guild_id: &str, user_id: &str, note_id: &str) -> Option<UserNote> {
        self.notes
            .get(&(guild_id.to_owned(), user_id.to_owned()))
            .and_then(|notes| notes.iter().find(|note| note.id == note_id).cloned())
    }

    /// Replaces a note's content and refreshes its update timestamp.
    pub fn edit(&self, guild_id: &str, user_id: &str, note_id: &str, content: &str) -> bool {
        let Ok(content) = non_empty_text(content, "Note", 2_000) else {
            return false;
        };
        let Some(mut notes) = self
            .notes
            .get_mut(&(guild_id.to_owned(), user_id.to_owned()))
        else {
            return false;
        };
        let Some(note) = notes.iter_mut().find(|note| note.id == note_id) else {
            return false;
        };
        note.content = content.to_owned();
        note.updated_at = now_ms();
        true
    }

    /// Deletes one note and removes the user's empty bucket when necessary.
    pub fn delete(&self, guild_id: &str, user_id: &str, note_id: &str) -> bool {
        match self.notes.entry((guild_id.to_owned(), user_id.to_owned())) {
            Entry::Occupied(mut entry) => {
                let before = entry.get().len();
                entry.get_mut().retain(|note| note.id != note_id);
                let changed = entry.get().len() != before;
                if entry.get().is_empty() {
                    entry.remove();
                }
                changed
            }
            Entry::Vacant(_) => false,
        }
    }

    /// Deletes every note belonging to one user.
    pub fn clear(&self, guild_id: &str, user_id: &str) {
        self.notes
            .remove(&(guild_id.to_owned(), user_id.to_owned()));
    }

    /// Counts the notes currently stored for one user.
    #[must_use]
    pub fn count(&self, guild_id: &str, user_id: &str) -> usize {
        self.notes
            .get(&(guild_id.to_owned(), user_id.to_owned()))
            .map_or(0, |notes| notes.len())
    }

    /// Clears every in-memory moderation note.
    pub fn clear_all(&self) {
        self.notes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deleting_an_old_note_preserves_a_concurrent_addition() {
        use std::sync::{Arc, Barrier};
        let notes = Arc::new(NoteHandler::default());
        for _ in 0..25 {
            let old = notes.add("1", "2", "3", "old").expect("old note");
            let barrier = Arc::new(Barrier::new(2));
            let added = {
                let notes = Arc::clone(&notes);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    notes.add("1", "2", "3", "new").expect("new note")
                })
            };
            barrier.wait();
            assert!(notes.delete("1", "2", &old));
            let id = added.join().expect("worker");
            assert!(notes.find("1", "2", &id).is_some());
            notes.clear("1", "2");
        }
    }

    #[test]
    fn notes_are_isolated_by_guild_and_empty_buckets_are_removed() {
        let notes = NoteHandler::default();
        let id = notes.add("1", "2", "3", "hello").expect("note");
        assert!(notes.get("4", "2").is_empty());
        assert!(!notes.delete("4", "2", &id));
        assert!(notes.delete("1", "2", &id));
        assert!(notes.notes.is_empty());
        assert!(notes.add("1", "2", "3", " ").is_err());
    }
}
