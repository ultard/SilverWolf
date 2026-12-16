use super::{ArrayTypeId, GenericClassId, GenericInstanceId, GenericParameterId, MethodId, TypeId, TypeRefId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeRef {
    pub kind: TypeRefKind,
    pub attributes: u16,
    pub is_by_ref: bool,
}

impl TypeRef {
    pub fn definition(&self) -> Option<TypeId> {
        match self.kind {
            TypeRefKind::ValueType(id) | TypeRefKind::Class(id) | TypeRefKind::Object(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeRefKind {
    Void,
    Boolean,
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
    String,
    Pointer(TypeRefId),
    ByReference(TypeRefId),
    ValueType(TypeId),
    Class(TypeId),
    TypeParameter(GenericParameterId),
    Array(ArrayTypeId),
    GenericInstance(GenericClassId),
    TypedReference,
    IntPtr,
    UIntPtr,
    FunctionPointer,
    Object(TypeId),
    SzArray(TypeRefId),
    MethodParameter(GenericParameterId),
    Other(u8),
}

impl TypeRefKind {
    pub fn from_raw(code: u8, data: u32) -> Self {
        match code {
            0x01 => Self::Void,
            0x02 => Self::Boolean,
            0x03 => Self::Char,
            0x04 => Self::SByte,
            0x05 => Self::Byte,
            0x06 => Self::Int16,
            0x07 => Self::UInt16,
            0x08 => Self::Int32,
            0x09 => Self::UInt32,
            0x0A => Self::Int64,
            0x0B => Self::UInt64,
            0x0C => Self::Single,
            0x0D => Self::Double,
            0x0E => Self::String,
            0x0F => Self::Pointer(TypeRefId(data)),
            0x10 => Self::ByReference(TypeRefId(data)),
            0x11 => Self::ValueType(TypeId(data)),
            0x12 => Self::Class(TypeId(data)),
            0x13 => Self::TypeParameter(GenericParameterId(data)),
            0x14 => Self::Array(ArrayTypeId(data)),
            0x15 => Self::GenericInstance(GenericClassId(data)),
            0x16 => Self::TypedReference,
            0x18 => Self::IntPtr,
            0x19 => Self::UIntPtr,
            0x1B => Self::FunctionPointer,
            0x1C => Self::Object(TypeId(data)),
            0x1D => Self::SzArray(TypeRefId(data)),
            0x1E => Self::MethodParameter(GenericParameterId(data)),
            other => Self::Other(other),
        }
    }

    pub fn is_primitive_value(self) -> bool {
        matches!(
            self,
            Self::Boolean
                | Self::Char
                | Self::SByte
                | Self::Byte
                | Self::Int16
                | Self::UInt16
                | Self::Int32
                | Self::UInt32
                | Self::Int64
                | Self::UInt64
                | Self::Single
                | Self::Double
                | Self::IntPtr
                | Self::UIntPtr
        )
    }

    pub fn generic_parameter(self) -> Option<GenericParameterId> {
        match self {
            Self::TypeParameter(id) | Self::MethodParameter(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrayType {
    pub element: TypeRefId,
    pub rank: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericParameter {
    pub name: String,
    pub owner: u16,
    pub number: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenericClass {
    pub definition: TypeId,
    pub instance: Option<GenericInstanceId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MethodSpec {
    pub method: MethodId,
    pub class_instance: Option<GenericInstanceId>,
    pub method_instance: Option<GenericInstanceId>,
}

impl MethodSpec {
    pub fn is_method_generic(&self) -> bool {
        self.class_instance.is_none() && self.method_instance.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenericMethod {
    pub spec_id: super::MethodSpecId,
    pub spec: MethodSpec,
    pub rva: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_carry_what_they_point_at() {
        assert_eq!(TypeRefKind::from_raw(0x12, 7), TypeRefKind::Class(TypeId(7)));
        assert_eq!(
            TypeRefKind::from_raw(0x1E, 3),
            TypeRefKind::MethodParameter(GenericParameterId(3))
        );
        assert_eq!(TypeRefKind::from_raw(0x17, 0), TypeRefKind::Other(0x17));
    }
}
