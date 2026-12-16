use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};

use metadata::Metadata;
use protocol::report::{ProtocolReport, ProtocolSummary};
use protocol::xref::{self, CrossReferences};

use crate::steps::json::write_json;

pub fn write(metadata: &Metadata, folder: &Path) -> Result<ProtocolReport> {
    let references = read(metadata)?;
    let proto_path = folder.join("obfuscated.proto");

    fs::write(&proto_path, protocol::write_obfuscated_proto(&references.protocol))
        .with_context(|| format!("cannot write {}", proto_path.display()))?;
    write_json(&folder.join("protocol-xrefs.json"), &references.protocol)?;
    write_json(&folder.join("string-xrefs.json"), &references.strings)?;

    log::info!("wrote the protocol to {}", folder.display());

    Ok(references.protocol)
}

pub fn report(metadata: &Metadata) -> Result<ProtocolReport> {
    Ok(read(metadata)?.protocol)
}

fn read(metadata: &Metadata) -> Result<CrossReferences> {
    let started = Instant::now();
    let references = xref::cross_reference(metadata)?;

    log_summary(&references.summary, started.elapsed().as_secs_f32());

    Ok(references)
}

fn log_summary(summary: &ProtocolSummary, seconds: f32) {
    log::info!(
        "read {} messages and {} enums in {seconds:.1}s: {} fields with a known offset, {} fields used by game code, \
         {} functions scanned",
        summary.messages,
        summary.enums,
        summary.fields_with_offset,
        summary.fields_with_references,
        summary.functions_scanned
    );

    match &summary.cmd_id_registry {
        Some(registry) => log::info!(
            "read {} cmd ids from {registry}: {} requests, {} responses and {} notifies",
            summary.cmd_ids_found,
            summary.requests,
            summary.responses,
            summary.notifies
        ),
        None => log::warn!("found no cmd id table in the client"),
    }

    for skipped in &summary.skipped_messages {
        log::warn!("skipped a message class: {skipped}");
    }
}
