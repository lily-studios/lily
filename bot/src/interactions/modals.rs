//! Modal dispatch and registry.
//!
//! The uploaded bot currently registers `send_message_modal`. The generic registry
//! mirrors the original TypeScript `CustomModalManager` while the active route is
//! kept explicit for compile-time registration.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use async_trait::async_trait;
use parking_lot::RwLock;
use serenity::{
    builder::{CreateAllowedMentions, CreateMessage},
    client::Context,
    model::{
        application::{ActionRowComponent, ModalInteraction},
        channel::Channel,
    },
};

use crate::{
    app::AppState,
    interactions::responses,
    permissions::PermissionSubject,
    utils::{EmbedOptions, embed::embed_color},
};

pub type ModalPayload = HashMap<String, String>;

#[async_trait]
pub trait ModalHandler: Send + Sync {
    fn identifier(&self) -> &str;

    fn validate(&self, _interaction: &ModalInteraction) -> bool {
        true
    }

    async fn execute(
        &self,
        ctx: &Context,
        interaction: &ModalInteraction,
        payload: &ModalPayload,
    ) -> anyhow::Result<()>;
}

#[derive(Default)]
pub struct ModalRegistry {
    handlers: RwLock<BTreeMap<String, Arc<dyn ModalHandler>>>,
}

impl ModalRegistry {
    pub fn register(&self, handler: Arc<dyn ModalHandler>) -> anyhow::Result<()> {
        let identifier = handler.identifier().to_owned();
        crate::utils::validation::registry_identifier(&identifier)?;
        let mut handlers = self.handlers.write();
        if handlers.contains_key(&identifier) {
            anyhow::bail!("Duplicate modal id: {identifier}");
        }
        handlers.insert(identifier, handler);
        Ok(())
    }

    #[must_use]
    pub fn extract(interaction: &ModalInteraction) -> ModalPayload {
        interaction
            .data
            .components
            .iter()
            .flat_map(|row| row.components.iter())
            .filter_map(|component| match component {
                ActionRowComponent::InputText(input) => input
                    .value
                    .clone()
                    .map(|value| (input.custom_id.clone(), value)),
                _ => None,
            })
            .collect()
    }

    pub async fn handle(
        &self,
        ctx: &Context,
        interaction: &ModalInteraction,
    ) -> anyhow::Result<bool> {
        let base_id = interaction
            .data
            .custom_id
            .split(':')
            .next()
            .unwrap_or(interaction.data.custom_id.as_str());
        let handler = self.handlers.read().get(base_id).cloned();
        let Some(handler) = handler else {
            return Ok(false);
        };

        if !handler.validate(interaction) {
            interaction
                .create_response(
                    &ctx.http,
                    serenity::builder::CreateInteractionResponse::Message(
                        serenity::builder::CreateInteractionResponseMessage::new()
                            .content("Invalid modal input.")
                            .ephemeral(true),
                    ),
                )
                .await?;
            return Ok(true);
        }

        let payload = Self::extract(interaction);
        handler.execute(ctx, interaction, &payload).await?;
        Ok(true)
    }
}

pub async fn handle(
    ctx: &Context,
    state: &AppState,
    interaction: &ModalInteraction,
) -> anyhow::Result<bool> {
    if interaction.data.custom_id.split(':').next() != Some("send_message_modal") {
        return Ok(false);
    }

    handle_send_message(ctx, state, interaction).await?;
    Ok(true)
}

async fn handle_send_message(
    ctx: &Context,
    state: &AppState,
    interaction: &ModalInteraction,
) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return modal_error(ctx, interaction, "This form requires a server.").await;
    };
    responses::defer_modal(ctx, interaction).await?;
    let parts: Vec<_> = interaction.data.custom_id.split(':').collect();
    let channel_id = match parts.as_slice() {
        ["send_message_modal", guild, channel, user]
            if *guild == guild_id.to_string() && *user == interaction.user.id.to_string() =>
        {
            channel
                .parse::<u64>()
                .ok()
                .filter(|id| *id != 0)
                .map(serenity::model::id::ChannelId::new)
        }
        _ => None,
    };
    let Some(channel_id) = channel_id else {
        return modal_error(
            ctx,
            interaction,
            "This form is invalid or belongs to another user.",
        )
        .await;
    };
    let member = guild_id.member(&ctx.http, interaction.user.id).await?;
    let permissions = {
        let guild = ctx
            .cache
            .guild(guild_id)
            .ok_or_else(|| anyhow::anyhow!("Server permissions are unavailable."))?;
        guild.member_permissions(&member)
    };
    let subject = PermissionSubject {
        user_id: interaction.user.id.to_string(),
        guild_id: Some(guild_id.to_string()),
        roles: member.roles.iter().map(ToString::to_string).collect(),
        is_owner: ctx
            .cache
            .guild(guild_id)
            .is_some_and(|guild| guild.owner_id == interaction.user.id),
        discord_permissions: permissions.bits(),
        ..Default::default()
    };
    if !state.permissions.check(
        &subject,
        &crate::commands::middle_settings(
            serenity::model::permissions::Permissions::MANAGE_MESSAGES,
        )
        .permissions,
    ) {
        return modal_error(
            ctx,
            interaction,
            "You no longer have permission to send this message.",
        )
        .await;
    }

    let message = interaction
        .data
        .components
        .iter()
        .flat_map(|row| row.components.iter())
        .find_map(|component| match component {
            ActionRowComponent::InputText(input) if input.custom_id == "message" => {
                input.value.clone()
            }
            _ => None,
        })
        .unwrap_or_default();

    if crate::utils::validation::non_empty_text(&message, "Message", 2_000).is_err()
        || message.encode_utf16().count() > 2_000
    {
        return modal_error(
            ctx,
            interaction,
            "Message must contain between 1 and 2,000 characters.",
        )
        .await;
    }
    let channel = match channel_id.to_channel(&ctx.http).await {
        Ok(channel) => channel,
        Err(_) => return modal_error(ctx, interaction, "Invalid channel.").await,
    };

    let Channel::Guild(channel) = channel else {
        return modal_error(ctx, interaction, "Invalid channel.").await;
    };
    if channel.guild_id != guild_id
        || !matches!(
            channel.kind,
            serenity::model::channel::ChannelType::Text
                | serenity::model::channel::ChannelType::News
                | serenity::model::channel::ChannelType::PublicThread
                | serenity::model::channel::ChannelType::PrivateThread
                | serenity::model::channel::ChannelType::NewsThread
        )
    {
        return modal_error(ctx, interaction, "Invalid channel.").await;
    }
    let can_send = ctx.cache.guild(guild_id).is_some_and(|guild| {
        guild.user_permissions_in(&channel, &member).contains(
            serenity::model::permissions::Permissions::VIEW_CHANNEL
                | serenity::model::permissions::Permissions::SEND_MESSAGES,
        )
    });
    if !can_send {
        return modal_error(
            ctx,
            interaction,
            "You cannot send messages to this channel.",
        )
        .await;
    }

    channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new()
                .content(message)
                .allowed_mentions(CreateAllowedMentions::new()),
        )
        .await?;

    responses::modal_embed(
        ctx,
        interaction,
        EmbedOptions {
            color: Some(embed_color::BLUE),
            title: Some("Success".into()),
            description: Some("Message sent successfully.".into()),
            ..EmbedOptions::default()
        }
        .build(),
        true,
    )
    .await
}

async fn modal_error(
    ctx: &Context,
    interaction: &ModalInteraction,
    description: &str,
) -> anyhow::Result<()> {
    responses::modal_embed(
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
    .await
}
