use std::collections::{BTreeMap, BTreeSet, HashMap};

use protocol::is_obfuscated_name;

use crate::report::{NameSuggestion, SuggestionSource};
use protocol::client_type;
use protocol::naming::{
    REPEATED_SUFFIX, is_row_class, pascal_case, primary_key_name, readable_name, short_primary_key_name, snake_case,
};
use protocol::report::{FieldReport, FlowKind, FunctionReference, MessageReport, ValueFlowReport};

use crate::command_names;
use crate::id_columns::IdColumns;
use crate::observations::{FieldKey, FieldObservation, MessageSighting, Observations};
use crate::references::ReferenceVotes;
use crate::reported_schema::{FieldShape, ReportedSchema};

const MIN_ID_VALUE: u64 = 100;
const MIN_SHARED_VALUES: usize = 2;
const MIN_SHARED_VALUE: u64 = 1000;
const FIELD_TYPE_NAME_SCORE: f64 = 0.15;
const QUALIFIED_NAME_SHARE: f64 = 0.9;
const FLOW_SOURCES: [SuggestionSource; 3] = [
    SuggestionSource::ValueFlow,
    SuggestionSource::CallFlow,
    SuggestionSource::RowLookup,
];
const SHARED_VALUES_SCORE: f64 = 0.6;
const MIN_FLOW_CLASS_FIELDS: usize = 2;
const MIN_MEMBER_NAME_LENGTH: usize = 2;
const FEATURE_CLASS_SUFFIXES: [&str; 2] = ["Module", "Manager"];

type FlowsByClientField<'a> = HashMap<(&'a str, &'a str), Vec<&'a ValueFlowReport>>;

pub struct Suggester<'a> {
    schema: &'a ReportedSchema<'a>,
    observations: &'a Observations,
    id_columns: &'a IdColumns,
    reference_votes: &'a ReferenceVotes,
    named_fields_by_values: HashMap<&'a BTreeSet<u64>, Vec<FieldKey>>,
    named_fields_by_type: HashMap<usize, Vec<(&'a str, &'a str)>>,
    flows_by_client_field: FlowsByClientField<'a>,
}

impl<'a> Suggester<'a> {
    pub fn new(
        schema: &'a ReportedSchema<'a>,
        observations: &'a Observations,
        id_columns: &'a IdColumns,
        reference_votes: &'a ReferenceVotes,
    ) -> Self {
        Self {
            schema,
            observations,
            id_columns,
            reference_votes,
            named_fields_by_values: named_fields_by_values(schema, observations),
            named_fields_by_type: named_fields_by_type(schema),
            flows_by_client_field: flows_by_client_field(schema),
        }
    }

    pub fn field_suggestions(&self, key: FieldKey) -> Vec<NameSuggestion> {
        let field = field_report(self.schema, key);
        let shape = self.schema.field_shape(field);
        let observation = self.observations.fields.get(&key);

        let mut suggestions: Vec<NameSuggestion> = [
            observation.and_then(|observation| self.excel_suggestion(observation, shape)),
            observation.and_then(|observation| self.shared_values_suggestion(key, observation)),
            self.field_type_suggestion(shape),
        ]
        .into_iter()
        .flatten()
        .collect();

        for source in FLOW_SOURCES {
            suggestions.extend(flow_suggestions(self.value_flows(field), shape, source));
        }

        suggestions.extend(
            self.reference_votes
                .fields
                .get(&key)
                .map(reference_suggestions)
                .unwrap_or_default(),
        );

        suggestions.sort_by(|left, right| right.score.total_cmp(&left.score));
        suggestions
    }

    pub fn message_suggestions(&self, message: usize) -> Vec<NameSuggestion> {
        let mut suggestions = self.holder_suggestions(message);
        suggestions.extend(self.client_code_suggestions(message));
        suggestions.extend(flow_class_suggestion(&self.schema.messages[message]));
        suggestions.extend(
            self.reference_votes
                .messages
                .get(&message)
                .map(reference_suggestions)
                .unwrap_or_default(),
        );

        let kind = self.schema.messages[message].kind;
        suggestions.retain(|suggestion| command_names::fits_kind(&suggestion.name, kind));
        suggestions.sort_by(|left, right| right.score.total_cmp(&left.score));
        suggestions
    }

    fn holder_suggestions(&self, message: usize) -> Vec<NameSuggestion> {
        let Some(holders) = self.named_fields_by_type.get(&message) else {
            return Vec::new();
        };

        let mut holders_by_name: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();

        for &(parent, field) in holders {
            let name = pascal_case(field.strip_suffix(REPEATED_SUFFIX).unwrap_or(field));
            holders_by_name.entry(name).or_default().push((parent, field));
        }

        holders_by_name
            .iter()
            .flat_map(|(name, agreeing)| agreeing_holder_suggestions(name, agreeing, holders.len()))
            .collect()
    }

    fn client_code_suggestions(&self, message: usize) -> Vec<NameSuggestion> {
        let report = &self.schema.messages[message];
        if report.cmd_id.is_none() {
            return Vec::new();
        }

        let sighting = self.observations.commands.get(&message);
        let mut functions_by_name: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();

        for reference in message_references(report) {
            for name in spelled_command_names(reference) {
                functions_by_name.entry(name).or_default().insert(&reference.name);
            }
        }

        functions_by_name.retain(|name, _| fits_direction(name, sighting));

        let naming_functions: BTreeSet<&str> = functions_by_name.values().flatten().copied().collect();
        let total = naming_functions.len();

        functions_by_name
            .into_iter()
            .map(|(name, functions)| {
                let agreeing = functions.len();
                let example = functions.first().copied().unwrap_or_default();

                NameSuggestion {
                    name: name.to_owned(),
                    score: agreeing as f64 / total as f64 * certainty(agreeing),
                    source: SuggestionSource::ClientCode,
                    evidence: format!("{agreeing} of {total} functions, such as {example}"),
                }
            })
            .collect()
    }

    fn excel_suggestion(&self, observation: &FieldObservation, shape: FieldShape) -> Option<NameSuggestion> {
        let values: BTreeSet<u64> = observation
            .numbers
            .iter()
            .copied()
            .filter(|&value| value != 0)
            .collect();
        if values.last().is_none_or(|&largest| largest < MIN_ID_VALUE) {
            return None;
        }

        let matches = self.id_columns.containing(&values);
        if matches.is_empty() {
            return None;
        }

        let mut weight_by_name: BTreeMap<&str, f64> = BTreeMap::new();
        for found in &matches {
            let weight = 1.0 / (found.value_count as f64 + std::f64::consts::E).ln();
            *weight_by_name.entry(&found.field_name).or_default() += weight;
        }

        let total_weight: f64 = weight_by_name.values().sum();
        let (best_name, best_weight) = weight_by_name
            .into_iter()
            .max_by(|left, right| left.1.total_cmp(&right.1).then_with(|| right.0.cmp(left.0)))?;
        let example = matches
            .iter()
            .filter(|found| found.field_name == best_name)
            .min_by_key(|found| found.value_count)?;

        Some(NameSuggestion {
            name: with_repeated_suffix(best_name, shape),
            score: best_weight / total_weight * certainty(values.len()),
            source: SuggestionSource::ExcelIdColumn,
            evidence: format!(
                "{} values, all in {}.{} and {} columns in all",
                values.len(),
                example.table,
                example.column,
                matches.len()
            ),
        })
    }

    fn shared_values_suggestion(&self, key: FieldKey, observation: &FieldObservation) -> Option<NameSuggestion> {
        let owners: Vec<FieldKey> = self
            .named_fields_by_values
            .get(&observation.numbers)?
            .iter()
            .copied()
            .filter(|&owner| owner != key)
            .collect();
        let names: BTreeSet<&str> = owners
            .iter()
            .map(|&owner| field_report(self.schema, owner).name.as_str())
            .collect();
        let name = *names.first()?;
        let owner = owners
            .iter()
            .find(|&&owner| field_report(self.schema, owner).name == name)?;

        Some(NameSuggestion {
            name: name.to_owned(),
            score: SHARED_VALUES_SCORE / names.len() as f64,
            source: SuggestionSource::SharedValues,
            evidence: format!(
                "the same {} values as {}.{name}",
                observation.numbers.len(),
                self.schema.messages[owner.0].name
            ),
        })
    }

    fn value_flows(&self, field: &'a FieldReport) -> Vec<&'a ValueFlowReport> {
        if !field.value_flows.is_empty() {
            return field.value_flows.iter().collect();
        }

        let client_field = (field.name.as_str(), field.client_type.as_str());

        self.flows_by_client_field
            .get(&client_field)
            .cloned()
            .unwrap_or_default()
    }

    fn field_type_suggestion(&self, shape: FieldShape) -> Option<NameSuggestion> {
        let message = shape.message()?;
        let type_name = &self.schema.messages[message].name;
        if is_obfuscated_name(type_name) {
            return None;
        }

        Some(NameSuggestion {
            name: with_repeated_suffix(&snake_case(type_name), shape),
            score: FIELD_TYPE_NAME_SCORE,
            source: SuggestionSource::FieldType,
            evidence: format!("typed {type_name}"),
        })
    }
}

fn flow_suggestions(flows: Vec<&ValueFlowReport>, shape: FieldShape, source: SuggestionSource) -> Vec<NameSuggestion> {
    let mut flows_by_name: BTreeMap<String, Vec<&ValueFlowReport>> = BTreeMap::new();

    for flow in flows {
        let is_temporary = flow.name.len() < MIN_MEMBER_NAME_LENGTH;
        if is_temporary || is_obfuscated_name(&flow.name) || flow_source(flow) != source {
            continue;
        }

        let name = with_repeated_suffix(&flow_name(flow), shape);
        flows_by_name.entry(name).or_default().push(flow);
    }

    let function_count = |flows: &[&ValueFlowReport]| {
        let functions: BTreeSet<&str> = flows.iter().map(|flow| flow.function.as_str()).collect();
        functions.len()
    };
    let total: usize = flows_by_name.values().map(|flows| function_count(flows)).sum();
    let best = flows_by_name.into_iter().max_by(|left, right| {
        function_count(&left.1)
            .cmp(&function_count(&right.1))
            .then(right.0.cmp(&left.0))
    });
    let Some((name, flows)) = best else {
        return Vec::new();
    };

    let agreeing = function_count(&flows);
    let example = flows[0];
    let score = agreeing as f64 / total as f64 * certainty(agreeing);
    let evidence = format!(
        "{agreeing} of {total} functions, such as {} with {}.{}",
        example.function, example.declared_in, example.name
    );
    let full_row_key = (example.kind == FlowKind::RowKey)
        .then(|| with_repeated_suffix(&primary_key_name(&example.name), shape))
        .filter(|full_name| *full_name != name)
        .map(|full_name| NameSuggestion {
            name: full_name,
            score: score * QUALIFIED_NAME_SHARE,
            source,
            evidence: evidence.clone(),
        });
    let suggestion = NameSuggestion {
        name,
        score,
        source,
        evidence,
    };

    [Some(suggestion), full_row_key].into_iter().flatten().collect()
}

fn flow_name(flow: &ValueFlowReport) -> String {
    if flow.kind == FlowKind::RowKey {
        return short_primary_key_name(&flow.name);
    }

    snake_case(&flow.name)
}

fn flow_source(flow: &ValueFlowReport) -> SuggestionSource {
    match (flow.kind, flow.through_call) {
        (FlowKind::RowKey, _) => SuggestionSource::RowLookup,
        (_, true) => SuggestionSource::CallFlow,
        (_, false) => SuggestionSource::ValueFlow,
    }
}

fn field_report<'a>(schema: &ReportedSchema<'a>, (message, number): FieldKey) -> &'a FieldReport {
    schema
        .field(message, number)
        .expect("observations only hold fields of the schema")
}

fn reference_suggestions(votes: &BTreeMap<String, BTreeSet<String>>) -> Vec<NameSuggestion> {
    let naming_references: BTreeSet<&String> = votes.values().flatten().collect();
    let total = naming_references.len();

    votes
        .iter()
        .map(|(name, labels)| {
            let agreeing = labels.len();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();

            NameSuggestion {
                name: name.clone(),
                score: agreeing as f64 / total as f64 * certainty(agreeing + 1),
                source: SuggestionSource::Reference,
                evidence: format!("{agreeing} of {total} references: {}", labels.join(", ")),
            }
        })
        .collect()
}

fn flow_class_suggestion(report: &MessageReport) -> Option<NameSuggestion> {
    if report.cmd_id.is_some() {
        return None;
    }

    let mut fields_by_class: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
    let mut flowing_fields = BTreeSet::new();
    let flows = report.fields.iter().flat_map(|field| {
        field
            .value_flows
            .iter()
            .filter(|flow| flow.kind != FlowKind::RowKey)
            .map(move |flow| (field.number, flow))
    });

    for (number, flow) in flows {
        flowing_fields.insert(number);
        fields_by_class.entry(&flow.declared_in).or_default().insert(number);
    }

    let (class, fields) = fields_by_class
        .into_iter()
        .filter(|(class, _)| is_message_like_class(client_type::short_name(class)))
        .max_by(|left, right| left.1.len().cmp(&right.1.len()).then(right.0.cmp(left.0)))?;
    let agreeing = fields.len();

    if agreeing < MIN_FLOW_CLASS_FIELDS {
        return None;
    }

    Some(NameSuggestion {
        name: client_type::short_name(class).to_owned(),
        score: agreeing as f64 / flowing_fields.len() as f64 * certainty(agreeing),
        source: SuggestionSource::FlowClass,
        evidence: format!(
            "{agreeing} of {} fields move their values into {class}",
            flowing_fields.len()
        ),
    })
}

fn is_message_like_class(short_name: &str) -> bool {
    let is_feature_class = FEATURE_CLASS_SUFFIXES.iter().any(|suffix| short_name.ends_with(suffix));

    readable_name(short_name).is_some() && !is_feature_class && !is_row_class(short_name)
}

fn message_references(report: &MessageReport) -> impl Iterator<Item = &FunctionReference> {
    let field_references = report
        .fields
        .iter()
        .flat_map(|field| field.reads.iter().chain(&field.writes));

    report
        .received_by
        .iter()
        .chain(&report.constructed_by)
        .chain(field_references)
}

fn spelled_command_names(reference: &FunctionReference) -> BTreeSet<&str> {
    let in_strings = reference
        .strings
        .iter()
        .flat_map(|string| command_names::in_text(string));

    command_names::in_function_name(&reference.name)
        .into_iter()
        .chain(in_strings)
        .collect()
}

fn fits_direction(name: &str, sighting: Option<&MessageSighting>) -> bool {
    let Some(sighting) = sighting else { return true };

    if command_names::is_request(name) {
        return sighting.sent > 0;
    }

    sighting.received > 0
}

fn agreeing_holder_suggestions(name: &str, agreeing: &[(&str, &str)], total: usize) -> Vec<NameSuggestion> {
    let score = agreeing.len() as f64 / total as f64 * certainty(agreeing.len());
    let (parent, field) = agreeing[0];
    let evidence = format!(
        "the type of {} of {total} named fields, such as {parent}.{field}",
        agreeing.len()
    );
    let has_one_parent = agreeing.iter().all(|&(other, _)| other == parent);
    let can_qualify = has_one_parent && !is_obfuscated_name(parent) && !name.starts_with(parent);

    let qualified = can_qualify.then(|| NameSuggestion {
        name: format!("{parent}{name}"),
        score: score * QUALIFIED_NAME_SHARE,
        source: SuggestionSource::NamedFieldType,
        evidence: evidence.clone(),
    });
    let plain = NameSuggestion {
        name: name.to_owned(),
        score,
        source: SuggestionSource::NamedFieldType,
        evidence,
    };

    [Some(plain), qualified].into_iter().flatten().collect()
}

fn certainty(agreeing: usize) -> f64 {
    let agreeing = i32::try_from(agreeing).unwrap_or(i32::MAX);

    1.0 - 0.5_f64.powi(agreeing)
}

fn named_fields_by_values<'a>(
    schema: &ReportedSchema<'a>,
    observations: &'a Observations,
) -> HashMap<&'a BTreeSet<u64>, Vec<FieldKey>> {
    let mut fields_by_values: HashMap<&BTreeSet<u64>, Vec<FieldKey>> = HashMap::new();

    for (&key, observation) in &observations.fields {
        let is_named = !is_obfuscated_name(&field_report(schema, key).name);

        if is_named && is_distinctive(&observation.numbers) {
            fields_by_values.entry(&observation.numbers).or_default().push(key);
        }
    }

    for owners in fields_by_values.values_mut() {
        owners.sort_unstable();
    }

    fields_by_values
}

fn named_fields_by_type<'a>(schema: &ReportedSchema<'a>) -> HashMap<usize, Vec<(&'a str, &'a str)>> {
    let mut fields_by_type: HashMap<usize, Vec<(&str, &str)>> = HashMap::new();

    for parent in schema.messages {
        let named_fields = parent.fields.iter().filter(|field| !is_obfuscated_name(&field.name));

        for field in named_fields {
            let Some(message) = schema.field_shape(field).message() else {
                continue;
            };

            fields_by_type
                .entry(message)
                .or_default()
                .push((&parent.name, &field.name));
        }
    }

    fields_by_type
}

fn flows_by_client_field<'a>(schema: &ReportedSchema<'a>) -> FlowsByClientField<'a> {
    let mut flows: FlowsByClientField = HashMap::new();
    let obfuscated = schema
        .messages
        .iter()
        .flat_map(|message| &message.fields)
        .filter(|field| is_obfuscated_name(&field.name));

    for field in obfuscated {
        flows
            .entry((field.name.as_str(), field.client_type.as_str()))
            .or_default()
            .extend(&field.value_flows);
    }

    flows
}

fn is_distinctive(values: &BTreeSet<u64>) -> bool {
    values.len() >= MIN_SHARED_VALUES || values.last().is_some_and(|&largest| largest >= MIN_SHARED_VALUE)
}

fn with_repeated_suffix(name: &str, shape: FieldShape) -> String {
    if shape.is_repeated() && !name.ends_with(REPEATED_SUFFIX) {
        return format!("{name}{REPEATED_SUFFIX}");
    }

    name.to_owned()
}
