//! Where `MetadataCache::Register` is and where the fields of the structs it stores sit.
//!
//! ```text
//! void *MetadataCache::Register()
//!   qword_8E5B0F8 = &off_3FD82F0;   // Il2CppCodeRegistration
//!   qword_8E5B100 = &unk_43FBFC8;   // Il2CppMetadataRegistration
//!   qword_8E5B108 = &off_43FC070;   // metadataUsages
//!   qword_8E5B110 = &unk_3FD8390;   // Il2CppCodeGenOptions
//!   qword_8E5B118 = &unk_438AD90;   // Il2CppGlobalMetadataHeader
//! ```

/// The start of `MetadataCache::Register`: five `lea rax, [global]; mov [slot], rax` pairs.
pub const REGISTER_PATTERN: &str = "48 8D 05 ?? ?? ?? ?? 48 89 05 ?? ?? ?? ?? 48 8D 05";
/// `lea rcx, "global-metadata.dat"; call LoadMetadataFile; mov rsi, rax; ...; add rsi, 208h`: the immediate of the
/// `add` is where the payload starts in the file.
pub const PAYLOAD_PATTERN: &str = "48 8D 0D ?? ?? ?? ?? E8 ?? ?? ?? ?? 48 89 C6 48 8D 0D";

/// 4.5.51 prepended 0x18 bytes to `Il2CppMetadataRegistration`. Only at this bias does `TYPE_REFS` land on a table
/// whose entries decode as valid `Il2CppType` kinds (512 of 512, against about 59 at other fields).
pub const METADATA_REGISTRATION_BIAS: u32 = 0x18;
/// il2cpp_class_from_type: `Il2CppType** types`.
pub const TYPE_REFS: u32 = 0x68;
/// MonoMethod::GetGenericArguments: the `Il2CppGenericInst {argc, argv}` table.
pub const GENERIC_INSTANCES: u32 = 0x20;
/// The `Il2CppArrayType` table.
pub const ARRAY_TYPES: u32 = 0x58;

/// ```text
/// v340 = (*(int *)(v337 + 8) ^ 0x1A7AF5FE) + (unsigned __int16)v338;            // method_start
/// v341 = *(_QWORD *)(*(_QWORD *)(qword_8E5B0F8 + 0x40) + 8 * v340);              // methodPointers
/// ```
pub const METHOD_POINTERS: u32 = 0x40;
/// `off_3FD82F0 dq offset off_438FC20 // invokerPointers`
pub const INVOKER_POINTERS: u32 = 0x00;
/// `E8 ? ? ? ? 48 89 47 18 48 8B 85 80 00 00 00`
/// `if ( (*(_DWORD *)(qword_8E5B0F8 + 0x70) ^ 0x274245BDu) <= (unsigned int)v43 )`
pub const INVOKER_COUNT: u32 = 0x70;
/// `E8 ? ? ? ? 48 8B 4F 28 EB ?`
///
/// ```text
/// if ( *(unsigned __int16 *)(entry + 8) != 0xFFFF )
///   return *(*(qword_8E5B0F8 + 0x90) + 8 * methodIndex);    // genericMethodPointers
/// return *(*(qword_8E5B0F8 + 0x30) + 8 * *(int *)(entry + 4)); // shared fallback
/// ```
pub const GENERIC_METHOD_POINTERS: u32 = 0x90;
pub const SHARED_GENERIC_METHOD_POINTERS: u32 = 0x30;

/// `E8 ? ? ? ? C6 05 ? ? ? ? ? EB ? CC CC CC CC`, the dispatch switch at 0x3D03FEC: the kind is `pair_high >> 29`,
/// every case does `mov rax, [usages]; mov rax, [rax + offset]; cmp [rax + index * 8], 0`.
pub const USAGE_TYPE_INFOS: u32 = 0x48;
pub const USAGE_METHODS: u32 = 0x08;
pub const USAGE_STRING_LITERALS: u32 = 0x10;

pub fn invoker_count(raw: u32) -> u32 {
    raw ^ 0x274245BD
}
