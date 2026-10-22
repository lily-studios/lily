//! Runtime configuration and environment validation.

use anyhow::{Context, Result};
use std::{env, str::FromStr};

#[derive(Clone)]
pub struct Config {
    pub discord_token: String,
    pub mongo_uri: String,
    pub mongo_database: String,
    pub debug_enabled: bool,
    pub ytdl_cookie: Option<String>,
}

impl Config {
    /// Loads Lily configuration from the process environment.
    ///
    /// Legacy lower-case MongoDB keys are retained for compatibility with the
    /// TypeScript application. Conventional upper-case aliases are accepted
    /// for production deployments.
    pub fn from_env() -> Result<Self> {
        let discord_token = required("DISCORD_API_BOT_TOKEN")?;
        let mongo_uri = required_any(&["mongo_uri", "MONGO_URI"])?;
        let mongo_database = required_any(&[
            "mongo_db_collection_name",
            "MONGO_DB_COLLECTION_NAME",
            "MONGO_DATABASE",
        ])?;
        let debug_enabled = optional_bool("DEBUG_ENABLED")?.unwrap_or(false);
        let ytdl_cookie = optional_non_empty("YTDL_COOKIE");
        if let Some(cookie) = &ytdl_cookie {
            anyhow::ensure!(
                !cookie.contains(['\r', '\n']),
                "YTDL_COOKIE must not contain newlines."
            );
        }

        Ok(Self {
            discord_token,
            mongo_uri,
            mongo_database,
            debug_enabled,
            ytdl_cookie,
        })
    }
}

pub fn required(key: &str) -> Result<String> {
    let value = env::var(key).with_context(|| format!("Missing environment variable: {key}"))?;
    normalize_required(key, &value)
}

pub fn required_any(keys: &[&str]) -> Result<String> {
    for key in keys {
        match env::var(key) {
            Ok(value) if !value.trim().is_empty() => return Ok(value.trim().to_owned()),
            Ok(_) | Err(env::VarError::NotPresent) => {}
            Err(error) => {
                return Err(error).with_context(|| format!("Invalid environment variable: {key}"));
            }
        }
    }

    anyhow::bail!("Missing environment variable: {}", keys.join(" or "))
}

fn normalize_required(key: &str, value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() {
        anyhow::bail!("Missing environment variable: {key}");
    }
    Ok(value.to_owned())
}

pub fn optional_non_empty(key: &str) -> Option<String> {
    env::var(key).ok().and_then(|value| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

pub fn parse_bool(value: &str, key: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "y" | "on" => Ok(true),
        "false" | "0" | "no" | "n" | "off" => Ok(false),
        _ => anyhow::bail!("Invalid bool: {key}"),
    }
}

pub fn optional_bool(key: &str) -> Result<Option<bool>> {
    match env::var(key) {
        Ok(value) => parse_bool(&value, key).map(Some),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Invalid environment variable: {key}")),
    }
}

pub fn parse_number<T>(value: &str, key: &str) -> Result<T>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    value
        .trim()
        .parse::<T>()
        .with_context(|| format!("Invalid number: {key}"))
}

pub fn parse_json(value: &str, key: &str) -> Result<serde_json::Value> {
    serde_json::from_str(value).with_context(|| format!("Invalid JSON: {key}"))
}

#[cfg(test)]
mod tests {
    use super::{parse_bool, parse_json, parse_number};

    #[test]
    fn parses_supported_boolean_spellings() {
        for value in ["true", "1", "yes", "Y", "on"] {
            assert!(parse_bool(value, "TEST").expect("valid true boolean"));
        }
        for value in ["false", "0", "no", "N", "off"] {
            assert!(!parse_bool(value, "TEST").expect("valid false boolean"));
        }
        assert!(parse_bool("maybe", "TEST").is_err());
    }

    #[test]
    fn parses_numbers_and_json() {
        assert_eq!(parse_number::<i64>(" 42 ", "TEST").expect("number"), 42);
        assert_eq!(
            parse_json(r#"{"enabled":true}"#, "TEST").expect("json")["enabled"],
            true
        );
    }
}
