//! Application runtime and shared state.

mod runtime;
mod state;

pub(crate) use runtime::set_shared_state;
pub use runtime::{ApplicationState, DiscordApplicationRuntime};
pub use state::AppState;
