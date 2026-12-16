//! The name each obfuscated field gets. The obfuscator renames a field name the same way in every message, so all fields
//! with one obfuscated name get one readable name, chosen from the evidence of all of them.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use protocol::is_obfuscated_name;

use crate::report::{FieldRecovery, MessageRecovery, NameSuggestion, SuggestionSource};
use protocol::client_type::ClientType;
use protocol::naming::{REPEATED_SUFFIX, name_key};

const VALUE_FLOW_APPLY_SCORE: f64 = 0.5;
const CALL_FLOW_APPLY_SCORE: f64 = 0.5;
pub const REFERENCE_APPLY_SCORE: f64 = 0.75;

type Candidate<'a> = (&'a FieldRecovery, &'a NameSuggestion);

pub struct FieldNames<'a> {
    by_obfuscated_name: HashMap<&'a str, Candidate<'a>>,
}

struct Support<'a> {
    fields: usize,
    best: Candidate<'a>,
}

impl<'a> FieldNames<'a> {
    pub fn resolve(messages: &'a [MessageRecovery]) -> Self {
        let mut support_by_obfuscated_name: HashMap<&str, BTreeMap<String, Support>> = HashMap::new();
        let obfuscated_fields = messages
            .iter()
            .flat_map(|message| &message.fields)
            .filter(|field| is_obfuscated_name(&field.name));

        for field in obfuscated_fields {
            let support = support_by_obfuscated_name.entry(&field.name).or_default();
            add_support(support, field);
        }

        let by_obfuscated_name = support_by_obfuscated_name
            .into_iter()
            .filter_map(|(name, support)| best_supported(support).map(|candidate| (name, candidate)))
            .collect();

        Self { by_obfuscated_name }
    }

    pub fn suggestion(&self, field: &FieldRecovery) -> Option<NameSuggestion> {
        let &(chosen_field, suggestion) = self.by_obfuscated_name.get(field.name.as_str())?;

        Some(NameSuggestion {
            name: fitted_name(&suggestion.name, is_repeated(chosen_field), is_repeated(field)),
            ..suggestion.clone()
        })
    }

    pub fn has_name(&self, field: &FieldRecovery) -> bool {
        self.by_obfuscated_name.contains_key(field.name.as_str())
    }
}

fn add_support<'a>(support: &mut BTreeMap<String, Support<'a>>, field: &'a FieldRecovery) {
    let mut counted_names = HashSet::new();
    let strong_suggestions = field
        .suggestions
        .iter()
        .filter(|suggestion| is_strong_enough(suggestion));

    for suggestion in strong_suggestions {
        let name = &suggestion.name;
        let key = name_key(name.strip_suffix(REPEATED_SUFFIX).unwrap_or(name));
        let is_new_field = counted_names.insert(key.clone());
        let entry = support.entry(key).or_insert(Support {
            fields: 0,
            best: (field, suggestion),
        });

        entry.fields += usize::from(is_new_field);

        if by_trust(suggestion, entry.best.1).is_gt() {
            entry.best = (field, suggestion);
        }
    }
}

fn best_supported(support: BTreeMap<String, Support>) -> Option<Candidate> {
    let (_, chosen) = support.into_iter().max_by(|left, right| {
        let by_source = trust(left.1.best.1.source).cmp(&trust(right.1.best.1.source));
        let by_fields = left.1.fields.cmp(&right.1.fields);
        let by_score = left.1.best.1.score.total_cmp(&right.1.best.1.score);
        let by_directness = is_direct(left.1.best.1.source).cmp(&is_direct(right.1.best.1.source));

        by_source
            .then(by_fields)
            .then(by_score)
            .then(by_directness)
            .then_with(|| right.0.cmp(&left.0))
    })?;

    Some(chosen.best)
}

fn by_trust(left: &NameSuggestion, right: &NameSuggestion) -> Ordering {
    let by_source = trust(left.source).cmp(&trust(right.source));

    by_source.then(left.score.total_cmp(&right.score))
}

fn trust(source: SuggestionSource) -> u8 {
    match source {
        SuggestionSource::Reference => 2,
        SuggestionSource::ValueFlow | SuggestionSource::CallFlow => 1,
        SuggestionSource::ExcelIdColumn
        | SuggestionSource::SharedValues
        | SuggestionSource::RowLookup
        | SuggestionSource::FieldType
        | SuggestionSource::NamedFieldType
        | SuggestionSource::ClientCode
        | SuggestionSource::FlowClass => 0,
    }
}

fn is_direct(source: SuggestionSource) -> bool {
    source != SuggestionSource::CallFlow
}

fn fitted_name(name: &str, is_chosen_repeated: bool, is_repeated: bool) -> String {
    match (is_chosen_repeated, is_repeated) {
        (false, true) if !name.ends_with(REPEATED_SUFFIX) => format!("{name}{REPEATED_SUFFIX}"),
        (true, false) => name.strip_suffix(REPEATED_SUFFIX).unwrap_or(name).to_owned(),
        _ => name.to_owned(),
    }
}

fn is_repeated(field: &FieldRecovery) -> bool {
    matches!(ClientType::parse(&field.client_type), ClientType::Repeated(_))
}

/// Shared values stay a comment at any score: positions, ranks and counts share small value sets by chance, and the
/// source checks find them wrong on most known names. Excel id columns stay a comment too: against the names references
/// give, the ones applied were wrong almost as often as right, at every score.
pub fn is_strong_enough(suggestion: &NameSuggestion) -> bool {
    match suggestion.source {
        SuggestionSource::ValueFlow => suggestion.score >= VALUE_FLOW_APPLY_SCORE,
        SuggestionSource::CallFlow => suggestion.score >= CALL_FLOW_APPLY_SCORE,
        SuggestionSource::Reference => suggestion.score >= REFERENCE_APPLY_SCORE,
        SuggestionSource::ExcelIdColumn
        | SuggestionSource::SharedValues
        | SuggestionSource::RowLookup
        | SuggestionSource::FieldType
        | SuggestionSource::NamedFieldType
        | SuggestionSource::ClientCode
        | SuggestionSource::FlowClass => false,
    }
}
