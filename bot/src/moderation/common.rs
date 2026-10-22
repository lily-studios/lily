use serenity::{
    client::Context,
    model::{
        guild::{Member, Role},
        id::{GuildId, RoleId},
    },
};

fn highest_role<'a>(
    roles: &'a std::collections::HashMap<RoleId, Role>,
    member: &Member,
) -> anyhow::Result<Option<&'a Role>> {
    let mut highest = None;
    for id in &member.roles {
        let role = roles
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Role information is unavailable; please retry."))?;
        if highest.is_none_or(|current| role > current) {
            highest = Some(role);
        }
    }
    Ok(highest)
}

/// Enforces Discord hierarchy, including equal-position role ID ordering.
pub fn ensure_member_hierarchy(
    ctx: &Context,
    guild_id: GuildId,
    actor: &Member,
    target: &Member,
) -> anyhow::Result<()> {
    let guild = ctx
        .cache
        .guild(guild_id)
        .ok_or_else(|| anyhow::anyhow!("Server information is unavailable; please retry."))?;
    anyhow::ensure!(
        actor.guild_id == guild_id && target.guild_id == guild_id,
        "Member belongs to another server."
    );
    anyhow::ensure!(
        actor.user.id != target.user.id,
        "You cannot perform this action on yourself."
    );
    anyhow::ensure!(
        target.user.id != guild.owner_id,
        "The server owner cannot be moderated."
    );
    if actor.user.id == guild.owner_id {
        return Ok(());
    }
    let actor_role = highest_role(&guild.roles, actor)?;
    let target_role = highest_role(&guild.roles, target)?;
    anyhow::ensure!(
        actor_role.is_some() && actor_role > target_role,
        "The target's role is equal to or higher than yours."
    );
    Ok(())
}

pub fn ensure_role_hierarchy(
    ctx: &Context,
    guild_id: GuildId,
    actor: &Member,
    role_id: RoleId,
) -> anyhow::Result<()> {
    let guild = ctx
        .cache
        .guild(guild_id)
        .ok_or_else(|| anyhow::anyhow!("Server information is unavailable."))?;
    let role = guild
        .roles
        .get(&role_id)
        .ok_or_else(|| anyhow::anyhow!("Role not found."))?;
    anyhow::ensure!(
        !role.managed && role_id.get() != guild_id.get(),
        "Managed roles and the everyone role cannot be changed."
    );
    if actor.user.id == guild.owner_id {
        return Ok(());
    }
    anyhow::ensure!(
        highest_role(&guild.roles, actor)?.is_some_and(|highest| highest > role),
        "You cannot change a role equal to or above your highest role."
    );
    Ok(())
}
