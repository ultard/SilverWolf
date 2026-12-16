mod attributes;
mod definitions;
mod ids;
mod type_ref;

use std::collections::HashMap;

use pe::{Layout, Section};

pub use attributes::{Access, FieldAttributes, MethodAttributes, TypeAttributes, Visibility};
pub use definitions::{
    Constant, Event, Field, GenericContainer, Image, Method, Parameter, Property, TypeDefinition, Usage, UsageTarget,
};
pub use ids::{
    ArrayTypeId, GenericClassId, GenericInstanceId, GenericParameterId, ImageId, MethodId, MethodSpecId, TypeId,
    TypeRefId,
};
pub use type_ref::{ArrayType, GenericClass, GenericMethod, GenericParameter, MethodSpec, TypeRef, TypeRefKind};

use crate::Warning;
use crate::code::WrapperName;

pub struct Metadata {
    pub(crate) game_assembly: Vec<u8>,
    pub(crate) layout: BinaryLayout,
    pub(crate) images: Vec<Image>,
    pub(crate) types: Vec<TypeDefinition>,
    pub(crate) methods: Vec<Method>,
    pub(crate) type_refs: Vec<TypeRef>,
    pub(crate) array_types: Vec<Option<ArrayType>>,
    pub(crate) generic_parameters: Vec<GenericParameter>,
    pub(crate) generic_classes: Vec<Option<GenericClass>>,
    pub(crate) generic_instances: Vec<Option<Vec<TypeRefId>>>,
    pub(crate) generic_methods: Vec<GenericMethod>,
    pub(crate) usages: Vec<Usage>,
    pub(crate) wrapper_names: HashMap<u64, WrapperName>,
    pub(crate) warnings: Vec<Warning>,
    pub(crate) reflection_names: Vec<String>,
}

impl Metadata {
    pub fn game_assembly(&self) -> pe::Image<'_> {
        pe::Image::parse(&self.game_assembly, Layout::File).expect("GameAssembly.dll parsed when the metadata loaded")
    }

    pub fn layout(&self) -> &BinaryLayout {
        &self.layout
    }

    pub fn image_base(&self) -> u64 {
        self.layout.image_base
    }

    pub fn images(&self) -> &[Image] {
        &self.images
    }

    pub fn image(&self, id: ImageId) -> &Image {
        &self.images[id.index()]
    }

    pub fn types(&self) -> &[TypeDefinition] {
        &self.types
    }

    pub fn type_definition(&self, id: TypeId) -> &TypeDefinition {
        &self.types[id.index()]
    }

    pub fn get_type_definition(&self, id: TypeId) -> Option<&TypeDefinition> {
        self.types.get(id.index())
    }

    pub fn type_ids(&self) -> impl Iterator<Item = TypeId> + use<> {
        (0..self.types.len() as u32).map(TypeId)
    }

    pub fn type_ids_by_image(&self) -> Vec<TypeId> {
        self.images.iter().flat_map(Image::type_ids).collect()
    }

    pub fn methods(&self) -> &[Method] {
        &self.methods
    }

    pub fn method(&self, id: MethodId) -> &Method {
        &self.methods[id.index()]
    }

    pub fn methods_of(&self, type_definition: &TypeDefinition) -> impl Iterator<Item = (MethodId, &Method)> {
        type_definition
            .method_ids()
            .map(|method_id| (method_id, &self.methods[method_id.index()]))
    }

    pub fn type_ref(&self, id: TypeRefId) -> Option<&TypeRef> {
        self.type_refs.get(id.index())
    }

    pub fn type_ref_kind(&self, id: TypeRefId) -> Option<TypeRefKind> {
        self.type_ref(id).map(|type_ref| type_ref.kind)
    }

    pub fn type_ref_count(&self) -> usize {
        self.type_refs.len()
    }

    pub fn array_type(&self, id: ArrayTypeId) -> Option<&ArrayType> {
        self.array_types.get(id.index())?.as_ref()
    }

    pub fn generic_parameter(&self, id: GenericParameterId) -> Option<&GenericParameter> {
        self.generic_parameters.get(id.index())
    }

    pub fn generic_class_ids(&self) -> impl Iterator<Item = GenericClassId> + use<> {
        (0..self.generic_classes.len() as u32).map(GenericClassId)
    }

    pub fn generic_class(&self, id: GenericClassId) -> Option<&GenericClass> {
        self.generic_classes.get(id.index())?.as_ref()
    }

    pub fn generic_instance(&self, id: GenericInstanceId) -> Option<&[TypeRefId]> {
        self.generic_instances.get(id.index())?.as_deref()
    }

    pub fn generic_class_arguments(&self, id: GenericClassId) -> Option<&[TypeRefId]> {
        self.generic_instance(self.generic_class(id)?.instance?)
    }

    pub fn generic_methods(&self) -> &[GenericMethod] {
        &self.generic_methods
    }

    pub fn usages(&self) -> &[Usage] {
        &self.usages
    }

    pub fn wrapper_name(&self, rva: u64) -> Option<&WrapperName> {
        self.wrapper_names.get(&rva)
    }

    pub fn wrapper_names(&self) -> &HashMap<u64, WrapperName> {
        &self.wrapper_names
    }

    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryLayout {
    pub image_base: u64,
    pub time_date_stamp: u32,
    pub size_of_image: u32,
    pub register_function: u32,
    pub code_registration: u32,
    pub metadata_registration: u32,
    pub metadata_usages: u32,
    pub header: u32,
    pub payload_offset: u32,
    pub type_ref_table: u32,
    pub type_ref_format: TypeRefFormat,
    pub sections: Vec<Section>,
}

impl BinaryLayout {
    pub fn file_offset(&self, rva: u64) -> Option<u32> {
        let rva = u32::try_from(rva).ok()?;
        let section = self.sections.iter().find(|section| section.contains_rva(rva))?;
        let offset_in_section = rva - section.virtual_address;

        (offset_in_section < section.raw_size).then(|| section.raw_offset + offset_in_section)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeRefFormat {
    /// `{data: u32, attributes: u16, kind: u8, bits: u8}`.
    Packed,
    /// `{data: u64, attributes: u16, kind: u8, bits: u8, padding: u32}`, where data may point at another entry.
    Pointer,
}

impl TypeRefFormat {
    pub fn stride(self) -> u32 {
        match self {
            TypeRefFormat::Packed => 8,
            TypeRefFormat::Pointer => 16,
        }
    }
}
