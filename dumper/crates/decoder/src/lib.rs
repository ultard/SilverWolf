mod layout;
mod lookup;
mod presence_bits;
mod program;
mod readers;
mod shape;
mod subclass_tags;
mod tag_switch;
mod values;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use serde_json::Value;

use metadata::Metadata;
use metadata::model::TypeId;

use layout::{RowLayout, row_layout};
use subclass_tags::SubclassTags;
use values::ValueReader;

pub use program::Program;
pub use readers::RowReaders;
pub use shape::{Primitive, Shape, shape};

const JSON_ENUM_CATEGORY: &str = "RPG.GameCore.JsonEnumCategory";
const TASK_CLASS: &str = "RPG.GameCore.TaskConfig";
const PROPERTY_ADSORPTION_CLASS: &str = "RPG.GameCore.PropertyAdsorptionConfig";
const DYNAMIC_VALUE_READ_TYPE: &str = "RPG.GameCore.DynamicValueReadType";

pub struct Decoder<'a> {
    program: Program<'a>,
    readers: RowReaders,
    subclass_tags: SubclassTags,
    json_enum_category: Option<TypeId>,
    dynamic_value_lookup: Option<DynamicValueLookup>,
    layouts: Mutex<HashMap<TypeId, Arc<Result<RowLayout, String>>>>,
    enums: Mutex<HashMap<TypeId, Arc<EnumType>>>,
}

struct DynamicValueLookup {
    type_id: TypeId,
    task: TypeId,
    property_adsorption: TypeId,
    read_type: TypeId,
}

struct EnumType {
    is_signed: bool,
    name_by_value: HashMap<i64, String>,
}

impl<'a> Decoder<'a> {
    pub fn new(metadata: &'a Metadata) -> Result<Self> {
        let program = Program::new(metadata);
        let readers = RowReaders::find(metadata)?;
        let subclass_tags = SubclassTags::find(&program, &readers);
        let dynamic_value_lookup = dynamic_value_lookup(&program)?;

        Ok(Self {
            json_enum_category: metadata.type_named(JSON_ENUM_CATEGORY),
            program,
            readers,
            subclass_tags,
            dynamic_value_lookup,
            layouts: Mutex::default(),
            enums: Mutex::default(),
        })
    }

    pub fn program(&self) -> &Program<'a> {
        &self.program
    }

    pub fn metadata(&self) -> &'a Metadata {
        self.program.metadata
    }

    pub fn readers(&self) -> &RowReaders {
        &self.readers
    }

    pub fn read_rows(&self, bytes: &[u8], row_type: TypeId) -> Result<Vec<Value>> {
        let mut reader = ValueReader::new(self, bytes);
        let rows = reader.read_rows(row_type)?;

        if reader.remaining() != 0 {
            bail!("{} bytes are left after {} rows", reader.remaining(), rows.len());
        }

        Ok(rows)
    }

    pub fn read_object(&self, bytes: &[u8], type_id: TypeId) -> Result<Value> {
        let mut reader = ValueReader::new(self, bytes);
        let object = reader.read_definition(type_id)?;

        if reader.remaining() != 0 {
            bail!("{} bytes are left after the object", reader.remaining());
        }

        Ok(object)
    }

    pub fn tagged_ancestors(&self, type_id: TypeId) -> Vec<TypeId> {
        let mut ancestors = Vec::new();
        let mut current = type_id;

        while let Some(parent) = self.program.metadata.base_class(current) {
            if self.subclass_tags.subclasses(parent).is_some() {
                ancestors.push(parent);
            }

            current = parent;
        }

        ancestors
    }

    fn layout(&self, type_id: TypeId) -> Arc<Result<RowLayout, String>> {
        if let Some(layout) = self.layouts.lock().expect("layout cache poisoned").get(&type_id) {
            return layout.clone();
        }

        let layout = row_layout(&self.program, &self.readers, type_id, self.subclass_tags.body(type_id))
            .map_err(|error| format!("{error:#}"));
        let layout = Arc::new(layout);

        self.layouts
            .lock()
            .expect("layout cache poisoned")
            .insert(type_id, layout.clone());

        layout
    }

    fn enum_type(&self, type_id: TypeId) -> Arc<EnumType> {
        if let Some(enum_type) = self.enums.lock().expect("enum cache poisoned").get(&type_id) {
            return enum_type.clone();
        }

        let metadata = self.metadata();
        let value_kind = self
            .program
            .metadata
            .type_definition(type_id)
            .enum_value_field()
            .and_then(|field| metadata.type_ref_kind(field.type_ref));
        let enum_type = Arc::new(EnumType {
            is_signed: values::is_signed_enum(value_kind),
            name_by_value: self.program.metadata.enum_names(type_id),
        });

        self.enums
            .lock()
            .expect("enum cache poisoned")
            .insert(type_id, enum_type.clone());

        enum_type
    }
}

fn dynamic_value_lookup(program: &Program) -> Result<Option<DynamicValueLookup>> {
    let Some(type_id) = lookup::find_lookup_type(program) else {
        return Ok(None);
    };
    let class = |name: &str| match program.metadata.type_named(name) {
        Some(type_id) => Ok(type_id),
        None => bail!("the client has no {name}"),
    };

    Ok(Some(DynamicValueLookup {
        type_id,
        task: class(TASK_CLASS)?,
        property_adsorption: class(PROPERTY_ADSORPTION_CLASS)?,
        read_type: class(DYNAMIC_VALUE_READ_TYPE)?,
    }))
}
