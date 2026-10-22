//! Static command registry and execution pipeline.

use std::{collections::BTreeMap, sync::Arc};

use serenity::{
    client::Context,
    model::{
        application::{Command, CommandInteraction},
        permissions::Permissions,
    },
};

use crate::{
    app::AppState,
    interactions::{LilyCommand, responses},
    permissions::PermissionSubject,
};

#[derive(Default)]
pub struct CommandRegistry {
    commands: BTreeMap<String, Arc<dyn LilyCommand>>,
}

impl CommandRegistry {
    pub fn new(commands: impl IntoIterator<Item = Arc<dyn LilyCommand>>) -> anyhow::Result<Self> {
        let mut registry = Self::default();
        for command in commands {
            registry.register(command)?;
        }
        Ok(registry)
    }

    pub fn register(&mut self, command: Arc<dyn LilyCommand>) -> anyhow::Result<()> {
        let name = command.name();
        anyhow::ensure!(
            !name.is_empty()
                && name.len() <= 32
                && name.bytes().all(|c| c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || c == b'_'
                    || c == b'-'),
            "Invalid command name: {name}"
        );
        anyhow::ensure!(
            !self.commands.contains_key(name),
            "Duplicate command: {name}"
        );
        self.commands.insert(name.to_owned(), command);
        Ok(())
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<Arc<dyn LilyCommand>> {
        self.commands.get(name).cloned()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn LilyCommand>> {
        self.commands.values()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    pub async fn sync(&self, ctx: &Context) -> anyhow::Result<usize> {
        let commands = self
            .commands
            .values()
            .filter(|command| {
                let settings = command.settings();
                settings.load_to_discord && settings.active
            })
            .map(|command| {
                let definition = command.create();
                if command.settings().guild_only {
                    definition.contexts(vec![
                        serenity::model::application::InteractionContext::Guild,
                    ])
                } else {
                    definition
                }
            })
            .collect::<Vec<_>>();
        let count = commands.len();
        Command::set_global_commands(&ctx.http, commands).await?;
        tracing::info!(
            "global command synchronization complete; synchronized {} commands",
            count
        );
        Ok(count)
    }

    pub async fn handle(
        &self,
        ctx: &Context,
        state: &AppState,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<bool> {
        let Some(command) = self.get(&interaction.data.name) else {
            return Ok(false);
        };
        let settings = command.settings();
        if settings.guild_only && interaction.guild_id.is_none() {
            responses::ephemeral_content(
                ctx,
                interaction,
                "This command can only be used in a server.",
            )
            .await?;
            return Ok(true);
        }

        // Runtime command state.
        if !settings.active {
            responses::command_disabled(ctx, interaction, settings.inactive_reason.as_deref())
                .await?;
            return Ok(true);
        }

        // Lily permission engine.
        let subject = build_permission_subject(ctx, interaction);
        if !state.permissions.check(&subject, &settings.permissions) {
            responses::access_denied(ctx, interaction).await?;
            return Ok(true);
        }

        // Required bot permissions.
        if !settings.required_bot_permissions.is_empty() {
            let current = interaction
                .app_permissions
                .unwrap_or_else(Permissions::empty);
            let missing = settings
                .required_bot_permissions
                .iter()
                .copied()
                .filter(|required| !current.contains(*required))
                .map(|permission| format!("{permission:?}"))
                .collect::<Vec<_>>();

            if !missing.is_empty() {
                responses::missing_bot_permissions(ctx, interaction, &missing).await?;
                return Ok(true);
            }
        }

        // Interaction cooldown.
        if let Some(cooldown) = settings.cooldown {
            let guild_id = interaction.guild_id.map(|id| id.to_string());
            let user_id = interaction.user.id.to_string();
            let key = crate::cooldown::CooldownManager::key(
                &user_id,
                command.name(),
                guild_id.as_deref(),
            )?;
            let duration = u64::try_from(cooldown.as_millis()).unwrap_or(u64::MAX);
            if !state.cooldowns.check(&key, duration) {
                let remaining = state.cooldowns.remaining(&key);
                responses::cooldown(ctx, interaction, command.name(), remaining).await?;
                return Ok(true);
            }
        }

        if settings.defer_response {
            responses::defer_ephemeral(ctx, interaction).await?;
        }

        // Command handler.
        if let Err(error) = command.execute(ctx, state, self, interaction).await {
            tracing::error!(
                "interaction execution failed for command {}: {:?}",
                command.name(),
                error
            );
            if let Err(response_error) = responses::unexpected_error(ctx, interaction).await {
                tracing::error!(
                    "failed to send interaction error response: {:?}",
                    response_error
                );
            }
        }

        responses::finish(ctx, interaction).await?;

        Ok(true)
    }
}

pub(crate) fn build_permission_subject(
    ctx: &Context,
    interaction: &CommandInteraction,
) -> PermissionSubject {
    let member = interaction.member.as_deref();
    let guild_owner = interaction
        .guild_id
        .and_then(|guild_id| ctx.cache.guild(guild_id).map(|guild| guild.owner_id));

    PermissionSubject {
        user_id: interaction.user.id.to_string(),
        guild_id: interaction.guild_id.map(|id| id.to_string()),
        roles: member
            .map(|member| member.roles.iter().map(|id| id.to_string()).collect())
            .unwrap_or_default(),
        is_owner: guild_owner == Some(interaction.user.id),
        level: if interaction.guild_id.is_some() {
            crate::permissions::GuildPermissionSet::GuildUser
        } else {
            crate::permissions::GuildPermissionSet::Global
        },
        discord_permissions: member
            .and_then(|member| member.permissions)
            .unwrap_or_else(Permissions::empty)
            .bits(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_commands_are_rejected_instead_of_overwritten() {
        let commands = crate::commands::all_commands();
        let duplicate = Arc::clone(&commands[0]);
        let mut registry = CommandRegistry::new(commands).expect("valid registry");
        assert!(registry.register(duplicate).is_err());
        assert_eq!(registry.len(), 13);
    }
}
