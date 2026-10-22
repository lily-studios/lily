//! Bounded audio queues and serialized Songbird playback transitions.

use async_trait::async_trait;
use rand::seq::SliceRandom;
use songbird::{
    Call,
    events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent},
    input::YoutubeDl,
    tracks::TrackHandle,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};
use tokio::sync::Mutex;

const MAX_QUEUE_TRACKS: usize = 1_000;
const MAX_HISTORY_TRACKS: usize = 100;

#[derive(Clone, Debug)]
pub struct YouTubeAudioTrackMetadata {
    pub title: String,
    pub url: String,
}
#[derive(Clone, Debug)]
pub struct YouTubeAudioTrack {
    pub metadata: YouTubeAudioTrackMetadata,
}

impl YouTubeAudioTrack {
    #[must_use]
    pub fn new(video_url: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            metadata: YouTubeAudioTrackMetadata {
                title: title.into(),
                url: video_url.into(),
            },
        }
    }

    fn validate(&self) -> anyhow::Result<()> {
        let url = reqwest::Url::parse(&self.metadata.url)?;
        anyhow::ensure!(
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none()
                && matches!(
                    url.host_str(),
                    Some(
                        "youtube.com"
                            | "www.youtube.com"
                            | "m.youtube.com"
                            | "music.youtube.com"
                            | "youtu.be"
                    )
                ),
            "Provide an HTTPS YouTube URL."
        );
        crate::utils::validation::non_empty_text(&self.metadata.title, "Track title", 512)?;
        anyhow::ensure!(self.metadata.url.len() <= 2_048, "Track URL is too long.");
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum YouTubePlaybackLoopMode {
    #[default]
    Off,
    Track,
    Queue,
}

#[derive(Debug, Default)]
struct QueueState {
    track_queue: VecDeque<YouTubeAudioTrack>,
    playback_history: VecDeque<YouTubeAudioTrack>,
    currently_playing_track: Option<YouTubeAudioTrack>,
    loop_mode: YouTubePlaybackLoopMode,
}

#[derive(Debug, Default)]
pub struct YouTubeAudioPlaybackQueueManager {
    state: Mutex<QueueState>,
}

impl YouTubeAudioPlaybackQueueManager {
    pub async fn active_track(&self) -> Option<YouTubeAudioTrack> {
        self.state.lock().await.currently_playing_track.clone()
    }

    pub async fn enqueue_track(&self, track: YouTubeAudioTrack) -> anyhow::Result<()> {
        track.validate()?;
        let mut state = self.state.lock().await;
        anyhow::ensure!(
            state.track_queue.len() < MAX_QUEUE_TRACKS,
            "Playback queue is full."
        );
        state.track_queue.push_back(track);
        Ok(())
    }

    pub async fn clear_queue(&self) {
        let mut state = self.state.lock().await;
        state.track_queue.clear();
        state.playback_history.clear();
        state.currently_playing_track = None;
    }

    pub async fn shuffle_queue(&self) {
        self.state
            .lock()
            .await
            .track_queue
            .make_contiguous()
            .shuffle(&mut rand::rng());
    }

    pub async fn queue_size(&self) -> usize {
        self.state.lock().await.track_queue.len()
    }
    pub async fn set_loop_mode(&self, mode: YouTubePlaybackLoopMode) {
        self.state.lock().await.loop_mode = mode;
    }

    pub async fn resolve_next_track(&self) -> Option<YouTubeAudioTrack> {
        let mut state = self.state.lock().await;
        let previous = state.currently_playing_track.take();
        if let Some(track) = &previous {
            if state.playback_history.len() == MAX_HISTORY_TRACKS {
                state.playback_history.pop_front();
            }
            state.playback_history.push_back(track.clone());
        }
        let next = match state.loop_mode {
            YouTubePlaybackLoopMode::Track => previous.or_else(|| state.track_queue.pop_front()),
            YouTubePlaybackLoopMode::Queue => {
                if let Some(track) = previous {
                    state.track_queue.push_back(track);
                }
                state.track_queue.pop_front()
            }
            YouTubePlaybackLoopMode::Off => state.track_queue.pop_front(),
        };
        state.currently_playing_track = next.clone();
        next
    }
}

struct PlaybackState {
    current: Option<TrackHandle>,
    generation: u64,
    volume: f32,
    muted: bool,
    stopped: bool,
}

impl PlaybackState {
    fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }
}

pub struct YouTubeAudioPlaybackEngine {
    call: Arc<Mutex<Call>>,
    queue: Arc<YouTubeAudioPlaybackQueueManager>,
    http: reqwest::Client,
    ytdl_cookie: Option<String>,
    // Every operation uses playback -> queue -> call lock ordering.
    playback: Mutex<PlaybackState>,
}

impl YouTubeAudioPlaybackEngine {
    #[must_use]
    pub fn new(call: Arc<Mutex<Call>>, http: reqwest::Client) -> Arc<Self> {
        Self::new_with_cookie(call, http, None)
    }

    #[must_use]
    pub fn new_with_cookie(
        call: Arc<Mutex<Call>>,
        http: reqwest::Client,
        ytdl_cookie: Option<String>,
    ) -> Arc<Self> {
        Arc::new(Self {
            call,
            queue: Arc::new(YouTubeAudioPlaybackQueueManager::default()),
            http,
            ytdl_cookie,
            playback: Mutex::new(PlaybackState {
                current: None,
                generation: 0,
                volume: 0.5,
                muted: false,
                stopped: false,
            }),
        })
    }

    #[must_use]
    pub fn queue_manager(&self) -> Arc<YouTubeAudioPlaybackQueueManager> {
        Arc::clone(&self.queue)
    }

    pub async fn set_playback_volume(&self, value: f32) -> anyhow::Result<()> {
        anyhow::ensure!(
            value.is_finite() && (0.0..=1.0).contains(&value),
            "Volume must be a finite number between 0 and 1."
        );
        let mut state = self.playback.lock().await;
        state.volume = value;
        if let Some(track) = &state.current {
            track.set_volume(state.effective_volume())?;
        }
        Ok(())
    }

    pub async fn toggle_mute_playback(&self) -> anyhow::Result<()> {
        let mut state = self.playback.lock().await;
        state.muted = !state.muted;
        if let Some(track) = &state.current {
            track.set_volume(state.effective_volume())?;
        }
        Ok(())
    }

    pub async fn stop_playback(&self) -> anyhow::Result<()> {
        let mut state = self.playback.lock().await;
        state.stopped = true;
        state.generation = state.generation.wrapping_add(1);
        let track = state.current.take();
        self.queue.clear_queue().await;
        if let Some(track) = track {
            track.stop()?;
        }
        Ok(())
    }

    pub async fn pause_playback(&self) -> anyhow::Result<()> {
        if let Some(track) = &self.playback.lock().await.current {
            track.pause()?;
        }
        Ok(())
    }

    pub async fn resume_playback(&self) -> anyhow::Result<()> {
        if let Some(track) = &self.playback.lock().await.current {
            track.play()?;
        }
        Ok(())
    }

    pub async fn add_track_to_queue(&self, track: YouTubeAudioTrack) -> anyhow::Result<()> {
        self.queue.enqueue_track(track).await
    }
    pub async fn shuffle_playback_queue(&self) {
        self.queue.shuffle_queue().await;
    }
    pub async fn set_loop_mode(&self, mode: YouTubePlaybackLoopMode) {
        self.queue.set_loop_mode(mode).await;
    }

    pub async fn play_next_track(self: &Arc<Self>, force: bool) -> anyhow::Result<()> {
        let mut state = self.playback.lock().await;
        if !force && state.current.is_some() {
            return Ok(());
        }
        state.stopped = false;
        self.advance(&mut state).await
    }

    async fn advance(self: &Arc<Self>, state: &mut PlaybackState) -> anyhow::Result<()> {
        state.generation = state.generation.wrapping_add(1);
        if let Some(previous) = state.current.take()
            && let Err(error) = previous.stop()
        {
            tracing::debug!(?error, "Previous track was already unavailable");
        }
        let Some(next) = self.queue.resolve_next_track().await else {
            return Ok(());
        };
        next.validate()?;
        let mut source = YoutubeDl::new(self.http.clone(), next.metadata.url);
        if let Some(cookie) = &self.ytdl_cookie {
            anyhow::ensure!(
                !cookie.contains(['\r', '\n']),
                "Audio cookie contains a newline."
            );
            source = source.user_args(vec!["--add-headers".to_owned(), format!("Cookie:{cookie}")]);
        }
        let handle = self.call.lock().await.play_input(source.into());
        let result = handle.set_volume(state.effective_volume()).and_then(|()| {
            handle.add_event(
                Event::Track(TrackEvent::End),
                TrackEndNotifier {
                    engine: Arc::downgrade(self),
                    generation: state.generation,
                },
            )
        });
        if let Err(error) = result {
            let _ = handle.stop();
            return Err(error.into());
        }
        state.current = Some(handle);
        Ok(())
    }
}

struct TrackEndNotifier {
    engine: Weak<YouTubeAudioPlaybackEngine>,
    generation: u64,
}
#[async_trait]
impl VoiceEventHandler for TrackEndNotifier {
    async fn act(&self, _ctx: &EventContext<'_>) -> Option<Event> {
        if let Some(engine) = self.engine.upgrade() {
            let mut state = engine.playback.lock().await;
            // Stopped or replaced tracks must never clear a newer handle or restart playback.
            if !state.stopped && state.generation == self.generation {
                state.current = None;
                if let Err(error) = engine.advance(&mut state).await {
                    tracing::error!(?error, "Failed to advance playback");
                }
            }
        }
        None
    }
}

#[must_use]
pub fn create_youtube_audio_track(
    video_url: impl Into<String>,
    title: impl Into<String>,
) -> YouTubeAudioTrack {
    YouTubeAudioTrack::new(video_url, title)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(name: &str) -> YouTubeAudioTrack {
        YouTubeAudioTrack::new("https://youtu.be/example", name)
    }

    #[tokio::test]
    async fn an_old_end_event_cannot_clear_a_newer_track() -> anyhow::Result<()> {
        let call = Arc::new(Mutex::new(Call::standalone(
            serenity::model::id::GuildId::new(1),
            serenity::model::id::UserId::new(2),
        )));
        let handle = call
            .lock()
            .await
            .play_input(songbird::input::Input::from(vec![0_u8; 32]));
        let id = handle.uuid();
        let engine = YouTubeAudioPlaybackEngine::new(call, reqwest::Client::new());
        {
            let mut state = engine.playback.lock().await;
            state.generation = 2;
            state.current = Some(handle);
        }
        let old_event = TrackEndNotifier {
            engine: Arc::downgrade(&engine),
            generation: 1,
        };
        old_event.act(&EventContext::Track(&[])).await;
        assert_eq!(
            engine
                .playback
                .lock()
                .await
                .current
                .as_ref()
                .map(TrackHandle::uuid),
            Some(id)
        );
        engine.stop_playback().await?;
        old_event.act(&EventContext::Track(&[])).await;
        assert!(engine.playback.lock().await.current.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn changing_volume_while_muted_restores_the_requested_volume() -> anyhow::Result<()> {
        let call = Arc::new(Mutex::new(Call::standalone(
            serenity::model::id::GuildId::new(3),
            serenity::model::id::UserId::new(4),
        )));
        let engine = YouTubeAudioPlaybackEngine::new(call, reqwest::Client::new());
        engine.toggle_mute_playback().await?;
        engine.set_playback_volume(0.2).await?;
        assert_eq!(engine.playback.lock().await.effective_volume(), 0.0);
        engine.toggle_mute_playback().await?;
        assert_eq!(engine.playback.lock().await.effective_volume(), 0.2);
        assert!(engine.set_playback_volume(f32::NAN).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn track_loop_starts_from_an_empty_current_slot_and_history_is_bounded() {
        let queue = YouTubeAudioPlaybackQueueManager::default();
        queue.set_loop_mode(YouTubePlaybackLoopMode::Track).await;
        queue.enqueue_track(track("first")).await.expect("enqueue");
        for _ in 0..250 {
            assert_eq!(
                queue
                    .resolve_next_track()
                    .await
                    .expect("track")
                    .metadata
                    .title,
                "first"
            );
        }
        assert_eq!(
            queue.state.lock().await.playback_history.len(),
            MAX_HISTORY_TRACKS
        );
    }

    #[tokio::test]
    async fn queue_loop_cycles_and_clear_removes_all_tracks() {
        let queue = YouTubeAudioPlaybackQueueManager::default();
        queue.set_loop_mode(YouTubePlaybackLoopMode::Queue).await;
        queue.enqueue_track(track("a")).await.expect("enqueue");
        queue.enqueue_track(track("b")).await.expect("enqueue");
        for name in ["a", "b", "a", "b"] {
            assert_eq!(
                queue
                    .resolve_next_track()
                    .await
                    .expect("track")
                    .metadata
                    .title,
                name
            );
        }
        queue.clear_queue().await;
        assert!(queue.resolve_next_track().await.is_none());
        assert!(
            YouTubeAudioTrack::new("http://localhost/private", "bad")
                .validate()
                .is_err()
        );
    }
}
