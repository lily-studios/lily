# Lily v2

Refactored Rust source for the uploaded Discord application. The package includes all source modules, a reconstructed Cargo manifest, a lockfile, regression tests, and a verification script.

## Build and check

Install Rust through rustup, a C/C++ build toolchain, CMake, and pkg-config. `rust-toolchain.toml` selects the tested Rust 1.99.1 toolchain. Songbird builds native Opus and DAVE dependencies on the first build.

```sh
sh verify.sh
cargo build --release --locked
```

The checks enforce formatting, compile every target through Clippy with warnings treated as errors, and run the automated tests. The crate forbids unsafe application code, rejects ignored must-use results, and denies production unwraps, expects, explicit panics, and synchronous locks held across await points.

Copy `.env.example` to `.env`, supply your own values, then run:

```sh
cargo run --release --locked
```

The existing lowercase MongoDB environment keys remain supported. Uppercase aliases are shown in the example. Configure the Discord application to permit the member and message-content intents used by this runtime. The bot also needs the Discord permissions required by each enabled action.

YouTube playback requires `yt-dlp` on PATH. Audio format support is enabled through Symphonia. No bot token or production database credentials are included.

## Behavior changes

- MongoDB connectivity and index setup must succeed before the bot connects to Discord. Startup fails instead of accepting moderation work without its audit store.
- Moderation notes, warning histories, and cached ban records are scoped to their guild. Existing persisted warnings without `metadata.guildId` are excluded from guild commands. Associate legacy records with their verified guild before using them; do not infer a guild automatically.
- A unique sparse index is created on `cases.metadata.caseId`. Existing duplicate IDs must be resolved before startup can succeed.
- Commands acknowledge slow operations privately. Error messages do not expose raw backend errors. Mention parsing is disabled for responses and the message relay.
- Generic `CaseBackend::list` queries return at most 500 records. Moderation history uses indexed pages instead.
- Note and warning history commands accept an optional `page` argument, with 20 records per history page. Long output is split across embeds and messages.
- Role and member actions check the actor and bot hierarchy. Role cloning copies assignable roles and preserves managed roles on the target. Role purging also preserves managed roles.
- Channel actions verify their target guild and the caller's permissions in the target channel. Submitted message forms recheck the current user's permission and ownership of the form.
- Timeout durations, reasons, component sizes, confidence values, audio volume, and TTS inputs are checked before use.
- Music queues hold at most 1,000 waiting tracks and 100 history entries. Stop and skip operations invalidate old end events. YouTube sources require HTTPS YouTube URLs.
- Tickets use a channel index, prevent duplicate channel records and duplicate claims, and preserve the owner membership. A close marks the local ticket closed only after the channel edit succeeds. Closed tickets can be explicitly removed.

## Public API changes

Update custom modules that call these APIs directly:

| API | Change |
| --- | --- |
| `CommandRegistry::new`, `register` | Return `Result`; invalid or duplicate command names fail registration. |
| `CommandSettings` | Adds `guild_only` and `defer_response`; a modal-opening command must disable deferral. |
| `CaseBackend::create` / `upsert` | Accept a `CaseInput` payload. Upsert writes atomically and preserves unrelated metadata keys. |
| `WarnCaseBackend::new` | Requires a guild ID. Warning reads and mutations remain within that guild. |
| `WarnHandler::list` / `edit` / `remove` | Require a guild ID; `list` also accepts a history page. |
| `NoteHandler` methods | Require a guild ID before the user ID. `page` copies only the requested records. |
| `BanManager::ban` | Accepts `BanOptions`; `BanRecord` includes `guild_id`. |
| `RoleChangeRequest` | Requires `executor_id`; duplicate members and roles are processed once. |
| Component builders | Return `Result` for invalid definitions; callers must handle it. |
| Translation preference setters | Return `Result` for invalid locale identifiers. |
| Playback control / enqueue methods | Return `Result` so failures cannot be mistaken for success. |
| `TicketManager::close` | Returns `Result<bool>`, distinguishing an API failure from an absent or closed ticket. |

The built-in commands have been updated to these APIs. Extension registries for components, modals, context menus, autocomplete, and DM commands are exposed on `AppState` and are routed by the event handler. No extension handlers are registered by default.

## Database regression check

The opt-in integration test creates and drops a uniquely named temporary database. Use an isolated MongoDB instance with permission to create indexes and drop test databases:

```sh
LILY_TEST_MONGO_URI=mongodb://127.0.0.1:27017 \
  cargo test --locked --test database -- --ignored
```

It checks concurrent atomic upserts, preservation of independently written metadata, guild isolation, and idempotent updates.

## Limits

Notes, tickets, trust profiles, permission configuration, voice metadata, and cached ban records remain process-local, as in the uploaded source. They do not survive a restart. Warning cases are persisted in MongoDB.

Discord moderation, gateway reconnects, real voice sessions, YouTube downloads, and external TTS providers require a configured test server and credentials for end-to-end validation. See `OVERHAUL.md` for the completed checks and remaining limits. Runtime performance has not been benchmarked against a production workload.
