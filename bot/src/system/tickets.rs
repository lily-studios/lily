//! In-memory ticket state manager.

use parking_lot::RwLock;
use rand::{Rng, distr::Alphanumeric};
use serenity::{builder::EditChannel, http::Http, model::id::ChannelId};
use std::collections::HashMap;

use crate::utils::{Snowflake, now_ms};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TicketCategory {
    Support,
    Billing,
    Report,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TicketPriority {
    Low,
    Medium,
    High,
    Urgent,
}

#[derive(Clone, Debug)]
pub struct TicketDocument {
    pub id: String,
    pub guild_id: String,
    pub channel_id: String,
    pub owner_id: String,

    pub category: TicketCategory,
    pub priority: TicketPriority,

    pub members: Vec<String>,

    pub is_closed: bool,
    pub locked: bool,

    pub claimed_by: Option<String>,

    pub created_at: i64,
    pub closed_at: Option<i64>,
    pub updated_at: i64,
}

#[derive(Default)]
struct TicketStore {
    by_id: HashMap<String, TicketDocument>,
    by_channel: HashMap<String, String>,
}

#[derive(Default)]
pub struct TicketManager {
    tickets: RwLock<TicketStore>,
}

impl TicketManager {
    #[must_use]
    pub fn generate_uuid() -> String {
        let suffix = rand::rng()
            .sample_iter(&Alphanumeric)
            .take(8)
            .map(char::from)
            .collect::<String>()
            .to_ascii_uppercase();

        format!("TKT-{suffix}")
    }

    pub fn create(
        &self,
        guild_id: &str,
        owner_id: &str,
        category: TicketCategory,
        channel_id: &str,
    ) -> anyhow::Result<TicketDocument> {
        for (label, value) in [
            ("Guild ID", guild_id),
            ("Owner ID", owner_id),
            ("Channel ID", channel_id),
        ] {
            crate::utils::validation::discord_id(value, label)?;
        }
        let mut tickets = self.tickets.write();
        anyhow::ensure!(
            !tickets.by_channel.contains_key(channel_id),
            "A ticket already exists for this channel."
        );
        anyhow::ensure!(
            tickets.by_id.len() < 10_000,
            "Ticket capacity reached. Remove closed tickets before creating more."
        );
        let now = now_ms();

        let ticket = TicketDocument {
            id: Snowflake::next_id()?,

            guild_id: guild_id.to_owned(),
            channel_id: channel_id.to_owned(),
            owner_id: owner_id.to_owned(),

            category,
            priority: TicketPriority::Medium,

            members: vec![owner_id.to_owned()],

            is_closed: false,
            locked: false,

            claimed_by: None,

            created_at: now,
            closed_at: None,
            updated_at: now,
        };

        tickets
            .by_channel
            .insert(channel_id.to_owned(), ticket.id.clone());
        tickets.by_id.insert(ticket.id.clone(), ticket.clone());

        Ok(ticket)
    }

    #[must_use]
    pub fn get_by_channel(&self, channel_id: &str) -> Option<TicketDocument> {
        let tickets = self.tickets.read();
        tickets
            .by_channel
            .get(channel_id)
            .and_then(|id| tickets.by_id.get(id))
            .cloned()
    }

    #[must_use]
    pub fn get_by_id(&self, id: &str) -> Option<TicketDocument> {
        self.tickets.read().by_id.get(id).cloned()
    }

    fn update(&self, id: &str, update: impl FnOnce(&mut TicketDocument) -> bool) -> bool {
        let mut tickets = self.tickets.write();
        let Some(ticket) = tickets.by_id.get_mut(id) else {
            return false;
        };

        if !update(ticket) {
            return false;
        }
        ticket.updated_at = now_ms();

        true
    }

    pub fn add_user(&self, channel_id: &str, user_id: &str) -> bool {
        let Some(ticket) = self.get_by_channel(channel_id) else {
            return false;
        };

        self.update(&ticket.id, |value| {
            if value.is_closed
                || value.locked
                || user_id.trim().is_empty()
                || value.members.len() >= 100
                || value.members.iter().any(|member| member == user_id)
            {
                return false;
            }

            value.members.push(user_id.to_owned());
            true
        })
    }

    pub fn remove_user(&self, channel_id: &str, user_id: &str) -> bool {
        let Some(ticket) = self.get_by_channel(channel_id) else {
            return false;
        };

        self.update(&ticket.id, |value| {
            if value.is_closed || value.locked || value.owner_id == user_id {
                return false;
            }
            let before = value.members.len();
            value.members.retain(|member| member != user_id);
            value.members.len() != before
        })
    }

    pub async fn close(&self, http: &Http, channel_id: ChannelId) -> anyhow::Result<bool> {
        let Some(ticket) = self.get_by_channel(&channel_id.to_string()) else {
            return Ok(false);
        };
        if ticket.is_closed {
            return Ok(false);
        }
        let channel = channel_id
            .to_channel(http)
            .await?
            .guild()
            .ok_or_else(|| anyhow::anyhow!("Ticket channel must belong to a server."))?;
        anyhow::ensure!(
            channel.guild_id.to_string() == ticket.guild_id,
            "Ticket channel belongs to another server."
        );
        if !channel.name.starts_with("closed-") {
            let name = crate::utils::embed::truncate_text(&format!("closed-{}", channel.name), 100);
            channel_id.edit(http, EditChannel::new().name(name)).await?;
        }
        Ok(self.update(&ticket.id, |value| {
            if value.is_closed {
                return false;
            }
            value.is_closed = true;
            value.locked = true;
            value.closed_at = Some(now_ms());
            true
        }))
    }

    /// Explicitly removes a closed ticket and its channel index together.
    pub fn remove_closed(&self, id: &str) -> bool {
        let mut tickets = self.tickets.write();
        if !tickets.by_id.get(id).is_some_and(|ticket| ticket.is_closed) {
            return false;
        }
        if let Some(ticket) = tickets.by_id.remove(id) {
            tickets.by_channel.remove(&ticket.channel_id);
        }
        true
    }

    pub fn claim(&self, channel_id: &str, user_id: &str) -> bool {
        let Some(ticket) = self.get_by_channel(channel_id) else {
            return false;
        };

        self.update(&ticket.id, |value| {
            if value.is_closed
                || value.locked
                || user_id.trim().is_empty()
                || value.claimed_by.is_some()
            {
                return false;
            }
            value.claimed_by = Some(user_id.to_owned());
            true
        })
    }

    pub fn lock(&self, channel_id: &str) -> bool {
        let Some(ticket) = self.get_by_channel(channel_id) else {
            return false;
        };

        self.update(&ticket.id, |value| {
            if value.is_closed || value.locked {
                return false;
            }
            value.locked = true;
            true
        })
    }

    pub fn unlock(&self, channel_id: &str) -> bool {
        let Some(ticket) = self.get_by_channel(channel_id) else {
            return false;
        };

        self.update(&ticket.id, |value| {
            if value.is_closed || !value.locked {
                return false;
            }
            value.locked = false;
            true
        })
    }

    pub fn set_priority(&self, channel_id: &str, priority: TicketPriority) -> bool {
        let Some(ticket) = self.get_by_channel(channel_id) else {
            return false;
        };

        self.update(&ticket.id, |value| {
            if value.is_closed {
                return false;
            }
            value.priority = priority;
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channels_are_unique_and_ticket_ownership_is_protected() {
        let tickets = TicketManager::default();
        let ticket = tickets
            .create("1", "2", TicketCategory::Support, "3")
            .expect("ticket");
        assert!(
            tickets
                .create("1", "2", TicketCategory::Support, "3")
                .is_err()
        );
        assert_eq!(
            tickets.get_by_channel("3").expect("indexed ticket").id,
            ticket.id
        );
        assert!(!tickets.remove_user("3", "2"));
        assert!(tickets.claim("3", "4"));
        assert!(!tickets.claim("3", "5"));
        assert!(tickets.lock("3"));
        assert!(!tickets.add_user("3", "6"));
        assert!(tickets.unlock("3"));
        assert!(tickets.add_user("3", "6"));
    }
}
