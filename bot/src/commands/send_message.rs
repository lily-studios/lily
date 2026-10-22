use async_trait::async_trait;
use serenity::{
    builder::{CreateActionRow, CreateCommand, CreateCommandOption, CreateInputText, CreateModal},
    client::Context,
    model::{
        application::{CommandInteraction, CommandOptionType, InputTextStyle},
        channel::ChannelType,
        permissions::Permissions,
    },
};

use crate::{
    app::AppState,
    interactions::{CommandRegistry, CommandSettings, LilyCommand, options, responses},
};

pub struct SendMessageCommand;

#[async_trait]
impl LilyCommand for SendMessageCommand {
    fn name(&self) -> &'static str {
        "send_message"
    }
    fn description(&self) -> &'static str {
        "Send a message to a channel"
    }

    fn create(&self) -> CreateCommand {
        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::Channel,
                    "channel",
                    "Channel to send message to",
                )
                .required(true),
            )
    }

    fn settings(&self) -> CommandSettings {
        let mut settings = super::middle_settings(Permissions::MANAGE_MESSAGES);
        settings.defer_response = false;
        settings
    }

    async fn execute(
        &self,
        ctx: &Context,
        _state: &AppState,
        _registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()> {
        let Some(channel_id) = options::channel_id(&interaction.data.options, "channel") else {
            return responses::ephemeral_content(ctx, interaction, "Invalid channel selected.")
                .await;
        };
        // A modal must be acknowledged within three seconds; avoid HTTP before opening it.
        let valid = interaction
            .guild_id
            .and_then(|id| ctx.cache.guild(id))
            .is_some_and(|guild| {
                guild
                    .channels
                    .get(&channel_id)
                    .is_some_and(|channel| channel.kind == ChannelType::Text)
            });
        if !valid {
            return responses::ephemeral_content(ctx, interaction, "Invalid channel selected.")
                .await;
        }

        let input = CreateInputText::new(InputTextStyle::Paragraph, "Message", "message")
            .required(true)
            .min_length(1)
            .max_length(2_000);
        let modal = CreateModal::new(
            format!(
                "send_message_modal:{}:{channel_id}:{}",
                interaction
                    .guild_id
                    .ok_or_else(|| anyhow::anyhow!("Server required."))?,
                interaction.user.id
            ),
            "Send Message",
        )
        .components(vec![CreateActionRow::InputText(input)]);
        responses::modal(ctx, interaction, modal).await
    }
}
