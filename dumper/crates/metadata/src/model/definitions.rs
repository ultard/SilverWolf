use std::ops::Range;

use super::{
    FieldAttributes, GenericParameterId, ImageId, MethodAttributes, MethodId, MethodSpec, MethodSpecId, TypeAttributes,
    TypeId, TypeRefId,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub name: String,
    pub(crate) types: Range<u32>,
}

impl Image {
    pub fn type_ids(&self) -> impl Iterator<Item = TypeId> + use<> {
        self.types.clone().map(TypeId)
    }

    pub fn type_count(&self) -> u32 {
        self.types.len() as u32
    }

    pub fn position_of(&self, id: TypeId) -> Option<u32> {
        self.types.contains(&id.0).then(|| id.0 - self.types.start)
    }

    pub fn assembly_name(&self) -> &str {
        self.name.strip_suffix(".dll").unwrap_or(&self.name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeDefinition {
    pub namespace: String,
    pub name: String,
    pub image: ImageId,
    pub attributes: TypeAttributes,
    pub is_value_type: bool,
    pub is_enum: bool,
    pub parent: Option<TypeRefId>,
    pub declaring_type: Option<TypeId>,
    pub interfaces: Vec<TypeRefId>,
    pub generic_container: Option<GenericContainer>,
    pub first_field: u32,
    pub fields: Vec<Field>,
    pub(crate) methods: Range<u32>,
    pub first_property: u32,
    pub properties: Vec<Property>,
    pub first_event: u32,
    pub events: Vec<Event>,
}

impl TypeDefinition {
    pub fn method_ids(&self) -> impl Iterator<Item = MethodId> + use<> {
        self.methods.clone().map(MethodId)
    }

    pub fn method_count(&self) -> u32 {
        self.methods.len() as u32
    }

    pub fn is_interface(&self) -> bool {
        self.attributes.is_interface()
    }

    pub fn enum_value_field(&self) -> Option<&Field> {
        self.fields
            .iter()
            .find(|field| !field.attributes.is_literal() && !field.attributes.is_static())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenericContainer {
    pub parameter_start: u32,
    pub parameter_count: u32,
}

impl GenericContainer {
    pub fn parameter_ids(&self) -> impl Iterator<Item = GenericParameterId> + use<> {
        (self.parameter_start..self.parameter_start + self.parameter_count).map(GenericParameterId)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub type_ref: TypeRefId,
    pub attributes: FieldAttributes,
    pub offset: u32,
    pub constant: Option<Constant>,
}

impl Field {
    pub fn is_instance(&self) -> bool {
        !self.attributes.is_static()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Integer(i128),
    Single(f32),
    Double(f64),
    String(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    pub name: String,
    pub declaring_type: Option<TypeId>,
    pub attributes: MethodAttributes,
    pub slot: Option<u16>,
    pub return_type: TypeRefId,
    pub parameters: Vec<Parameter>,
    pub rva: u64,
    pub invoker_rva: Option<u64>,
}

impl Method {
    pub fn is_public(&self) -> bool {
        self.attributes.is_public()
    }

    pub fn is_constructor(&self) -> bool {
        self.name.ends_with(".ctor") || self.name.ends_with(".cctor")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub type_ref: TypeRefId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    pub has_getter: bool,
    pub has_setter: bool,
    pub getter: Option<MethodId>,
    pub setter: Option<MethodId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub type_ref: Option<TypeRefId>,
    pub add: Option<MethodId>,
    pub remove: Option<MethodId>,
    pub raise: Option<MethodId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub slot: u64,
    pub target: UsageTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageTarget {
    TypeInfo(TypeRefId),
    Method(MethodId),
    StringLiteral(String),
    MethodSpec { id: MethodSpecId, spec: MethodSpec },
}

impl UsageTarget {
    pub fn method(&self) -> Option<MethodId> {
        match self {
            Self::Method(method) => Some(*method),
            Self::MethodSpec { spec, .. } => Some(spec.method),
            Self::TypeInfo(_) | Self::StringLiteral(_) => None,
        }
    }
}
