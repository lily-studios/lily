//! Natural-language command interpretation pipeline.

use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc};

use serde_json::Value;
use serenity::{
    client::Context,
    model::{application::CommandInteraction, user::User},
};

#[derive(Clone, Debug)]
pub struct NaturalLanguageCommandInterpretationResult {
    pub resolved_command_identifier: String,
    pub resolved_arguments: HashMap<String, Value>,
    pub confidence_score: f64,
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

pub type NaturalLanguageCommandInferenceProvider = Arc<
    dyn Fn(
            String,
            User,
            Option<serenity::model::id::GuildId>,
        ) -> BoxFuture<Option<NaturalLanguageCommandInterpretationResult>>
        + Send
        + Sync,
>;

pub type CommandExecutionDispatchFunction = Arc<
    dyn Fn(
            Context,
            NaturalLanguageCommandInterpretationResult,
            CommandInteraction,
        ) -> BoxFuture<anyhow::Result<()>>
        + Send
        + Sync,
>;

pub struct NaturalLanguageCommandProcessingPipeline {
    inference_provider: NaturalLanguageCommandInferenceProvider,
    execution_dispatcher: CommandExecutionDispatchFunction,
    minimum_confidence_threshold: f64,
}

impl NaturalLanguageCommandProcessingPipeline {
    #[must_use]
    pub fn new(
        inference_provider: NaturalLanguageCommandInferenceProvider,
        execution_dispatcher: CommandExecutionDispatchFunction,
        minimum_confidence_threshold: Option<f64>,
    ) -> Self {
        Self {
            inference_provider,
            execution_dispatcher,
            minimum_confidence_threshold: minimum_confidence_threshold
                .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
                .unwrap_or(0.75),
        }
    }

    pub async fn process_input(
        &self,
        ctx: Context,
        interaction: CommandInteraction,
        raw_input_text: impl Into<String>,
    ) -> anyhow::Result<()> {
        let raw_input_text = raw_input_text.into();
        crate::utils::validation::non_empty_text(&raw_input_text, "Input", 4_000)?;
        let interpretation = (self.inference_provider)(
            raw_input_text,
            interaction.user.clone(),
            interaction.guild_id,
        )
        .await;

        let Some(interpretation) = interpretation else {
            return Ok(());
        };
        if !interpretation.confidence_score.is_finite()
            || !(0.0..=1.0).contains(&interpretation.confidence_score)
            || interpretation.confidence_score < self.minimum_confidence_threshold
            || interpretation.resolved_command_identifier.trim().is_empty()
        {
            return Ok(());
        }

        (self.execution_dispatcher)(ctx, interpretation, interaction).await
    }
}
