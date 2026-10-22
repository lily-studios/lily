//! Warning moderation and MongoDB-backed warning cases.

use serenity::{
    builder::CreateMessage,
    client::Context,
    model::{application::CommandInteraction, id::UserId},
};

use crate::{
    app::AppState,
    backend::WarnCaseBackend,
    interactions::responses,
    moderation::common::ensure_member_hierarchy,
    utils::{EmbedField, EmbedOptions, embed::embed_color},
};

pub struct WarnHandler;

impl WarnHandler {
    pub async fn warn(
        ctx: &Context,
        state: &AppState,
        interaction: &CommandInteraction,
        target_id: UserId,
        reason: &str,
    ) -> anyhow::Result<bool> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(false);
        };
        let Some(staff) = interaction.member.as_deref() else {
            return Ok(false);
        };
        let target = guild_id.member(&ctx.http, target_id).await?;
        let reason = reason.trim();

        if crate::utils::validation::reason(reason).is_err() {
            return fail(ctx, interaction, "You must provide a valid reason.").await;
        }
        if staff.user.id == target.user.id {
            return fail(ctx, interaction, "You cannot warn yourself.").await;
        }
        if target.user.id == ctx.cache.current_user().id {
            return fail(ctx, interaction, "You cannot warn me.").await;
        }
        if target.user.bot {
            return fail(ctx, interaction, "You cannot warn bots.").await;
        }
        if ctx.cache.guild(guild_id).map(|guild| guild.owner_id) == Some(target.user.id) {
            return fail(ctx, interaction, "You cannot warn the server owner.").await;
        }
        ensure_member_hierarchy(ctx, guild_id, staff, &target)?;

        let target_user_id = target.user.id.to_string();
        let moderator_user_id = staff.user.id.to_string();

        WarnCaseBackend::new(state.database.clone(), guild_id.to_string())
            .create(&target_user_id, &moderator_user_id, reason)
            .await?;

        responses::embed(
            ctx,
            interaction,
            EmbedOptions {
                color: Some(embed_color::RED),
                title: Some("User Warned".into()),
                description: Some(format!("<@{}> has been warned.", target.user.id)),
                fields: vec![EmbedField {
                    name: "Reason".into(),
                    value: reason.into(),
                    inline: false,
                }],
                footer: Some(format!("Warned by {}", staff.user.tag())),
                ..EmbedOptions::default()
            }
            .build(),
            false,
        )
        .await?;

        let guild_name = ctx
            .cache
            .guild(guild_id)
            .map(|guild| guild.name.clone())
            .unwrap_or_default();
        let dm = EmbedOptions {
            color: Some(embed_color::BLUE),
            title: Some("You were warned".into()),
            description: Some(format!("In **{guild_name}**")),
            fields: vec![EmbedField {
                name: "Reason".into(),
                value: reason.into(),
                inline: false,
            }],
            footer: Some(format!("Warned by {}", staff.user.tag())),
            ..EmbedOptions::default()
        }
        .build();
        let _ = target
            .user
            .direct_message(&ctx.http, CreateMessage::new().embed(dm))
            .await;

        Ok(true)
    }

    pub async fn list(
        state: &AppState,
        guild_id: serenity::model::id::GuildId,
        user_id: UserId,
        page: u64,
    ) -> anyhow::Result<Vec<crate::database::models::CaseDocument>> {
        let user_id = user_id.to_string();

        WarnCaseBackend::new(state.database.clone(), guild_id.to_string())
            .list_page(&user_id, page)
            .await
    }

    pub async fn edit(
        state: &AppState,
        guild_id: serenity::model::id::GuildId,
        case_id: &str,
        new_reason: &str,
    ) -> anyhow::Result<bool> {
        WarnCaseBackend::new(state.database.clone(), guild_id.to_string())
            .edit(case_id, new_reason)
            .await
    }

    pub async fn remove(
        state: &AppState,
        guild_id: serenity::model::id::GuildId,
        case_id: &str,
    ) -> anyhow::Result<bool> {
        WarnCaseBackend::new(state.database.clone(), guild_id.to_string())
            .remove(case_id)
            .await
    }
}

async fn fail(
    ctx: &Context,
    interaction: &CommandInteraction,
    message: &str,
) -> anyhow::Result<bool> {
    responses::embed(
        ctx,
        interaction,
        EmbedOptions {
            color: Some(embed_color::RED),
            title: Some("Error".into()),
            description: Some(message.into()),
            ..EmbedOptions::default()
        }
        .build(),
        false,
    )
    .await?;
    Ok(false)
}
