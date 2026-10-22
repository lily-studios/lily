//! Serialized acknowledgements, safe mention defaults, and bounded response state.

use crate::utils::{EmbedField, EmbedOptions, embed::embed_color};
use dashmap::DashMap;
use once_cell::sync::Lazy;
use serenity::{
    builder::{
        CreateAllowedMentions, CreateEmbed, CreateInteractionResponse,
        CreateInteractionResponseFollowup, CreateInteractionResponseMessage, CreateModal,
        EditInteractionResponse,
    },
    client::Context,
    model::application::{CommandInteraction, ModalInteraction},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ResponseState {
    #[default]
    New,
    Deferred,
    Replied,
    Modal,
}

struct ResponseEntry {
    created_at: Instant,
    state: Mutex<(ResponseState, bool)>,
}

static COMMAND_STATES: Lazy<DashMap<u64, Arc<ResponseEntry>>> = Lazy::new(DashMap::new);

fn entry(id: u64) -> Arc<ResponseEntry> {
    Arc::clone(
        COMMAND_STATES
            .entry(id)
            .or_insert_with(|| {
                Arc::new(ResponseEntry {
                    created_at: Instant::now(),
                    state: Mutex::new((ResponseState::New, false)),
                })
            })
            .value(),
    )
}

/// Removes response state even when routing is cancelled or returns early.
pub struct ResponseGuard {
    id: u64,
    entry: Arc<ResponseEntry>,
}
impl Drop for ResponseGuard {
    fn drop(&mut self) {
        COMMAND_STATES.remove_if(&self.id, |_, entry| {
            Arc::ptr_eq(entry, &self.entry) && Arc::strong_count(entry) == 2
        });
    }
}

pub fn track(id: u64) -> ResponseGuard {
    ResponseGuard {
        id,
        entry: entry(id),
    }
}

pub fn cleanup() {
    COMMAND_STATES.retain(|_, value| {
        value.created_at.elapsed() < Duration::from_secs(15 * 60) || Arc::strong_count(value) > 1
    });
}

pub async fn defer_ephemeral(
    ctx: &Context,
    interaction: &CommandInteraction,
) -> anyhow::Result<()> {
    let entry = entry(interaction.id.get());
    let mut state = entry.state.lock().await;
    if state.0 != ResponseState::New {
        return Ok(());
    }
    interaction
        .create_response(
            &ctx.http,
            CreateInteractionResponse::Defer(
                CreateInteractionResponseMessage::new().ephemeral(true),
            ),
        )
        .await?;
    *state = (ResponseState::Deferred, true);
    Ok(())
}

async fn respond(
    ctx: &Context,
    interaction: &CommandInteraction,
    content: String,
    embeds: Vec<CreateEmbed>,
    ephemeral: bool,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        content.encode_utf16().count() <= 2_000,
        "Message exceeds 2,000 characters."
    );
    let entry = entry(interaction.id.get());
    let mut state = entry.state.lock().await;
    match state.0 {
        ResponseState::New => {
            let result = interaction
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new()
                            .content(content.clone())
                            .embeds(embeds.clone())
                            .allowed_mentions(CreateAllowedMentions::new())
                            .ephemeral(ephemeral),
                    ),
                )
                .await;
            if let Err(error) = result {
                if !already_acknowledged(&error) {
                    return Err(error.into());
                }
                interaction
                    .create_followup(
                        &ctx.http,
                        CreateInteractionResponseFollowup::new()
                            .content(content)
                            .embeds(embeds)
                            .ephemeral(ephemeral)
                            .allowed_mentions(CreateAllowedMentions::new()),
                    )
                    .await?;
                *state = (ResponseState::Replied, false);
                return Ok(());
            }
            *state = (ResponseState::Replied, ephemeral);
        }
        ResponseState::Deferred | ResponseState::Replied if !ephemeral || state.1 => {
            interaction
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new()
                        .content(content)
                        .embeds(embeds)
                        .allowed_mentions(CreateAllowedMentions::new()),
                )
                .await?;
            state.0 = ResponseState::Replied;
        }
        _ => {
            interaction
                .create_followup(
                    &ctx.http,
                    CreateInteractionResponseFollowup::new()
                        .content(content)
                        .embeds(embeds)
                        .allowed_mentions(CreateAllowedMentions::new())
                        .ephemeral(ephemeral),
                )
                .await?;
        }
    }
    Ok(())
}

pub async fn content(
    ctx: &Context,
    interaction: &CommandInteraction,
    content: impl Into<String>,
    ephemeral: bool,
) -> anyhow::Result<()> {
    respond(ctx, interaction, content.into(), Vec::new(), ephemeral).await
}

pub async fn ephemeral_content(
    ctx: &Context,
    interaction: &CommandInteraction,
    message: impl Into<String>,
) -> anyhow::Result<()> {
    content(ctx, interaction, message, true).await
}

pub async fn embed(
    ctx: &Context,
    interaction: &CommandInteraction,
    embed: CreateEmbed,
    ephemeral: bool,
) -> anyhow::Result<()> {
    embeds(ctx, interaction, vec![embed], ephemeral).await
}

fn embed_size(embed: &CreateEmbed) -> anyhow::Result<usize> {
    crate::utils::embed::validate_embed(embed)
}

pub async fn embeds(
    ctx: &Context,
    interaction: &CommandInteraction,
    embeds: Vec<CreateEmbed>,
    ephemeral: bool,
) -> anyhow::Result<()> {
    anyhow::ensure!(!embeds.is_empty(), "At least one embed is required.");
    // Discord applies its 6,000-character limit across all embeds in one message.
    let mut batches: Vec<Vec<CreateEmbed>> = Vec::new();
    let mut batch = Vec::new();
    let mut size = 0;
    for embed in embeds {
        let length = embed_size(&embed)?;
        anyhow::ensure!(
            length <= 6_000,
            "Embed exceeds Discord's 6,000-character limit."
        );
        if batch.len() == 10 || size + length > 6_000 {
            batches.push(std::mem::take(&mut batch));
            size = 0;
        }
        size += length;
        batch.push(embed);
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    for (index, batch) in batches.into_iter().enumerate() {
        if index == 0 {
            respond(ctx, interaction, String::new(), batch, ephemeral).await?;
        } else {
            interaction
                .create_followup(
                    &ctx.http,
                    CreateInteractionResponseFollowup::new()
                        .embeds(batch)
                        .ephemeral(ephemeral)
                        .allowed_mentions(CreateAllowedMentions::new()),
                )
                .await?;
        }
    }
    Ok(())
}

pub async fn followup_embed(
    ctx: &Context,
    interaction: &CommandInteraction,
    embed: CreateEmbed,
    ephemeral: bool,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        embed_size(&embed)? <= 6_000,
        "Embed exceeds Discord's character limit."
    );
    interaction
        .create_followup(
            &ctx.http,
            CreateInteractionResponseFollowup::new()
                .embed(embed)
                .ephemeral(ephemeral)
                .allowed_mentions(CreateAllowedMentions::new()),
        )
        .await?;
    Ok(())
}

pub async fn modal(
    ctx: &Context,
    interaction: &CommandInteraction,
    modal: CreateModal,
) -> anyhow::Result<()> {
    let entry = entry(interaction.id.get());
    let mut state = entry.state.lock().await;
    anyhow::ensure!(
        state.0 == ResponseState::New,
        "A modal must be the initial interaction response."
    );
    interaction
        .create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
        .await?;
    *state = (ResponseState::Modal, true);
    Ok(())
}

pub async fn defer_modal(ctx: &Context, interaction: &ModalInteraction) -> anyhow::Result<()> {
    let entry = entry(interaction.id.get());
    let mut state = entry.state.lock().await;
    if state.0 != ResponseState::New {
        return Ok(());
    }
    interaction
        .create_response(
            &ctx.http,
            CreateInteractionResponse::Defer(
                CreateInteractionResponseMessage::new().ephemeral(true),
            ),
        )
        .await?;
    *state = (ResponseState::Deferred, true);
    Ok(())
}

pub async fn modal_embed(
    ctx: &Context,
    interaction: &ModalInteraction,
    embed: CreateEmbed,
    ephemeral: bool,
) -> anyhow::Result<()> {
    embed_size(&embed)?;
    let entry = entry(interaction.id.get());
    let mut state = entry.state.lock().await;
    if state.0 == ResponseState::New {
        interaction
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .embed(embed)
                        .ephemeral(ephemeral)
                        .allowed_mentions(CreateAllowedMentions::new()),
                ),
            )
            .await?;
        *state = (ResponseState::Replied, ephemeral);
    } else {
        interaction
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .content("")
                    .embed(embed)
                    .allowed_mentions(CreateAllowedMentions::new()),
            )
            .await?;
        state.0 = ResponseState::Replied;
    }
    Ok(())
}

pub async fn access_denied(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    embed(
        ctx,
        interaction,
        EmbedOptions {
            color: Some(embed_color::RED),
            title: Some("Access Denied".into()),
            description: Some("You do not have permission to use this interaction.".into()),
            ..EmbedOptions::default()
        }
        .build(),
        true,
    )
    .await
}

pub async fn command_disabled(
    ctx: &Context,
    interaction: &CommandInteraction,
    reason: Option<&str>,
) -> anyhow::Result<()> {
    embed(
        ctx,
        interaction,
        EmbedOptions {
            color: Some(embed_color::RED),
            title: Some("Command Disabled".into()),
            description: Some(
                reason
                    .unwrap_or("This command is currently disabled.")
                    .into(),
            ),
            ..EmbedOptions::default()
        }
        .build(),
        true,
    )
    .await
}

pub async fn missing_bot_permissions(
    ctx: &Context,
    interaction: &CommandInteraction,
    missing: &[String],
) -> anyhow::Result<()> {
    let description = if missing.is_empty() {
        "I am missing required permissions to run this command.".into()
    } else {
        format!(
            "I am missing the following permissions:\n{}",
            missing.join(", ")
        )
    };

    embed(
        ctx,
        interaction,
        EmbedOptions {
            color: Some(embed_color::RED),
            title: Some("Missing Bot Permissions".into()),
            description: Some(description),
            ..EmbedOptions::default()
        }
        .build(),
        true,
    )
    .await
}

pub async fn cooldown(
    ctx: &Context,
    interaction: &CommandInteraction,
    command_id: &str,
    remaining_ms: u64,
) -> anyhow::Result<()> {
    let seconds = remaining_ms.div_ceil(1_000).max(1);
    let suffix = if seconds == 1 { "" } else { "s" };
    embed(
        ctx,
        interaction,
        EmbedOptions {
            color: Some(embed_color::RED),
            title: Some("Cooldown Active".into()),
            description: Some(format!(
                "Please wait **{seconds} second{suffix}** before using this command again."
            )),
            footer: Some(format!("Command: {command_id}")),
            ..EmbedOptions::default()
        }
        .build(),
        true,
    )
    .await
}

pub async fn unexpected_error(
    ctx: &Context,
    interaction: &CommandInteraction,
) -> anyhow::Result<()> {
    embed(
        ctx,
        interaction,
        EmbedOptions {
            color: Some(embed_color::RED),
            title: Some("Unexpected Error".into()),
            description: Some("Something went wrong while executing this interaction.".into()),
            fields: Vec::<EmbedField>::new(),
            footer: Some("Lily Development Group".into()),
            ..EmbedOptions::default()
        }
        .build(),
        true,
    )
    .await
}

pub fn forget(interaction: &CommandInteraction) {
    COMMAND_STATES.remove(&interaction.id.get());
}

/// Completes a deferred interaction when a handler rejects malformed options silently.
pub async fn finish(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let entry = entry(interaction.id.get());
    let unfinished = matches!(
        entry.state.lock().await.0,
        ResponseState::New | ResponseState::Deferred
    );
    if unfinished {
        ephemeral_content(
            ctx,
            interaction,
            "No result was returned. Check the command options and try again.",
        )
        .await?;
    }
    Ok(())
}

pub(crate) fn already_acknowledged(error: &serenity::Error) -> bool {
    matches!(error, serenity::Error::Http(serenity::http::HttpError::UnsuccessfulRequest(response)) if response.error.code == 40060)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_routing_guards_keep_state_until_the_last_owner_leaves() {
        let id = 9_001;
        let first = track(id);
        let second = track(id);
        drop(first);
        assert!(COMMAND_STATES.contains_key(&id));
        drop(second);
        assert!(!COMMAND_STATES.contains_key(&id));
    }
}
