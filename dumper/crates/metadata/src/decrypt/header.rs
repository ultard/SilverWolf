use super::Entry;

pub const SIZE: usize = 0x200;

/// The decrypted `Il2CppGlobalMetadataHeader`. Offsets are relative to the payload of `global-metadata.dat`, except
/// `images` and `generic_classes`, which point into `startup-metadata.dat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub image_count: u32,
    pub assembly_count: u32,
    pub images: u32,
    pub type_definitions: u32,
    pub nested_types: u32,
    pub interfaces: u32,
    pub fields: u32,
    pub field_offset_map: u32,
    pub field_offset_groups: u32,
    pub field_offsets: u32,
    pub methods: u32,
    pub invoker_indices: u32,
    pub parameters: u32,
    pub properties: u32,
    pub events: u32,
    pub generic_classes: u32,
    pub generic_class_count: u32,
    pub generic_containers: u32,
    pub generic_parameters: u32,
    pub generic_method_table: u32,
    pub generic_method_count: u32,
    pub strings: u32,
    pub usage_lists: u32,
    pub usage_pairs: u32,
    pub string_literals: u32,
    pub string_literal_data: i32,
    pub method_specs: u32,
    pub field_default_values: u32,
    pub default_value_data: u32,
}

pub fn decode(header: Entry<'_>) -> Header {
    let field = |offset| header.u32(offset);
    let signed = |offset| header.u32(offset) as i32;

    Header {
        // 48 C1 EA ? 89 15 ? ? ? ?
        // v61 = (*(int *)(qword_8E5B118 + 0x134) ^ 0x10210728uLL) / 0x28;
        image_count: (field(0x134) ^ 0x10210728) / 0x28,
        // 41 81 F7 ? ? ? ? 44 89 3D ? ? ? ?
        // v72 = (*(int *)(qword_8E5B118 + 0x178) >> 4) ^ 0x5CC1AE1;
        assembly_count: (signed(0x178) >> 4) as u32 ^ 0x05CC1AE1,
        // 0F 8E ? ? ? ? B9 ? ? ? ? 03 88 50 01 00 00
        // v144 = (char *)qword_8E5B128 + *(_DWORD *)(qword_8E5B118 + 0x150) - 0x277D9EA2;
        images: field(0x150).wrapping_sub(0x277D9EA2),
        // System_RuntimeTypeHandle__GetMetadataToken, E8 ? ? ? ? 48 8B 4F 28 EB ?
        // ((*(_QWORD *)(v4 + 112) - (qword_8E5B120 + (*(int *)(qword_8E5B118 + 132) ^ 0x68531D3FuLL))) >> 1)
        type_definitions: field(0x84) ^ 0x68531D3F,
        // il2cpp_class_get_nested_types, E8 ? ? ? ? 4C 8B 73 ? 4D 85 ? 0F 84
        // + (*(int *)(qword_8E5B118 + 0x12C) ^ 0x26F0FC20LL)
        nested_types: field(0x12C) ^ 0x26F0FC20,
        // System_RuntimeType__GetInterfaces_0, E8 ? ? ? ? 48 8B 0D ? ? ? ? FF 15 ? ? ? ? 48 8B 5D F8
        // + (*(int *)(qword_8E5B118 + 0x1C8) ^ 0x42F9275LL)
        interfaces: field(0x1C8) ^ 0x42F9275,
        // E8 ? ? ? ? 49 8B 47 38 48 85 C0 0F 84 ? ? ? ? 8B 08
        // v44 = v37 + *(_DWORD *)(v36 + 0x20) - 0x4D031E77;
        fields: field(0x20).wrapping_sub(0x4D031E77),
        // + *(_DWORD *)(qword_8E5B118 + 0x180) - 0x1B24189D            // field offset map
        field_offset_map: field(0x180).wrapping_sub(0x1B24189D),
        // + *(_DWORD *)(qword_8E5B118 + 0x9C) - 0x43813629             // field offset groups
        field_offset_groups: field(0x9C).wrapping_sub(0x43813629),
        // + (*(int *)(qword_8E5B118 + 0x148) ^ 0x329E1172LL)          // field offsets
        field_offsets: field(0x148) ^ 0x329E1172,
        // 66 0F 6F 05 ?? ?? ?? ?? 4C 89 C5
        // v43 = v37 + *(_DWORD *)(v38 + 0x14C) - 0xC5FBD6C;
        methods: field(0x14C).wrapping_sub(0xC5FBD6C),
        // v50 = *(unsigned __int16 *)(v37 + (*(int *)(v38 + 0x13C) ^ 0x46C8010FLL) + 2 * v42);
        invoker_indices: field(0x13C) ^ 0x46C8010F,
        // il2cpp_method_get_param, E8 ? ? ? ? 49 8B 56 28 0F B6 5A 2E
        // v29 = qword_8E5B120 + *(_DWORD *)(qword_8E5B118 + 0x30) - 0x230A0242;
        parameters: field(0x30).wrapping_sub(0x230A0242),
        // Class::SetupProperties, E8 ? ? ? ? 48 85 C0 0F 84 ? ? ? ? 48 89 C5 89 D8
        // v36 = qword_8E5B120 + (*(int *)(qword_8E5B118 + 0x40) ^ 0x3C685CDBLL);
        properties: field(0x40) ^ 0x3C685CDB,
        // E8 ? ? ? ? 48 8B 85 88 00 00 00 48 8B 08 FF 15 ? ? ? ? 4C 8B 7B 18
        // v35 = qword_8E5B120 + (*(int *)(qword_8E5B118 + 0x1AC) ^ 0x37080D6E);
        events: field(0x1AC) ^ 0x37080D6E,
        // v606 = (__int64)qword_8E5B128 + (*(int *)(v83 + 0x164) ^ 0x7F5C5934LL);         // generic classes
        generic_classes: field(0x164) ^ 0x7F5C5934,
        // v84 = (*(int *)(qword_8E5B118 + 0xBC) >> 3) ^ 0x79FC2EC;
        generic_class_count: ((signed(0xBC) >> 3) ^ 0x79FC2EC) as u32,
        // MonoMethod::GetGenericArguments, E8 ? ? ? ? 48 85 C0 0F 84 ? ? ? ? 48 8B 40 18 49 8B 4F 18
        // v8 = (_DWORD *)(*(_DWORD *)(qword_8E5B118 + 0xF0) - 0x62B76DF1 + qword_8E5B120 + 16 * v7);
        generic_containers: field(0xF0).wrapping_sub(0x62B76DF1),
        // v14 = qword_8E5B120 + *(_DWORD *)(qword_8E5B118 + 0x140) - 0x25538CF7 + 14LL * v16;
        generic_parameters: field(0x140).wrapping_sub(0x25538CF7),
        // v626 = qword_8E5B120 + (*(int *)(qword_8E5B118 + 0xEC) ^ 0x67F701BALL);
        generic_method_table: field(0xEC) ^ 0x67F701BA,
        // v628 = (*(int *)(qword_8E5B118 + 484) ^ 0x720FEF70uLL) / 0xC;
        generic_method_count: (field(0x1E4) ^ 0x720FEF70) / 12,
        // il2cpp_class_get_namespace, FF 15 ? ? ? ? 4D 85 F7 8B 85 80 00 00 00
        // v117 = *(_DWORD *)(qword_8E5B118 + 0x1B4) - 0x72BC5B12;
        strings: field(0x1B4).wrapping_sub(0x72BC5B12),
        // v3 = qword_8E5B120 + *(_DWORD *)(qword_8E5B118 + 0x1D0) - 0x36599B5B;
        usage_lists: field(0x1D0).wrapping_sub(0x36599B5B),
        // v12 = v2 + *(_DWORD *)(v1 + 0x190) - 0x1286EF8D;
        usage_pairs: field(0x190).wrapping_sub(0x1286EF8D),
        // case 5: v35 = v2 + (*(int *)(v1 + 0x1F0) ^ 0x56C7D20DLL);
        string_literals: field(0x1F0) ^ 0x56C7D20D,
        // case 5: ... + *(_DWORD *)(v1 + 8) - 0x8EEB1A7
        string_literal_data: field(0x08).wrapping_sub(0x8EEB1A7) as i32,
        // case 3 | 6: v16 = *(_DWORD *)(v1 + 0x38) - 0x8870E55 + v2;
        method_specs: field(0x38).wrapping_sub(0x8870E55),
        // *(_QWORD *)&v5 = qword_8E5B120 + (*(int *)(qword_8E5B118 + 0x1FC) ^ 0x6238CDB0LL);
        field_default_values: field(0x1FC) ^ 0x6238CDB0,
        // v5 = (__int16 *)(v12 + *(_DWORD *)(qword_8E5B118 + 0x3C) - 0x6874185B + qword_8E5B120);
        default_value_data: field(0x3C).wrapping_sub(0x6874185B),
    }
}
