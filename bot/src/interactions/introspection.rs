//! Safe runtime metadata inspection used by `/commands` and `/command-info`.

use serenity::{
    client::Context,
    model::{application::CommandInteraction, permissions::Permissions},
};

use crate::{
    app::AppState,
    permissions::{PermissionMode, PermissionRule},
};

use super::LilyCommand;

#[derive(Clone, Debug)]
pub struct EvaluatedCommandInfo {
    pub identifier: String,
    pub description: String,
    pub is_allowed: bool,
    pub permission_rules_description: String,
    pub required_bot_permissions: String,
    pub cooldown_duration: String,
    pub hidden: bool,
    pub interaction_type: String,
    pub permission_mode: String,
    pub permission_rule_count: usize,
    pub bot_permission_count: usize,
    pub owner_only: bool,
    pub role_requirement_count: usize,
}

pub fn evaluate(
    ctx: &Context,
    state: &AppState,
    interaction: &CommandInteraction,
    command: &dyn LilyCommand,
) -> EvaluatedCommandInfo {
    let settings = command.settings();
    let subject = super::registry::build_permission_subject(ctx, interaction);
    let is_allowed = settings.active
        && (!settings.guild_only || interaction.guild_id.is_some())
        && state.permissions.check(&subject, &settings.permissions);
    let permission_rules_description = if settings.permissions.rules.is_empty() {
        "No permission restrictions defined".into()
    } else {
        settings
            .permissions
            .rules
            .iter()
            .map(describe_rule)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let cooldown_duration = settings.cooldown.map_or_else(
        || "No cooldown configured".into(),
        |duration| format!("{}ms", duration.as_millis()),
    );
    let required_bot_permissions = if settings.required_bot_permissions.is_empty() {
        "No bot permission requirements".into()
    } else {
        settings
            .required_bot_permissions
            .iter()
            .map(|permission| permission_name(*permission))
            .collect::<Vec<_>>()
            .join(", ")
    };

    EvaluatedCommandInfo {
        identifier: command.name().into(),
        description: command.description().into(),
        is_allowed,
        permission_rules_description,
        required_bot_permissions,
        cooldown_duration,
        hidden: settings.hidden || !settings.load_to_discord,
        interaction_type: "1".into(),
        permission_mode: match settings.permissions.mode {
            PermissionMode::And => "AND",
            PermissionMode::Or => "OR",
        }
        .into(),
        permission_rule_count: settings.permissions.rules.len(),
        bot_permission_count: settings.required_bot_permissions.len(),
        owner_only: settings
            .permissions
            .rules
            .iter()
            .any(|rule| matches!(rule, PermissionRule::Owner))
            && (settings.permissions.mode == PermissionMode::And
                || settings.permissions.rules.len() == 1),
        role_requirement_count: settings
            .permissions
            .rules
            .iter()
            .filter(|rule| matches!(rule, PermissionRule::Role(_)))
            .count(),
    }
}

fn describe_rule(rule: &PermissionRule) -> String {
    match rule {
        PermissionRule::Owner => "Owner requirement".into(),
        PermissionRule::User(id) => format!("User only: {id}"),
        PermissionRule::Role(id) => format!("Required role: {id}"),
        PermissionRule::Level(level) => format!("Minimum level: {}", *level as u8),
        PermissionRule::Discord(bits) => format!(
            "Discord permission: {}",
            permission_name(Permissions::from_bits_truncate(*bits))
        ),
        PermissionRule::Custom(_) => "Custom permission check".into(),
    }
}

fn permission_name(permission: Permissions) -> String {
    let known = [
        (Permissions::ADMINISTRATOR, "Administrator"),
        (Permissions::BAN_MEMBERS, "BanMembers"),
        (Permissions::KICK_MEMBERS, "KickMembers"),
        (Permissions::MANAGE_CHANNELS, "ManageChannels"),
        (Permissions::MANAGE_MESSAGES, "ManageMessages"),
        (Permissions::MANAGE_ROLES, "ManageRoles"),
        (Permissions::MODERATE_MEMBERS, "ModerateMembers"),
    ];
    known
        .iter()
        .find_map(|(flag, name)| (*flag == permission).then_some((*name).to_owned()))
        .unwrap_or_else(|| permission.bits().to_string())
}
