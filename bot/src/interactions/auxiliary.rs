//! Auxiliary interaction managers from the original Lily framework.
//!
//! These registries replace runtime JavaScript discovery with explicit, typed
//! registration. The uploaded bot does not currently register any context-menu,
//! autocomplete, or direct-message commands, but the framework APIs are retained
//! for feature parity and future Lily modules.

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use parking_lot::RwLock;
use serenity::{
    builder::{AutocompleteChoice, CreateAutocompleteResponse, CreateInteractionResponse},
    client::Context,
    model::{
        application::{CommandInteraction, CommandType},
        channel::Message,
    },
};

/// Context-menu command contract corresponding to the TypeScript
/// `CustomContextMenu` wrapper.
#[async_trait]
pub trait ContextMenuHandler: Send + Sync {
    fn identifier(&self) -> &str;
    fn command_type(&self) -> CommandType;

    fn validate(&self, _interaction: &CommandInteraction) -> bool {
        true
    }

    async fn execute(&self, ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()>;
}

#[derive(Default)]
pub struct ContextMenuRegistry {
    handlers: RwLock<BTreeMap<String, Arc<dyn ContextMenuHandler>>>,
}

impl ContextMenuRegistry {
    pub fn register(&self, handler: Arc<dyn ContextMenuHandler>) -> anyhow::Result<()> {
        let identifier = handler.identifier().to_owned();
        crate::utils::validation::registry_identifier(&identifier)?;
        let mut handlers = self.handlers.write();
        if handlers.contains_key(&identifier) {
            anyhow::bail!("Duplicate context menu: {identifier}");
        }
        handlers.insert(identifier, handler);
        Ok(())
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.handlers.read().len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.handlers.read().is_empty()
    }

    pub async fn handle(
        &self,
        ctx: &Context,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<bool> {
        if !matches!(
            interaction.data.kind,
            CommandType::User | CommandType::Message
        ) {
            return Ok(false);
        }

        let handler = self.handlers.read().get(&interaction.data.name).cloned();
        let Some(handler) = handler else {
            return Ok(false);
        };

        if handler.command_type() != interaction.data.kind {
            return Ok(false);
        }

        if !handler.validate(interaction) {
            interaction
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        serenity::builder::CreateInteractionResponseMessage::new()
                            .content("You cannot use this action.")
                            .ephemeral(true),
                    ),
                )
                .await?;
            return Ok(true);
        }

        if let Err(error) = handler.execute(ctx, interaction).await {
            tracing::error!(?error, context_menu = %handler.identifier(), "context menu execution failed");
            super::responses::unexpected_error(ctx, interaction).await?;
        }

        Ok(true)
    }
}

/// Metadata attached to an autocomplete-enabled slash-command option.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AutocompleteOptionMetadata {
    pub option_name: String,
    pub source: String,
}

/// Provider contract corresponding to the TypeScript autocomplete source map.
#[async_trait]
pub trait AutocompleteSource: Send + Sync {
    async fn complete(
        &self,
        ctx: &Context,
        interaction: &CommandInteraction,
        input: &str,
    ) -> anyhow::Result<Vec<AutocompleteChoice>>;
}

#[derive(Default)]
pub struct AutocompleteRegistry {
    sources: RwLock<BTreeMap<String, Arc<dyn AutocompleteSource>>>,
    command_options: RwLock<BTreeMap<String, Vec<AutocompleteOptionMetadata>>>,
}

impl AutocompleteRegistry {
    pub fn register_source(
        &self,
        name: impl Into<String>,
        source: Arc<dyn AutocompleteSource>,
    ) -> anyhow::Result<()> {
        let name = name.into();
        let mut sources = self.sources.write();
        if sources.contains_key(&name) {
            anyhow::bail!("Duplicate autocomplete source: {name}");
        }
        sources.insert(name, source);
        Ok(())
    }

    pub fn register_command_options(
        &self,
        command_name: impl Into<String>,
        options: Vec<AutocompleteOptionMetadata>,
    ) {
        self.command_options
            .write()
            .insert(command_name.into(), options);
    }

    pub async fn handle(
        &self,
        ctx: &Context,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<bool> {
        let Some(focused) = interaction.data.autocomplete() else {
            return Ok(false);
        };

        let source_name = self
            .command_options
            .read()
            .get(&interaction.data.name)
            .and_then(|options| {
                options
                    .iter()
                    .find(|metadata| metadata.option_name == focused.name)
                    .map(|metadata| metadata.source.clone())
            });
        let Some(source_name) = source_name else {
            return Ok(false);
        };

        let source = self.sources.read().get(&source_name).cloned();
        let Some(source) = source else {
            return Ok(false);
        };

        let choices = tokio::time::timeout(
            std::time::Duration::from_millis(2_000),
            source.complete(ctx, interaction, focused.value),
        )
        .await??;
        interaction
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Autocomplete(
                    CreateAutocompleteResponse::new()
                        .set_choices(choices.into_iter().take(25).collect()),
                ),
            )
            .await?;
        Ok(true)
    }
}

/// Direct-message command contract corresponding to the TypeScript
/// `DirectMessageCommand` wrapper.
#[async_trait]
pub trait DirectMessageCommand: Send + Sync {
    fn identifier(&self) -> &str;

    async fn execute(
        &self,
        ctx: &Context,
        message: &Message,
        raw_content: &str,
    ) -> anyhow::Result<()>;
}

#[derive(Default)]
pub struct DirectMessageCommandRegistry {
    commands: RwLock<BTreeMap<String, Arc<dyn DirectMessageCommand>>>,
}

impl DirectMessageCommandRegistry {
    pub fn register(&self, command: Arc<dyn DirectMessageCommand>) -> anyhow::Result<()> {
        let identifier = command.identifier().to_ascii_lowercase();
        crate::utils::validation::registry_identifier(&identifier)?;
        let mut commands = self.commands.write();
        if commands.contains_key(&identifier) {
            anyhow::bail!("Duplicate DM command: {identifier}");
        }
        commands.insert(identifier, command);
        Ok(())
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.commands.read().len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commands.read().is_empty()
    }

    pub async fn handle(&self, ctx: &Context, message: &Message) -> anyhow::Result<bool> {
        if message.author.bot || message.guild_id.is_some() {
            return Ok(false);
        }

        let raw_content = message.content.trim();
        let Some(command_text) = raw_content.strip_prefix('/') else {
            return Ok(false);
        };
        let Some(identifier) = command_text.split_whitespace().next() else {
            return Ok(false);
        };
        if identifier.is_empty() {
            return Ok(false);
        }

        let identifier = identifier.to_ascii_lowercase();
        let command = self.commands.read().get(&identifier).cloned();
        let Some(command) = command else {
            return Ok(false);
        };

        if let Err(error) = command.execute(ctx, message, raw_content).await {
            tracing::error!(?error, dm_command = %identifier, "DM command execution failed");
            let _ = message
                .channel_id
                .say(
                    &ctx.http,
                    format!("Command \"{identifier}\" failed while executing."),
                )
                .await;
        }

        Ok(true)
    }
}
