//! Member moderation with explicit actor, bot, and role hierarchy checks.

use super::common::{ensure_member_hierarchy, ensure_role_hierarchy};
use serenity::{
    builder::EditMember,
    client::Context,
    model::{
        guild::Member,
        id::{ChannelId, GuildId, RoleId, UserId},
        permissions::Permissions,
    },
};

#[derive(Clone, Copy, Debug)]
pub struct StaffModerationContext {
    pub guild_id: GuildId,
    pub executor_id: UserId,
}

#[derive(Clone, Debug, Default)]
pub struct StaffModerationResult {
    pub target_user_id: UserId,
    pub success: bool,
}

pub struct StaffModerationManager;

impl StaffModerationManager {
    async fn validate_target(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        permission: Permissions,
    ) -> anyhow::Result<(Member, Member, Member)> {
        let bot_id = ctx.cache.current_user().id;
        let (actor, bot, target) = tokio::try_join!(
            context.guild_id.member(&ctx.http, context.executor_id),
            context.guild_id.member(&ctx.http, bot_id),
            context.guild_id.member(&ctx.http, target),
        )?;
        ensure_member_hierarchy(ctx, context.guild_id, &actor, &target)?;
        ensure_member_hierarchy(ctx, context.guild_id, &bot, &target)?;
        let permissions = ctx
            .cache
            .guild(context.guild_id)
            .ok_or_else(|| anyhow::anyhow!("Server information unavailable."))?
            .member_permissions(&bot);
        anyhow::ensure!(
            permissions.contains(permission),
            "The bot lacks the required permission."
        );
        Ok((actor, bot, target))
    }

    async fn edit(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        mut builder: EditMember<'_>,
        reason: Option<&str>,
    ) -> anyhow::Result<StaffModerationResult> {
        if let Some(reason) = reason {
            builder = builder.audit_log_reason(crate::utils::validation::reason(reason)?);
        }
        context
            .guild_id
            .edit_member(&ctx.http, target, builder)
            .await?;
        Ok(StaffModerationResult {
            target_user_id: target,
            success: true,
        })
    }

    pub async fn set_nickname(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        nickname: Option<&str>,
        reason: Option<&str>,
    ) -> anyhow::Result<StaffModerationResult> {
        Self::validate_target(ctx, context, target, Permissions::MANAGE_NICKNAMES).await?;
        if let Some(nickname) = nickname {
            crate::utils::validation::non_empty_text(nickname, "Nickname", 32)?;
        }
        Self::edit(
            ctx,
            context,
            target,
            EditMember::new().nickname(nickname.unwrap_or("")),
            reason,
        )
        .await
    }

    pub async fn add_role(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        role: RoleId,
        reason: Option<&str>,
    ) -> anyhow::Result<StaffModerationResult> {
        Self::change_role(ctx, context, target, role, reason, true).await
    }

    pub async fn remove_role(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        role: RoleId,
        reason: Option<&str>,
    ) -> anyhow::Result<StaffModerationResult> {
        Self::change_role(ctx, context, target, role, reason, false).await
    }

    async fn change_role(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        role: RoleId,
        reason: Option<&str>,
        add: bool,
    ) -> anyhow::Result<StaffModerationResult> {
        let (actor, bot, _) =
            Self::validate_target(ctx, context, target, Permissions::MANAGE_ROLES).await?;
        ensure_role_hierarchy(ctx, context.guild_id, &actor, role)?;
        ensure_role_hierarchy(ctx, context.guild_id, &bot, role)?;
        let reason = reason.map(crate::utils::validation::reason).transpose()?;
        if add {
            ctx.http
                .add_member_role(context.guild_id, target, role, reason)
                .await?;
        } else {
            ctx.http
                .remove_member_role(context.guild_id, target, role, reason)
                .await?;
        }
        Ok(StaffModerationResult {
            target_user_id: target,
            success: true,
        })
    }

    /// Copies the executor's assignable roles, preserving the target's managed roles.
    pub async fn clone_roles(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        reason: Option<&str>,
    ) -> anyhow::Result<StaffModerationResult> {
        let (actor, bot, member) =
            Self::validate_target(ctx, context, target, Permissions::MANAGE_ROLES).await?;
        let mut roles = {
            let guild = ctx
                .cache
                .guild(context.guild_id)
                .ok_or_else(|| anyhow::anyhow!("Server information unavailable."))?;
            member
                .roles
                .iter()
                .copied()
                .filter(|id| guild.roles.get(id).is_some_and(|role| role.managed))
                .collect::<Vec<_>>()
        };
        for role in &actor.roles {
            if ensure_role_hierarchy(ctx, context.guild_id, &actor, *role).is_ok()
                && ensure_role_hierarchy(ctx, context.guild_id, &bot, *role).is_ok()
            {
                roles.push(*role);
            }
        }
        roles.sort_unstable();
        roles.dedup();
        Self::edit(ctx, context, target, EditMember::new().roles(roles), reason).await
    }

    pub async fn clear_roles(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        reason: Option<&str>,
    ) -> anyhow::Result<StaffModerationResult> {
        let (_, _, member) =
            Self::validate_target(ctx, context, target, Permissions::MANAGE_ROLES).await?;
        let managed = {
            let guild = ctx
                .cache
                .guild(context.guild_id)
                .ok_or_else(|| anyhow::anyhow!("Server information unavailable."))?;
            member
                .roles
                .iter()
                .copied()
                .filter(|id| guild.roles.get(id).is_some_and(|role| role.managed))
                .collect::<Vec<_>>()
        };
        Self::edit(
            ctx,
            context,
            target,
            EditMember::new().roles(managed),
            reason,
        )
        .await
    }

    pub async fn move_voice_channel(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        channel: ChannelId,
        reason: Option<&str>,
    ) -> anyhow::Result<StaffModerationResult> {
        Self::validate_target(ctx, context, target, Permissions::MOVE_MEMBERS).await?;
        {
            let guild = ctx
                .cache
                .guild(context.guild_id)
                .ok_or_else(|| anyhow::anyhow!("Server information unavailable."))?;
            anyhow::ensure!(
                guild
                    .voice_states
                    .get(&target)
                    .and_then(|state| state.channel_id)
                    .is_some(),
                "Target is not connected to voice."
            );
            let channel = guild
                .channels
                .get(&channel)
                .ok_or_else(|| anyhow::anyhow!("Voice channel not found in this server."))?;
            anyhow::ensure!(
                matches!(
                    channel.kind,
                    serenity::model::channel::ChannelType::Voice
                        | serenity::model::channel::ChannelType::Stage
                ),
                "Select a voice channel."
            );
        }
        Self::edit(
            ctx,
            context,
            target,
            EditMember::new().voice_channel(channel),
            reason,
        )
        .await
    }

    pub async fn disconnect_voice_channel(
        ctx: &Context,
        context: StaffModerationContext,
        target: UserId,
        reason: Option<&str>,
    ) -> anyhow::Result<StaffModerationResult> {
        Self::validate_target(ctx, context, target, Permissions::MOVE_MEMBERS).await?;
        Self::edit(
            ctx,
            context,
            target,
            EditMember::new().disconnect_member(),
            reason,
        )
        .await
    }
}
