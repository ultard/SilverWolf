use std::path::PathBuf;

use clap::{Parser, ValueEnum};

/// Dumps a game install into `dumps/<client version>` inside it.
#[derive(Parser)]
#[command(name = "dumper")]
pub struct Args {
    /// The game install. Defaults to the install the dumper sits in.
    #[arg(long)]
    pub game: Option<PathBuf>,

    /// Where the dump goes. Defaults to `dumps/<client version>` inside the install.
    #[arg(long)]
    pub out: Option<PathBuf>,

    /// A folder of proto files recovered for earlier client versions, whose names recovery weighs as votes.
    #[arg(long)]
    pub references: Option<PathBuf>,

    /// What to dump. Defaults to everything.
    #[arg(value_enum)]
    pub steps: Vec<Step>,
}

/// The steps run in the order they are declared, as config and recovery read what earlier steps find.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum Step {
    /// dump.cs, il2cpp.h, script.json and string-literals.json.
    Metadata,
    /// One JSON file of rows per Excel table, at its path under `BakedConfig/`.
    Excel,
    /// One decompiled source file per Lua script, at its path in the script list.
    Lua,
    /// One JSON file per config file, at its path under `BakedConfig/`.
    Config,
    /// obfuscated.proto, with the game code that touches each message field in protocol-xrefs.json and the functions
    /// that load each string in string-xrefs.json.
    Protocol,
    /// recovered.proto, named from the captured sessions, the Excel tables and the references, with the evidence in
    /// protocol-recovery.json and the names for IDA in ida-names.json.
    Recovery,
}

impl Step {
    pub fn folder(self) -> &'static str {
        match self {
            Step::Metadata => "metadata",
            Step::Excel => "excel",
            Step::Lua => "lua",
            Step::Config => "config",
            Step::Protocol | Step::Recovery => "protocol",
        }
    }
}

impl Args {
    pub fn steps(&self) -> Vec<Step> {
        if self.steps.is_empty() {
            return Step::value_variants().to_vec();
        }

        let mut steps = self.steps.clone();
        steps.sort_unstable();
        steps.dedup();

        steps
    }
}
