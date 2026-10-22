//! Lily v2 application commands.

mod ban_manager;
mod channel;
mod command_info;
mod command_list;
mod mute;
mod note;
mod ping;
mod purge;
mod role;
mod send_message;
mod timeout;
mod user_moderation;
mod warn;

use std::sync::Arc;

use serenity::model::permissions::Permissions as DiscordPermissions;

use crate::{
    interactions::{CommandSettings, LilyCommand},
    permissions::{GuildPermissionSet, PermissionRule, PermissionSet},
};

#[must_use]
fn register_command<T: LilyCommand + 'static>(command: T) -> Arc<dyn LilyCommand> {
    Arc::new(command)
}

#[must_use]
pub fn all_commands() -> Vec<Arc<dyn LilyCommand>> {
    vec![
        register_command(ban_manager::BanManagerCommand),
        register_command(command_info::CommandInfoCommand),
        register_command(purge::PurgeCommand),
        register_command(user_moderation::UserModerationCommand),
        register_command(send_message::SendMessageCommand),
        register_command(ping::PingCommand),
        register_command(channel::ChannelCommand),
        register_command(command_list::CommandsCommand),
        register_command(mute::MuteCommand),
        register_command(note::NoteCommand),
        register_command(role::RoleCommand),
        register_command(timeout::TimeoutCommand),
        register_command(warn::WarnCommand),
    ]
}

pub(crate) fn global_settings() -> CommandSettings {
    CommandSettings::new(PermissionSet::allow([PermissionRule::Level(
        GuildPermissionSet::Global,
    )]))
}

pub(crate) fn middle_settings(discord_permission: DiscordPermissions) -> CommandSettings {
    let mut settings = CommandSettings::new(PermissionSet::allow([
        PermissionRule::Owner,
        PermissionRule::Level(GuildPermissionSet::MiddleLevel),
        PermissionRule::Discord(discord_permission.bits()),
    ]));
    settings.guild_only = true;
    settings
}

pub(crate) fn higher_settings(discord_permission: DiscordPermissions) -> CommandSettings {
    let mut settings = CommandSettings::new(PermissionSet::allow([
        PermissionRule::Owner,
        PermissionRule::Level(GuildPermissionSet::HigherLevel),
        PermissionRule::Discord(discord_permission.bits()),
    ]));
    settings.guild_only = true;
    settings
}

#[cfg(test)]
mod tests {
    use super::*;
    fn validate_options(options: &[serde_json::Value]) {
        assert!(options.len() <= 25);
        let mut optional_seen = false;
        let mut names = std::collections::HashSet::new();
        for option in options {
            assert!(names.insert(option["name"].as_str().expect("option name")));
            let kind = option["type"].as_u64().expect("option type");
            if kind > 2 {
                let required = option["required"].as_bool().unwrap_or(false);
                assert!(
                    !optional_seen || !required,
                    "Required options must precede optional ones"
                );
                optional_seen |= !required;
            }
            if let Some(nested) = option["options"].as_array() {
                validate_options(nested);
            }
        }
    }
    #[test]
    fn every_command_has_a_valid_discord_option_schema() {
        for command in all_commands() {
            let value = serde_json::to_value(command.create()).expect("command schema");
            assert_eq!(value["name"].as_str(), Some(command.name()));
            assert!(!command.description().is_empty() && command.description().len() <= 100);
            if let Some(options) = value["options"].as_array() {
                validate_options(options);
            }
            if command.name() != "ping" {
                assert!(command.settings().guild_only);
            }
        }
    }
}
