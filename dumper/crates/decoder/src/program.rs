use metadata::Metadata;
use metadata::code::Code;
use metadata::query::UsageIndex;

pub struct Program<'a> {
    pub metadata: &'a Metadata,
    pub code: Code<'a>,
    pub usages: UsageIndex<'a>,
}

impl<'a> Program<'a> {
    pub fn new(metadata: &'a Metadata) -> Self {
        Self {
            metadata,
            code: Code::new(metadata),
            usages: UsageIndex::new(metadata),
        }
    }
}
