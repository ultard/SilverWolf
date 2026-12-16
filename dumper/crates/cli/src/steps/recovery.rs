use std::cmp::Reverse;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use install::GameInstall;
use metadata::Metadata;
use metadata::write::script;
use protocol::ProtoSchema;
use protocol::report::ProtocolReport;
use recovery::{IdColumns, RecoveryInput, RecoveryReport, RecoverySummary, Reference, SchemaStats, SourceCheck};
use session::{Packet, Session};

use crate::steps::json::write_json;

const CAPTURE_TARGETS_SHOWN: usize = 20;

pub struct Evidence<'a> {
    pub install: &'a GameInstall,
    pub id_columns: &'a IdColumns,
    pub references: Option<&'a Path>,
}

pub fn write(metadata: &Metadata, report: &ProtocolReport, evidence: &Evidence, folder: &Path) -> Result<()> {
    let client_build = metadata.game_assembly().time_date_stamp();
    let packets = captured_packets(&evidence.install.sessions_folder(), client_build)?;
    let references = evidence
        .references
        .map(read_references)
        .transpose()?
        .unwrap_or_default();
    let (recovery, summary) = recovery::recover(&RecoveryInput {
        report,
        packets: &packets,
        id_columns: evidence.id_columns,
        references: &references,
    });

    log_summary(&summary);
    log_capture_targets(&recovery);

    let proto = recovery::write_proto(&recovery, &report.enums, packets.len());
    let proto_path = folder.join("recovered.proto");

    fs::write(&proto_path, &proto).with_context(|| format!("cannot write {}", proto_path.display()))?;
    log_stats(&proto)?;
    write_json(&folder.join("protocol-recovery.json"), &recovery)?;

    let recovered = recovery::recovered_names(&recovery, &report.enums);
    let ida_names = recovery::ida_names(&script::names(metadata), &recovered, report);

    write_json(&folder.join("ida-names.json"), &ida_names)?;
    log::info!(
        "wrote the recovered protocol and {} names for IDA to {}",
        ida_names.len(),
        folder.display()
    );

    Ok(())
}

fn captured_packets(sessions_folder: &Path, client_build: u32) -> Result<Vec<Packet>> {
    let mut packets = Vec::new();
    let mut session_count = 0;

    for path in session::session_paths(sessions_folder)? {
        let session = session::load(&path)?;

        if session.info.client_build.is_some_and(|build| build != client_build) {
            log::info!("skipped {}: captured from another client build", path.display());
            continue;
        }

        log_losses(&path, &session);
        packets.extend(session.packets.into_iter().filter(|packet| !packet.is_injected));
        session_count += 1;
    }

    if session_count == 0 {
        log::warn!(
            "no session in {} was captured from this client build, so no field is named from traffic",
            sessions_folder.display()
        );
    }

    log::info!("read {} packets from {session_count} sessions", packets.len());

    Ok(packets)
}

fn log_losses(path: &Path, session: &Session) {
    let missed = session.missed;

    if missed.total() > 0 {
        log::warn!(
            "{}: the agent missed {} packets, {} dropped and {} unreadable",
            path.display(),
            missed.total(),
            missed.dropped,
            missed.unreadable
        );
    }

    if session.is_truncated {
        log::warn!(
            "{}: ends inside a packet; everything before it was read",
            path.display()
        );
    }
}

fn read_references(folder: &Path) -> Result<Vec<Reference>> {
    let entries = fs::read_dir(folder).with_context(|| format!("cannot list {}", folder.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "proto"))
        .collect();

    paths.sort_by_key(|path| Reverse(version_in_name(&file_name(path))));

    let references: Vec<Reference> = paths.iter().filter_map(|path| read_reference(path)).collect();
    let labels: Vec<&str> = references.iter().map(|reference| reference.label.as_str()).collect();

    log::info!("read {} references: {}", references.len(), labels.join(", "));

    Ok(references)
}

fn read_reference(path: &Path) -> Option<Reference> {
    let parsed = fs::read_to_string(path)
        .map_err(anyhow::Error::from)
        .and_then(|text| ProtoSchema::parse(&text));

    match parsed {
        Ok(schema) => Some(Reference {
            label: file_name(path),
            schema,
        }),
        Err(error) => {
            log::warn!("skipped the reference {}: {error:#}", path.display());
            None
        }
    }
}

fn version_in_name(name: &str) -> Vec<u32> {
    let start = name
        .find(|character: char| character.is_ascii_digit())
        .unwrap_or(name.len());

    name[start..].split('.').map_while(|part| part.parse().ok()).collect()
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn log_summary(summary: &RecoverySummary) {
    log::info!(
        "{} packets, {} of them of no known command; {} Excel id columns",
        summary.packets,
        summary.packets_without_message,
        summary.excel_id_columns
    );
    log::info!(
        "{} fields seen in traffic, {} of them obfuscated; {} obfuscated fields and {} obfuscated messages have a \
         suggestion",
        summary.observed_fields,
        summary.observed_obfuscated_fields,
        summary.obfuscated_fields_with_suggestion,
        summary.obfuscated_messages_with_suggestion
    );

    for check in &summary.source_checks {
        log_source_check(check, "readable names");
    }

    if summary.consensus_names == 0 {
        return;
    }

    log::info!(
        "{} obfuscated field names have one name from several references",
        summary.consensus_names
    );

    for check in &summary.consensus_checks {
        log_source_check(check, "names the references agree on");
    }
}

fn log_source_check(check: &SourceCheck, known_names: &str) {
    log::info!(
        "{:?} on {} {known_names}: {} exact and {} related; {} of the {} names strong enough to apply are exact",
        check.source,
        check.names_checked,
        check.exact,
        check.related,
        check.applied_exact,
        check.applied
    );
}

fn log_capture_targets(recovery: &RecoveryReport) {
    let targets = &recovery.capture_targets;
    let most_wanted: Vec<String> = targets
        .iter()
        .take(CAPTURE_TARGETS_SHOWN)
        .map(|target| {
            format!(
                "{} (cmd {}, {} fields)",
                target.message, target.cmd_id, target.unnamed_fields
            )
        })
        .collect();

    log::info!(
        "{} commands were never captured; these hold the most fields only traffic can name: {}",
        targets.len(),
        most_wanted.join(", ")
    );
}

fn log_stats(proto: &str) -> Result<()> {
    let stats = SchemaStats::of(proto).context("the recovered proto does not parse")?;

    log::info!("{}", stats.obfuscated_summary());

    Ok(())
}
