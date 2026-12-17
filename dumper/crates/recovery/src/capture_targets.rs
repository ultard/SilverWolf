use std::collections::HashSet;

use protocol::is_obfuscated_name;

use crate::report::{CaptureTarget, FieldRecovery, MessageRecovery};

use crate::field_names::FieldNames;
use crate::reported_schema::ReportedSchema;

pub fn capture_targets(schema: &ReportedSchema, messages: &[MessageRecovery]) -> Vec<CaptureTarget> {
    let field_names = FieldNames::resolve(messages, |_| None);
    let mut targets: Vec<CaptureTarget> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| !message.is_captured())
        .filter_map(|(index, message)| {
            let cmd_id = message.cmd_id?;
            let unnamed_fields = unnamed_fields(schema, messages, &field_names, index);

            (unnamed_fields > 0).then(|| CaptureTarget {
                message: message.name.clone(),
                cmd_id,
                unnamed_fields,
            })
        })
        .collect();

    targets.sort_by(|left, right| {
        let by_count = right.unnamed_fields.cmp(&left.unnamed_fields);
        by_count.then_with(|| left.message.cmp(&right.message))
    });

    targets
}

fn unnamed_fields(
    schema: &ReportedSchema,
    messages: &[MessageRecovery],
    field_names: &FieldNames,
    root: usize,
) -> usize {
    let mut visited = HashSet::from([root]);
    let mut pending = vec![root];
    let mut count = 0;

    while let Some(message) = pending.pop() {
        let fields = schema.messages[message].fields.iter().zip(&messages[message].fields);

        for (field, recovery) in fields {
            count += usize::from(is_unnamed(recovery, field_names));

            let nested = schema.field_shape(field).nested_messages();
            pending.extend(nested.filter(|&nested| visited.insert(nested)));
        }
    }

    count
}

fn is_unnamed(field: &FieldRecovery, field_names: &FieldNames) -> bool {
    is_obfuscated_name(&field.name) && field.observed.is_none() && !field_names.has_name(field)
}
