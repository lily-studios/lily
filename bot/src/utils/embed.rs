//! Shared Discord embed helpers.

use serenity::{
    builder::{CreateEmbed, CreateEmbedFooter},
    model::Colour,
};

pub mod embed_color {
    pub const RED: u32 = 0xff4d4d;
    pub const GREEN: u32 = 0x2ecc71;
    pub const YELLOW: u32 = 0xf1c40f;
    pub const BLUE: u32 = 0x3498db;
    pub const PURPLE: u32 = 0x9b59b6;
    pub const GRAY: u32 = 0x95a5a6;
}

pub mod additional_embed_color {
    pub const ORANGE: u32 = 0xe67e22;
    pub const PINK: u32 = 0xff69b4;
    pub const AQUA: u32 = 0x1abc9c;
    pub const WHITE: u32 = 0xffffff;
    pub const BLACK: u32 = 0x000000;
    pub const DISCORD_BLURPLE: u32 = 0x5865f2;
}

#[derive(Clone, Debug)]
pub struct EmbedField {
    pub name: String,
    pub value: String,
    pub inline: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EmbedOptions {
    pub title: Option<String>,
    pub description: Option<String>,
    pub color: Option<u32>,
    pub footer: Option<String>,
    pub author: Option<String>,
    pub thumbnail: Option<String>,
    pub image: Option<String>,
    pub fields: Vec<EmbedField>,
}

impl EmbedOptions {
    pub fn build(self) -> CreateEmbed {
        let mut embed = CreateEmbed::new();
        let mut remaining = 6_000;
        let mut bounded = |value: String, limit: usize| {
            let value = truncate_text(&value, limit.min(remaining));
            remaining = remaining.saturating_sub(value.encode_utf16().count());
            value
        };

        if let Some(title) = self.title {
            embed = embed.title(bounded(title, 256));
        }
        if let Some(description) = self.description {
            embed = embed.description(bounded(description, 4_096));
        }
        if let Some(color) = self.color {
            embed = embed.color(Colour::new(color));
        }
        if let Some(footer) = self.footer {
            embed = embed.footer(CreateEmbedFooter::new(bounded(footer, 2_048)));
        }
        if let Some(author) = self.author {
            embed = embed.author(serenity::builder::CreateEmbedAuthor::new(bounded(
                author, 256,
            )));
        }
        if let Some(thumbnail) = self.thumbnail {
            embed = embed.thumbnail(thumbnail);
        }
        if let Some(image) = self.image {
            embed = embed.image(image);
        }
        // Each field needs a non-empty name and value; reserve space for both.
        for field in self.fields.into_iter().take(25) {
            let name = bounded(non_empty(field.name), 256);
            let value = bounded(non_empty(field.value), 1_024);
            if name.is_empty() || value.is_empty() {
                break;
            }
            embed = embed.field(name, value, field.inline);
        }

        embed
    }
}

pub fn error_embed(title: impl Into<String>, description: impl Into<String>) -> CreateEmbed {
    EmbedOptions {
        title: Some(title.into()),
        description: Some(description.into()),
        color: Some(embed_color::RED),
        ..EmbedOptions::default()
    }
    .build()
}

/// Truncates on a Unicode boundary using Discord's conservative UTF-16 budget.
#[must_use]
pub fn truncate_text(value: &str, limit: usize) -> String {
    if value.encode_utf16().count() <= limit {
        return value.to_owned();
    }
    if limit == 0 {
        return String::new();
    }
    let mut output = String::new();
    let mut used = 0;
    for character in value.chars() {
        let length = character.len_utf16();
        if used + length >= limit {
            break;
        }
        used += length;
        output.push(character);
    }
    output.push('…');
    output
}

fn non_empty(value: String) -> String {
    if value.trim().is_empty() {
        "\u{200b}".into()
    } else {
        value
    }
}

/// Splits arbitrary input without losing long lines or splitting a Unicode scalar.
pub fn split_text(text: &str, limit: usize) -> Vec<String> {
    if limit < 2 {
        return vec![truncate_text(text, limit)];
    }
    let mut pages = Vec::new();
    let mut page = String::new();
    let mut used = 0;
    for character in text.chars() {
        let length = character.len_utf16();
        if used + length > limit {
            pages.push(std::mem::take(&mut page));
            used = 0;
        }
        page.push(character);
        used += length;
    }
    if !page.is_empty() {
        pages.push(page);
    }
    if pages.is_empty() {
        pages.push("None".into());
    }
    pages
}

pub fn description_pages(title: &str, description: &str, color: u32) -> Vec<CreateEmbed> {
    let pages = split_text(description, 4_000);
    let count = pages.len();
    pages
        .into_iter()
        .enumerate()
        .map(|(index, page)| {
            EmbedOptions {
                title: Some(title.to_owned()),
                description: Some(page),
                color: Some(color),
                footer: (count > 1).then(|| format!("Page {} of {count}", index + 1)),
                ..Default::default()
            }
            .build()
        })
        .collect()
}

/// Validates caller-supplied Serenity embeds before an HTTP request.
pub fn validate_embed(embed: &CreateEmbed) -> anyhow::Result<usize> {
    let value = serde_json::to_value(embed)?;
    fn text(value: &serde_json::Value, limit: usize) -> anyhow::Result<usize> {
        let length = value.as_str().map_or(0, |text| text.encode_utf16().count());
        anyhow::ensure!(
            length <= limit,
            "An embed field exceeds Discord's character limit."
        );
        Ok(length)
    }
    let mut total = text(&value["title"], 256)?
        + text(&value["description"], 4_096)?
        + text(&value["footer"]["text"], 2_048)?
        + text(&value["author"]["name"], 256)?;
    if let Some(fields) = value["fields"].as_array() {
        anyhow::ensure!(
            fields.len() <= 25,
            "An embed cannot contain more than 25 fields."
        );
        for field in fields {
            let name = text(&field["name"], 256)?;
            let content = text(&field["value"], 1_024)?;
            anyhow::ensure!(name != 0 && content != 0, "Embed fields cannot be empty.");
            total += name + content;
        }
    }
    anyhow::ensure!(
        total <= 6_000,
        "An embed exceeds Discord's 6,000-character limit."
    );
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_embeds_are_rejected_when_individual_fields_exceed_limits() {
        assert!(validate_embed(&CreateEmbed::new().description("x".repeat(4_097))).is_err());
        assert!(validate_embed(&CreateEmbed::new().field("", "value", false)).is_err());
        assert!(validate_embed(&CreateEmbed::new().description("valid")).is_ok());
    }

    #[test]
    fn splitting_preserves_long_lines_and_every_unicode_character() {
        let input = "😀hello".repeat(500);
        let parts = split_text(&input, 1_024);
        assert_eq!(parts.concat(), input);
        assert!(
            parts
                .iter()
                .all(|part| part.encode_utf16().count() <= 1_024)
        );
    }

    #[test]
    fn truncation_preserves_unicode_and_discord_limits() {
        assert_eq!(truncate_text("😀😀", 3), "😀…");
        assert_eq!(truncate_text("test", 0), "");
        let embed = EmbedOptions {
            title: Some("x".repeat(1_000)),
            description: Some("😀".repeat(5_000)),
            fields: (0..30)
                .map(|_| EmbedField {
                    name: "n".repeat(500),
                    value: "v".repeat(2_000),
                    inline: false,
                })
                .collect(),
            ..Default::default()
        }
        .build();
        let value = serde_json::to_value(embed).expect("embed");
        assert!(
            value["title"]
                .as_str()
                .expect("title")
                .encode_utf16()
                .count()
                <= 256
        );
        assert!(
            value["description"]
                .as_str()
                .expect("description")
                .encode_utf16()
                .count()
                <= 4_096
        );
        assert!(value["fields"].as_array().expect("fields").len() <= 25);
    }
}
