//! Tells requests, responses and notifies apart from the client alone. Every response carries a return code, and the
//! obfuscator gives that property one name in all of them, so it is the field name the most commands share. The client
//! declares each request right before its response, so a command without a return code that the next command answers
//! is a request; the others are notifies.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::naming::name_key;
use crate::report::MessageReport;

const RETCODE_KEY: &str = "retcode";
/// The return code is in about half of the commands, and in many more than any other field name.
const MIN_RETCODE_SHARE: usize = 4;
const MIN_RETCODE_LEAD: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandKind {
    Request,
    Response,
    Notify,
}

impl CommandKind {
    /// How proto files name the kind in the comment above a command.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Response => "response",
            Self::Notify => "notify",
        }
    }

    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Request => "CsReq",
            Self::Response => "ScRsp",
            Self::Notify => "Notify",
        }
    }
}

/// The kind of each message, `None` for those without a command id.
pub fn command_kinds(messages: &[MessageReport]) -> Vec<Option<CommandKind>> {
    let commands: Vec<usize> = (0..messages.len())
        .filter(|&index| messages[index].cmd_id.is_some())
        .collect();
    let retcode = retcode_name(messages, &commands);
    let has_retcode = |index: usize| {
        messages[index]
            .fields
            .iter()
            .any(|field| Some(field.name.as_str()) == retcode || name_key(&field.name) == RETCODE_KEY)
    };

    let mut kinds = vec![None; messages.len()];

    for (position, &index) in commands.iter().enumerate() {
        let is_answered = commands.get(position + 1).is_some_and(|&next| has_retcode(next));

        kinds[index] = Some(if has_retcode(index) {
            CommandKind::Response
        } else if is_answered {
            CommandKind::Request
        } else {
            CommandKind::Notify
        });
    }

    kinds
}

fn retcode_name<'a>(messages: &'a [MessageReport], commands: &[usize]) -> Option<&'a str> {
    let mut commands_by_name: HashMap<&str, usize> = HashMap::new();

    for &index in commands {
        let names: HashSet<&str> = messages[index].fields.iter().map(|field| field.name.as_str()).collect();

        for name in names {
            *commands_by_name.entry(name).or_default() += 1;
        }
    }

    let mut counts: Vec<(&str, usize)> = commands_by_name.into_iter().collect();
    counts.sort_unstable_by_key(|&(name, count)| (std::cmp::Reverse(count), name));

    let &(name, count) = counts.first()?;
    let runner_up = counts.get(1).map_or(0, |&(_, count)| count);
    let is_shared = count * MIN_RETCODE_SHARE >= commands.len() && count > runner_up * MIN_RETCODE_LEAD;

    is_shared.then_some(name)
}

#[cfg(test)]
mod tests {
    use super::{CommandKind, command_kinds};
    use crate::report::{FieldReport, MessageReport};

    fn message(cmd_id: Option<u16>, fields: &[&str]) -> MessageReport {
        let fields = fields
            .iter()
            .enumerate()
            .map(|(index, name)| FieldReport {
                number: index as u32 + 1,
                name: (*name).to_owned(),
                client_type: "uint".to_owned(),
                oneof: None,
                encoding: None,
                packed: None,
                offset: None,
                getter: None,
                setter: None,
                reads: Vec::new(),
                writes: Vec::new(),
                value_flows: Vec::new(),
            })
            .collect();

        MessageReport {
            name: "ABCDEFGHIJK".to_owned(),
            cmd_id,
            kind: None,
            fields,
            received_by: Vec::new(),
            constructed_by: Vec::new(),
            class_referenced_by: Vec::new(),
        }
    }

    #[test]
    fn the_shared_field_marks_responses_and_what_they_answer() {
        let messages = [
            message(Some(1), &["AAAAAAAAAAA"]),
            message(None, &["BBBBBBBBBBB"]),
            message(Some(2), &["RRRRRRRRRRR", "CCCCCCCCCCC"]),
            message(Some(3), &["DDDDDDDDDDD"]),
            message(Some(4), &["EEEEEEEEEEE"]),
            message(Some(5), &["FFFFFFFFFFF", "RRRRRRRRRRR"]),
            message(Some(6), &["GGGGGGGGGGG"]),
            message(Some(7), &["RRRRRRRRRRR"]),
        ];

        assert_eq!(
            command_kinds(&messages),
            [
                Some(CommandKind::Request),
                None,
                Some(CommandKind::Response),
                Some(CommandKind::Notify),
                Some(CommandKind::Request),
                Some(CommandKind::Response),
                Some(CommandKind::Request),
                Some(CommandKind::Response),
            ]
        );
    }

    #[test]
    fn a_readable_retcode_counts_without_the_shared_name() {
        let messages = [message(Some(1), &["AAAAAAAAAAA"]), message(Some(2), &["Retcode"])];

        assert_eq!(
            command_kinds(&messages),
            [Some(CommandKind::Request), Some(CommandKind::Response)]
        );
    }
}
