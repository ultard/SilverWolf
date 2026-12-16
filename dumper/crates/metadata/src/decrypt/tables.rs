use super::Entry;

pub const IMAGE_SIZE: usize = 40;
pub const TYPE_DEFINITION_SIZE: usize = 0x46;
pub const FIELD_SIZE: usize = 8;
pub const METHOD_SIZE: usize = 26;
pub const PARAMETER_SIZE: usize = 8;
pub const PROPERTY_SIZE: usize = 10;
pub const EVENT_SIZE: usize = 14;
pub const GENERIC_CONTAINER_SIZE: usize = 16;
pub const GENERIC_PARAMETER_SIZE: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawImage {
    pub name: u32,
    pub type_start: u32,
    pub type_count: u32,
}

/// The first loop over images in global metadata init, before "The hash table exceeds its maximum size."
pub fn decode_image(entry: Entry<'_>, index: u32) -> RawImage {
    // v146 = ((0x120D0703 * ((0xE07C * v145) ^ 0x7538159E)) ^ 0x6032C9D3) + 0x2EBB0085;
    let key =
        ((index.wrapping_mul(0xE07C) ^ 0x7538159E).wrapping_mul(0x120D0703) ^ 0x6032C9D3).wrapping_add(0x2EBB0085);

    RawImage {
        // v148 = sub_392E220(v146 ^ *(_DWORD *)&v144[40 * v145 + 0xC] ^ 0x4D648371u);
        name: entry.u32(0x0C) ^ key ^ 0x4D648371,
        // *(_DWORD *)(v147 + v149) = v146 ^ *(_DWORD *)(v159 + 0x14) ^ 0x7BABEEA0;  then ^ 0x235AEAF5 at the use
        type_start: entry.u32(0x14) ^ key ^ 0x7BABEEA0 ^ 0x235AEAF5,
        // *(_DWORD *)(v147 + v149 + 80) = v146 ^ *(_DWORD *)(v159 + 4) ^ 0x10FEA394;  then ^ 0x7C06D18C at the use
        type_count: entry.u32(0x04) ^ key ^ 0x10FEA394 ^ 0x7C06D18C,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawTypeDefinition {
    pub namespace: u32,
    pub name: u32,
    pub flags: u32,
    /// Index into the type ref table, `None` for types without a parent.
    pub parent: Option<u32>,
    pub bitfield: u32,
    pub field_start: u32,
    pub field_count: u32,
    /// What the keys of the fields of this type derive from.
    pub field_key_seed: u32,
    /// `u32::MAX` for types without methods.
    pub method_start: u32,
    pub method_count: u32,
    pub property_start: u32,
    pub property_count: u32,
    pub event_start: u32,
    pub event_count: u32,
    pub nested_type_start: u32,
    pub nested_type_count: u32,
    pub interface_start: u32,
    pub interface_count: u32,
    /// `u16::MAX` for types that are not generic.
    pub generic_container: u16,
}

/// il2cpp_image_get_class and the readers of each member range.
pub fn decode_type_definition(entry: Entry<'_>) -> RawTypeDefinition {
    // if ( *(_DWORD *)(v38 + 4) != 0x48F95546 )  ... - 0x48F95547
    const NO_PARENT: u32 = 0x48F95546;
    const PARENT_BIAS: u32 = 0x48F95547;

    let raw_parent = entry.u32(0x04);
    let raw_field_start = entry.u32(0x20);

    RawTypeDefinition {
        // E8 ? ? ? ? FF C7 8B 46 50
        // v7 = *(_DWORD *)(v2 + 0x24) - 0xE2CD277;  v8 = *(_DWORD *)(v2 + 0x28) - 0x16029708;
        namespace: entry.u32(0x24).wrapping_sub(0xE2CD277),
        name: entry.u32(0x28).wrapping_sub(0x16029708),
        // LODWORD(declaring_type->static_fields) = *(_DWORD *)(v38 + 0x14) - 0x1127390;
        flags: entry.u32(0x14).wrapping_sub(0x1127390),
        parent: (raw_parent != NO_PARENT).then(|| raw_parent.wrapping_sub(PARENT_BIAS)),
        bitfield: entry.u32(0x38),
        // v34 = *(_DWORD *)(v33 + 0x20); v35 = v34 - 0x74853864;
        field_start: raw_field_start.wrapping_sub(0x74853864),
        // v23 = *(_WORD *)(*(_QWORD *)(v3 + 112) + 0x32LL) + 0x444D;
        field_count: u32::from(entry.u16(0x32).wrapping_add(0x444D)),
        field_key_seed: raw_field_start,
        // v35 = *(int *)(*(_QWORD *)(a1 + 0x70) + 8LL) ^ 0x1A7AF5FELL;
        method_start: entry.u32(0x08) ^ 0x1A7AF5FE,
        // if ( (unsigned __int16)++v329 >= (unsigned __int16)(*(_WORD *)(v328 + 0x34) + 0x5F93) )
        method_count: u32::from(entry.u16(0x34).wrapping_add(0x5F93)),
        // v41 = v32 + v24 - 0x39D706EF;  v32 = *(_DWORD *)(*(_QWORD *)(v3 + 0x70) + 0x1CLL);
        property_start: entry.u32(0x1C).wrapping_sub(0x39D706EF),
        // v7 = 40LL * (unsigned __int8)(*(_BYTE *)(*(_QWORD *)(v39 + 0x70) + 0x41LL) + 0x1F);
        property_count: u32::from(entry.u8(0x41).wrapping_add(0x1F)),
        // EventStart = *(_WORD *)(typedef + 0x30) ^ 0x6ECD;  EventCount = *(_BYTE *)(typedef + 0x40) ^ 0x73
        event_start: u32::from(entry.u16(0x30) ^ 0x6ECD),
        event_count: u32::from(entry.u8(0x40) ^ 0x73),
        // il2cpp_class_get_nested_types, E8 ? ? ? ? 4C 8B 73 ? 4D 85 ? 0F 84
        // v2 = *(_BYTE *)(a1[14] + 0x43LL) + 4;  + (*(__int16 *)(a1[14] + 0x3ALL) ^ 0x3FFFFFFFFFFFB2C0LL)
        nested_type_start: u32::from(entry.u16(0x3A) ^ 0xB2C0),
        nested_type_count: u32::from(entry.u8(0x43).wrapping_add(4)),
        // System_RuntimeType__GetInterfaces
        // + 4LL * (unsigned __int16)(v26 + (*(_WORD *)(*(_QWORD *)(a1 + 112) + 0x36LL) ^ 0xC28C))
        // v19 = *(unsigned __int8 *)(*(_QWORD *)(a1 + 112) + 68LL) ^ 0xC7LL;
        interface_start: u32::from(entry.u16(0x36) ^ 0xC28C),
        interface_count: u32::from(entry.u8(0x44) ^ 0xC7),
        // E8 ? ? ? ? 48 89 C1 31 D2 E8 ? ? ? ? 40 F6 C7 ? 74 ?
        // v17 = (unsigned int)(__int16)(*(_WORD *)(*(_QWORD *)(v44 + 112) + 0x3CLL) + 0x5404);
        generic_container: entry.u16(0x3C).wrapping_add(0x5404),
    }
}

/// What the key of a field depends on besides its index within its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldKey {
    pub seed: u32,
    pub local_index: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawField {
    pub name: u32,
    pub type_ref: u32,
}

pub fn decode_field(entry: Entry<'_>, key: FieldKey) -> RawField {
    // v38 = 0xAD416BB9 - 0x2C5DCB00 * v34;  advanced by 0xD3A23500 per field
    let key = 0xAD416BB9_u32
        .wrapping_sub(key.seed.wrapping_mul(0x2C5DCB00))
        .wrapping_add(key.local_index.wrapping_mul(0xD3A23500));

    RawField {
        // sub_392E220(v38 + *(_DWORD *)(v44 + 8 * v43) + 0x2AAFC785)
        name: entry.u32(0).wrapping_add(key).wrapping_add(0x2AAFC785),
        type_ref: entry.u32(4).wrapping_add(key),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawMethod {
    pub name: u32,
    /// Negative for methods without parameters.
    pub parameter_start: i32,
    pub parameter_count: u32,
    pub return_type: u32,
    pub flags: u16,
    /// `u16::MAX` for methods without a vtable slot.
    pub slot: u16,
}

pub fn decode_method(entry: Entry<'_>, index: u32) -> RawMethod {
    // v47 = ((0x540CC9F4 * ((0x2C03F17D * ((0x31E1LL * (unsigned int)v42) ^ 0x33914937uLL)) >> 0x17)) >> 0x15)
    //       + 0x71BC7861;
    let key = (((u64::from(index).wrapping_mul(0x31E1) ^ 0x33914937).wrapping_mul(0x2C03F17D) >> 0x17)
        .wrapping_mul(0x540CC9F4)
        >> 0x15) as u32;
    let key = key.wrapping_add(0x71BC7861);
    // 66 0F 6F 05 ?? ?? ?? ?? 4C 89 C5: the flags are XORed again with a SIMD constant.
    const ATTRIBUTE_XOR: u16 = 0x3733;

    RawMethod {
        // il2cpp_class_get_method_from_name, E8 ? ? ? ? 48 8B 05 ? ? ? ? 48 8B 15 ? ? ? ? EB ?
        // v21 = sub_392E220(*(_DWORD *)(v20 + v8) ^ v19 ^ 0xE714BC1);
        name: entry.u32(0) ^ key ^ 0xE714BC1,
        // il2cpp_method_get_param: v28 = v25 + ((unsigned int)v32 ^ *(_DWORD *)(v12 + 4) ^ 0x9889B8);
        parameter_start: (entry.u32(4) ^ key ^ 0x9889B8) as i32,
        // BYTE6(v30->_1.this_arg) = v47 ^ *(_BYTE *)(v48 + 0x18) ^ 0xA8;
        parameter_count: u32::from(entry.u8(0x18) ^ key as u8 ^ 0xA8),
        // il2cpp_method_get_return_type, 48 89 C6 0F B6 46 06 C1 E0 ? 3D ? ? ? ? 74 ?
        // v18 = (*(_DWORD *)(... - 0xC5FBD6C + 26 * v4 + 8) - 0x653E0B1D) ^ key
        return_type: entry.u32(8).wrapping_sub(0x653E0B1D) ^ key,
        // if ( (((unsigned __int16)v47 ^ *(_WORD *)(v48 + 0xE)) & 0x1000) == 0 )
        flags: entry.u16(0x0E) ^ key as u16 ^ ATTRIBUTE_XOR,
        slot: entry.u16(0x0C) ^ key as u16 ^ 0x09F7,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawParameter {
    /// `u32::MAX` for parameters without a name.
    pub name: u32,
    pub type_ref: u32,
}

pub fn decode_parameter(entry: Entry<'_>, index: u32) -> RawParameter {
    // v30 = 0x58B870A2 * ((unsigned __int64)(0x72E1D74B12BLL * v28 + 0x1911D05AFF5LL) >> 0xB) - 0x7C3084BC;
    let key = ((u64::from(index).wrapping_mul(0x72E1D74B12B).wrapping_add(0x1911D05AFF5) >> 0x0B) as u32)
        .wrapping_mul(0x58B870A2)
        .wrapping_sub(0x7C3084BC);

    RawParameter {
        // v26->_1.image = sub_392E220((*(_DWORD *)(v29 + 8 * v28 + 4) ^ 0x7103092Eu) - v30);
        name: (entry.u32(4) ^ 0x7103092E).wrapping_sub(key),
        // v31 = (*(_DWORD *)(v29 + 8 * v28) ^ 0x67E90DC5) - v30;
        type_ref: (entry.u32(0) ^ 0x67E90DC5).wrapping_sub(key),
    }
}

/// Accessors are indices into the methods of the declaring type, `u16::MAX` when absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawProperty {
    pub name: u32,
    pub getter: u16,
    pub setter: u16,
}

pub fn decode_property(entry: Entry<'_>, index: u32) -> RawProperty {
    // v37 = ((((0x6D28A1EF * ((6035LL * v33) ^ 0x280E7A20uLL)) >> 17) ^ 0x727EFF5B) + 0x633C43D6) ^ 0x4ADBD505;
    let key = ((u64::from(index).wrapping_mul(6035) ^ 0x280E7A20).wrapping_mul(0x6D28A1EF) >> 17) as u32;
    let key = ((key ^ 0x727EFF5B).wrapping_add(0x633C43D6)) ^ 0x4ADBD505;

    RawProperty {
        name: (entry.u32(0) ^ 0x6199063C).wrapping_sub(key),
        setter: (entry.u16(4) ^ 0x4B8F).wrapping_sub(key as u16),
        getter: (entry.u16(6) ^ 0xFA36).wrapping_sub(key as u16),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawEvent {
    pub name: u32,
    /// Negative for events without a handler type.
    pub type_ref: i32,
    pub add: u16,
    pub remove: u16,
    pub raise: u16,
}

pub fn decode_event(entry: Entry<'_>, index: u32) -> RawEvent {
    // v34 = (1598447864 * ((1057473644 * ((15580 * idx) ^ 0x550D63BA)) >> 19) + 0x26824684CA69CA48) >> 15;
    let mixed = (u64::from(index).wrapping_mul(0x3CDC) ^ 0x550D63BA).wrapping_mul(0x3F07C46C) >> 19;
    let key = (mixed.wrapping_mul(0x5F4660F8).wrapping_add(0x26824684CA69CA48) >> 15) as u32;

    RawEvent {
        // ((*(_DWORD *)v35 ^ 0x78981CB) - (unsigned int)v34)
        name: (entry.u32(0) ^ 0x078981CB).wrapping_sub(key),
        // v36 = (*(_DWORD *)(v35 + 4) ^ 0x53243DF3) - v34;
        type_ref: (entry.u32(4) ^ 0x53243DF3).wrapping_sub(key) as i32,
        raise: (entry.u16(8) ^ 0x8450).wrapping_sub(key as u16),
        add: (entry.u16(10) ^ 0xE8CB).wrapping_sub(key as u16),
        remove: (entry.u16(12) ^ 0x3CE2).wrapping_sub(key as u16),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawGenericContainer {
    pub parameter_start: u32,
    pub parameter_count: u32,
}

/// MonoMethod::GetGenericArguments.
pub fn decode_generic_container(entry: Entry<'_>, index: u32) -> RawGenericContainer {
    // v9 = (0x2C9A0EA3 * ((0x770E3FE8 * ((unsigned __int64)(0x3D6913E0AF40LL * v7 + 0xA64CAD60FA052C0LL) >> 0x17))
    //       >> 0xB)) >> 0x17;
    let mixed = u64::from(index)
        .wrapping_mul(0x3D6913E0AF40)
        .wrapping_add(0xA64CAD60FA052C0);
    let mixed = (mixed >> 0x17).wrapping_mul(0x770E3FE8);
    let key = ((mixed >> 0x0B).wrapping_mul(0x2C9A0EA3) >> 0x17) as u32;

    RawGenericContainer {
        // v10 = (unsigned int)v9 ^ (*(_DWORD *)v8 - 0xCCEBB89);
        parameter_count: entry.u32(0).wrapping_sub(0xCCEBB89) ^ key,
        // v16 = (v9 ^ (*(_DWORD *)(v8 + 0xC) - 0xED50E4F)) + (unsigned __int16)j;
        parameter_start: entry.u32(0x0C).wrapping_add(0xF12AF1B1) ^ key,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawGenericParameter {
    pub name: u32,
    pub owner: u16,
    pub number: u16,
}

/// System_RuntimeTypeHandle__GetGenericParameterInfo, E8 ? ? ? ? 48 89 46 08 41 0F B7 4F 08.
pub fn decode_generic_parameter(entry: Entry<'_>, index: u32) -> RawGenericParameter {
    // v13 = (0x4AADBD4B * ((((0x617FE3CC452CLL * v16 + 0x9DC5DB71F0EB440LL) >> 9) + 0x2AD8C631) ^ 0x5278374D)) >> 0xF;
    let mixed = u64::from(index)
        .wrapping_mul(0x617FE3CC452C)
        .wrapping_add(0x09DC5DB71F0EB440);
    let mixed = ((mixed >> 9).wrapping_add(0x2AD8C631)) ^ 0x5278374D;
    let key = (mixed.wrapping_mul(0x4AADBD4B) >> 0x0F) as u32;

    RawGenericParameter {
        // *((_QWORD *)v18 + 1) = sub_392E220(*(_DWORD *)v5 - (int)v4 - 0x44888123);
        name: entry.u32(0).wrapping_sub(key).wrapping_sub(0x44888123),
        owner: (entry.u16(8) ^ 0x7526).wrapping_sub(key as u16),
        // *((_DWORD *)v18 + 5) = (unsigned __int16)((*(_WORD *)(v5 + 10) ^ 0xBD3B) - v4);
        number: (entry.u16(10) ^ 0xBD3B).wrapping_sub(key as u16),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_without_parent_has_none() {
        let mut bytes = [0u8; TYPE_DEFINITION_SIZE];
        bytes[4..8].copy_from_slice(&0x48F95546u32.to_le_bytes());

        assert_eq!(decode_type_definition(Entry::new(&bytes)).parent, None);

        bytes[4..8].copy_from_slice(&(0x48F95547u32 + 7).to_le_bytes());

        assert_eq!(decode_type_definition(Entry::new(&bytes)).parent, Some(7));
    }
}
