use std::collections::{HashMap, HashSet};

use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use rayon::prelude::*;

use pe::Image;

use super::{FunctionBounds, near_call_target};
use crate::model::{Metadata, Method, TypeId, TypeRefId, TypeRefKind, UsageTarget};

const GETTER_INDEX: i32 = -2;
const SETTER_INDEX: i32 = -1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapperName {
    pub lua_name: String,
    pub kind: WrapperKind,
    pub wrapped_type: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapperKind {
    Method,
    Getter,
    Setter,
    Creator,
    Register,
}

impl WrapperName {
    pub fn method_name(&self) -> String {
        match self.kind {
            WrapperKind::Method => self.lua_name.clone(),
            WrapperKind::Getter => format!("get_{}", self.lua_name),
            WrapperKind::Setter => format!("set_{}", self.lua_name),
            WrapperKind::Creator => "__CreateInstance".to_owned(),
            WrapperKind::Register => "__Register".to_owned(),
        }
    }

    pub fn qualified_name(&self) -> String {
        match &self.wrapped_type {
            Some(wrapped_type) => format!("{wrapped_type}.{}", self.method_name()),
            None => self.method_name(),
        }
    }
}

pub(crate) fn recover_wrapper_names(metadata: &Metadata) -> HashMap<u64, WrapperName> {
    let image = &metadata.game_assembly();
    let methods = MethodCatalog::new(metadata);
    let slots = RegisterSlots::new(metadata, &methods);
    let code = Code {
        metadata,
        image,
        functions: FunctionBounds::new(metadata),
    };
    let register_functions: Vec<(u64, RegisterScan)> = methods
        .nameless_rvas
        .par_iter()
        .filter_map(|&rva| {
            let scan = scan_registrations(&code, &slots, rva);

            scan.registers_by_name().then_some((rva, scan))
        })
        .collect();
    let named_types: Vec<HashMap<u64, WrapperName>> = register_functions
        .par_iter()
        .map(|(register_rva, scan)| named_type(&code, &methods, *register_rva, scan))
        .collect();
    let mut names = HashMap::new();

    for (rva, name) in named_types.into_iter().flatten() {
        names.entry(rva).or_insert(name);
    }

    names
}

struct Code<'a, 'i> {
    metadata: &'a Metadata,
    image: &'a Image<'i>,
    functions: FunctionBounds,
}

impl Code<'_, '_> {
    fn instructions(&self, function_rva: u64) -> impl Iterator<Item = Instruction> {
        self.functions.instructions(self.image, function_rva)
    }

    fn direct_callees(&self, function_rva: u64) -> Vec<u64> {
        self.instructions(function_rva)
            .filter_map(|instruction| near_call_target(&instruction))
            .collect()
    }
}

fn named_type(
    code: &Code<'_, '_>,
    methods: &MethodCatalog,
    register_rva: u64,
    scan: &RegisterScan,
) -> HashMap<u64, WrapperName> {
    let mut names: HashMap<u64, WrapperName> = scan
        .registrations
        .iter()
        .filter_map(|registration| Some((registration.wrapper_rva, registration.name(methods)?)))
        .collect();

    names.insert(
        register_rva,
        WrapperName {
            lua_name: String::new(),
            kind: WrapperKind::Register,
            wrapped_type: None,
        },
    );

    let metadata = code.metadata;
    let type_of_name = scan
        .first_type_of
        .filter(|&index| metadata.type_ref(TypeRefId(index)).is_some())
        .map(|index| metadata.reflection_name(TypeRefId(index)).to_owned());

    let wrapped_type = type_of_name.or_else(|| called_type(code, methods, &names));

    for name in names.values_mut() {
        name.wrapped_type.clone_from(&wrapped_type);
    }

    names
}

fn called_type(code: &Code<'_, '_>, methods: &MethodCatalog, names: &HashMap<u64, WrapperName>) -> Option<String> {
    let mut votes: HashMap<TypeId, usize> = HashMap::new();

    for (&wrapper_rva, name) in names {
        let Some(expected_name) = expected_callee_name(name) else {
            continue;
        };
        let called_types: HashSet<TypeId> = code
            .direct_callees(wrapper_rva)
            .into_iter()
            .filter_map(|callee| methods.named.get(&callee)?.as_ref())
            .filter(|callee| callee.name == expected_name)
            .map(|callee| callee.declaring_type)
            .collect();

        for type_id in called_types {
            *votes.entry(type_id).or_default() += 1;
        }
    }

    let (type_id, _) = votes
        .into_iter()
        .max_by_key(|&(type_id, count)| (count, std::cmp::Reverse(type_id)))?;

    Some(code.metadata.display_full_name(type_id))
}

fn expected_callee_name(name: &WrapperName) -> Option<String> {
    match name.kind {
        WrapperKind::Method | WrapperKind::Getter | WrapperKind::Setter => Some(name.method_name()),
        WrapperKind::Creator | WrapperKind::Register => None,
    }
}

struct NamedMethod {
    name: String,
    declaring_type: TypeId,
}

struct MethodCatalog {
    nameless_rvas: Vec<u64>,
    returns_int: HashMap<u64, bool>,
    named: HashMap<u64, Option<NamedMethod>>,
}

impl MethodCatalog {
    fn new(metadata: &Metadata) -> Self {
        let mut catalog = Self {
            nameless_rvas: Vec::new(),
            returns_int: HashMap::new(),
            named: HashMap::new(),
        };

        for type_id in metadata.type_ids() {
            for (_, method) in metadata.methods_of(metadata.type_definition(type_id)) {
                if method.rva != 0 {
                    catalog.add(metadata, method, type_id);
                }
            }
        }

        catalog
    }

    fn add(&mut self, metadata: &Metadata, method: &Method, declaring_type: TypeId) {
        if method.name.is_empty() {
            let returns_int = metadata
                .type_ref(method.return_type)
                .is_some_and(|type_ref| type_ref.kind == TypeRefKind::Int32 && !type_ref.is_by_ref);

            self.nameless_rvas.push(method.rva);
            self.returns_int.insert(method.rva, returns_int);

            return;
        }

        self.named
            .entry(method.rva)
            .and_modify(|named| *named = None)
            .or_insert(Some(NamedMethod {
                name: method.name.clone(),
                declaring_type,
            }));
    }
}

struct RegisterSlots {
    wrapper_by_slot: HashMap<u64, u64>,
    name_by_slot: HashMap<u64, String>,
}

impl RegisterSlots {
    fn new(metadata: &Metadata, methods: &MethodCatalog) -> Self {
        let nameless_rvas: HashSet<u64> = methods.nameless_rvas.iter().copied().collect();
        let mut slots = Self {
            wrapper_by_slot: HashMap::new(),
            name_by_slot: HashMap::new(),
        };

        for usage in metadata.usages() {
            if let UsageTarget::StringLiteral(value) = &usage.target {
                slots.name_by_slot.insert(usage.slot, value.clone());
            }

            let wrapper_rva = usage
                .target
                .method()
                .map(|method| metadata.method(method).rva)
                .filter(|rva| nameless_rvas.contains(rva));

            if let Some(wrapper_rva) = wrapper_rva {
                slots.wrapper_by_slot.insert(usage.slot, wrapper_rva);
            }
        }

        slots
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Registration {
    wrapper_rva: u64,
    lua_name: Option<String>,
    register_index: Option<i32>,
}

impl Registration {
    fn name(&self, methods: &MethodCatalog) -> Option<WrapperName> {
        let Some(lua_name) = &self.lua_name else {
            let is_creator = *methods.returns_int.get(&self.wrapper_rva)?;

            return is_creator.then(|| WrapperName {
                lua_name: String::new(),
                kind: WrapperKind::Creator,
                wrapped_type: None,
            });
        };

        let kind = match self.register_index {
            Some(GETTER_INDEX) => WrapperKind::Getter,
            Some(SETTER_INDEX) => WrapperKind::Setter,
            _ => WrapperKind::Method,
        };

        Some(WrapperName {
            lua_name: lua_name.clone(),
            kind,
            wrapped_type: None,
        })
    }
}

#[derive(Default)]
struct RegisterScan {
    registrations: Vec<Registration>,
    first_type_of: Option<u32>,
}

impl RegisterScan {
    fn registers_by_name(&self) -> bool {
        self.registrations
            .iter()
            .any(|registration| registration.lua_name.is_some())
    }
}

fn scan_registrations(code: &Code<'_, '_>, slots: &RegisterSlots, function_rva: u64) -> RegisterScan {
    let stride = code.metadata.layout().type_ref_format.stride();
    let mut pending = PendingRegistration::default();
    let mut scan = RegisterScan::default();
    let mut type_offset = None;

    for instruction in code.instructions(function_rva) {
        if scan.first_type_of.is_none() {
            scan.first_type_of = type_of_index(stride, type_offset, &instruction);
        }

        type_offset = type_table_offset(&instruction);

        if instruction.mnemonic() == Mnemonic::Call {
            scan.registrations.extend(pending.take_registration());
            continue;
        }

        pending.read(&instruction, slots);
    }

    scan
}

/// `typeof(X)` compiles to an offset into the runtime's type table added to the table's base:
///
/// ```text
/// mov ecx, 37A660h
/// add rcx, [rax+80h]
/// call Class::FromIl2CppType
/// ```
fn type_table_offset(instruction: &Instruction) -> Option<u32> {
    let is_offset_load = instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Register
        && instruction.op0_register() == Register::ECX
        && instruction.op1_kind() == OpKind::Immediate32;

    is_offset_load.then(|| instruction.immediate32())
}

fn type_of_index(stride: u32, type_offset: Option<u32>, instruction: &Instruction) -> Option<u32> {
    let type_offset = type_offset?;
    let adds_table_base = instruction.mnemonic() == Mnemonic::Add
        && instruction.op0_kind() == OpKind::Register
        && instruction.op0_register() == Register::RCX
        && instruction.op1_kind() == OpKind::Memory
        && !instruction.is_ip_rel_memory_operand();

    (adds_table_base && type_offset.is_multiple_of(stride)).then_some(type_offset / stride)
}

#[derive(Default)]
struct PendingRegistration {
    wrapper_rva: Option<u64>,
    lua_name: Option<String>,
    register_index: Option<i32>,
}

impl PendingRegistration {
    fn read(&mut self, instruction: &Instruction, slots: &RegisterSlots) {
        if let Some(register_index) = register_index(instruction) {
            self.register_index = Some(register_index);

            return;
        }

        if !instruction.is_ip_rel_memory_operand() {
            return;
        }

        let slot = instruction.ip_rel_memory_address();

        if let Some(&wrapper_rva) = slots.wrapper_by_slot.get(&slot) {
            self.wrapper_rva = Some(wrapper_rva);

            return;
        }

        if let Some(lua_name) = slots.name_by_slot.get(&slot) {
            self.lua_name = Some(lua_name.clone());
        }
    }

    fn take_registration(&mut self) -> Option<Registration> {
        let pending = std::mem::take(self);

        Some(Registration {
            wrapper_rva: pending.wrapper_rva?,
            lua_name: pending.lua_name,
            register_index: pending.register_index,
        })
    }
}

fn register_index(instruction: &Instruction) -> Option<i32> {
    let is_index_load = instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Register
        && instruction.op0_register() == Register::EDX
        && instruction.op1_kind() == OpKind::Immediate32;

    is_index_load.then(|| instruction.immediate32() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog_with_nameless(rva: u64, returns_int: bool) -> MethodCatalog {
        MethodCatalog {
            nameless_rvas: vec![rva],
            returns_int: HashMap::from([(rva, returns_int)]),
            named: HashMap::new(),
        }
    }

    #[test]
    fn accessors_are_named_after_their_property() {
        let getter = WrapperName {
            lua_name: "volume".to_owned(),
            kind: WrapperKind::Getter,
            wrapped_type: Some("AkAudioListener".to_owned()),
        };

        assert_eq!(getter.method_name(), "get_volume");
        assert_eq!(getter.qualified_name(), "AkAudioListener.get_volume");
    }

    #[test]
    fn the_register_index_decides_the_member_kind() {
        let registration = Registration {
            wrapper_rva: 0x1000,
            lua_name: Some("volume".to_owned()),
            register_index: Some(SETTER_INDEX),
        };
        let name = registration.name(&catalog_with_nameless(0x1000, true)).unwrap();

        assert_eq!(name.method_name(), "set_volume");
    }

    #[test]
    fn a_wrapper_registered_without_a_name_is_the_creator() {
        let registration = Registration {
            wrapper_rva: 0x1000,
            lua_name: None,
            register_index: None,
        };
        let creator = registration.name(&catalog_with_nameless(0x1000, true)).unwrap();
        let register = registration.name(&catalog_with_nameless(0x1000, false));

        assert_eq!(creator.kind, WrapperKind::Creator);
        assert_eq!(register, None);
    }

    #[test]
    fn a_call_without_a_loaded_wrapper_registers_nothing() {
        let mut pending = PendingRegistration {
            wrapper_rva: None,
            lua_name: Some("Init".to_owned()),
            register_index: Some(-4),
        };

        assert_eq!(pending.take_registration(), None);
        assert!(pending.lua_name.is_none());
    }
}
