#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    CompilerControlled,
    Private,
    FamilyAndAssembly,
    Assembly,
    Family,
    FamilyOrAssembly,
    Public,
}

impl Access {
    fn from_bits(bits: u16) -> Option<Self> {
        Some(match bits & 0x7 {
            0 => Self::CompilerControlled,
            1 => Self::Private,
            2 => Self::FamilyAndAssembly,
            3 => Self::Assembly,
            4 => Self::Family,
            5 => Self::FamilyOrAssembly,
            6 => Self::Public,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    NotPublic,
    Public,
    NestedPublic,
    NestedPrivate,
    NestedFamily,
    NestedAssembly,
    NestedFamilyAndAssembly,
    NestedFamilyOrAssembly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TypeAttributes(pub u32);

impl TypeAttributes {
    pub const PUBLIC: u32 = 0x0001;
    pub const EXPLICIT_LAYOUT: u32 = 0x0010;
    pub const INTERFACE: u32 = 0x0020;
    pub const ABSTRACT: u32 = 0x0080;
    pub const SEALED: u32 = 0x0100;

    pub fn visibility(self) -> Visibility {
        match self.0 & 0x7 {
            1 => Visibility::Public,
            2 => Visibility::NestedPublic,
            3 => Visibility::NestedPrivate,
            4 => Visibility::NestedFamily,
            5 => Visibility::NestedAssembly,
            6 => Visibility::NestedFamilyAndAssembly,
            7 => Visibility::NestedFamilyOrAssembly,
            _ => Visibility::NotPublic,
        }
    }

    pub fn is_interface(self) -> bool {
        self.0 & Self::INTERFACE != 0
    }

    pub fn has_explicit_layout(self) -> bool {
        self.0 & 0x0018 == Self::EXPLICIT_LAYOUT
    }

    pub fn is_abstract(self) -> bool {
        self.0 & Self::ABSTRACT != 0
    }

    pub fn is_sealed(self) -> bool {
        self.0 & Self::SEALED != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FieldAttributes(pub u16);

impl FieldAttributes {
    pub const PRIVATE: u16 = 0x0001;
    pub const PUBLIC: u16 = 0x0006;
    pub const STATIC: u16 = 0x0010;
    pub const INIT_ONLY: u16 = 0x0020;
    pub const LITERAL: u16 = 0x0040;
    pub const HAS_FIELD_RVA: u16 = 0x0100;

    pub fn access(self) -> Option<Access> {
        Access::from_bits(self.0)
    }

    pub fn is_static(self) -> bool {
        self.0 & Self::STATIC != 0
    }

    pub fn is_init_only(self) -> bool {
        self.0 & Self::INIT_ONLY != 0
    }

    pub fn is_literal(self) -> bool {
        self.0 & Self::LITERAL != 0
    }

    pub fn has_field_rva(self) -> bool {
        self.0 & Self::HAS_FIELD_RVA != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MethodAttributes(pub u16);

impl MethodAttributes {
    pub const PUBLIC: u16 = 0x0006;
    pub const FAMILY: u16 = 0x0004;
    pub const STATIC: u16 = 0x0010;
    pub const FINAL: u16 = 0x0020;
    pub const VIRTUAL: u16 = 0x0040;
    pub const NEW_SLOT: u16 = 0x0100;
    pub const ABSTRACT: u16 = 0x0400;
    pub const PINVOKE_IMPL: u16 = 0x2000;

    pub fn access(self) -> Option<Access> {
        Access::from_bits(self.0)
    }

    pub fn is_public(self) -> bool {
        self.access() == Some(Access::Public)
    }

    pub fn is_static(self) -> bool {
        self.0 & Self::STATIC != 0
    }

    pub fn is_final(self) -> bool {
        self.0 & Self::FINAL != 0
    }

    pub fn is_virtual(self) -> bool {
        self.0 & Self::VIRTUAL != 0
    }

    pub fn is_new_slot(self) -> bool {
        self.0 & Self::NEW_SLOT != 0
    }

    pub fn is_abstract(self) -> bool {
        self.0 & Self::ABSTRACT != 0
    }

    pub fn is_pinvoke(self) -> bool {
        self.0 & Self::PINVOKE_IMPL != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_is_the_low_three_bits() {
        assert_eq!(MethodAttributes(0x0046).access(), Some(Access::Public));
        assert_eq!(FieldAttributes(0x0007).access(), None);
        assert_eq!(TypeAttributes(0x0102).visibility(), Visibility::NestedPublic);
    }
}
