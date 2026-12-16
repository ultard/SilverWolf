use std::mem;
use std::path::{Path, PathBuf};

use anyhow::Result;

use config::PathHints;
use install::GameInstall;
use metadata::Metadata;
use protocol::report::ProtocolReport;

use crate::args::Step;
use crate::steps;
use crate::steps::excel::TableFindings;
use crate::steps::recovery::Evidence;

pub struct Dump {
    install: GameInstall,
    references: Option<PathBuf>,
    metadata: Option<Metadata>,
    tables: Option<TableFindings>,
    lua_hints: Option<PathHints>,
    protocol: Option<ProtocolReport>,
}

impl Dump {
    pub fn new(install: GameInstall, references: Option<PathBuf>) -> Self {
        Self {
            install,
            references,
            metadata: None,
            tables: None,
            lua_hints: None,
            protocol: None,
        }
    }

    pub fn run(&mut self, step: Step, folder: &Path) -> Result<()> {
        let install = &self.install;

        match step {
            Step::Metadata => {
                steps::metadata::write(found(&mut self.metadata, || steps::metadata::load(install))?, folder)
            }
            Step::Excel => {
                let metadata = found(&mut self.metadata, || steps::metadata::load(install))?;
                self.tables = Some(steps::excel::write(install, metadata, folder)?);

                Ok(())
            }
            Step::Lua => {
                self.lua_hints = Some(steps::lua::write(install, folder)?);

                Ok(())
            }
            Step::Config => self.config(folder),
            Step::Protocol => {
                let metadata = found(&mut self.metadata, || steps::metadata::load(install))?;
                self.protocol = Some(steps::protocol::write(metadata, folder)?);

                Ok(())
            }
            Step::Recovery => self.recovery(folder),
        }
    }

    fn config(&mut self, folder: &Path) -> Result<()> {
        let install = &self.install;
        let metadata = found(&mut self.metadata, || steps::metadata::load(install))?;
        let tables = found(&mut self.tables, || steps::excel::findings(install, metadata))?;
        let lua_hints = match self.lua_hints.take() {
            Some(hints) => hints,
            None => steps::lua::hints(install)?,
        };
        let hints = mem::take(&mut tables.path_hints).merged(lua_hints);

        steps::config::write(install, metadata, &hints, folder)
    }

    fn recovery(&mut self, folder: &Path) -> Result<()> {
        let install = &self.install;
        let metadata = found(&mut self.metadata, || steps::metadata::load(install))?;
        let report = found(&mut self.protocol, || steps::protocol::report(metadata))?;
        let tables = found(&mut self.tables, || steps::excel::findings(install, metadata))?;
        let evidence = Evidence {
            install,
            id_columns: &tables.id_columns,
            references: self.references.as_deref(),
        };

        steps::recovery::write(metadata, report, &evidence, folder)
    }
}

fn found<T>(slot: &mut Option<T>, compute: impl FnOnce() -> Result<T>) -> Result<&mut T> {
    match slot {
        Some(value) => Ok(value),
        None => Ok(slot.insert(compute()?)),
    }
}
