//! Runtime locale registry and translator.

use std::{collections::HashMap, path::Path};

use anyhow::Context;
use dashmap::DashMap;
use parking_lot::RwLock;
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct LocalePack {
    pub locale: String,
    pub dictionary: HashMap<String, String>,
}

#[derive(Clone, Debug, Default)]
pub struct TranslateContext {
    pub guild_id: Option<String>,
    pub user_id: Option<String>,
    pub locale: Option<String>,
}

pub struct TranslateHandler {
    locale_registry: RwLock<HashMap<String, LocalePack>>,
    guild_locale_preferences: DashMap<String, String>,
    user_locale_preferences: DashMap<String, String>,
    default_locale: parking_lot::RwLock<String>,
}

impl Default for TranslateHandler {
    fn default() -> Self {
        Self {
            locale_registry: RwLock::new(HashMap::new()),
            guild_locale_preferences: DashMap::new(),
            user_locale_preferences: DashMap::new(),
            default_locale: parking_lot::RwLock::new("en".to_owned()),
        }
    }
}

impl TranslateHandler {
    /// Loads JSON locale packs. Rust cannot dynamically import executable JS
    /// modules, so JSON is the direct data-format equivalent used by the port.
    pub async fn load(&self, directory: impl AsRef<Path>) -> anyhow::Result<usize> {
        let mut registry = HashMap::new();
        let mut stack = vec![directory.as_ref().to_path_buf()];
        let mut loaded = 0;

        while let Some(path) = stack.pop() {
            let mut entries = tokio::fs::read_dir(&path)
                .await
                .with_context(|| format!("Cannot read locale directory: {}", path.display()))?;

            while let Some(entry) = entries.next_entry().await? {
                let file_type = entry.file_type().await?;
                let entry_path = entry.path();
                if file_type.is_dir() {
                    let name = entry.file_name();
                    if name != "node_modules" && name != "dist" {
                        stack.push(entry_path);
                    }
                    continue;
                }
                if !file_type.is_file() {
                    continue;
                }
                if entry_path.extension().and_then(|value| value.to_str()) != Some("json") {
                    continue;
                }

                anyhow::ensure!(
                    entry.metadata().await?.len() <= 5 * 1_024 * 1_024,
                    "Locale pack is larger than 5 MiB."
                );
                let bytes = tokio::fs::read(&entry_path).await?;
                let pack: LocalePack = serde_json::from_slice(&bytes)?;
                validate_locale(&pack.locale)?;
                if registry.contains_key(&pack.locale) {
                    anyhow::bail!("Duplicate locale detected: {}", pack.locale);
                }
                registry.insert(pack.locale.clone(), pack);
                loaded += 1;
            }
        }

        *self.locale_registry.write() = registry;
        Ok(loaded)
    }

    pub fn set_default_locale(&self, locale: impl Into<String>) -> anyhow::Result<()> {
        let locale = locale.into();
        validate_locale(&locale)?;
        *self.default_locale.write() = locale;
        Ok(())
    }

    pub fn set_guild_locale_preference(
        &self,
        guild_id: impl Into<String>,
        locale: impl Into<String>,
    ) -> anyhow::Result<()> {
        let locale = locale.into();
        validate_locale(&locale)?;
        self.guild_locale_preferences
            .insert(guild_id.into(), locale);
        Ok(())
    }

    pub fn set_user_locale_preference(
        &self,
        user_id: impl Into<String>,
        locale: impl Into<String>,
    ) -> anyhow::Result<()> {
        let locale = locale.into();
        validate_locale(&locale)?;
        self.user_locale_preferences.insert(user_id.into(), locale);
        Ok(())
    }

    pub fn remove_guild_preference(&self, guild_id: &str) {
        self.guild_locale_preferences.remove(guild_id);
    }
    pub fn remove_user_preference(&self, user_id: &str) {
        self.user_locale_preferences.remove(user_id);
    }

    pub fn resolve_active_locale(&self, guild_id: Option<&str>, user_id: Option<&str>) -> String {
        if let Some(locale) = user_id.and_then(|id| self.user_locale_preferences.get(id)) {
            return locale.clone();
        }
        if let Some(locale) = guild_id.and_then(|id| self.guild_locale_preferences.get(id)) {
            return locale.clone();
        }
        self.default_locale.read().clone()
    }

    pub fn translate_key(
        &self,
        context: &TranslateContext,
        key: &str,
        variables: Option<&HashMap<String, String>>,
    ) -> String {
        let requested_locale = context.locale.clone().unwrap_or_else(|| {
            self.resolve_active_locale(context.guild_id.as_deref(), context.user_id.as_deref())
        });
        let default_locale = self.default_locale.read().clone();
        let raw = {
            let registry = self.locale_registry.read();
            registry
                .get(&requested_locale)
                .and_then(|pack| pack.dictionary.get(key))
                .or_else(|| {
                    registry
                        .get(&default_locale)
                        .and_then(|pack| pack.dictionary.get(key))
                })
                .cloned()
                .unwrap_or_else(|| key.to_owned())
        };
        match variables {
            Some(values) => interpolate(&raw, values),
            None => raw,
        }
    }
}

fn validate_locale(locale: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        !locale.is_empty()
            && locale.len() <= 35
            && locale
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
        "Invalid locale identifier."
    );
    Ok(())
}

fn interpolate(template: &str, values: &HashMap<String, String>) -> String {
    let mut result = String::with_capacity(template.len());
    let mut remaining = template;
    while let Some(start) = remaining.find('{') {
        result.push_str(&remaining[..start]);
        let Some(end) = remaining[start + 1..].find('}') else {
            result.push_str(&remaining[start..]);
            return result;
        };
        let end = start + 1 + end;
        let key = &remaining[start + 1..end];
        if let Some(value) = values.get(key) {
            result.push_str(value);
        } else {
            result.push_str(&remaining[start..=end]);
        }
        remaining = &remaining[end + 1..];
    }
    result.push_str(remaining);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_keys_fall_back_and_substitutions_do_not_cascade() {
        let handler = TranslateHandler::default();
        handler.locale_registry.write().insert(
            "en".into(),
            LocalePack {
                locale: "en".into(),
                dictionary: HashMap::from([("greeting".into(), "Hello {name}".into())]),
            },
        );
        handler.locale_registry.write().insert(
            "fr".into(),
            LocalePack {
                locale: "fr".into(),
                dictionary: HashMap::new(),
            },
        );
        let variables = HashMap::from([
            ("name".into(), "{other}".into()),
            ("other".into(), "unexpected".into()),
        ]);
        assert_eq!(
            handler.translate_key(
                &TranslateContext {
                    locale: Some("fr".into()),
                    ..Default::default()
                },
                "greeting",
                Some(&variables)
            ),
            "Hello {other}"
        );
    }

    #[tokio::test]
    async fn failed_reload_preserves_existing_locales() {
        let handler = TranslateHandler::default();
        handler.locale_registry.write().insert(
            "en".into(),
            LocalePack {
                locale: "en".into(),
                dictionary: HashMap::new(),
            },
        );
        assert!(
            handler
                .load("/nonexistent-lily-locale-directory")
                .await
                .is_err()
        );
        assert!(handler.locale_registry.read().contains_key("en"));
    }
}
