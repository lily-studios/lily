//! Shared input limits applied before external side effects.

pub const MAX_TIMEOUT_MINUTES: i64 = 28 * 24 * 60;
pub const MAX_REASON_CHARS: usize = 512;

pub fn non_empty_text<'a>(
    value: &'a str,
    label: &str,
    max_chars: usize,
) -> anyhow::Result<&'a str> {
    let value = value.trim();
    anyhow::ensure!(!value.is_empty(), "{label} cannot be empty.");
    anyhow::ensure!(
        value.chars().count() <= max_chars,
        "{label} exceeds {max_chars} characters."
    );
    Ok(value)
}

pub fn reason(value: &str) -> anyhow::Result<&str> {
    non_empty_text(value, "Reason", MAX_REASON_CHARS)
}

pub fn timeout_timestamp(duration_ms: i64) -> anyhow::Result<serenity::model::Timestamp> {
    anyhow::ensure!(
        (1..=MAX_TIMEOUT_MINUTES * 60_000).contains(&duration_ms),
        "Timeout must be between 1 millisecond and 28 days."
    );
    let until = super::now_ms()
        .checked_add(duration_ms)
        .ok_or_else(|| anyhow::anyhow!("Timeout timestamp exceeds the supported range."))?;
    Ok(serenity::model::Timestamp::from_unix_timestamp(
        until / 1_000,
    )?)
}

pub fn discord_id(value: &str, label: &str) -> anyhow::Result<u64> {
    anyhow::ensure!(
        !value.is_empty() && value.len() <= 20 && value.bytes().all(|byte| byte.is_ascii_digit()),
        "{label} must be a Discord ID."
    );
    let id = value.parse::<u64>()?;
    anyhow::ensure!(id != 0, "{label} must not be zero.");
    Ok(id)
}

pub fn registry_identifier(identifier: &str) -> anyhow::Result<()> {
    non_empty_text(identifier, "Handler identifier", 100)?;
    anyhow::ensure!(
        identifier == identifier.trim() && !identifier.contains(':'),
        "Handler identifiers cannot have surrounding whitespace or contain a colon."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discord_ids_reject_zero_overflow_and_non_numeric_values() {
        for id in ["0", "", "-1", "abc", "18446744073709551616", " 1"] {
            assert!(discord_id(id, "ID").is_err());
        }
        assert_eq!(discord_id("123", "ID").expect("valid ID"), 123);
    }

    #[test]
    fn rejects_invalid_timeouts_and_blank_reasons() {
        for duration in [0, -1, i64::MAX, MAX_TIMEOUT_MINUTES * 60_000 + 1] {
            assert!(timeout_timestamp(duration).is_err());
        }
        assert!(timeout_timestamp(60_000).is_ok());
        assert!(reason(" \n ").is_err());
        assert_eq!(reason(" valid ").expect("valid reason"), "valid");
    }
}
