//! Discord webhook execution and Lily's custom webhook/event routers.

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use parking_lot::RwLock;
use serde_json::Value;
use serenity::{
    builder::{CreateAllowedMentions, CreateEmbed, ExecuteWebhook},
    client::Context,
    http::Http,
    model::{application::Interaction, webhook::Webhook},
};

/// Payload accepted by Lily's custom webhook router.
pub type WebhookPayload = serde_json::Map<String, Value>;

#[derive(Clone, Debug, Default)]
pub struct DiscordWebhookPayload {
    pub content: Option<String>,
    pub username: Option<String>,
    pub avatar_url: Option<String>,
    pub tts: bool,
    pub embeds: Vec<CreateEmbed>,
}

/// Package-backed Discord webhook sender using Serenity's webhook model.
pub struct DiscordWebhookClient;

impl DiscordWebhookClient {
    pub async fn execute(
        http: &Http,
        webhook_url: &str,
        payload: DiscordWebhookPayload,
        wait: bool,
    ) -> anyhow::Result<()> {
        if let Some(content) = &payload.content {
            anyhow::ensure!(
                content.encode_utf16().count() <= 2_000,
                "Webhook content exceeds 2,000 characters."
            );
        }
        if let Some(username) = &payload.username {
            crate::utils::validation::non_empty_text(username, "Webhook username", 80)?;
        }
        anyhow::ensure!(
            payload.embeds.len() <= 10,
            "A webhook message cannot contain more than 10 embeds."
        );
        let mut total = 0;
        for embed in &payload.embeds {
            total += crate::utils::embed::validate_embed(embed)?;
        }
        anyhow::ensure!(total <= 6_000, "Webhook embeds exceed 6,000 characters.");
        anyhow::ensure!(
            payload
                .content
                .as_ref()
                .is_some_and(|value| !value.is_empty())
                || !payload.embeds.is_empty(),
            "Webhook message cannot be empty."
        );
        let webhook = Webhook::from_url(http, webhook_url).await?;

        let mut builder = ExecuteWebhook::new()
            .tts(payload.tts)
            .embeds(payload.embeds)
            .allowed_mentions(CreateAllowedMentions::new());

        if let Some(content) = payload.content {
            builder = builder.content(content);
        }

        if let Some(username) = payload.username {
            builder = builder.username(username);
        }

        if let Some(avatar_url) = payload.avatar_url {
            builder = builder.avatar_url(avatar_url);
        }

        webhook.execute(http, wait, builder).await?;

        Ok(())
    }
}

#[async_trait]
pub trait WebhookHandler: Send + Sync {
    fn identifier(&self) -> &str;

    fn validate(&self, _payload: &WebhookPayload) -> bool {
        true
    }

    async fn execute(&self, ctx: &Context, payload: &WebhookPayload) -> anyhow::Result<()>;
}

/// Explicit webhook registry replacing TypeScript's recursive `.js` loader.
#[derive(Default)]
pub struct WebhookRouter {
    handlers: RwLock<BTreeMap<String, Arc<dyn WebhookHandler>>>,
}

impl WebhookRouter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, handler: Arc<dyn WebhookHandler>) -> anyhow::Result<()> {
        let identifier = handler.identifier().to_owned();
        crate::utils::validation::registry_identifier(&identifier)?;
        let mut handlers = self.handlers.write();

        if handlers.contains_key(&identifier) {
            anyhow::bail!("Duplicate webhook id detected: {identifier}");
        }

        handlers.insert(identifier, handler);

        Ok(())
    }

    pub async fn handle(
        &self,
        ctx: &Context,
        webhook_id: &str,
        payload: &WebhookPayload,
    ) -> anyhow::Result<()> {
        let handler = self
            .handlers
            .read()
            .get(webhook_id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Webhook \"{webhook_id}\" not found"))?;

        if !handler.validate(payload) {
            anyhow::bail!("Webhook \"{webhook_id}\" validation failed");
        }

        handler.execute(ctx, payload).await
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.handlers.read().len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.handlers.read().is_empty()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscordHandlerType {
    Interaction,
    Message,
    Ready,
}

#[async_trait]
pub trait DiscordLifecycleHandler: Send + Sync {
    fn identifier(&self) -> &str;

    fn kind(&self) -> DiscordHandlerType;

    fn validate(&self, _interaction: &Interaction) -> bool {
        true
    }

    async fn execute(
        &self,
        ctx: &Context,
        interaction: &Interaction,
        payload: &WebhookPayload,
    ) -> anyhow::Result<()>;
}

/// Registry equivalent of the original `CustomDiscordHandlerHandler`.
#[derive(Default)]
pub struct DiscordLifecycleRouter {
    handlers: RwLock<BTreeMap<String, Arc<dyn DiscordLifecycleHandler>>>,
}

impl DiscordLifecycleRouter {
    pub fn register(&self, handler: Arc<dyn DiscordLifecycleHandler>) -> anyhow::Result<()> {
        let identifier = handler.identifier().to_owned();
        crate::utils::validation::registry_identifier(&identifier)?;
        let mut handlers = self.handlers.write();

        if handlers.contains_key(&identifier) {
            anyhow::bail!("Duplicate Discord handler id detected: {identifier}");
        }

        handlers.insert(identifier, handler);

        Ok(())
    }

    pub async fn handle(
        &self,
        ctx: &Context,
        interaction: &Interaction,
        identifier: &str,
        payload: &WebhookPayload,
    ) -> anyhow::Result<bool> {
        let handler = self.handlers.read().get(identifier).cloned();

        let Some(handler) = handler else {
            return Ok(false);
        };

        if !handler.validate(interaction) {
            return Ok(true);
        }

        handler.execute(ctx, interaction, payload).await?;

        Ok(true)
    }
}
