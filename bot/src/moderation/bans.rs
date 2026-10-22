//! Guild ban moderation, in-memory ban records, DMs, and moderation logging.

use dashmap::DashMap;
use serenity::{
    builder::CreateMessage,
    client::Context,
    model::{
        application::CommandInteraction,
        id::{GuildId, UserId},
        permissions::Permissions,
        user::User,
    },
};

use crate::{
    interactions::responses,
    moderation::common::ensure_member_hierarchy,
    utils::{EmbedField, EmbedOptions, embed::embed_color},
};

/// In-memory audit snapshot for a ban issued during the current process lifetime.
#[derive(Clone, Debug)]
pub struct BanRecord {
    pub guild_id: GuildId,
    pub user_id: UserId,
    pub moderator_id: UserId,
    pub reason: String,
    pub timestamp: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct BanOptions<'a> {
    pub reason: &'a str,
    pub appealable: bool,
    pub delete_message_days: i64,
}

/// Coordinates ban/unban operations and keeps lightweight runtime ban records.
#[derive(Default)]
pub struct BanManager {
    records: DashMap<(GuildId, UserId), BanRecord>,
}

impl BanManager {
    pub fn records(&self) -> Vec<BanRecord> {
        self.records.iter().map(|entry| entry.clone()).collect()
    }

    pub async fn ban(
        &self,
        ctx: &Context,
        interaction: &CommandInteraction,
        target: &User,
        options: BanOptions<'_>,
    ) -> anyhow::Result<bool> {
        let BanOptions {
            reason,
            appealable,
            delete_message_days,
        } = options;
        let Some(guild_id) = interaction.guild_id else {
            return Ok(false);
        };
        responses::defer_ephemeral(ctx, interaction).await?;
        let reason = reason.trim();
        if crate::utils::validation::reason(reason).is_err() {
            return fail(ctx, interaction, "Invalid reason.").await;
        }
        if target.id == interaction.user.id {
            return fail(ctx, interaction, "You cannot ban yourself.").await;
        }
        if target.id == ctx.cache.current_user().id {
            return fail(ctx, interaction, "You cannot ban me.").await;
        }

        let owner_id = ctx
            .cache
            .guild(guild_id)
            .ok_or_else(|| anyhow::anyhow!("Server information unavailable."))?
            .owner_id;
        if owner_id == target.id {
            return fail(ctx, interaction, "You cannot ban the server owner.").await;
        }

        let bot_id = ctx.cache.current_user().id;
        let (bot_member, staff_member) = tokio::try_join!(
            guild_id.member(&ctx.http, bot_id),
            guild_id.member(&ctx.http, interaction.user.id)
        )?;
        let target_member = match guild_id.member(&ctx.http, target.id).await {
            Ok(member) => Some(member),
            Err(serenity::Error::Http(serenity::http::HttpError::UnsuccessfulRequest(
                ref response,
            ))) if response.error.code == 10007 => None,
            Err(error) => return Err(error.into()),
        };

        let bot_permissions = ctx
            .cache
            .guild(guild_id)
            .ok_or_else(|| anyhow::anyhow!("Server information unavailable."))?
            .member_permissions(&bot_member);
        if !bot_permissions.contains(Permissions::BAN_MEMBERS) {
            return fail(ctx, interaction, "I don't have Ban Members permission.").await;
        }
        if let Some(target_member) = target_member.as_ref() {
            ensure_member_hierarchy(ctx, guild_id, &staff_member, target_member)?;
            ensure_member_hierarchy(ctx, guild_id, &bot_member, target_member)?;
        }

        anyhow::ensure!(
            (0..=7).contains(&delete_message_days),
            "Message deletion must be between 0 and 7 days."
        );
        let safe_days = u8::try_from(delete_message_days)?;
        if let Err(error) = guild_id
            .ban_with_reason(&ctx.http, target.id, safe_days, reason)
            .await
        {
            tracing::error!(?error, "ban failed");
            return fail(ctx, interaction, "Failed to ban user.").await;
        }

        self.records.insert(
            (guild_id, target.id),
            BanRecord {
                guild_id,
                user_id: target.id,
                moderator_id: interaction.user.id,
                reason: reason.to_owned(),
                timestamp: crate::utils::now_ms(),
            },
        );

        responses::embed(
            ctx,
            interaction,
            EmbedOptions {
                color: Some(embed_color::GREEN),
                title: Some("User Banned".into()),
                description: Some(format!("<@{}> was banned.", target.id)),
                fields: vec![
                    EmbedField {
                        name: "Reason".into(),
                        value: reason.into(),
                        inline: false,
                    },
                    EmbedField {
                        name: "Appealable".into(),
                        value: appealable.to_string(),
                        inline: false,
                    },
                ],
                ..EmbedOptions::default()
            }
            .build(),
            true,
        )
        .await?;

        let guild_name = ctx
            .cache
            .guild(guild_id)
            .map(|guild| guild.name.clone())
            .unwrap_or_else(|| "Unknown Guild".into());
        try_dm(ctx, target, reason, &guild_name, appealable).await;
        log_ban(ctx, guild_id, &interaction.user, target, reason).await;
        Ok(true)
    }

    pub async fn unban(
        &self,
        ctx: &Context,
        interaction: &CommandInteraction,
        user_id: UserId,
        reason: &str,
    ) -> anyhow::Result<bool> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(false);
        };
        responses::defer_ephemeral(ctx, interaction).await?;

        match guild_id.unban(&ctx.http, user_id).await {
            Ok(()) => {
                self.records.remove(&(guild_id, user_id));
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(embed_color::GREEN),
                        title: Some("User Unbanned".into()),
                        description: Some(format!("User `{user_id}` has been unbanned.")),
                        fields: vec![EmbedField {
                            name: "Reason".into(),
                            value: if reason.is_empty() {
                                "No reason provided".into()
                            } else {
                                reason.into()
                            },
                            inline: false,
                        }],
                        ..EmbedOptions::default()
                    }
                    .build(),
                    true,
                )
                .await?;
                Ok(true)
            }
            Err(error) => {
                tracing::error!(?error, "unban failed");
                fail(ctx, interaction, "Failed to unban user (maybe not banned).").await
            }
        }
    }

    pub async fn list(
        &self,
        ctx: &Context,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<bool> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(false);
        };
        responses::defer_ephemeral(ctx, interaction).await?;
        let bans = match guild_id.bans(&ctx.http, None, Some(20)).await {
            Ok(bans) => bans,
            Err(error) => {
                tracing::error!(?error, "failed to fetch bans");
                return fail(ctx, interaction, "Failed to load banned users.").await;
            }
        };

        let description = if bans.is_empty() {
            "No banned users found.".into()
        } else {
            bans.iter()
                .take(20)
                .map(|ban| format!("• {} (`{}`)", ban.user.tag(), ban.user.id))
                .collect::<Vec<_>>()
                .join("\n")
        };
        responses::embed(
            ctx,
            interaction,
            EmbedOptions {
                color: Some(embed_color::YELLOW),
                title: Some("Banned Users".into()),
                description: Some(description),
                ..EmbedOptions::default()
            }
            .build(),
            true,
        )
        .await?;
        Ok(true)
    }
}

async fn fail(
    ctx: &Context,
    interaction: &CommandInteraction,
    description: &str,
) -> anyhow::Result<bool> {
    responses::embed(
        ctx,
        interaction,
        EmbedOptions {
            color: Some(embed_color::RED),
            title: Some("Error".into()),
            description: Some(description.into()),
            ..EmbedOptions::default()
        }
        .build(),
        true,
    )
    .await?;
    Ok(false)
}

async fn try_dm(ctx: &Context, target: &User, reason: &str, guild_name: &str, appealable: bool) {
    let embed = EmbedOptions {
        color: Some(embed_color::RED),
        title: Some("You were banned".into()),
        description: Some(format!("From **{guild_name}**")),
        fields: vec![
            EmbedField {
                name: "Reason".into(),
                value: reason.into(),
                inline: false,
            },
            EmbedField {
                name: "Appealable".into(),
                value: appealable.to_string(),
                inline: false,
            },
        ],
        ..EmbedOptions::default()
    }
    .build();
    let _ = target
        .direct_message(&ctx.http, CreateMessage::new().embed(embed))
        .await;
}

async fn log_ban(
    ctx: &Context,
    guild_id: serenity::model::id::GuildId,
    staff: &User,
    target: &User,
    reason: &str,
) {
    let channel_id = ctx.cache.guild(guild_id).and_then(|guild| {
        guild
            .channels
            .values()
            .find(|channel| channel.name == "moderation-logs")
            .map(|channel| channel.id)
    });
    let Some(channel_id) = channel_id else {
        return;
    };
    let embed = EmbedOptions {
        color: Some(embed_color::YELLOW),
        title: Some("Ban Log".into()),
        fields: vec![
            EmbedField {
                name: "User".into(),
                value: target.id.to_string(),
                inline: false,
            },
            EmbedField {
                name: "Moderator".into(),
                value: staff.id.to_string(),
                inline: false,
            },
            EmbedField {
                name: "Reason".into(),
                value: reason.into(),
                inline: false,
            },
        ],
        ..EmbedOptions::default()
    }
    .build();
    let _ = channel_id
        .send_message(&ctx.http, CreateMessage::new().embed(embed))
        .await;
}
