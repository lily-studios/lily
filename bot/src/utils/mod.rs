pub mod embed;
pub mod snowflake;
pub mod validation;

pub use embed::{EmbedField, EmbedOptions, additional_embed_color, embed_color};
pub use snowflake::{DecodedSnowflake, Snowflake};

pub fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};

    let milliseconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(milliseconds).unwrap_or(i64::MAX)
}
