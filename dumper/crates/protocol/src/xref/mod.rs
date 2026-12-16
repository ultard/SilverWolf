mod client_classes;
mod encodings;
mod functions;
mod members;
mod report;
mod scan;
mod source_names;
mod statics;

use anyhow::Result;

use metadata::Metadata;
use metadata::write::csharp::CSharpNames;

use crate::report::{ProtocolReport, ProtocolSummary, StringReference};

use client_classes::ClientProtocol;
use functions::FunctionTable;
use members::MemberNames;
use report::Findings;
use scan::CodeScan;
use statics::StaticFields;

pub const PROTOCOL_ASSEMBLY: &str = "RPG.Network.Proto.dll";

pub struct CrossReferences {
    pub protocol: ProtocolReport,
    pub summary: ProtocolSummary,
    pub strings: Vec<StringReference>,
}

pub fn cross_reference(metadata: &Metadata) -> Result<CrossReferences> {
    let names = CSharpNames::new(metadata);
    let mut client = ClientProtocol::load(metadata, &names, PROTOCOL_ASSEMBLY)?;
    let mut functions = FunctionTable::load(metadata, &names);

    encodings::read_encodings(&metadata.game_assembly(), &functions, &mut client);
    source_names::rename_cached_methods(metadata, &mut functions);

    let members = MemberNames::load(metadata);
    let statics = StaticFields::load(metadata, &names, &functions);
    let scan = CodeScan::run(metadata, &functions, &client, &members, &statics);
    let findings = Findings {
        client: &client,
        functions: &functions,
        members: &members,
        scan: &scan,
    };

    let (protocol, summary) = findings.protocol_report();

    Ok(CrossReferences {
        protocol,
        summary,
        strings: findings.string_report(),
    })
}
