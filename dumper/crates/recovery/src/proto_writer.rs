use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use protocol::is_obfuscated_name;

use crate::report::{FieldRecovery, MessageRecovery, NameSuggestion, RecoveryReport, SuggestionSource};
use protocol::client_type::{self, ClientType};
use protocol::command_kind::CommandKind;
use protocol::naming::{REPEATED_SUFFIX, name_key, pascal_case, snake_case};
use protocol::proto_file::{self, WrittenEnum, WrittenField, WrittenMessage};
use protocol::report::EnumReport;

use crate::command_names;
use crate::field_names::{FieldNames, REFERENCE_APPLY_SCORE};

const MESSAGE_APPLY_SCORE: f64 = 0.4;
const CLIENT_CODE_APPLY_SCORE: f64 = 0.5;
const FLOW_CLASS_APPLY_SCORE: f64 = 0.55;
const CLAIM_MARGIN: f64 = 0.1;
const MIN_CONTESTED_SOURCES: usize = 2;

pub fn write_proto(recovery: &RecoveryReport, enums: &[EnumReport], packets: usize) -> String {
    let type_names = TypeNames::new(recovery, enums);
    let message_names = &type_names.messages;
    let names = Names::new(recovery, &type_names);

    let mut proto = String::from(proto_file::SYNTAX_LINE);
    let _ = writeln!(proto, "\n// Recovered from {packets} captured packets.");

    let mut messages: Vec<(&str, &MessageRecovery)> = recovery
        .messages
        .iter()
        .map(|message| (message_names[message.name.as_str()].as_ref(), message))
        .collect();
    messages.sort_by_key(|&(_, message)| message.name.as_str());

    for (name, message) in messages {
        let applied = applied_field_names(message, &names);
        let written = written_message(name, message, &applied);
        proto_file::write_message(&mut proto, &written, &names.type_by_client_name);
    }

    let mut enums: Vec<(&str, &EnumReport)> = enums
        .iter()
        .map(|proto_enum| (type_names.enum_name(proto_enum), proto_enum))
        .collect();
    enums.sort_by_key(|&(_, proto_enum)| proto_enum.name.as_str());

    for (name, proto_enum) in enums {
        proto_file::write_enum(&mut proto, &written_enum(name, proto_enum));
    }

    proto
}

struct TypeNames<'a> {
    enums: &'a [EnumReport],
    messages: HashMap<&'a str, Cow<'a, str>>,
    enum_renames: HashMap<&'a str, String>,
}

impl<'a> TypeNames<'a> {
    fn new(recovery: &'a RecoveryReport, enums: &'a [EnumReport]) -> Self {
        let mut type_names = Self {
            enums,
            messages: message_names(recovery, enums),
            enum_renames: HashMap::new(),
        };
        type_names.enum_renames = enum_renames(recovery, enums, &type_names);

        type_names
    }

    fn enum_name<'b>(&'b self, proto_enum: &'b EnumReport) -> &'b str {
        self.enum_renames
            .get(proto_enum.name.as_str())
            .map_or(proto_enum.name.as_str(), String::as_str)
    }
}

fn enum_renames<'a>(
    recovery: &'a RecoveryReport,
    enums: &'a [EnumReport],
    type_names: &TypeNames<'a>,
) -> HashMap<&'a str, String> {
    let obfuscated: HashSet<&str> = enums
        .iter()
        .filter(|proto_enum| is_obfuscated_name(&proto_enum.name))
        .map(|proto_enum| proto_enum.name.as_str())
        .collect();
    let names = Names::new(recovery, type_names);
    let mut field_names: HashMap<&str, HashSet<String>> = HashMap::new();

    for message in &recovery.messages {
        for (field, applied) in message.fields.iter().zip(applied_field_names(message, &names)) {
            let element = match ClientType::parse(&field.client_type) {
                ClientType::Single(element) | ClientType::Repeated(element) => client_type::short_name(element),
                ClientType::Map(..) => continue,
            };

            if !obfuscated.contains(element) {
                continue;
            }

            let name = applied.map_or_else(|| field.name.clone(), |suggestion| suggestion.name);

            if !is_obfuscated_name(&name) {
                let name = snake_case(&name);
                let name = name.strip_suffix(REPEATED_SUFFIX).unwrap_or(&name).to_owned();
                field_names.entry(element).or_default().insert(name);
            }
        }
    }

    let candidates: Vec<(&str, String)> = field_names
        .into_iter()
        .filter_map(|(client_name, names)| {
            let [name] = names.into_iter().collect::<Vec<_>>().try_into().ok()?;
            let words: Vec<&str> = name.split('_').filter(|word| !word.is_empty()).collect();
            let is_specific = words.len() > 1
                && !matches!(words.last(), Some(&("id" | "ids")))
                && !name.chars().any(|character| character.is_ascii_digit());

            is_specific.then(|| (client_name, pascal_case(&name)))
        })
        .collect();

    let mut wanted: HashMap<&str, usize> = HashMap::new();

    for (_, name) in &candidates {
        *wanted.entry(name.as_str()).or_default() += 1;
    }

    let taken: HashSet<&str> = type_names
        .messages
        .values()
        .map(AsRef::as_ref)
        .chain(enums.iter().map(|proto_enum| proto_enum.name.as_str()))
        .collect();

    candidates
        .iter()
        .filter(|(_, name)| wanted[name.as_str()] == 1 && !taken.contains(name.as_str()))
        .map(|(client_name, name)| (*client_name, name.clone()))
        .collect()
}

struct Names<'a> {
    type_by_client_name: HashMap<&'a str, &'a str>,
    fields: FieldNames<'a>,
}

impl<'n> Names<'n> {
    fn new(recovery: &'n RecoveryReport, type_names: &'n TypeNames<'_>) -> Self {
        let enum_names = type_names
            .enums
            .iter()
            .map(|proto_enum| (proto_enum.name.as_str(), type_names.enum_name(proto_enum)));

        let type_by_client_name: HashMap<&str, &str> = type_names
            .messages
            .iter()
            .map(|(&client, name)| (client, name.as_ref()))
            .chain(enum_names)
            .collect();
        let fields = FieldNames::resolve(&recovery.messages, |field| type_suggestion(field, &type_by_client_name));

        Self {
            type_by_client_name,
            fields,
        }
    }
}

pub struct RecoveredMessage {
    pub name: String,
    pub fields: HashMap<u32, String>,
}

pub struct RecoveredNames {
    pub messages: HashMap<String, RecoveredMessage>,
    pub enums: HashMap<String, String>,
}

pub fn recovered_names(recovery: &RecoveryReport, enums: &[EnumReport]) -> RecoveredNames {
    let type_names = TypeNames::new(recovery, enums);
    let message_names = &type_names.messages;
    let names = Names::new(recovery, &type_names);

    let messages = recovery
        .messages
        .iter()
        .map(|message| {
            let fields = message
                .fields
                .iter()
                .zip(applied_field_names(message, &names))
                .map(|(field, applied)| {
                    let name = applied.map_or_else(|| field.name.clone(), |suggestion| suggestion.name);
                    (field.number, name)
                })
                .collect();
            let recovered = RecoveredMessage {
                name: message_names[message.name.as_str()].clone().into_owned(),
                fields,
            };

            (message.name.clone(), recovered)
        })
        .collect();
    let enums = enums
        .iter()
        .map(|proto_enum| (proto_enum.name.clone(), type_names.enum_name(proto_enum).to_owned()))
        .collect();

    RecoveredNames { messages, enums }
}

fn message_names<'a>(recovery: &'a RecoveryReport, enums: &'a [EnumReport]) -> HashMap<&'a str, Cow<'a, str>> {
    let mut names: HashMap<&str, &str> = recovery
        .messages
        .iter()
        .map(|message| (message.name.as_str(), message.name.as_str()))
        .collect();
    let enum_names = enums.iter().map(|proto_enum| proto_enum.name.as_str());
    let enum_value_names = enums
        .iter()
        .flat_map(|proto_enum| &proto_enum.values)
        .map(|value| value.name.as_str());
    let mut taken: HashSet<&str> = names
        .values()
        .copied()
        .chain(enum_names)
        .chain(enum_value_names)
        .collect();

    let renamable: Vec<(&MessageRecovery, Vec<&str>)> = recovery
        .messages
        .iter()
        .filter(|message| is_obfuscated_name(&message.name))
        .map(|message| (message, applicable_message_names(message)))
        .filter(|(_, choices)| !choices.is_empty())
        .collect();

    let mut claims_by_name: HashMap<&str, Vec<Claim>> = HashMap::new();

    for (message, choices) in &renamable {
        let first = choices[0];
        claims_by_name
            .entry(first)
            .or_default()
            .push(Claim::new(message, first));
    }

    for (&name, claims) in &claims_by_name {
        if let Some(message) = winning_claim(claims)
            && taken.insert(name)
        {
            names.insert(&message.name, name);
        }
    }

    taken.extend(claims_by_name.keys());

    for (message, choices) in &renamable {
        if names[message.name.as_str()] != message.name {
            continue;
        }
        let Some(&choice) = choices.iter().find(|choice| !taken.contains(*choice)) else {
            continue;
        };

        taken.insert(choice);
        names.insert(&message.name, choice);
    }

    let mut names: HashMap<&str, Cow<str>> = names
        .into_iter()
        .map(|(client, name)| (client, Cow::Borrowed(name)))
        .collect();
    let paired = paired_names(recovery, &names);
    let mut wanted: HashMap<&str, usize> = HashMap::new();

    for (_, name) in &paired {
        *wanted.entry(name.as_str()).or_default() += 1;
    }

    for (client, name) in &paired {
        if wanted[name.as_str()] == 1 && !taken.contains(name.as_str()) {
            names.insert(client, Cow::Owned(name.clone()));
        }
    }

    names
}

/// The client declares each request right before its response, so a pair named on one side names the other.
fn paired_names<'a>(recovery: &'a RecoveryReport, names: &HashMap<&'a str, Cow<'a, str>>) -> Vec<(&'a str, String)> {
    let request_suffix = CommandKind::Request.suffix();
    let response_suffix = CommandKind::Response.suffix();
    let commands: Vec<&MessageRecovery> = recovery
        .messages
        .iter()
        .filter(|message| message.cmd_id.is_some())
        .collect();

    commands
        .windows(2)
        .filter_map(|pair| {
            let &[request, response] = pair else { return None };
            if request.kind != Some(CommandKind::Request) || response.kind != Some(CommandKind::Response) {
                return None;
            }

            let request_name = names[request.name.as_str()].as_ref();
            let response_name = names[response.name.as_str()].as_ref();

            match (is_obfuscated_name(request_name), is_obfuscated_name(response_name)) {
                (false, true) => {
                    let subject = request_name.strip_suffix(request_suffix)?;
                    Some((response.name.as_str(), format!("{subject}{response_suffix}")))
                }
                (true, false) => {
                    let subject = response_name.strip_suffix(response_suffix)?;
                    Some((request.name.as_str(), format!("{subject}{request_suffix}")))
                }
                _ => None,
            }
        })
        .collect()
}

struct Claim<'a> {
    message: &'a MessageRecovery,
    support: f64,
    sources: usize,
}

impl<'a> Claim<'a> {
    fn new(message: &'a MessageRecovery, name: &str) -> Self {
        let suggestions: Vec<&NameSuggestion> = message
            .suggestions
            .iter()
            .filter(|suggestion| suggestion.name == name && is_applicable_message_name(suggestion))
            .collect();
        let sources: HashSet<SuggestionSource> = suggestions.iter().map(|suggestion| suggestion.source).collect();

        Self {
            message,
            support: suggestions.iter().map(|suggestion| suggestion.score).sum(),
            sources: sources.len(),
        }
    }
}

fn winning_claim<'a>(claims: &[Claim<'a>]) -> Option<&'a MessageRecovery> {
    let [first, rest @ ..] = claims else { return None };
    if rest.is_empty() {
        return Some(first.message);
    }

    let strongest = claims
        .iter()
        .max_by(|left, right| left.support.total_cmp(&right.support))?;
    let is_confirmed = strongest.sources >= MIN_CONTESTED_SOURCES;
    let is_ahead = claims
        .iter()
        .filter(|claim| !std::ptr::eq(claim.message, strongest.message))
        .all(|claim| strongest.support - claim.support > CLAIM_MARGIN);

    (is_confirmed && is_ahead).then_some(strongest.message)
}

fn applicable_message_names(message: &MessageRecovery) -> Vec<&str> {
    let mut applicable: Vec<&NameSuggestion> = message
        .suggestions
        .iter()
        .filter(|suggestion| is_applicable_message_name(suggestion))
        .filter(|suggestion| message.cmd_id.is_some() || !command_names::has_command_suffix(&suggestion.name))
        .collect();
    let has_reference = applicable
        .iter()
        .any(|suggestion| suggestion.source == SuggestionSource::Reference);

    applicable.sort_by_key(|suggestion| has_reference && suggestion.source == SuggestionSource::FlowClass);
    applicable
        .into_iter()
        .map(|suggestion| suggestion.name.as_str())
        .collect()
}

fn is_applicable_message_name(suggestion: &NameSuggestion) -> bool {
    match suggestion.source {
        SuggestionSource::NamedFieldType => suggestion.score >= MESSAGE_APPLY_SCORE,
        SuggestionSource::ClientCode => suggestion.score >= CLIENT_CODE_APPLY_SCORE,
        SuggestionSource::FlowClass => suggestion.score >= FLOW_CLASS_APPLY_SCORE,
        SuggestionSource::Reference => suggestion.score >= REFERENCE_APPLY_SCORE,
        SuggestionSource::ExcelIdColumn
        | SuggestionSource::SharedValues
        | SuggestionSource::ValueFlow
        | SuggestionSource::CallFlow
        | SuggestionSource::RowLookup
        | SuggestionSource::FieldType => false,
    }
}

fn applied_field_names(message: &MessageRecovery, names: &Names) -> Vec<Option<NameSuggestion>> {
    let mut used_names: HashSet<String> = message.fields.iter().map(|field| name_key(&field.name)).collect();

    message
        .fields
        .iter()
        .map(|field| {
            let is_unused = |suggestion: &NameSuggestion| !used_names.contains(&name_key(&suggestion.name));
            let applied = names.fields.suggestion(field).filter(is_unused);

            if let Some(suggestion) = &applied {
                used_names.insert(name_key(&suggestion.name));
            }

            applied
        })
        .collect()
}

fn type_suggestion(field: &FieldRecovery, type_by_client_name: &HashMap<&str, &str>) -> Option<NameSuggestion> {
    if !is_obfuscated_name(&field.name) {
        return None;
    }

    let (element, is_repeated) = match ClientType::parse(&field.client_type) {
        ClientType::Single(element) => (element, false),
        ClientType::Repeated(element) => (element, true),
        ClientType::Map(..) => return None,
    };

    let type_name = *type_by_client_name.get(client_type::short_name(element))?;

    if is_obfuscated_name(type_name) {
        return None;
    }

    let suffix = if is_repeated { REPEATED_SUFFIX } else { "" };

    Some(NameSuggestion {
        name: format!("{}{suffix}", snake_case(type_name)),
        score: 0.0,
        source: SuggestionSource::FieldType,
        evidence: format!("typed {type_name}"),
    })
}

fn written_message<'a>(
    name: &'a str,
    message: &'a MessageRecovery,
    applied: &'a [Option<NameSuggestion>],
) -> WrittenMessage<'a> {
    let mut comments = Vec::new();

    if name != message.name {
        comments.push(format!("Obf: {}", message.name));
    }

    comments.extend(proto_file::command_comments(message.cmd_id, message.kind));

    let fields = message
        .fields
        .iter()
        .zip(applied)
        .map(|(field, applied)| written_field(field, applied.as_ref()))
        .collect();

    WrittenMessage { name, comments, fields }
}

fn written_field<'a>(field: &'a FieldRecovery, applied: Option<&'a NameSuggestion>) -> WrittenField<'a> {
    let wire_types = field
        .observed
        .as_ref()
        .map(|observed| observed.wire_types.as_slice())
        .unwrap_or_default();

    WrittenField {
        name: applied.map_or(field.name.as_str(), |suggestion| suggestion.name.as_str()),
        number: field.number,
        client_type: &field.client_type,
        oneof: field.oneof.as_deref(),
        encoding: field.encoding,
        packed: field.packed,
        wire_types,
    }
}

fn written_enum<'a>(name: &'a str, proto_enum: &EnumReport) -> WrittenEnum<'a> {
    let old_prefix = format!("{}_", proto_enum.name);
    let new_prefix = format!("{}_", snake_case(name).to_ascii_uppercase());
    let value_name = |value: &str| match value.strip_prefix(&old_prefix) {
        Some(rest) if name != proto_enum.name => format!("{new_prefix}{rest}"),
        _ => value.to_owned(),
    };

    let comments = (name != proto_enum.name)
        .then(|| format!("Obf: {}", proto_enum.name))
        .into_iter()
        .collect();
    let values = proto_enum
        .values
        .iter()
        .map(|value| (value_name(&value.name), value.number))
        .collect();

    WrittenEnum {
        name,
        comments,
        values,
        unspecified_value: format!("{}_UNSPECIFIED", value_name(&proto_enum.name).trim_end_matches('_')),
    }
}
