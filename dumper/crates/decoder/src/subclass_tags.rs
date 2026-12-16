use std::collections::HashMap;

use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use metadata::model::TypeId;
use rayon::prelude::*;

use crate::program::Program;
use crate::readers::RowReaders;
use crate::shape::{Primitive, Shape, shape};
use crate::tag_switch::switch_cases;

const ARRAY_HEADER_SIZE: u64 = 0x20;
const POINTER_SIZE: u64 = 8;

/// A field of a class with subclasses holds a tag, then the subclass. The tag indexes an array of factories that a
/// generated dispatch class fills in its static constructor; each factory allocates one subclass and reads it. A base
/// class with few subclasses branches on the tag in its own reader instead.
pub struct SubclassTags {
    subclasses_by_base: HashMap<TypeId, Vec<Option<TypeId>>>,
    body_by_class: HashMap<TypeId, u64>,
}

struct SwitchCases {
    subclasses: Vec<Option<TypeId>>,
    own_body: Option<u64>,
}

struct DispatchClass {
    base: TypeId,
    constructor: u64,
}

impl SubclassTags {
    pub fn find(program: &Program, readers: &RowReaders) -> Self {
        let type_ids: Vec<TypeId> = program.metadata.type_ids().collect();
        let dispatch_classes: Vec<DispatchClass> = type_ids
            .par_iter()
            .filter_map(|&type_id| dispatch_class(program, readers, type_id))
            .collect();

        let mut subclasses_by_base = HashMap::new();
        let mut body_by_class = HashMap::new();
        for dispatch in dispatch_classes {
            let factories = factory_rvas(program, &program.code.instructions(dispatch.constructor));

            let mut subclasses = Vec::with_capacity(factories.len());
            for factory in factories {
                let instructions = factory.map(|factory| program.code.instructions(factory));
                let class = instructions
                    .as_deref()
                    .and_then(|instructions| allocated_class(program, instructions));
                let body = instructions
                    .as_deref()
                    .and_then(|instructions| factory_body(program, instructions));

                if let (Some(class), Some(body)) = (class, body) {
                    body_by_class.insert(class, body);
                }

                subclasses.push(class);
            }

            subclasses_by_base.insert(dispatch.base, subclasses);
        }

        let switch_bases: Vec<(TypeId, SwitchCases)> = type_ids
            .par_iter()
            .filter(|type_id| !subclasses_by_base.contains_key(type_id))
            .filter_map(|&type_id| Some((type_id, switch_cases_of(program, readers, type_id)?)))
            .collect();

        for (base, cases) in switch_bases {
            if let Some(own_body) = cases.own_body {
                body_by_class.insert(base, own_body);
            }

            subclasses_by_base.insert(base, cases.subclasses);
        }

        Self {
            subclasses_by_base,
            body_by_class,
        }
    }

    pub fn body(&self, type_id: TypeId) -> Option<u64> {
        self.body_by_class.get(&type_id).copied()
    }

    pub fn subclasses(&self, base: TypeId) -> Option<&[Option<TypeId>]> {
        self.subclasses_by_base.get(&base).map(Vec::as_slice)
    }
}

fn switch_cases_of(program: &Program, readers: &RowReaders, base: TypeId) -> Option<SwitchCases> {
    let reader = readers.rva(base)?;
    let cases = switch_cases(
        program.code.image(),
        &program.code.instructions(reader),
        readers.varint_reader(),
    );
    if cases.is_empty() {
        return None;
    }

    let mut subclass_by_tag = HashMap::new();
    let mut own_body = None;
    for (tag, case) in cases {
        let instructions = program.code.instructions(case);
        let class = allocated_class(program, &instructions)?;
        if !program.metadata.derives_from(class, base) {
            return None;
        }

        if class == base {
            own_body = case_tail_target(&instructions);
        }

        subclass_by_tag.insert(usize::try_from(tag).ok()?, class);
    }

    let tag_count = subclass_by_tag.keys().max().map_or(0, |&tag| tag + 1);

    Some(SwitchCases {
        subclasses: (0..tag_count).map(|tag| subclass_by_tag.get(&tag).copied()).collect(),
        own_body,
    })
}

fn case_tail_target(instructions: &[Instruction]) -> Option<u64> {
    let case_start = instructions.first()?.ip();
    let case_end = instructions.last()?.next_ip();

    instructions
        .iter()
        .filter(|instruction| instruction.mnemonic() == Mnemonic::Jmp && instruction.op0_kind() == OpKind::NearBranch64)
        .map(Instruction::near_branch_target)
        .find(|target| !(case_start..case_end).contains(target))
}

fn factory_body(program: &Program, instructions: &[Instruction]) -> Option<u64> {
    let mut holding_object: Vec<Register> = Vec::new();
    let mut body = None;

    for instruction in instructions {
        let is_branch = matches!(instruction.mnemonic(), Mnemonic::Call | Mnemonic::Jmp)
            && instruction.op0_kind() == OpKind::NearBranch64;
        let target = instruction.near_branch_target();
        let is_method = is_branch && program.code.is_start(target);

        if is_method && holding_object.contains(&Register::RDX) {
            body = Some(target);
        }

        let allocates =
            instruction.mnemonic() == Mnemonic::Call && is_branch && !is_method && holding_object.is_empty();
        if allocates {
            holding_object.push(Register::RAX);
            continue;
        }

        let copies_object = instruction.mnemonic() == Mnemonic::Mov
            && instruction.op0_kind() == OpKind::Register
            && instruction.op1_kind() == OpKind::Register
            && holding_object.contains(&instruction.op1_register().full_register());
        if copies_object {
            holding_object.push(instruction.op0_register().full_register());
        }
    }

    body
}

fn dispatch_class(program: &Program, readers: &RowReaders, type_id: TypeId) -> Option<DispatchClass> {
    let definition = program.metadata.type_definition(type_id);
    let factory_array = Shape::Array(Box::new(Shape::Primitive(Primitive::IntPtr)));
    let has_factory_array = definition
        .fields
        .iter()
        .any(|field| field.attributes.is_static() && shape(program.metadata, field.type_ref) == factory_array);
    if !has_factory_array {
        return None;
    }

    let base = program
        .metadata
        .methods_of(definition)
        .filter(|(_, method)| readers.reads_by_ref(program.metadata, method))
        .filter_map(
            |(_, method)| match shape(program.metadata, method.parameters[1].type_ref) {
                Shape::Definition(base) => Some(base),
                _ => None,
            },
        )
        .last()?;

    Some(DispatchClass {
        base,
        constructor: program.metadata.static_constructor(type_id)?,
    })
}

/// The static constructor stores each factory into the array: `mov reg, [method slot]` then
/// `mov [array + 20h + 8 * tag], reg`. Tag 0 stays empty.
fn factory_rvas(program: &Program, instructions: &[Instruction]) -> Vec<Option<u64>> {
    let mut method_by_register: HashMap<Register, u64> = HashMap::new();
    let mut factory_by_tag: HashMap<usize, u64> = HashMap::new();

    for instruction in instructions {
        if instruction.mnemonic() != Mnemonic::Mov {
            continue;
        }

        let loads_method = instruction.op0_kind() == OpKind::Register && instruction.is_ip_rel_memory_operand();
        if loads_method {
            let register = instruction.op0_register().full_register();
            match program.usages.method(instruction.ip_rel_memory_address()) {
                Some(rva) => method_by_register.insert(register, rva),
                None => method_by_register.remove(&register),
            };
            continue;
        }

        let stores_register = instruction.op0_kind() == OpKind::Memory && instruction.op1_kind() == OpKind::Register;
        if !stores_register {
            continue;
        }

        let Some(&factory) = method_by_register.get(&instruction.op1_register().full_register()) else {
            continue;
        };
        let Some(tag) = array_index(instruction.memory_displacement64()) else {
            continue;
        };

        factory_by_tag.insert(tag, factory);
    }

    let tag_count = factory_by_tag.keys().max().map_or(0, |&tag| tag + 1);

    (0..tag_count).map(|tag| factory_by_tag.get(&tag).copied()).collect()
}

fn array_index(displacement: u64) -> Option<usize> {
    let offset = displacement.checked_sub(ARRAY_HEADER_SIZE)?;
    if offset % POINTER_SIZE != 0 {
        return None;
    }

    usize::try_from(offset / POINTER_SIZE).ok()
}

fn allocated_class(program: &Program, instructions: &[Instruction]) -> Option<TypeId> {
    instructions
        .iter()
        .filter(|instruction| instruction.is_ip_rel_memory_operand())
        .find_map(|instruction| program.usages.class(instruction.ip_rel_memory_address()))
}
