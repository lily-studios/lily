use async_trait::async_trait;
use serenity::{
    builder::CreateCommand,
    client::Context,
    model::{application::CommandInteraction, permissions::Permissions},
};

use crate::{
    app::AppState,
    interactions::{CommandRegistry, CommandSettings, LilyCommand, introspection, responses},
    utils::{EmbedField, EmbedOptions, embed::embed_color},
};

const FIELD_LIMIT: usize = 1024;
const MAX_FIELDS: usize = 24;

pub struct CommandsCommand;

#[async_trait]
impl LilyCommand for CommandsCommand {
    fn name(&self) -> &'static str {
        "commands"
    }
    fn description(&self) -> &'static str {
        "Displays all registered commands in a structured 3-column layout."
    }
    fn create(&self) -> CreateCommand {
        CreateCommand::new(self.name()).description(self.description())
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
        let mut embeds = Vec::new();
        let mut fields = Vec::<EmbedField>::new();
        let mut first = true;

        for command in registry.iter() {
            let info = introspection::evaluate(ctx, state, interaction, command.as_ref());
            let access = split(&format!(
                "Allowed: {}\nRules:\n{}",
                if info.is_allowed { "Yes" } else { "No" },
                info.permission_rules_description
                    .lines()
                    .map(|line| format!("• {line}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
            let settings = split(&format!(
                "Cooldown: {}\nHidden: {}\nBot Permissions: {}",
                info.cooldown_duration,
                if info.hidden { "Yes" } else { "No" },
                info.required_bot_permissions,
            ));
            let rows = access.len().max(settings.len()).max(1);
            for index in 0..rows {
                if fields.len() + 3 > MAX_FIELDS {
                    embeds.push(build_page(std::mem::take(&mut fields), first));
                    first = false;
                }
                fields.push(EmbedField {
                    name: if index == 0 {
                        "Command".into()
                    } else {
                        "\u{200B}".into()
                    },
                    value: if index == 0 {
                        format!("**/{}**\n{}", info.identifier, info.description)
                    } else {
                        "\u{200B}".into()
                    },
                    inline: true,
                });
                fields.push(EmbedField {
                    name: "Access".into(),
                    value: access
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| "\u{200B}".into()),
                    inline: true,
                });
                fields.push(EmbedField {
                    name: "Settings".into(),
                    value: settings
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| "\u{200B}".into()),
                    inline: true,
                });
            }
        }
        if !fields.is_empty() || embeds.is_empty() {
            embeds.push(build_page(fields, first));
        }
        responses::embeds(ctx, interaction, embeds, true).await
    }
}

fn build_page(fields: Vec<EmbedField>, first: bool) -> serenity::builder::CreateEmbed {
    EmbedOptions {
        title: Some(
            if first {
                "📜 Command Registry"
            } else {
                "📜 Command Registry (continued)"
            }
            .into(),
        ),
        description: first.then(|| "Structured 3-column command overview".into()),
        color: Some(embed_color::GREEN),
        fields,
        ..EmbedOptions::default()
    }
    .build()
}

fn split(text: &str) -> Vec<String> {
    crate::utils::embed::split_text(text, FIELD_LIMIT)
}
