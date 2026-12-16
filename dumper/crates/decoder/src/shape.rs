use metadata::{
    Metadata,
    model::{TypeId, TypeRefId, TypeRefKind},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    Primitive(Primitive),
    String,
    Definition(TypeId),
    Array(Box<Shape>),
    Generic { definition: TypeId, arguments: Vec<Shape> },
    Object,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primitive {
    Bool,
    Char,
    SByte,
    Byte,
    Int16,
    UInt16,
    Int32,
    UInt32,
    Int64,
    UInt64,
    Single,
    Double,
    IntPtr,
    UIntPtr,
}

pub fn shape(metadata: &Metadata, id: TypeRefId) -> Shape {
    let Some(kind) = metadata.type_ref_kind(id) else {
        return Shape::Unsupported;
    };

    let primitive = match kind {
        TypeRefKind::Boolean => Primitive::Bool,
        TypeRefKind::Char => Primitive::Char,
        TypeRefKind::SByte => Primitive::SByte,
        TypeRefKind::Byte => Primitive::Byte,
        TypeRefKind::Int16 => Primitive::Int16,
        TypeRefKind::UInt16 => Primitive::UInt16,
        TypeRefKind::Int32 => Primitive::Int32,
        TypeRefKind::UInt32 => Primitive::UInt32,
        TypeRefKind::Int64 => Primitive::Int64,
        TypeRefKind::UInt64 => Primitive::UInt64,
        TypeRefKind::Single => Primitive::Single,
        TypeRefKind::Double => Primitive::Double,
        TypeRefKind::IntPtr => Primitive::IntPtr,
        TypeRefKind::UIntPtr => Primitive::UIntPtr,
        TypeRefKind::String => return Shape::String,
        TypeRefKind::Class(id) | TypeRefKind::ValueType(id) => return Shape::Definition(id),
        TypeRefKind::Object(_) => return Shape::Object,
        TypeRefKind::SzArray(element) => return Shape::Array(Box::new(shape(metadata, element))),
        TypeRefKind::GenericInstance(class) => {
            let Some(generic) = metadata.generic_class(class) else {
                return Shape::Unsupported;
            };
            let arguments = metadata
                .generic_class_arguments(class)
                .unwrap_or_default()
                .iter()
                .map(|&argument| shape(metadata, argument))
                .collect();

            return Shape::Generic {
                definition: generic.definition,
                arguments,
            };
        }
        _ => return Shape::Unsupported,
    };

    Shape::Primitive(primitive)
}
