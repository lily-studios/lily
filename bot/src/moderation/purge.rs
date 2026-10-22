//! Filtered message purge implementation.

use serenity::{
    builder::GetMessages,
    client::Context,
    model::{
        channel::Message,
        id::{ChannelId, MessageId, UserId},
    },
};

#[derive(Clone, Debug, Default)]
pub struct PurgeOptions {
    pub amount: usize,
    pub target_user_id: Option<UserId>,
    pub contains_text: Option<String>,
    pub include_bots: bool,
    pub include_attachments: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PurgeResult {
    pub requested_amount: usize,
    pub scanned_messages: usize,
    pub deleted_messages: usize,
}

pub struct MessagePurgeManager;

impl MessagePurgeManager {
    pub async fn execute(
        ctx: &Context,
        channel_id: ChannelId,
        options: PurgeOptions,
    ) -> anyhow::Result<PurgeResult> {
        anyhow::ensure!(
            (1..=1_000).contains(&options.amount),
            "Purge amount must be between 1 and 1,000 messages."
        );
        let requested_amount = options.amount;
        let contains_text = options.contains_text.as_deref().map(str::to_lowercase);

        let mut fetched_messages = Vec::with_capacity(requested_amount);
        let mut before: Option<MessageId> = None;

        while fetched_messages.len() < requested_amount {
            let remaining = requested_amount - fetched_messages.len();

            let mut request = GetMessages::new().limit(u8::try_from(remaining.min(100))?);

            if let Some(message_id) = before {
                request = request.before(message_id);
            }

            let batch = channel_id.messages(&ctx.http, request).await?;

            if batch.is_empty() {
                break;
            }

            let batch_len = batch.len();

            before = batch.last().map(|message| message.id);

            fetched_messages.extend(batch);

            if fetched_messages.len() >= requested_amount {
                fetched_messages.truncate(requested_amount);
                break;
            }

            if batch_len < remaining.min(100) {
                break;
            }
        }

        let scanned_messages = fetched_messages.len();

        let fourteen_days_ago = crate::utils::now_ms() - 14 * 24 * 60 * 60 * 1_000 + 5 * 60 * 1_000;

        let deletable = fetched_messages
            .into_iter()
            .filter(|message| message.timestamp.unix_timestamp() * 1_000 >= fourteen_days_ago)
            .filter(|message| message_matches(message, &options, contains_text.as_deref()))
            .collect::<Vec<_>>();

        let mut deleted_messages = 0usize;

        for chunk in deletable.chunks(100) {
            if chunk.is_empty() {
                continue;
            }

            let ids = chunk.iter().map(|message| message.id).collect::<Vec<_>>();

            let bulk_result = if ids.len() == 1 {
                channel_id.delete_message(&ctx.http, ids[0]).await
            } else {
                channel_id.delete_messages(&ctx.http, &ids).await
            };

            if bulk_result.is_ok() {
                deleted_messages += ids.len();
                continue;
            }
            if ids.len() == 1 {
                continue;
            }
            if let Err(serenity::Error::Http(serenity::http::HttpError::UnsuccessfulRequest(
                ref response,
            ))) = bulk_result
                && matches!(response.error.code, 50001 | 50013 | 10003)
            {
                return Err(bulk_result
                    .err()
                    .ok_or_else(|| anyhow::anyhow!("Purge request failed."))?
                    .into());
            }

            for id in ids {
                if channel_id.delete_message(&ctx.http, id).await.is_ok() {
                    deleted_messages += 1;
                }
            }
        }

        Ok(PurgeResult {
            requested_amount,
            scanned_messages,
            deleted_messages,
        })
    }
}

fn message_matches(message: &Message, options: &PurgeOptions, contains_text: Option<&str>) -> bool {
    let wrong_user = match options.target_user_id {
        Some(user_id) => message.author.id != user_id,
        None => false,
    };

    if wrong_user {
        return false;
    }

    if let Some(contains) = contains_text
        && !message.content.to_lowercase().contains(contains)
    {
        return false;
    }

    // Preserve the TypeScript implementation's filter semantics:
    // when enabled, these options select bot/attachment messages
    // rather than merely permitting them.

    if options.include_bots && !message.author.bot {
        return false;
    }

    if options.include_attachments && message.attachments.is_empty() {
        return false;
    }

    true
}
