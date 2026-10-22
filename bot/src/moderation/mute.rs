//! Timeout-based mute compatibility layer.

use serenity::{
    builder::EditMember,
    client::Context,
    model::{application::CommandInteraction, id::UserId},
};

use crate::interactions::responses;

pub struct MuteHandler;

impl MuteHandler {
    pub async fn mute(
        ctx: &Context,
        interaction: &CommandInteraction,
        target: UserId,
        duration_ms: i64,
        reason: &str,
    ) -> anyhow::Result<()> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(());
        };
        let reason = crate::utils::validation::reason(reason)?;
        ensure_target(ctx, interaction, target).await?;
        responses::defer_ephemeral(ctx, interaction).await?;
        let until = crate::utils::validation::timeout_timestamp(duration_ms)?;
        let builder = EditMember::new()
            .disable_communication_until_datetime(until)
            .audit_log_reason(reason);
        match guild_id.edit_member(&ctx.http, target, builder).await {
            Ok(member) => {
                responses::ephemeral_content(
                    ctx,
                    interaction,
                    format!(
                        "Muted {} for {}\nReason: {reason}",
                        member.user.tag(),
                        format_duration(duration_ms)
                    ),
                )
                .await?;
            }
            Err(error) => {
                tracing::error!(?error, "mute failed");
                return Err(error.into());
            }
        }
        Ok(())
    }

    pub async fn unmute(
        ctx: &Context,
        interaction: &CommandInteraction,
        target: UserId,
        reason: &str,
    ) -> anyhow::Result<()> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(());
        };
        let reason = crate::utils::validation::reason(reason)?;
        ensure_target(ctx, interaction, target).await?;
        responses::defer_ephemeral(ctx, interaction).await?;
        let builder = EditMember::new()
            .enable_communication()
            .audit_log_reason(reason);
        match guild_id.edit_member(&ctx.http, target, builder).await {
            Ok(member) => {
                responses::ephemeral_content(
                    ctx,
                    interaction,
                    format!("Unmuted {}\nReason: {reason}", member.user.tag()),
                )
                .await?;
            }
            Err(error) => {
                tracing::error!(?error, "unmute failed");
                return Err(error.into());
            }
        }
        Ok(())
    }
}

fn format_duration(ms: i64) -> String {
    let seconds = ms / 1000;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    if seconds < 3600 {
        return format!("{}m", seconds / 60);
    }
    if seconds < 86_400 {
        return format!("{}h", seconds / 3600);
    }
    format!("{}d", seconds / 86_400)
}

async fn ensure_target(
    ctx: &Context,
    interaction: &CommandInteraction,
    target: UserId,
) -> anyhow::Result<()> {
    let guild_id = interaction
        .guild_id
        .ok_or_else(|| anyhow::anyhow!("Server required."))?;
    let staff = interaction
        .member
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("Member information unavailable."))?;
    let target = guild_id.member(&ctx.http, target).await?;
    anyhow::ensure!(!target.user.bot, "Bots cannot be muted.");
    crate::moderation::common::ensure_member_hierarchy(ctx, guild_id, staff, &target)?;
    let bot_id = ctx.cache.current_user().id;
    let bot = guild_id.member(&ctx.http, bot_id).await?;
    crate::moderation::common::ensure_member_hierarchy(ctx, guild_id, &bot, &target)?;
    anyhow::ensure!(
        !ctx.cache.guild(guild_id).is_some_and(|guild| guild
            .member_permissions(&target)
            .contains(serenity::model::permissions::Permissions::ADMINISTRATOR)),
        "Administrators cannot be muted."
    );
    Ok(())
}
