//! Lily permission engine.
//!
//! This module combines Lily's own guild permission tiers with native Discord
//! permissions, direct user/role rules, owner checks, and optional custom
//! predicates. Permission checks are resolved from an immutable subject copy so
//! command handlers cannot mutate shared permission state while evaluating rules.

use std::{collections::HashMap, sync::Arc};

use dashmap::DashMap;
use serenity::model::permissions::Permissions as DiscordPermissions;

/// Lily's ordered guild permission tiers.
///
/// The enum ordering is intentional: a higher numeric variant satisfies rules
/// that require any lower tier.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum GuildPermissionSet {
    /// Global/default permission level.
    #[default]
    Global = 0,
    /// Normal member of a guild.
    GuildUser = 1,
    /// Entry-level moderation or staff access.
    LowerLevel = 2,
    /// Mid-level moderation or staff access.
    MiddleLevel = 3,
    /// High-level administration access.
    HigherLevel = 4,
    /// Developer-level Lily access.
    Developer = 5,
}

/// Guild-specific role-to-tier mapping used by [`PermissionManager`].
#[derive(Clone, Debug)]
pub struct GuildPermissionConfig {
    /// Discord guild identifier encoded as a string.
    pub guild_id: String,
    /// Mapping from Discord role IDs to Lily permission tiers.
    pub role_levels: HashMap<String, GuildPermissionSet>,
    /// Optional explicitly configured Lily owner for this guild.
    pub owner_id: Option<String>,
}

/// Fully resolved input used while evaluating permission rules.
#[derive(Clone, Debug, Default)]
pub struct PermissionSubject {
    /// Discord user ID encoded as a string.
    pub user_id: String,
    /// Guild ID, or `None` for a direct-message context.
    pub guild_id: Option<String>,
    /// Discord role IDs currently held by the user.
    pub roles: Vec<String>,
    /// Whether the user is considered the guild/Lily owner.
    pub is_owner: bool,
    /// Base Lily permission level before role resolution.
    pub level: GuildPermissionSet,
    /// Raw Serenity/Discord permission bitset.
    pub discord_permissions: u64,
}

/// Thread-safe user-defined permission predicate.
pub type CustomPermissionCheck = Arc<dyn Fn(&PermissionSubject) -> bool + Send + Sync>;

/// One permission requirement that Lily can evaluate.
#[derive(Clone)]
pub enum PermissionRule {
    /// Require at least the supplied Lily permission tier.
    Level(GuildPermissionSet),
    /// Require every bit in the supplied Discord permission mask.
    Discord(u64),
    /// Require a specific Discord user ID.
    User(String),
    /// Require a specific Discord role ID.
    Role(String),
    /// Require guild/Lily ownership.
    Owner,
    /// Execute an application-defined permission predicate.
    Custom(CustomPermissionCheck),
}

impl std::fmt::Debug for PermissionRule {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Level(level) => write!(formatter, "Level({level:?})"),
            Self::Discord(bits) => write!(formatter, "Discord({bits:?})"),
            Self::User(id) => write!(formatter, "User({id:?})"),
            Self::Role(id) => write!(formatter, "Role({id:?})"),
            Self::Owner => formatter.write_str("Owner"),
            Self::Custom(_) => formatter.write_str("Custom(<function>)"),
        }
    }
}

/// Determines whether every rule or any rule must match.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionMode {
    /// Every rule must pass.
    And,
    /// At least one rule must pass.
    Or,
}

/// Collection of rules attached to a Lily command or action.
#[derive(Clone, Debug)]
pub struct PermissionSet {
    /// Rule-combination mode.
    pub mode: PermissionMode,
    /// Rules evaluated in declaration order.
    pub rules: Vec<PermissionRule>,
}

impl PermissionSet {
    /// Creates a permission set where any matching rule grants access.
    #[must_use]
    pub fn allow(rules: impl IntoIterator<Item = PermissionRule>) -> Self {
        Self {
            mode: PermissionMode::Or,
            rules: rules.into_iter().collect(),
        }
    }

    /// Creates a permission set where every rule must match.
    #[must_use]
    pub fn require(rules: impl IntoIterator<Item = PermissionRule>) -> Self {
        Self {
            mode: PermissionMode::And,
            rules: rules.into_iter().collect(),
        }
    }
}

/// Concurrent store for guild permission configuration.
#[derive(Default)]
pub struct PermissionManager {
    configs: DashMap<String, GuildPermissionConfig>,
}

impl PermissionManager {
    /// Inserts or replaces one guild's permission configuration.
    pub fn set(&self, config: GuildPermissionConfig) {
        self.configs.insert(config.guild_id.clone(), config);
    }

    /// Returns an owned snapshot of a guild's permission configuration.
    #[must_use]
    pub fn get(&self, guild_id: Option<&str>) -> Option<GuildPermissionConfig> {
        let guild_id = guild_id?;
        let config = self.configs.get(guild_id)?;
        Some(config.value().clone())
    }

    /// Removes one guild's permission configuration.
    pub fn remove(&self, guild_id: &str) {
        self.configs.remove(guild_id);
    }

    /// Removes every cached guild permission configuration.
    pub fn clear(&self) {
        self.configs.clear();
    }

    /// Resolves owner/tier state and evaluates a complete permission set.
    #[must_use]
    pub fn check(&self, subject: &PermissionSubject, set: &PermissionSet) -> bool {
        let mut resolved = subject.clone();
        // Resolve only the needed values while borrowing configuration. Release the
        // map guard before invoking a custom predicate, which may update this manager.
        if let Some(config) = subject
            .guild_id
            .as_deref()
            .and_then(|id| self.configs.get(id))
        {
            resolved.is_owner |= config.owner_id.as_deref() == Some(subject.user_id.as_str());
            resolved.level = resolve_level(subject, Some(config.value()));
        }

        match set.mode {
            PermissionMode::And => set.rules.iter().all(|rule| evaluate(&resolved, rule)),
            PermissionMode::Or => set.rules.iter().any(|rule| evaluate(&resolved, rule)),
        }
    }
}

/// Resolves the highest Lily permission tier granted by the subject and roles.
#[must_use]
pub fn resolve_level(
    subject: &PermissionSubject,
    config: Option<&GuildPermissionConfig>,
) -> GuildPermissionSet {
    let mut highest = subject.level;

    let Some(config) =
        config.filter(|config| subject.guild_id.as_deref() == Some(config.guild_id.as_str()))
    else {
        return highest;
    };

    for role_id in &subject.roles {
        let Some(level) = config.role_levels.get(role_id).copied() else {
            continue;
        };

        if level > highest {
            highest = level;
        }
    }

    highest
}

/// Evaluates a single permission rule against an already resolved subject.
#[must_use]
pub fn evaluate(subject: &PermissionSubject, rule: &PermissionRule) -> bool {
    match rule {
        PermissionRule::Owner => subject.is_owner,
        PermissionRule::User(user_id) => subject.user_id == user_id.as_str(),
        PermissionRule::Role(role_id) => subject.roles.iter().any(|id| id == role_id),
        PermissionRule::Level(level) => subject.level >= *level,
        PermissionRule::Discord(permission) => {
            subject.is_owner
                || subject.discord_permissions & DiscordPermissions::ADMINISTRATOR.bits() != 0
                || subject.discord_permissions & permission == *permission
        }
        PermissionRule::Custom(check) => check(subject),
    }
}

/// Converts Serenity's typed Discord permission value into a Lily rule.
#[must_use]
pub fn discord_permission(permission: DiscordPermissions) -> PermissionRule {
    PermissionRule::Discord(permission.bits())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_checks_can_update_configuration_without_holding_a_map_lock() {
        let manager = Arc::new(PermissionManager::default());
        manager.set(GuildPermissionConfig {
            guild_id: "1".into(),
            role_levels: HashMap::new(),
            owner_id: None,
        });
        let updating_manager = Arc::clone(&manager);
        let rules = PermissionSet::require([PermissionRule::Custom(Arc::new(move |_| {
            updating_manager.clear();
            true
        }))]);
        assert!(manager.check(
            &PermissionSubject {
                guild_id: Some("1".into()),
                ..Default::default()
            },
            &rules
        ));
    }

    #[test]
    fn a_role_mapping_from_another_guild_cannot_grant_a_level() {
        let config = GuildPermissionConfig {
            guild_id: "2".into(),
            role_levels: HashMap::from([("role".into(), GuildPermissionSet::Developer)]),
            owner_id: None,
        };
        let subject = PermissionSubject {
            guild_id: Some("1".into()),
            roles: vec!["role".into()],
            ..Default::default()
        };
        assert_eq!(
            resolve_level(&subject, Some(&config)),
            GuildPermissionSet::Global
        );
    }

    #[test]
    fn administrator_satisfies_discord_permissions_without_bypassing_custom_rules() {
        let subject = PermissionSubject {
            discord_permissions: DiscordPermissions::ADMINISTRATOR.bits(),
            ..Default::default()
        };
        assert!(evaluate(
            &subject,
            &PermissionRule::Discord(DiscordPermissions::BAN_MEMBERS.bits())
        ));
        assert!(!evaluate(
            &subject,
            &PermissionRule::User("someone-else".into())
        ));
        assert!(!PermissionManager::default().check(&subject, &PermissionSet::allow([])));
    }
}
