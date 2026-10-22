//! Lily v2 — professional Rust port of the original TypeScript Discord application.

#![forbid(unsafe_code)]
#![deny(unused_must_use, clippy::await_holding_lock)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod app;
pub mod backend;
pub mod commands;
pub mod components;
pub mod config;
pub mod cooldown;
pub mod database;
pub mod events;
pub mod interactions;
pub mod moderation;
pub mod permissions;
pub mod system;
pub mod utils;
pub mod webhooks;
