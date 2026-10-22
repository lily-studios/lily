//! Reusable Discord component builders and interaction registries.
//!
//! The TypeScript project discovered JavaScript modules at runtime. Rust keeps the
//! same routing semantics through explicit registration, which makes duplicate IDs
//! detectable at startup and keeps handlers fully typed.

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use parking_lot::RwLock;
use serenity::{
    builder::{
        CreateActionRow, CreateButton, CreateInteractionResponse, CreateInteractionResponseMessage,
        CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption,
    },
    client::Context,
    model::{
        application::{ButtonStyle, ComponentInteraction, ComponentInteractionDataKind},
        channel::ReactionType,
    },
};

/// Plain-data button configuration mirroring Lily's TypeScript button builder.
#[derive(Clone, Debug)]
pub struct ButtonOptions {
    pub custom_id: String,
    pub label: String,
    pub style: ButtonStyle,
    pub emoji: Option<String>,
    pub disabled: Option<bool>,
    pub url: Option<String>,
}

impl ButtonOptions {
    #[must_use]
    pub fn new(custom_id: impl Into<String>, label: impl Into<String>, style: ButtonStyle) -> Self {
        Self {
            custom_id: custom_id.into(),
            label: label.into(),
            style,
            emoji: None,
            disabled: None,
            url: None,
        }
    }
}

/// Builds Discord components from Lily's object-based definitions.
pub struct CustomButtonBuilder;

impl CustomButtonBuilder {
    pub fn create(options: ButtonOptions) -> anyhow::Result<CreateButton> {
        crate::utils::validation::non_empty_text(&options.label, "Button label", 80)?;
        if options.url.is_none() {
            crate::utils::validation::non_empty_text(&options.custom_id, "Button ID", 100)?;
            anyhow::ensure!(
                matches!(
                    options.style,
                    ButtonStyle::Primary
                        | ButtonStyle::Secondary
                        | ButtonStyle::Success
                        | ButtonStyle::Danger
                ),
                "Invalid interactive button style."
            );
        }
        let mut button = if let Some(url) = options.url {
            let parsed = reqwest::Url::parse(&url)?;
            anyhow::ensure!(
                matches!(parsed.scheme(), "https" | "http")
                    && parsed.host_str().is_some()
                    && url.len() <= 512,
                "Invalid button URL."
            );
            CreateButton::new_link(url)
        } else {
            CreateButton::new(options.custom_id).style(options.style)
        }
        .label(options.label);

        if let Some(emoji) = options.emoji {
            button = button.emoji(ReactionType::try_from(emoji)?);
        }
        if let Some(disabled) = options.disabled {
            button = button.disabled(disabled);
        }
        Ok(button)
    }

    pub fn row(
        buttons: impl IntoIterator<Item = ButtonOptions>,
    ) -> anyhow::Result<CreateActionRow> {
        let buttons = buttons
            .into_iter()
            .map(Self::create)
            .collect::<anyhow::Result<Vec<_>>>()?;
        anyhow::ensure!(
            (1..=5).contains(&buttons.len()),
            "A button row requires 1–5 buttons."
        );
        Ok(CreateActionRow::Buttons(buttons))
    }

    pub fn single_row(button: ButtonOptions) -> anyhow::Result<CreateActionRow> {
        Self::row([button])
    }
}

/// Structured component definition used by the generic component framework.
#[derive(Clone, Debug)]
pub struct InteractiveButtonDefinition {
    pub custom_identifier: String,
    pub display_label: String,
    pub visual_style: ButtonStyle,
    pub emoji_representation: Option<String>,
    pub is_disabled: bool,
}

/// Structured option definition for a Discord string select menu.
#[derive(Clone, Debug)]
pub struct InteractiveSelectMenuOptionDefinition {
    pub display_label: String,
    pub internal_value: String,
    pub description_text: Option<String>,
    pub emoji_representation: Option<String>,
}

pub struct InteractiveComponentFramework;

impl InteractiveComponentFramework {
    pub fn create_button_action_row(
        definitions: &[InteractiveButtonDefinition],
    ) -> anyhow::Result<CreateActionRow> {
        CustomButtonBuilder::row(definitions.iter().map(|definition| ButtonOptions {
            custom_id: definition.custom_identifier.clone(),
            label: definition.display_label.clone(),
            style: definition.visual_style,
            emoji: definition.emoji_representation.clone(),
            disabled: Some(definition.is_disabled),
            url: None,
        }))
    }

    pub fn create_string_select_menu_action_row(
        custom_identifier: impl Into<String>,
        definitions: &[InteractiveSelectMenuOptionDefinition],
        placeholder: Option<&str>,
    ) -> anyhow::Result<CreateActionRow> {
        anyhow::ensure!(
            (1..=25).contains(&definitions.len()),
            "A string menu requires 1–25 options."
        );
        let custom_identifier = validate_menu(custom_identifier, placeholder)?;
        let mut seen = std::collections::HashSet::new();
        for definition in definitions {
            crate::utils::validation::non_empty_text(
                &definition.display_label,
                "Option label",
                100,
            )?;
            crate::utils::validation::non_empty_text(
                &definition.internal_value,
                "Option value",
                100,
            )?;
            anyhow::ensure!(
                seen.insert(&definition.internal_value),
                "Duplicate select option value."
            );
            if let Some(description) = &definition.description_text {
                crate::utils::validation::non_empty_text(description, "Option description", 100)?;
            }
        }
        let options = definitions
            .iter()
            .map(|definition| {
                let mut option = CreateSelectMenuOption::new(
                    definition.display_label.clone(),
                    definition.internal_value.clone(),
                );
                if let Some(description) = &definition.description_text {
                    option = option.description(description.clone());
                }
                if let Some(emoji) = &definition.emoji_representation {
                    option = option.emoji(ReactionType::try_from(emoji.as_str())?);
                }
                Ok(option)
            })
            .collect::<anyhow::Result<Vec<_>>>()?;

        let mut menu =
            CreateSelectMenu::new(custom_identifier, CreateSelectMenuKind::String { options });
        if let Some(placeholder) = placeholder {
            menu = menu.placeholder(placeholder);
        }
        Ok(CreateActionRow::SelectMenu(menu))
    }

    pub fn create_user_select_menu_action_row(
        custom_identifier: impl Into<String>,
        placeholder: Option<&str>,
    ) -> anyhow::Result<CreateActionRow> {
        let custom_identifier = validate_menu(custom_identifier, placeholder)?;
        let mut menu = CreateSelectMenu::new(
            custom_identifier,
            CreateSelectMenuKind::User {
                default_users: None,
            },
        );
        if let Some(placeholder) = placeholder {
            menu = menu.placeholder(placeholder);
        }
        Ok(CreateActionRow::SelectMenu(menu))
    }

    pub fn create_role_select_menu_action_row(
        custom_identifier: impl Into<String>,
        placeholder: Option<&str>,
    ) -> anyhow::Result<CreateActionRow> {
        let custom_identifier = validate_menu(custom_identifier, placeholder)?;
        let mut menu = CreateSelectMenu::new(
            custom_identifier,
            CreateSelectMenuKind::Role {
                default_roles: None,
            },
        );
        if let Some(placeholder) = placeholder {
            menu = menu.placeholder(placeholder);
        }
        Ok(CreateActionRow::SelectMenu(menu))
    }

    pub fn create_channel_select_menu_action_row(
        custom_identifier: impl Into<String>,
        placeholder: Option<&str>,
    ) -> anyhow::Result<CreateActionRow> {
        let custom_identifier = validate_menu(custom_identifier, placeholder)?;
        let mut menu = CreateSelectMenu::new(
            custom_identifier,
            CreateSelectMenuKind::Channel {
                channel_types: None,
                default_channels: None,
            },
        );
        if let Some(placeholder) = placeholder {
            menu = menu.placeholder(placeholder);
        }
        Ok(CreateActionRow::SelectMenu(menu))
    }
}

fn validate_menu(
    identifier: impl Into<String>,
    placeholder: Option<&str>,
) -> anyhow::Result<String> {
    let identifier = identifier.into();
    crate::utils::validation::non_empty_text(&identifier, "Select menu ID", 100)?;
    if let Some(placeholder) = placeholder {
        crate::utils::validation::non_empty_text(placeholder, "Placeholder", 150)?;
    }
    Ok(identifier)
}

/// Handler contract shared by buttons and all select-menu variants.
#[async_trait]
pub trait ComponentHandler: Send + Sync {
    fn identifier(&self) -> &str;

    fn validate(&self, _interaction: &ComponentInteraction) -> bool {
        true
    }

    async fn execute(
        &self,
        ctx: &Context,
        interaction: &ComponentInteraction,
    ) -> anyhow::Result<()>;
}

/// Explicit component registry replacing JavaScript runtime module discovery.
#[derive(Default)]
pub struct ComponentRegistry {
    handlers: RwLock<BTreeMap<String, Arc<dyn ComponentHandler>>>,
}

impl ComponentRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, handler: Arc<dyn ComponentHandler>) -> anyhow::Result<()> {
        let identifier = handler.identifier().to_owned();
        crate::utils::validation::registry_identifier(&identifier)?;
        let mut handlers = self.handlers.write();
        if handlers.contains_key(&identifier) {
            anyhow::bail!("Duplicate component id detected: {identifier}");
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
        interaction: &ComponentInteraction,
    ) -> anyhow::Result<bool> {
        let identifier = interaction
            .data
            .custom_id
            .split(':')
            .next()
            .unwrap_or(interaction.data.custom_id.as_str());
        let handler = self.handlers.read().get(identifier).cloned();
        let Some(handler) = handler else {
            return Ok(false);
        };

        if !handler.validate(interaction) {
            interaction
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new()
                            .content("You cannot use this interaction.")
                            .ephemeral(true),
                    ),
                )
                .await?;
            return Ok(true);
        }

        handler.execute(ctx, interaction).await?;
        Ok(true)
    }
}

/// Compatibility wrapper for the TypeScript button manager.
#[derive(Default)]
pub struct ButtonRegistry {
    inner: ComponentRegistry,
}

impl ButtonRegistry {
    pub fn register(&self, handler: Arc<dyn ComponentHandler>) -> anyhow::Result<()> {
        self.inner.register(handler)
    }

    pub async fn handle(
        &self,
        ctx: &Context,
        interaction: &ComponentInteraction,
    ) -> anyhow::Result<bool> {
        if !matches!(&interaction.data.kind, ComponentInteractionDataKind::Button) {
            return Ok(false);
        }
        self.inner.handle(ctx, interaction).await
    }
}

/// Compatibility wrapper for all Discord select-menu kinds.
#[derive(Default)]
pub struct SelectMenuRegistry {
    inner: ComponentRegistry,
}

impl SelectMenuRegistry {
    pub fn register(&self, handler: Arc<dyn ComponentHandler>) -> anyhow::Result<()> {
        self.inner.register(handler)
    }

    pub async fn handle(
        &self,
        ctx: &Context,
        interaction: &ComponentInteraction,
    ) -> anyhow::Result<bool> {
        if matches!(&interaction.data.kind, ComponentInteractionDataKind::Button) {
            return Ok(false);
        }
        self.inner.handle(ctx, interaction).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_component_sizes_and_parses_custom_emoji() {
        let button = || ButtonOptions::new("button", "Label", ButtonStyle::Primary);
        assert!(CustomButtonBuilder::row(Vec::<ButtonOptions>::new()).is_err());
        assert!(CustomButtonBuilder::row((0..6).map(|_| button())).is_err());
        let mut emoji = button();
        emoji.emoji = Some("<:test:123456789012345678>".into());
        let value = serde_json::to_value(CustomButtonBuilder::create(emoji).expect("custom emoji"))
            .expect("button");
        assert_eq!(value["emoji"]["id"], "123456789012345678");
        assert!(
            InteractiveComponentFramework::create_string_select_menu_action_row("menu", &[], None)
                .is_err()
        );
    }
}
