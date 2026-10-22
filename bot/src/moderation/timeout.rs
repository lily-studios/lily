//! Explicit timeout moderation service.

use serenity::{
    builder::EditMember,
    client::Context,
    model::{application::CommandInteraction, id::UserId},
};

use crate::{
    app::AppState,
    interactions::responses,
    moderation::common::ensure_member_hierarchy,
    utils::{
        EmbedField, EmbedOptions,
        embed::{embed_color, error_embed},
    },
};

pub struct TimeoutHandler;

impl TimeoutHandler {
    pub async fn timeout(
        ctx: &Context,
        state: &AppState,
        interaction: &CommandInteraction,
        target_id: UserId,
        reason: &str,
        duration_minutes: i64,
    ) -> anyhow::Result<bool> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(false);
        };
        let reason = crate::utils::validation::reason(reason)?;
        responses::defer_ephemeral(ctx, interaction).await?;
        if !check_local_cooldown(state, interaction, "timeout", 5_000)? {
            responses::cooldown(ctx, interaction, "timeout", 5_000).await?;
            return Ok(false);
        }
        if reason.is_empty() {
            return fail(ctx, interaction, "You must provide a valid reason.").await;
        }
        if !(1..=crate::utils::validation::MAX_TIMEOUT_MINUTES).contains(&duration_minutes) {
            return fail(
                ctx,
                interaction,
                "You must provide a valid timeout duration.",
            )
            .await;
        }
        let Some(staff) = interaction.member.as_deref() else {
            return Ok(false);
        };
        if target_id == staff.user.id {
            return fail(ctx, interaction, "You cannot timeout yourself.").await;
        }
        if target_id == ctx.cache.current_user().id {
            return fail(ctx, interaction, "You cannot timeout me.").await;
        }
        let target = guild_id.member(&ctx.http, target_id).await?;
        if target.user.bot {
            return fail(ctx, interaction, "You cannot timeout bots.").await;
        }
        let owner_id = ctx.cache.guild(guild_id).map(|guild| guild.owner_id);
        if owner_id == Some(target_id) {
            return fail(ctx, interaction, "You cannot timeout the server owner.").await;
        }
        ensure_member_hierarchy(ctx, guild_id, staff, &target)?;
        let bot_id = ctx.cache.current_user().id;
        let bot = guild_id.member(&ctx.http, bot_id).await?;
        ensure_member_hierarchy(ctx, guild_id, &bot, &target)?;
        let target_is_admin = ctx.cache.guild(guild_id).is_some_and(|guild| {
            guild
                .member_permissions(&target)
                .contains(serenity::model::permissions::Permissions::ADMINISTRATOR)
        });
        anyhow::ensure!(!target_is_admin, "Administrators cannot be timed out.");

        let until = crate::utils::validation::timeout_timestamp(duration_minutes * 60_000)?;
        let builder = EditMember::new()
            .disable_communication_until_datetime(until)
            .audit_log_reason(reason);
        if guild_id
            .edit_member(&ctx.http, target_id, builder)
            .await
            .is_err()
        {
            return fail(ctx, interaction, "Failed to apply timeout.").await;
        }

        let embed = EmbedOptions {
            color: Some(embed_color::RED),
            title: Some("Member Timed Out".into()),
            description: Some(format!("<@{target_id}> has been timed out.")),
            fields: vec![
                EmbedField {
                    name: "Reason".into(),
                    value: reason.into(),
                    inline: false,
                },
                EmbedField {
                    name: "Duration".into(),
                    value: format!("{duration_minutes} minute(s)"),
                    inline: false,
                },
            ],
            footer: Some(format!("Timed out by {}", staff.user.tag())),
            ..EmbedOptions::default()
        }
        .build();
        responses::embed(ctx, interaction, embed, false).await?;
        Ok(true)
    }

    pub async fn untimeout(
        ctx: &Context,
        state: &AppState,
        interaction: &CommandInteraction,
        target_id: UserId,
        reason: &str,
    ) -> anyhow::Result<bool> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(false);
        };
        let reason = crate::utils::validation::reason(reason)?;
        responses::defer_ephemeral(ctx, interaction).await?;
        if !check_local_cooldown(state, interaction, "untimeout", 5_000)? {
            responses::cooldown(ctx, interaction, "untimeout", 5_000).await?;
            return Ok(false);
        }
        if reason.is_empty() {
            return fail(ctx, interaction, "You must provide a valid reason.").await;
        }
        let Some(staff) = interaction.member.as_deref() else {
            return Ok(false);
        };
        if target_id == staff.user.id {
            return fail(ctx, interaction, "You cannot remove your own timeout.").await;
        }
        if target_id == ctx.cache.current_user().id {
            return fail(ctx, interaction, "You cannot remove my timeout.").await;
        }
        let target = guild_id.member(&ctx.http, target_id).await?;
        if target.user.bot {
            return fail(ctx, interaction, "You cannot remove timeout from bots.").await;
        }
        let owner_id = ctx.cache.guild(guild_id).map(|guild| guild.owner_id);
        if owner_id == Some(target_id) {
            return fail(
                ctx,
                interaction,
                "You cannot remove timeout from the server owner.",
            )
            .await;
        }
        ensure_member_hierarchy(ctx, guild_id, staff, &target)?;
        let bot_id = ctx.cache.current_user().id;
        let bot = guild_id.member(&ctx.http, bot_id).await?;
        ensure_member_hierarchy(ctx, guild_id, &bot, &target)?;
        let target_is_admin = ctx.cache.guild(guild_id).is_some_and(|guild| {
            guild
                .member_permissions(&target)
                .contains(serenity::model::permissions::Permissions::ADMINISTRATOR)
        });
        anyhow::ensure!(!target_is_admin, "Administrators cannot be timed out.");

        let builder = EditMember::new()
            .enable_communication()
            .audit_log_reason(reason);
        if guild_id
            .edit_member(&ctx.http, target_id, builder)
            .await
            .is_err()
        {
            return fail(ctx, interaction, "Failed to remove timeout.").await;
        }
        let embed = EmbedOptions {
            color: Some(embed_color::BLUE),
            title: Some("Timeout Removed".into()),
            description: Some(format!("<@{target_id}> is no longer timed out.")),
            fields: vec![EmbedField {
                name: "Reason".into(),
                value: reason.into(),
                inline: false,
            }],
            footer: Some(format!("Action by {}", staff.user.tag())),
            ..EmbedOptions::default()
        }
        .build();
        responses::embed(ctx, interaction, embed, false).await?;
        Ok(true)
    }
}

fn check_local_cooldown(
    state: &AppState,
    interaction: &CommandInteraction,
    id: &str,
    duration: u64,
) -> anyhow::Result<bool> {
    let user = interaction.user.id.to_string();
    let guild = interaction.guild_id.map(|id| id.to_string());
    let key = crate::cooldown::CooldownManager::key(&user, id, guild.as_deref())?;
    Ok(state.cooldowns.check(&key, duration))
}

async fn fail(
    ctx: &Context,
    interaction: &CommandInteraction,
    message: &str,
) -> anyhow::Result<bool> {
    responses::embed(ctx, interaction, error_embed("Error", message), false).await?;
    Ok(false)
}
