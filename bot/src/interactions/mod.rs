//! Discord interaction framework.
//!
//! The TypeScript implementation discovered handlers from compiled JavaScript at runtime.
//! Rust keeps the same public command contract but registers handlers explicitly at compile time,
//! eliminating filesystem discovery and dynamic module loading.

pub mod auxiliary;
pub mod command;
pub mod introspection;
pub mod modals;
pub mod options;
pub mod registry;
pub mod responses;

pub use command::{CommandSettings, LilyCommand};
pub use registry::CommandRegistry;
