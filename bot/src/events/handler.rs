use std::sync::Arc;

use parking_lot::RwLock;
use serenity::{
    async_trait,
    client::{Context, EventHandler},
    gateway::ActivityData,
    model::{application::Interaction, gateway::Ready, user::OnlineStatus},
};
use tokio::sync::OnceCell;

use crate::{
    app::{AppState, ApplicationState, set_shared_state},
    interactions::{CommandRegistry, modals, responses},
};

pub struct LilyEventHandler {
    state: Arc<AppState>,
    registry: Arc<CommandRegistry>,
    lifecycle: Arc<RwLock<ApplicationState>>,
    synchronized: OnceCell<()>,
}

impl LilyEventHandler {
    #[must_use]
    pub fn new(
        state: Arc<AppState>,
        registry: Arc<CommandRegistry>,
        lifecycle: Arc<RwLock<ApplicationState>>,
    ) -> Self {
        Self {
            state,
            registry,
            lifecycle,
            synchronized: OnceCell::new(),
        }
    }
}

#[async_trait]
impl EventHandler for LilyEventHandler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        set_shared_state(&self.lifecycle, ApplicationState::Ready);
        tracing::info!(user = %ready.user.tag(), guilds = ready.guilds.len(), "Discord client ready");
        ctx.set_presence(
            Some(ActivityData::listening("Lily is listening")),
            OnlineStatus::Online,
        );

        // Ready fires for every shard and reconnect. Synchronize once after success.
        if let Err(error) = self
            .synchronized
            .get_or_try_init(|| async { self.registry.sync(&ctx).await.map(|_| ()) })
            .await
        {
            tracing::error!(?error, "Discord command synchronization failed");
        }
    }

    async fn message(&self, ctx: Context, message: serenity::model::channel::Message) {
        if let Err(error) = self.state.direct_messages.handle(&ctx, &message).await {
            tracing::error!(?error, "DM command routing failed");
        }
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        match interaction {
            Interaction::Command(command) => {
                if command.user.bot {
                    return;
                }

                let _response = responses::track(command.id.get());
                let result = if matches!(
                    command.data.kind,
                    serenity::model::application::CommandType::User
                        | serenity::model::application::CommandType::Message
                ) {
                    self.state.context_menus.handle(&ctx, &command).await
                } else {
                    self.registry.handle(&ctx, &self.state, &command).await
                };
                if let Ok(false) = result {
                    let _ = responses::ephemeral_content(&ctx, &command, "This command is unavailable. Please try again after commands have synchronized.").await;
                }
                if let Err(error) = result {
                    tracing::error!(?error, "interaction routing failed");
                    let _ = responses::ephemeral_content(
                        &ctx,
                        &command,
                        "Something went wrong while handling this interaction.",
                    )
                    .await;
                }
            }
            Interaction::Modal(modal) => {
                if modal.user.bot {
                    return;
                }

                let _response = responses::track(modal.id.get());
                if let Err(error) = async {
                    if !modals::handle(&ctx, &self.state, &modal).await?
                        && !self.state.modals.handle(&ctx, &modal).await?
                    {
                        responses::modal_embed(
                            &ctx,
                            &modal,
                            crate::utils::embed::error_embed(
                                "Unavailable",
                                "This form is no longer available.",
                            ),
                            true,
                        )
                        .await?;
                    }
                    Ok::<_, anyhow::Error>(())
                }
                .await
                {
                    tracing::error!(?error, "modal routing failed");
                    let _ = responses::modal_embed(
                        &ctx,
                        &modal,
                        crate::utils::embed::error_embed(
                            "Error",
                            "The form could not be processed.",
                        ),
                        true,
                    )
                    .await;
                }
            }
            Interaction::Component(component) => {
                if component.user.bot {
                    return;
                }
                match self.state.components.handle(&ctx, &component).await {
                    Ok(true) => {}
                    Ok(false) => {
                        let _ = component
                            .create_response(
                                &ctx.http,
                                serenity::builder::CreateInteractionResponse::Message(
                                    serenity::builder::CreateInteractionResponseMessage::new()
                                        .content("This control is no longer available.")
                                        .ephemeral(true),
                                ),
                            )
                            .await;
                    }
                    Err(error) => {
                        tracing::error!(?error, "component routing failed");
                        let response = serenity::builder::CreateInteractionResponseMessage::new()
                            .content("The action could not be completed.")
                            .ephemeral(true);
                        if let Err(response_error) = component
                            .create_response(
                                &ctx.http,
                                serenity::builder::CreateInteractionResponse::Message(response),
                            )
                            .await
                            && responses::already_acknowledged(&response_error)
                        {
                            let _ = component
                                .create_followup(
                                    &ctx.http,
                                    serenity::builder::CreateInteractionResponseFollowup::new()
                                        .content("The action could not be completed.")
                                        .ephemeral(true),
                                )
                                .await;
                        }
                    }
                }
            }
            Interaction::Autocomplete(command) => {
                match self.state.autocomplete.handle(&ctx, &command).await {
                    Ok(true) => {}
                    result => {
                        if let Err(error) = result {
                            tracing::error!(?error, "autocomplete routing failed");
                        }
                        let _ = command
                            .create_response(
                                &ctx.http,
                                serenity::builder::CreateInteractionResponse::Autocomplete(
                                    serenity::builder::CreateAutocompleteResponse::new(),
                                ),
                            )
                            .await;
                    }
                }
            }
            _ => {}
        }
    }
}
