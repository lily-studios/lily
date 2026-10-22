use async_trait::async_trait;
use serenity::{
    builder::{CreateCommand, CreateCommandOption},
    client::Context,
    model::{
        application::{CommandInteraction, CommandOptionType},
        permissions::Permissions,
    },
};

use crate::{
    app::AppState,
    interactions::{
        CommandRegistry, CommandSettings, LilyCommand, introspection, options, responses,
    },
    utils::{EmbedField, EmbedOptions, embed::embed_color},
};

const FIELD_LIMIT: usize = 1024;
const MAX_FIELDS: usize = 24;

pub struct CommandInfoCommand;

#[async_trait]
impl LilyCommand for CommandInfoCommand {
    fn name(&self) -> &'static str {
        "command-info"
    }
    fn description(&self) -> &'static str {
        "Displays full safe runtime information about a command."
    }

    fn create(&self) -> CreateCommand {
        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "command", "Command name")
                    .required(true),
            )
    }

    fn settings(&self) -> CommandSettings {
        super::middle_settings(Permissions::MODERATE_MEMBERS)
    }

    async fn execute(
        &self,
        ctx: &Context,
        state: &AppState,
        registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()> {
        responses::defer_ephemeral(ctx, interaction).await?;
        let name = options::string(&interaction.data.options, "command")
            .unwrap_or_default()
            .trim()
            .trim_start_matches('/')
            .to_owned();
        let Some(command) = registry.get(&name) else {
            responses::embed(
                ctx,
                interaction,
                EmbedOptions {
                    title: Some("Command Not Found".into()),
                    description: Some(format!("`/{name}` does not exist.")),
                    color: Some(embed_color::RED),
                    ..EmbedOptions::default()
                }
                .build(),
                true,
            )
            .await?;
            return Ok(());
        };
        let info = introspection::evaluate(ctx, state, interaction, command.as_ref());
        let access = split_lines(&info.permission_rules_description);
        let settings = split_lines(&format!(
            "Type: {}\nCooldown: {}\nHidden: {}\nMode: {}\nBot Perms: {}",
            info.interaction_type,
            info.cooldown_duration,
            if info.hidden { "Yes" } else { "No" },
            info.permission_mode,
            info.required_bot_permissions,
        ));

        let mut fields = Vec::new();
        fields.push(EmbedField {
            name: "📌 Command".into(),
            value: safe(&format!("/{}\n{}", info.identifier, info.description)),
            inline: false,
        });
        for (index, value) in access.into_iter().enumerate() {
            fields.push(EmbedField {
                name: if index == 0 {
                    "🔐 Access Status".into()
                } else {
                    "🔐 Access (cont.)".into()
                },
                value,
                inline: false,
            });
        }
        for (index, value) in settings.into_iter().enumerate() {
            fields.push(EmbedField {
                name: if index == 0 {
                    "⚙️ Settings".into()
                } else {
                    "⚙️ Settings (cont.)".into()
                },
                value,
                inline: true,
            });
        }
        fields.push(EmbedField {
            name: "🧠 Permission Breakdown".into(),
            value: format!(
                "Rules: {}\nOwner Only: {}\nRole Requirements: {}\nBot Permissions: {}",
                info.permission_rule_count,
                if info.owner_only { "Yes" } else { "No" },
                info.role_requirement_count,
                info.bot_permission_count,
            ),
            inline: true,
        });

        let mut embeds = Vec::new();
        for chunk in fields.chunks(MAX_FIELDS) {
            embeds.push(
                EmbedOptions {
                    title: Some("📌 Command Inspector".into()),
                    color: Some(embed_color::GREEN),
                    fields: chunk.to_vec(),
                    ..EmbedOptions::default()
                }
                .build(),
            );
        }
        responses::embeds(ctx, interaction, embeds, true).await
    }
}

fn safe(value: &str) -> String {
    crate::utils::embed::truncate_text(
        if value.trim().is_empty() {
            "None"
        } else {
            value
        },
        FIELD_LIMIT,
    )
}

fn split_lines(text: &str) -> Vec<String> {
    crate::utils::embed::split_text(text, FIELD_LIMIT)
}
