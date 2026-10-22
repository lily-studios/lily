//! Provider-agnostic text-to-speech support backed by Songbird playback.

use std::{future::Future, pin::Pin, sync::Arc};

use songbird::{Call, input::Input};

#[derive(Clone, Debug)]
pub struct TextToSpeechOptions {
    pub guild_id: String,
    pub text: String,
    pub language_code: Option<String>,
    pub voice_name: Option<String>,
    pub speaking_rate: Option<f64>,
    pub pitch: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct TextToSpeechAudioResult {
    pub bytes: Vec<u8>,
    pub content_type: String,
}

type ProviderFuture = Pin<Box<dyn Future<Output = anyhow::Result<TextToSpeechAudioResult>> + Send>>;
pub type TextToSpeechProviderFunction =
    Arc<dyn Fn(TextToSpeechOptions) -> ProviderFuture + Send + Sync>;

pub struct TextToSpeechEngine {
    provider: TextToSpeechProviderFunction,
}

impl TextToSpeechEngine {
    pub fn new(provider: TextToSpeechProviderFunction) -> Self {
        Self { provider }
    }

    pub async fn synthesize_speech(
        &self,
        options: TextToSpeechOptions,
    ) -> anyhow::Result<TextToSpeechAudioResult> {
        crate::utils::validation::non_empty_text(&options.text, "Speech text", 5_000)?;
        if let Some(rate) = options.speaking_rate {
            anyhow::ensure!(
                rate.is_finite() && (0.25..=4.0).contains(&rate),
                "Speaking rate must be between 0.25 and 4."
            );
        }
        if let Some(pitch) = options.pitch {
            anyhow::ensure!(
                pitch.is_finite() && (-20.0..=20.0).contains(&pitch),
                "Pitch must be between -20 and 20."
            );
        }
        let audio =
            tokio::time::timeout(std::time::Duration::from_secs(30), (self.provider)(options))
                .await??;
        anyhow::ensure!(
            !audio.bytes.is_empty() && audio.bytes.len() <= 25 * 1_024 * 1_024,
            "Speech provider returned empty or oversized audio."
        );
        anyhow::ensure!(
            audio.content_type.starts_with("audio/"),
            "Speech provider returned a non-audio response."
        );
        Ok(audio)
    }

    pub async fn play_audio(
        &self,
        call: &mut Call,
        audio: TextToSpeechAudioResult,
    ) -> songbird::tracks::TrackHandle {
        let input = Input::from(audio.bytes);
        call.play_input(input)
    }
}
