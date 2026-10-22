//! Bounded bulk role changes with explicit executor authority.

use super::common::{ensure_member_hierarchy, ensure_role_hierarchy};
use serenity::{
    client::Context,
    model::{
        id::{GuildId, RoleId, UserId},
        permissions::Permissions,
    },
};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoleChangeAction {
    Add,
    Remove,
    Toggle,
}

#[derive(Clone, Debug)]
pub struct RoleChangeRequest {
    pub executor_id: UserId,
    pub member_ids: Vec<UserId>,
    pub role_ids: Vec<RoleId>,
    pub action: RoleChangeAction,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct RoleChangeResult {
    pub requested_members: usize,
    pub processed_members: usize,
    pub roles_affected: usize,
    pub successful: usize,
    pub failed: usize,
}

pub struct RoleChangeManager;
impl RoleChangeManager {
    pub async fn execute(
        ctx: &Context,
        guild_id: GuildId,
        request: RoleChangeRequest,
    ) -> anyhow::Result<RoleChangeResult> {
        anyhow::ensure!(
            (1..=100).contains(&request.member_ids.len())
                && (1..=25).contains(&request.role_ids.len()),
            "Select 1–100 members and 1–25 roles."
        );
        let reason = request
            .reason
            .as_deref()
            .map(crate::utils::validation::reason)
            .transpose()?;
        let bot_id = ctx.cache.current_user().id;
        let (bot, actor) = tokio::try_join!(
            guild_id.member(&ctx.http, bot_id),
            guild_id.member(&ctx.http, request.executor_id)
        )?;
        {
            let guild = ctx
                .cache
                .guild(guild_id)
                .ok_or_else(|| anyhow::anyhow!("Server information unavailable."))?;
            anyhow::ensure!(
                guild
                    .member_permissions(&actor)
                    .contains(Permissions::MANAGE_ROLES),
                "Executor requires Manage Roles permission."
            );
            anyhow::ensure!(
                guild
                    .member_permissions(&bot)
                    .contains(Permissions::MANAGE_ROLES),
                "Bot requires Manage Roles permission."
            );
        }
        let roles: HashSet<_> = request.role_ids.into_iter().collect();
        for role in &roles {
            ensure_role_hierarchy(ctx, guild_id, &actor, *role)?;
            ensure_role_hierarchy(ctx, guild_id, &bot, *role)?;
        }
        let members: HashSet<_> = request.member_ids.into_iter().collect();
        let mut result = RoleChangeResult {
            requested_members: members.len(),
            roles_affected: roles.len(),
            ..Default::default()
        };
        for member_id in members {
            let member = match guild_id.member(&ctx.http, member_id).await {
                Ok(member) => member,
                Err(error) => {
                    tracing::warn!(?error, %member_id, "Bulk role target could not be loaded");
                    result.failed += roles.len();
                    continue;
                }
            };
            if ensure_member_hierarchy(ctx, guild_id, &actor, &member).is_err()
                || ensure_member_hierarchy(ctx, guild_id, &bot, &member).is_err()
            {
                result.failed += roles.len();
                continue;
            }
            result.processed_members += 1;
            for role in &roles {
                let remove = match request.action {
                    RoleChangeAction::Remove => true,
                    RoleChangeAction::Add => false,
                    RoleChangeAction::Toggle => member.roles.contains(role),
                };
                let operation = if remove {
                    ctx.http
                        .remove_member_role(guild_id, member_id, *role, reason)
                        .await
                } else {
                    ctx.http
                        .add_member_role(guild_id, member_id, *role, reason)
                        .await
                };
                match operation {
                    Ok(()) => result.successful += 1,
                    Err(error) => {
                        tracing::warn!(?error, %member_id, %role, "Bulk role mutation failed");
                        result.failed += 1;
                    }
                }
            }
        }
        Ok(result)
    }
}
