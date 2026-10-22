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
    interactions::{CommandRegistry, CommandSettings, LilyCommand, options, responses},
    utils::{EmbedOptions, embed::embed_color},
};

pub struct NoteCommand;

#[async_trait]
impl LilyCommand for NoteCommand {
    fn name(&self) -> &'static str {
        "note"
    }
    fn description(&self) -> &'static str {
        "Moderation notes system."
    }

    fn create(&self) -> CreateCommand {
        fn user() -> CreateCommandOption {
            CreateCommandOption::new(CommandOptionType::User, "user", "Target user.").required(true)
        }
        let add = CreateCommandOption::new(CommandOptionType::SubCommand, "add", "Add a note.")
            .add_sub_option(user())
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "content", "Note content.")
                    .required(true),
            );
        let list =
            CreateCommandOption::new(CommandOptionType::SubCommand, "list", "List user notes.")
                .add_sub_option(user())
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "page",
                        "History page (20 records per page)",
                    )
                    .min_int_value(1)
                    .max_int_value(100_000),
                );
        let edit = CreateCommandOption::new(CommandOptionType::SubCommand, "edit", "Edit a note.")
            .add_sub_option(user())
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "note_id", "Note ID.")
                    .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "content", "New content.")
                    .required(true),
            );
        let delete =
            CreateCommandOption::new(CommandOptionType::SubCommand, "delete", "Delete a note.")
                .add_sub_option(user())
                .add_sub_option(
                    CreateCommandOption::new(CommandOptionType::String, "note_id", "Note ID.")
                        .required(true),
                );
        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(add)
            .add_option(list)
            .add_option(edit)
            .add_option(delete)
    }

    fn settings(&self) -> CommandSettings {
        super::middle_settings(Permissions::MODERATE_MEMBERS)
    }

    async fn execute(
        &self,
        ctx: &Context,
        state: &AppState,
        _registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()> {
        let guild_id = interaction
            .guild_id
            .ok_or_else(|| anyhow::anyhow!("This command requires a server."))?
            .to_string();
        responses::defer_ephemeral(ctx, interaction).await?;
        let Some((sub, values)) = options::subcommand(&interaction.data.options) else {
            return Ok(());
        };
        let Some(user_id) = options::user_id(values, "user") else {
            return Ok(());
        };
        let user = user_id.to_user(&ctx.http).await?;
        let user_id_string = user_id.to_string();

        match sub {
            "add" => {
                let content = options::string(values, "content").unwrap_or_default();
                let id = state.notes.add(
                    &guild_id,
                    &user_id_string,
                    &interaction.user.id.to_string(),
                    &content,
                )?;
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(embed_color::GREEN),
                        title: Some("Note Added".into()),
                        description: Some(format!(
                            "**User:** {}\n**Note ID:** `{id}`\n**Content:** {content}",
                            user.tag()
                        )),
                        ..EmbedOptions::default()
                    }
                    .build(),
                    false,
                )
                .await?;
            }
            "list" => {
                let page = usize::try_from(options::integer(values, "page").unwrap_or(1))?;
                anyhow::ensure!((1..=100_000).contains(&page), "Invalid history page.");
                let notes = state.notes.page(&guild_id, &user_id_string, page, 20);
                if notes.is_empty() {
                    responses::embed(
                        ctx,
                        interaction,
                        EmbedOptions {
                            color: Some(embed_color::RED),
                            title: Some("Error".into()),
                            description: Some("No notes found for this user.".into()),
                            ..EmbedOptions::default()
                        }
                        .build(),
                        false,
                    )
                    .await?;
                } else {
                    let description = notes.iter().take(20).map(|note| format!(
                        "**ID:** `{}`\n**Content:** {}\n**Moderator:** <@{}>\n**Created:** <t:{}:R>",
                        note.id, note.content, note.moderator_id, note.created_at / 1000
                    )).collect::<Vec<_>>().join("\n\n──────────────────\n\n");
                    responses::embeds(
                        ctx,
                        interaction,
                        crate::utils::embed::description_pages(
                            &format!("Notes for {} — page {page}", user.tag()),
                            &description,
                            embed_color::BLUE,
                        ),
                        true,
                    )
                    .await?;
                }
            }
            "edit" => {
                let note_id = options::string(values, "note_id").unwrap_or_default();
                let content = options::string(values, "content").unwrap_or_default();
                let ok = state
                    .notes
                    .edit(&guild_id, &user_id_string, &note_id, &content);
                let embed = if ok {
                    EmbedOptions {
                        color: Some(embed_color::GREEN),
                        title: Some("Note Updated".into()),
                        description: Some(format!(
                            "**User:** {}\n**Note ID:** `{note_id}`\n**Updated Content:** {content}",
                            user.tag()
                        )),
                        ..EmbedOptions::default()
                    }
                } else {
                    EmbedOptions {
                        color: Some(embed_color::RED),
                        title: Some("Error".into()),
                        description: Some("Note not found.".into()),
                        ..EmbedOptions::default()
                    }
                };
                responses::embed(ctx, interaction, embed.build(), false).await?;
            }
            "delete" => {
                let note_id = options::string(values, "note_id").unwrap_or_default();
                let ok = state.notes.delete(&guild_id, &user_id_string, &note_id);
                let embed = if ok {
                    EmbedOptions {
                        color: Some(embed_color::GREEN),
                        title: Some("Note Deleted".into()),
                        description: Some(format!(
                            "**User:** {}\n**Note ID:** `{note_id}`",
                            user.tag()
                        )),
                        ..EmbedOptions::default()
                    }
                } else {
                    EmbedOptions {
                        color: Some(embed_color::RED),
                        title: Some("Error".into()),
                        description: Some("Note not found.".into()),
                        ..EmbedOptions::default()
                    }
                };
                responses::embed(ctx, interaction, embed.build(), false).await?;
            }
            _ => {}
        }
        Ok(())
    }
}
