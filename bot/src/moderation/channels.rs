//! Channel moderation actions.

use serenity::{
    builder::{CreateChannel, EditChannel},
    client::Context,
    model::{
        channel::{Channel, PermissionOverwrite, PermissionOverwriteType},
        id::ChannelId,
        permissions::Permissions,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelPermissionAction {
    Lock,
    Unlock,
    Hide,
    Unhide,
}

pub struct ChannelControlManager;

impl ChannelControlManager {
    pub async fn permission_action(
        ctx: &Context,
        channel_id: ChannelId,
        action: ChannelPermissionAction,
        reason: Option<&str>,
    ) -> anyhow::Result<bool> {
        let channel = channel_id.to_channel(&ctx.http).await?;
        let Channel::Guild(channel) = channel else {
            return Ok(false);
        };
        let everyone = serenity::model::id::RoleId::new(channel.guild_id.get());
        let mut overwrite = channel
            .permission_overwrites
            .iter()
            .find(|overwrite| overwrite.kind == PermissionOverwriteType::Role(everyone))
            .cloned()
            .unwrap_or(PermissionOverwrite {
                allow: Permissions::empty(),
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Role(everyone),
            });

        match action {
            ChannelPermissionAction::Lock => {
                overwrite.allow.remove(Permissions::SEND_MESSAGES);
                overwrite.deny.insert(Permissions::SEND_MESSAGES);
            }
            ChannelPermissionAction::Unlock => {
                overwrite.allow.remove(Permissions::SEND_MESSAGES);
                overwrite.deny.remove(Permissions::SEND_MESSAGES);
            }
            ChannelPermissionAction::Hide => {
                overwrite.allow.remove(Permissions::VIEW_CHANNEL);
                overwrite.deny.insert(Permissions::VIEW_CHANNEL);
            }
            ChannelPermissionAction::Unhide => {
                overwrite.allow.remove(Permissions::VIEW_CHANNEL);
                overwrite.deny.remove(Permissions::VIEW_CHANNEL);
            }
        }

        channel_id.create_permission(&ctx.http, overwrite).await?;
        if let Some(reason) = reason {
            tracing::info!(%channel_id, %reason, ?action, "channel permission action");
        }
        Ok(true)
    }

    pub async fn slowmode(
        ctx: &Context,
        channel_id: ChannelId,
        seconds: i64,
        reason: Option<&str>,
    ) -> anyhow::Result<bool> {
        anyhow::ensure!(
            (0..=21_600).contains(&seconds),
            "Slowmode must be between 0 and 21,600 seconds."
        );
        let seconds = u16::try_from(seconds)?;
        let mut builder = EditChannel::new().rate_limit_per_user(seconds);
        if let Some(reason) = reason {
            builder = builder.audit_log_reason(reason);
        }
        channel_id.edit(&ctx.http, builder).await?;
        Ok(true)
    }

    pub async fn rename(
        ctx: &Context,
        channel_id: ChannelId,
        name: &str,
        reason: Option<&str>,
    ) -> anyhow::Result<bool> {
        let name = crate::utils::validation::non_empty_text(name, "Channel name", 100)?;
        let mut builder = EditChannel::new().name(name);
        if let Some(reason) = reason {
            builder = builder.audit_log_reason(reason);
        }
        channel_id.edit(&ctx.http, builder).await?;
        Ok(true)
    }

    pub async fn clone(
        ctx: &Context,
        channel_id: ChannelId,
        reason: Option<&str>,
    ) -> anyhow::Result<Option<ChannelId>> {
        let channel = channel_id.to_channel(&ctx.http).await?;
        let Channel::Guild(channel) = channel else {
            return Ok(None);
        };
        let mut builder = CreateChannel::new(&channel.name)
            .kind(channel.kind)
            .position(channel.position)
            .permissions(channel.permission_overwrites.clone());
        if let Some(parent_id) = channel.parent_id {
            builder = builder.category(parent_id);
        }
        if let Some(topic) = channel.topic.clone() {
            builder = builder.topic(topic);
        }
        if let Some(bitrate) = channel.bitrate {
            builder = builder.bitrate(bitrate);
        }
        if let Some(user_limit) = channel.user_limit {
            builder = builder.user_limit(user_limit);
        }
        if let Some(slowmode) = channel.rate_limit_per_user {
            builder = builder.rate_limit_per_user(slowmode);
        }
        if channel.nsfw {
            builder = builder.nsfw(true);
        }
        if let Some(reason) = reason {
            builder = builder.audit_log_reason(reason);
        }
        let cloned = channel.guild_id.create_channel(&ctx.http, builder).await?;
        Ok(Some(cloned.id))
    }
}
