use std::collections::{BTreeMap, HashMap};

use protocol::is_obfuscated_name;

use crate::report::{MessageRecovery, NameSuggestion, SourceCheck, SuggestionSource};
use protocol::naming::name_key;

use crate::field_names::is_strong_enough;
use crate::reported_schema::ReportedSchema;

type BestSuggestions<'a> = HashMap<(&'a str, SuggestionSource), &'a NameSuggestion>;

pub fn known_names<'a>(schema: &ReportedSchema<'a>) -> HashMap<&'a str, &'a str> {
    schema
        .messages
        .iter()
        .flat_map(|message| &message.fields)
        .filter(|field| !is_obfuscated_name(&field.name))
        .map(|field| (field.name.as_str(), field.name.as_str()))
        .collect()
}

pub fn source_checks(
    schema: &ReportedSchema,
    messages: &[MessageRecovery],
    known_names: &HashMap<&str, &str>,
    known_from: Option<SuggestionSource>,
) -> Vec<SourceCheck> {
    let mut checks: BTreeMap<SuggestionSource, SourceCheck> = BTreeMap::new();

    for ((client_name, source), suggestion) in best_suggestions(schema, messages, known_names, known_from) {
        let check = checks.entry(source).or_insert(SourceCheck {
            source,
            names_checked: 0,
            exact: 0,
            related: 0,
            applied: 0,
            applied_exact: 0,
        });
        let known_key = name_key(known_names[client_name]);
        let suggestion_key = name_key(&suggestion.name);
        let is_exact = suggestion_key == known_key;
        let is_related = known_key.ends_with(&suggestion_key) || suggestion_key.ends_with(&known_key);
        let is_applied = is_strong_enough(suggestion);

        check.names_checked += 1;
        check.exact += usize::from(is_exact);
        check.related += usize::from(!is_exact && is_related);
        check.applied += usize::from(is_applied);
        check.applied_exact += usize::from(is_applied && is_exact);
    }

    checks.into_values().collect()
}

fn best_suggestions<'a>(
    schema: &ReportedSchema<'a>,
    messages: &'a [MessageRecovery],
    known_names: &HashMap<&str, &str>,
    known_from: Option<SuggestionSource>,
) -> BestSuggestions<'a> {
    let mut best: BestSuggestions = HashMap::new();
    let known_fields = schema
        .messages
        .iter()
        .zip(messages)
        .flat_map(|(report, recovery)| report.fields.iter().zip(&recovery.fields))
        .filter(|(report, _)| known_names.contains_key(report.name.as_str()));

    for (report, recovery) in known_fields {
        let suggestions = recovery
            .suggestions
            .iter()
            .filter(|suggestion| Some(suggestion.source) != known_from);

        for suggestion in suggestions {
            let slot = best
                .entry((report.name.as_str(), suggestion.source))
                .or_insert(suggestion);

            if suggestion.score > slot.score {
                *slot = suggestion;
            }
        }
    }

    best
}
