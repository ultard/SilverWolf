use std::io::{self, Write};

use serde::Serialize;

use crate::model::{Metadata, UsageTarget};

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct StringLiteral<'a> {
    value: &'a str,
    address: String,
}

pub fn write(metadata: &Metadata, output: &mut dyn Write) -> io::Result<()> {
    let literals: Vec<StringLiteral<'_>> = metadata
        .usages()
        .iter()
        .filter_map(|usage| match &usage.target {
            UsageTarget::StringLiteral(value) => Some(StringLiteral {
                value,
                address: format!("0x{:X}", usage.slot),
            }),
            _ => None,
        })
        .collect();

    serde_json::to_writer_pretty(output, &literals).map_err(io::Error::from)
}
