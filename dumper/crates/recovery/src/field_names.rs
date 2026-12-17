//! The name each obfuscated field gets. The obfuscator renames a field name the same way in every message and gives
//! every name its own obfuscated name, so readable and obfuscated names pair one to one: all fields with one obfuscated
//! name get one readable name, chosen from the evidence of all of them, and no two obfuscated names get the same one.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use protocol::is_obfuscated_name;

use crate::report::{FieldRecovery, MessageRecovery, NameSuggestion, SuggestionSource};
use protocol::client_type::ClientType;
use protocol::naming::{REPEATED_SUFFIX, name_key};

const VALUE_FLOW_APPLY_SCORE: f64 = 0.5;
const CALL_FLOW_APPLY_SCORE: f64 = 0.5;
pub const REFERENCE_APPLY_SCORE: f64 = 0.75;

pub struct FieldNames<'a> {
    by_obfuscated_name: HashMap<&'a str, Claim>,
}

/// One readable name wanted for one obfuscated name: how many of its fields back it, and the most trusted suggestion.
#[derive(Clone)]
struct Claim {
    key: String,
    fields: usize,
    best: NameSuggestion,
    is_best_repeated: bool,
}

impl<'a> FieldNames<'a> {
    /// `type_name` names a field after its type; it is the last resort, used for an obfuscated name only when every
    /// field with that name gets the same type name.
    pub fn resolve(
        messages: &'a [MessageRecovery],
        type_name: impl Fn(&FieldRecovery) -> Option<NameSuggestion>,
    ) -> Self {
        let mut fields_by_obfuscated_name: BTreeMap<&str, Vec<&FieldRecovery>> = BTreeMap::new();
        let mut taken: HashSet<String> = HashSet::new();

        for field in messages.iter().flat_map(|message| &message.fields) {
            if is_obfuscated_name(&field.name) {
                fields_by_obfuscated_name.entry(&field.name).or_default().push(field);
            } else {
                taken.insert(key_of(&field.name));
            }
        }

        let strong: BTreeMap<&str, Vec<Claim>> = fields_by_obfuscated_name
            .iter()
            .map(|(&name, fields)| (name, strong_claims(fields)))
            .collect();
        let mut by_obfuscated_name = assign(&strong, &mut taken);

        let by_type: BTreeMap<&str, Vec<Claim>> = fields_by_obfuscated_name
            .iter()
            .filter(|(name, _)| !by_obfuscated_name.contains_key(*name))
            .filter_map(|(&name, fields)| Some((name, vec![type_claim(fields, &type_name)?])))
            .collect();
        by_obfuscated_name.extend(assign(&by_type, &mut taken));

        Self { by_obfuscated_name }
    }

    pub fn suggestion(&self, field: &FieldRecovery) -> Option<NameSuggestion> {
        let claim = self.by_obfuscated_name.get(field.name.as_str())?;

        Some(NameSuggestion {
            name: fitted_name(&claim.best.name, claim.is_best_repeated, is_repeated(field)),
            ..claim.best.clone()
        })
    }

    pub fn has_name(&self, field: &FieldRecovery) -> bool {
        self.by_obfuscated_name.contains_key(field.name.as_str())
    }
}

fn assign<'a>(
    claims_by_obfuscated_name: &BTreeMap<&'a str, Vec<Claim>>,
    taken: &mut HashSet<String>,
) -> HashMap<&'a str, Claim> {
    let mut assigned: HashMap<&str, Claim> = HashMap::new();

    loop {
        let mut asks: BTreeMap<&str, Vec<(&'a str, &Claim)>> = BTreeMap::new();

        for (&obfuscated_name, claims) in claims_by_obfuscated_name {
            if assigned.contains_key(obfuscated_name) {
                continue;
            }

            if let Some(claim) = claims.iter().find(|claim| !taken.contains(&claim.key)) {
                asks.entry(&claim.key).or_default().push((obfuscated_name, claim));
            }
        }

        if asks.is_empty() {
            return assigned;
        }

        for (key, mut claims) in asks {
            taken.insert(key.to_owned());
            claims.sort_by(|(_, left), (_, right)| strength(right, left));

            let winner = match claims.as_slice() {
                [only] => Some(only),
                [first, second, ..] if is_clearly_stronger(first.1, second.1) => Some(first),
                _ => None,
            };

            if let Some(&(obfuscated_name, claim)) = winner {
                assigned.insert(obfuscated_name, claim.clone());
            }
        }
    }
}

fn strong_claims(fields: &[&FieldRecovery]) -> Vec<Claim> {
    let mut claims: BTreeMap<String, Claim> = BTreeMap::new();

    for field in fields {
        let mut counted_keys = HashSet::new();
        let strong_suggestions = field
            .suggestions
            .iter()
            .filter(|suggestion| is_strong_enough(suggestion));

        for suggestion in strong_suggestions {
            let key = key_of(&suggestion.name);
            let is_new_field = counted_keys.insert(key.clone());
            let claim = claims.entry(key.clone()).or_insert_with(|| Claim {
                key,
                fields: 0,
                best: suggestion.clone(),
                is_best_repeated: is_repeated(field),
            });

            claim.fields += usize::from(is_new_field);

            if by_trust(suggestion, &claim.best).is_gt() {
                claim.best = suggestion.clone();
                claim.is_best_repeated = is_repeated(field);
            }
        }
    }

    let mut claims: Vec<Claim> = claims.into_values().collect();
    claims.sort_by(|left, right| strength(right, left));
    claims
}

fn type_claim(
    fields: &[&FieldRecovery],
    type_name: impl Fn(&FieldRecovery) -> Option<NameSuggestion>,
) -> Option<Claim> {
    let (first, rest) = fields.split_first()?;
    let best = type_name(first)?;
    let key = key_of(&best.name);

    for field in rest {
        if key_of(&type_name(field)?.name) != key {
            return None;
        }
    }

    Some(Claim {
        key,
        fields: fields.len(),
        best,
        is_best_repeated: is_repeated(first),
    })
}

fn strength(left: &Claim, right: &Claim) -> Ordering {
    let by_source = trust(left.best.source).cmp(&trust(right.best.source));
    let by_fields = left.fields.cmp(&right.fields);
    let by_score = left.best.score.total_cmp(&right.best.score);
    let by_directness = is_direct(left.best.source).cmp(&is_direct(right.best.source));

    by_source
        .then(by_fields)
        .then(by_score)
        .then(by_directness)
        .then_with(|| right.key.cmp(&left.key))
}

/// A more trusted source settles a contest; within one source the stronger claim needs more fields behind it and a
/// score at least as high.
fn is_clearly_stronger(stronger: &Claim, weaker: &Claim) -> bool {
    match trust(stronger.best.source).cmp(&trust(weaker.best.source)) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => stronger.fields > weaker.fields && stronger.best.score >= weaker.best.score,
    }
}

fn key_of(name: &str) -> String {
    name_key(name.strip_suffix(REPEATED_SUFFIX).unwrap_or(name))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, client_type: &str, suggestions: &[(&str, SuggestionSource, f64)]) -> FieldRecovery {
        FieldRecovery {
            number: 1,
            name: name.to_owned(),
            client_type: client_type.to_owned(),
            oneof: None,
            encoding: None,
            packed: None,
            observed: None,
            suggestions: suggestions
                .iter()
                .map(|&(name, source, score)| NameSuggestion {
                    name: name.to_owned(),
                    score,
                    source,
                    evidence: String::new(),
                })
                .collect(),
        }
    }

    fn message(fields: Vec<FieldRecovery>) -> MessageRecovery {
        MessageRecovery {
            name: "AAAAAAAAAAA".to_owned(),
            cmd_id: None,
            kind: None,
            sent: 0,
            received: 0,
            suggestions: Vec::new(),
            fields,
        }
    }

    fn name_of(names: &FieldNames, field: &FieldRecovery) -> Option<String> {
        names.suggestion(field).map(|suggestion| suggestion.name)
    }

    #[test]
    fn a_name_goes_to_the_clearly_strongest_obfuscated_name_only() {
        let flow = SuggestionSource::ValueFlow;
        let messages = vec![
            message(vec![field("PLIDNBMCIJH", "uint", &[("user_id", flow, 0.75)])]),
            message(vec![field("PLIDNBMCIJH", "uint", &[("user_id", flow, 0.75)])]),
            message(vec![field(
                "HCJCIAGKHHL",
                "uint",
                &[("user_id", flow, 0.5), ("target_uid", flow, 0.5)],
            )]),
        ];
        let names = FieldNames::resolve(&messages, |_| None);

        assert_eq!(name_of(&names, &messages[0].fields[0]).as_deref(), Some("user_id"));
        assert_eq!(name_of(&names, &messages[2].fields[0]).as_deref(), Some("target_uid"));
    }

    #[test]
    fn a_tied_name_goes_to_nobody() {
        let flow = SuggestionSource::CallFlow;
        let messages = vec![message(vec![
            field("EJPHNNPLCJI", "uint", &[("user_id", flow, 0.75)]),
            field("JNBIALMKFCL", "uint", &[("user_id", flow, 0.75)]),
        ])];
        let names = FieldNames::resolve(&messages, |_| None);

        assert!(!names.has_name(&messages[0].fields[0]));
        assert!(!names.has_name(&messages[0].fields[1]));
    }

    #[test]
    fn a_readable_field_name_is_never_given_again() {
        let messages = vec![message(vec![
            field("uid", "uint", &[]),
            field("LJMNNBMALLL", "uint", &[("uid", SuggestionSource::Reference, 0.9)]),
        ])];
        let names = FieldNames::resolve(&messages, |_| None);

        assert!(!names.has_name(&messages[0].fields[1]));
    }

    #[test]
    fn a_type_name_needs_every_field_to_agree() {
        let messages = vec![
            message(vec![field("KJPFENPNFBP", "ItemList", &[])]),
            message(vec![field("KJPFENPNFBP", "RepeatedField<ItemCost>", &[])]),
            message(vec![field("DKCFMFPKANO", "ItemList", &[])]),
        ];
        let type_name = |field: &FieldRecovery| {
            Some(NameSuggestion {
                name: if field.client_type == "ItemList" {
                    "item_list"
                } else {
                    "item_cost_list"
                }
                .to_owned(),
                score: 0.0,
                source: SuggestionSource::FieldType,
                evidence: String::new(),
            })
        };
        let names = FieldNames::resolve(&messages, type_name);

        assert!(!names.has_name(&messages[0].fields[0]));
        assert_eq!(name_of(&names, &messages[2].fields[0]).as_deref(), Some("item_list"));
    }
}
