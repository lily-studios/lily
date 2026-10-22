//! Strongly typed slash-command option extraction.

use serenity::model::{
    application::{CommandDataOption, CommandDataOptionValue},
    id::{ChannelId, RoleId, UserId},
};

#[must_use]
pub fn subcommand(options: &[CommandDataOption]) -> Option<(&str, &[CommandDataOption])> {
    let option = options.iter().find(|option| {
        matches!(
            option.value,
            CommandDataOptionValue::SubCommand(_) | CommandDataOptionValue::SubCommandGroup(_)
        )
    })?;
    match &option.value {
        CommandDataOptionValue::SubCommand(values) => Some((&option.name, values)),
        CommandDataOptionValue::SubCommandGroup(values) => subcommand(values),
        _ => None,
    }
}

#[must_use]
pub fn option<'a>(
    options: &'a [CommandDataOption],
    name: &str,
) -> Option<&'a CommandDataOptionValue> {
    options
        .iter()
        .find(|option| option.name == name)
        .map(|option| &option.value)
}

#[must_use]
pub fn string(options: &[CommandDataOption], name: &str) -> Option<String> {
    match option(options, name)? {
        CommandDataOptionValue::String(value) => Some(value.clone()),
        _ => None,
    }
}

#[must_use]
pub fn integer(options: &[CommandDataOption], name: &str) -> Option<i64> {
    match option(options, name)? {
        CommandDataOptionValue::Integer(value) => Some(*value),
        _ => None,
    }
}

#[must_use]
pub fn boolean(options: &[CommandDataOption], name: &str) -> Option<bool> {
    match option(options, name)? {
        CommandDataOptionValue::Boolean(value) => Some(*value),
        _ => None,
    }
}

#[must_use]
pub fn user_id(options: &[CommandDataOption], name: &str) -> Option<UserId> {
    match option(options, name)? {
        CommandDataOptionValue::User(value) => Some(*value),
        _ => None,
    }
}

#[must_use]
pub fn role_id(options: &[CommandDataOption], name: &str) -> Option<RoleId> {
    match option(options, name)? {
        CommandDataOptionValue::Role(value) => Some(*value),
        _ => None,
    }
}

#[must_use]
pub fn channel_id(options: &[CommandDataOption], name: &str) -> Option<ChannelId> {
    match option(options, name)? {
        CommandDataOptionValue::Channel(value) => Some(*value),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_groups_and_mismatched_option_types_are_handled() {
        let options: Vec<CommandDataOption> = serde_json::from_str(
            r#"[
            {"name":"group","type":2,"options":[{"name":"add","type":1,"options":[
                {"name":"amount","type":4,"value":42},
                {"name":"user","type":6,"value":"123"}
            ]}]}
        ]"#,
        )
        .expect("Discord command options");
        let (name, values) = subcommand(&options).expect("nested subcommand");
        assert_eq!(name, "add");
        assert_eq!(integer(values, "amount"), Some(42));
        assert_eq!(user_id(values, "user").expect("user").get(), 123);
        assert!(string(values, "amount").is_none());
        assert!(subcommand(&[]).is_none());
    }
}
