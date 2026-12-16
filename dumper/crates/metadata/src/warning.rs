use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    TablePointerOutside {
        pointer_rva: u32,
    },
    Undecoded {
        table: &'static str,
        missing: usize,
        total: usize,
    },
    UnresolvedUsages {
        unresolved: usize,
        total: usize,
    },
}

impl fmt::Display for Warning {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TablePointerOutside { pointer_rva } => write!(
                formatter,
                "the table pointer at rva {pointer_rva:#x} points outside GameAssembly.dll"
            ),
            Self::Undecoded { table, missing, total } => {
                write!(formatter, "{missing} of {total} {table} did not decode")
            }
            Self::UnresolvedUsages { unresolved, total } => write!(
                formatter,
                "{unresolved} of {total} metadata usages name nothing and were left out"
            ),
        }
    }
}
