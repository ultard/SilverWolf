use std::collections::HashMap;

use protocol::client_type::{self, ClientType};
use protocol::report::{FieldReport, MessageReport, ProtocolReport};

pub struct ReportedSchema<'a> {
    pub messages: &'a [MessageReport],
    index_by_name: HashMap<&'a str, usize>,
    index_by_cmd_id: HashMap<u16, usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FieldValue<'a> {
    Scalar(&'a str),
    Message(usize),
    Named(&'a str),
}

#[derive(Clone, Copy)]
pub enum FieldShape<'a> {
    Single(FieldValue<'a>),
    Repeated(FieldValue<'a>),
    Map(FieldValue<'a>, FieldValue<'a>),
}

impl<'a> FieldShape<'a> {
    pub fn is_repeated(self) -> bool {
        matches!(self, Self::Repeated(_) | Self::Map(..))
    }

    pub fn message(self) -> Option<usize> {
        match self {
            Self::Single(FieldValue::Message(message)) | Self::Repeated(FieldValue::Message(message)) => Some(message),
            _ => None,
        }
    }

    pub fn nested_messages(self) -> impl Iterator<Item = usize> {
        let values = match self {
            Self::Single(value) | Self::Repeated(value) => [Some(value), None],
            Self::Map(key, value) => [Some(key), Some(value)],
        };

        values.into_iter().flatten().filter_map(|value| match value {
            FieldValue::Message(message) => Some(message),
            FieldValue::Scalar(_) | FieldValue::Named(_) => None,
        })
    }
}

impl<'a> ReportedSchema<'a> {
    pub fn new(report: &'a ProtocolReport) -> Self {
        let messages = report.messages.as_slice();
        let index_by_name = messages
            .iter()
            .enumerate()
            .map(|(index, message)| (message.name.as_str(), index))
            .collect();
        let index_by_cmd_id = messages
            .iter()
            .enumerate()
            .filter_map(|(index, message)| Some((message.cmd_id?, index)))
            .collect();

        Self {
            messages,
            index_by_name,
            index_by_cmd_id,
        }
    }

    pub fn message_by_name(&self, name: &str) -> Option<usize> {
        self.index_by_name.get(name).copied()
    }

    pub fn message_by_cmd_id(&self, cmd_id: u32) -> Option<usize> {
        let cmd_id = u16::try_from(cmd_id).ok()?;

        self.index_by_cmd_id.get(&cmd_id).copied()
    }

    pub fn field(&self, message: usize, number: u32) -> Option<&'a FieldReport> {
        self.messages[message]
            .fields
            .iter()
            .find(|field| field.number == number)
    }

    pub fn field_shape(&self, field: &'a FieldReport) -> FieldShape<'a> {
        match ClientType::parse(&field.client_type) {
            ClientType::Single(type_name) => FieldShape::Single(self.field_value(type_name)),
            ClientType::Repeated(element) => FieldShape::Repeated(self.field_value(element)),
            ClientType::Map(key, value) => FieldShape::Map(self.field_value(key), self.field_value(value)),
        }
    }

    fn field_value(&self, type_name: &'a str) -> FieldValue<'a> {
        if client_type::is_scalar(type_name) {
            return FieldValue::Scalar(type_name);
        }

        let short_name = client_type::short_name(type_name);

        match self.index_by_name.get(short_name) {
            Some(&index) => FieldValue::Message(index),
            None => FieldValue::Named(short_name),
        }
    }
}
