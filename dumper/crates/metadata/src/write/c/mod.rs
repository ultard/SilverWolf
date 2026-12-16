mod ident;
mod registry;

pub use ident::{avoid_reserved, fix_name, unique_name};
pub use registry::Registry;

use crate::model::{
    ArrayTypeId, GenericClassId, GenericParameterId, Metadata, MethodId, TypeId, TypeRefId, TypeRefKind,
};

const OBJECT: &str = "Il2CppObject*";

#[derive(Clone, Copy)]
pub struct GenericArguments<'a> {
    pub first_parameter: u32,
    pub types: &'a [TypeRefId],
}

impl GenericArguments<'_> {
    pub const NONE: GenericArguments<'static> = GenericArguments {
        first_parameter: 0,
        types: &[],
    };

    fn resolve(&self, parameter: GenericParameterId) -> Option<TypeRefId> {
        let position = parameter.0.checked_sub(self.first_parameter)?;

        self.types.get(position as usize).copied()
    }
}

pub struct CTypes<'a> {
    pub metadata: &'a Metadata,
    pub registry: &'a Registry,
    pub arrays: Vec<(String, String)>,
}

impl<'a> CTypes<'a> {
    pub fn new(metadata: &'a Metadata, registry: &'a Registry) -> Self {
        Self {
            metadata,
            registry,
            arrays: Vec::new(),
        }
    }

    pub fn of(&mut self, id: TypeRefId, arguments: GenericArguments<'_>) -> String {
        let Some(&type_ref) = self.metadata.type_ref(id) else {
            return OBJECT.to_owned();
        };

        match type_ref.kind {
            TypeRefKind::Pointer(inner) | TypeRefKind::ByReference(inner) => format!("{}*", self.of(inner, arguments)),
            TypeRefKind::ValueType(definition) => self.value_type(definition, arguments),
            TypeRefKind::Class(definition) => self.class(definition),
            TypeRefKind::TypeParameter(parameter) => match arguments.resolve(parameter) {
                Some(argument) => self.of(argument, GenericArguments::NONE),
                None => OBJECT.to_owned(),
            },
            TypeRefKind::Array(array) => self.multidimensional_array(array, arguments),
            TypeRefKind::SzArray(element) => self.array(element, arguments),
            TypeRefKind::GenericInstance(class) => self.generic_instance(class),
            kind => primitive(kind).to_owned(),
        }
    }

    pub fn class(&self, id: TypeId) -> String {
        match self.registry.type_name(id) {
            Some(name) => format!("{name}_o*"),
            None => OBJECT.to_owned(),
        }
    }

    fn value_type(&mut self, id: TypeId, arguments: GenericArguments<'_>) -> String {
        let Some(definition) = self.metadata.get_type_definition(id) else {
            return OBJECT.to_owned();
        };

        if !definition.is_enum {
            return self.class(id);
        }

        match definition.enum_value_field() {
            Some(value) => self.of(value.type_ref, arguments),
            None => "int32_t".to_owned(),
        }
    }

    fn generic_instance(&self, id: GenericClassId) -> String {
        if let Some(name) = self.registry.generic_class_name(id) {
            return format!("{name}_o*");
        }

        match self.metadata.generic_class(id) {
            Some(class) => self.class(class.definition),
            None => OBJECT.to_owned(),
        }
    }

    fn multidimensional_array(&mut self, id: ArrayTypeId, arguments: GenericArguments<'_>) -> String {
        match self.metadata.array_type(id) {
            Some(array) => self.array(array.element, arguments),
            None => OBJECT.to_owned(),
        }
    }

    fn array(&mut self, element: TypeRefId, arguments: GenericArguments<'_>) -> String {
        let element = self.substitute(element, arguments);
        let element_name = self.metadata.reflection_name(element);
        let (struct_name, element_type) = match self.registry.by_full_name(element_name) {
            Some(known) => (format!("{known}_array"), format!("{known}_o*")),
            None => {
                let element_type = self.of(element, arguments);
                let base = element_type.strip_suffix("_o*").unwrap_or(&element_type);

                (format!("{}_array", base.trim_end_matches('*')), "void*".to_owned())
            }
        };

        self.arrays.push((struct_name.clone(), element_type));

        format!("{struct_name}*")
    }

    fn substitute(&self, element: TypeRefId, arguments: GenericArguments<'_>) -> TypeRefId {
        match self.metadata.type_ref_kind(element) {
            Some(TypeRefKind::TypeParameter(parameter)) => arguments.resolve(parameter).unwrap_or(element),
            _ => element,
        }
    }
}

fn primitive(kind: TypeRefKind) -> &'static str {
    match kind {
        TypeRefKind::Void => "void",
        TypeRefKind::Boolean => "bool",
        TypeRefKind::Char | TypeRefKind::UInt16 => "uint16_t",
        TypeRefKind::SByte => "int8_t",
        TypeRefKind::Byte => "uint8_t",
        TypeRefKind::Int16 => "int16_t",
        TypeRefKind::Int32 => "int32_t",
        TypeRefKind::UInt32 => "uint32_t",
        TypeRefKind::Int64 => "int64_t",
        TypeRefKind::UInt64 => "uint64_t",
        TypeRefKind::Single => "float",
        TypeRefKind::Double => "double",
        TypeRefKind::String => "System_String_o*",
        TypeRefKind::IntPtr => "intptr_t",
        TypeRefKind::UIntPtr => "uintptr_t",
        TypeRefKind::FunctionPointer => "Il2CppMethodPointer",
        _ => OBJECT,
    }
}

pub fn method_signature(
    types: &mut CTypes<'_>,
    method_id: MethodId,
    declaring_type: TypeId,
    name: &str,
) -> (String, String) {
    let metadata = types.metadata;
    let method = metadata.method(method_id);

    let type_struct = fix_name(types.registry.type_name(declaring_type).unwrap_or(""));
    let return_type = types.of(method.return_type, GenericArguments::NONE);

    let mut parameters = Vec::with_capacity(method.parameters.len() + 2);
    let mut codes = String::from(calling_code(metadata, method.return_type));

    if !method.attributes.is_static() {
        parameters.push(format!("{type_struct}_o* __this"));
        codes.push('i');
    }

    for (position, parameter) in method.parameters.iter().enumerate() {
        parameters.push(format!(
            "{} p{position}",
            types.of(parameter.type_ref, GenericArguments::NONE)
        ));
        codes.push(calling_code(metadata, parameter.type_ref));
    }

    parameters.push("const MethodInfo* method".to_owned());
    codes.push('i');

    let signature = format!(
        "{return_type} {type_struct}__{} ({});",
        fix_name(name),
        parameters.join(", ")
    );

    (signature, codes)
}

fn calling_code(metadata: &Metadata, id: TypeRefId) -> char {
    match metadata.type_ref_kind(id) {
        Some(TypeRefKind::Void) => 'v',
        Some(TypeRefKind::Int64 | TypeRefKind::UInt64) => 'j',
        Some(TypeRefKind::Single) => 'f',
        Some(TypeRefKind::Double) => 'd',
        _ => 'i',
    }
}
