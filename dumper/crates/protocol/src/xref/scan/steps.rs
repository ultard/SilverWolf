use iced_x86::{ConditionCode, Instruction, Mnemonic, OpKind, Register};

use super::state::{TrackedValue, TypeState, is_stack_base};
use super::{AccessKind, AccessorTarget, FieldAccess, FunctionFacts, ScanContext};

/// Where a class records that its static constructor has run: `cmp byte ptr [rcx+0B7h], 0` before the call that runs it.
const CCTOR_FINISHED_OFFSET: u64 = 0xB7;

/// Where the method pointers of a class start. The client splits il2cpp's `VirtualInvokeData` in two arrays: the method
/// pointers of every slot, then their `MethodInfo`s, after the slot count at `0xB0`.
const VTABLE_OFFSET: u64 = 0xC0;
const VTABLE_ENTRY_SIZE: u64 = 8;

const VOLATILE_REGISTERS: [Register; 7] = [
    Register::RAX,
    Register::RCX,
    Register::RDX,
    Register::R8,
    Register::R9,
    Register::R10,
    Register::R11,
];

impl ScanContext<'_> {
    pub(super) fn step(
        &self,
        instruction: &Instruction,
        function_index: usize,
        state: &mut TypeState,
        facts: &mut FunctionFacts,
    ) {
        if instruction.condition_code() != ConditionCode::None && is_conditional_move(instruction.mnemonic()) {
            step_conditional_move(instruction, state);
            return;
        }

        match instruction.mnemonic() {
            Mnemonic::Call => self.step_call(instruction, state, facts),
            Mnemonic::Jmp => self.record_tail_call(instruction, function_index, state, facts),
            Mnemonic::Mov => self.step_move(instruction, state),
            Mnemonic::Movzx | Mnemonic::Movsx | Mnemonic::Movsxd => self.step_extend(instruction, state),
            Mnemonic::Cmp => {
                if let Some(class) = class_init_check(instruction) {
                    state.class_init_check = Some(class);
                }
                self.step_type_check(instruction, state);
            }
            Mnemonic::Add => step_add(instruction, state),
            _ => clear_written_register(instruction, state),
        }
    }

    fn step_call(&self, instruction: &Instruction, state: &mut TypeState, facts: &mut FunctionFacts) {
        if let (Some(message), Some(cmd_id)) = (state.class_handle(Register::RDX), state.r8_constant) {
            facts.cmd_id_registrations.push((message, cmd_id));
        }

        let is_class_init = state.class_init_check.take() == Some(Register::RCX);
        let allocated_class = state.object_class_handle(Register::RCX).filter(|_| !is_class_init);
        let allocated_message = state.class_handle(Register::RCX).filter(|_| !is_class_init);
        let target = self.branch_target(instruction, state);
        for register in VOLATILE_REGISTERS {
            state.overwrite(register, None);
        }

        let Some(target) = target else { return };
        let Some(callee) = self.functions.index_of(target) else {
            // il2cpp allocates an object by passing its class to a runtime function outside the method table. A
            // message constructor has an empty body and is inlined, so the allocation is all that is left of `new`.
            state.overwrite(Register::RAX, allocated_message);
            state.set_object(Register::RAX, allocated_class);
            if let Some(message) = allocated_message {
                facts.constructed_messages.push(message);
            }
            return;
        };

        facts.callees.push(callee as u32);
        state.overwrite(Register::RAX, self.return_message[callee]);
        if self.return_message[callee].is_none() {
            let return_class = self.functions.functions[callee]
                .signature
                .as_ref()
                .and_then(|signature| signature.return_class);
            state.set_object(Register::RAX, return_class.map(|class| class as u32));
        }
        if self.getter_name(callee).is_some() {
            state.set_value(Register::RAX, Some(TrackedValue::Property(callee as u32)));
        }

        match self.accessor_by_rva.get(&target) {
            Some(&AccessorTarget::Getter { message, field }) => {
                facts.field_accesses.push(FieldAccess {
                    message,
                    field,
                    kind: AccessKind::Read,
                    is_exact: true,
                });
                let field_message = self.client.messages[message as usize].fields[field as usize].message_index;
                state.overwrite(Register::RAX, field_message.map(|index| index as u32));
                state.set_value(Register::RAX, Some(TrackedValue::MessageField { message, field }));
            }
            Some(&AccessorTarget::Setter { message, field }) => {
                facts.field_accesses.push(FieldAccess {
                    message,
                    field,
                    kind: AccessKind::Write,
                    is_exact: true,
                });
            }
            Some(&AccessorTarget::Constructor { message }) => facts.constructed_messages.push(message),
            None => {}
        }
    }

    fn record_tail_call(
        &self,
        instruction: &Instruction,
        function_index: usize,
        state: &TypeState,
        facts: &mut FunctionFacts,
    ) {
        let Some(target) = self.branch_target(instruction, state) else {
            return;
        };
        let Some(callee) = self.functions.index_of(target) else {
            return;
        };

        if callee != function_index {
            facts.callees.push(callee as u32);
        }
    }

    fn step_move(&self, instruction: &Instruction, state: &mut TypeState) {
        match (instruction.op0_kind(), instruction.op1_kind()) {
            (OpKind::Register, OpKind::Register) => move_register(instruction, state),
            (OpKind::Register, OpKind::Memory) => self.load(instruction, state),
            (OpKind::Register, _) => load_constant(instruction, state),
            (OpKind::Memory, _) => store(instruction, state),
            _ => {}
        }
    }

    fn load(&self, instruction: &Instruction, state: &mut TypeState) {
        let destination = instruction.op0_register();
        if instruction.is_ip_rel_memory_operand() {
            let class = self.message_class_slot(instruction);
            state.overwrite(destination, None);
            state.set_class_handle(destination, class);
            state.set_object_class_handle(destination, self.object_class_slot(instruction));
            let is_static_block = destination.is_gpr64()
                && u32::try_from(instruction.ip_rel_memory_address())
                    .is_ok_and(|rva| self.statics.is_block_pointer(rva));
            state.set_static_block(destination, is_static_block);
            state.set_value(destination, self.loaded_value(instruction, state));
            return;
        }

        let base = instruction.memory_base();
        let has_plain_address = instruction.memory_index() == Register::None && base != Register::None;
        let is_full_width = destination.is_gpr64();
        let instance = (has_plain_address && is_full_width)
            .then(|| self.loaded_message(instruction, state))
            .flatten();
        let value = self.loaded_value(instruction, state);
        let object = (has_plain_address && is_full_width)
            .then(|| self.loaded_object(instruction, state))
            .flatten();
        let is_object_header =
            has_plain_address && is_full_width && instruction.memory_displacement64() == 0 && !is_stack_base(base);
        let reads_class_pointer = is_object_header && base.full_register() != destination.full_register();
        let class_pointer = is_object_header.then(|| state.object(base)).flatten();
        let virtual_target = (has_plain_address && is_full_width)
            .then(|| self.virtual_target(instruction, state))
            .flatten();

        state.overwrite(destination, instance);
        state.set_value(destination, value);
        state.set_object(destination, object);
        state.set_class_pointer(destination, class_pointer);
        state.set_virtual_target(destination, virtual_target);
        if reads_class_pointer {
            state.set_class_of_object(destination, base);
        }
    }

    fn virtual_target(&self, instruction: &Instruction, state: &TypeState) -> Option<u32> {
        let class = state.class_pointer(instruction.memory_base())?;
        let offset = instruction.memory_displacement64().checked_sub(VTABLE_OFFSET)?;
        if offset % VTABLE_ENTRY_SIZE != 0 {
            return None;
        }

        let slot = u16::try_from(offset / VTABLE_ENTRY_SIZE).ok()?;
        let function = self.functions.virtual_method(class as usize, slot)?;

        u32::try_from(function).ok()
    }

    pub(super) fn branch_target(&self, instruction: &Instruction, state: &TypeState) -> Option<u32> {
        match instruction.op0_kind() {
            OpKind::NearBranch64 => u32::try_from(instruction.near_branch_target()).ok(),
            OpKind::Register => {
                let function = state.virtual_target(instruction.op0_register())?;

                Some(self.functions.functions[function as usize].rva)
            }
            _ => None,
        }
    }

    fn step_extend(&self, instruction: &Instruction, state: &mut TypeState) {
        if instruction.op0_kind() != OpKind::Register {
            return;
        }

        let value = match instruction.op1_kind() {
            OpKind::Register => state.value(instruction.op1_register()),
            OpKind::Memory => self.loaded_value(instruction, state),
            _ => None,
        };
        let destination = instruction.op0_register();
        state.overwrite(destination, None);
        state.set_value(destination, value);
    }

    pub(super) fn static_field(&self, instruction: &Instruction, state: &TypeState) -> Option<usize> {
        if instruction.memory_index() != Register::None {
            return None;
        }

        if instruction.is_ip_rel_memory_operand() {
            let rva = u32::try_from(instruction.ip_rel_memory_address()).ok()?;

            return self.statics.value_field(rva);
        }

        if !state.is_static_block(instruction.memory_base()) {
            return None;
        }

        let offset = u32::try_from(instruction.memory_displacement64()).ok()?;

        self.statics.reference_field(offset)
    }

    pub(super) fn loaded_value(&self, instruction: &Instruction, state: &TypeState) -> Option<TrackedValue> {
        let base = instruction.memory_base();
        if instruction.memory_index() != Register::None || base == Register::None {
            return None;
        }

        if let Some(field) = self.static_field(instruction, state) {
            let field = u32::try_from(field).ok()?;

            return Some(TrackedValue::StaticField(field));
        }

        if is_stack_base(base) {
            return state.stack_value(base, instruction.memory_displacement64() as i64);
        }

        let offset = u32::try_from(instruction.memory_displacement64()).ok()?;
        if let Some(message) = state.instance(base) {
            let field = *self.field_by_offset[message as usize].get(&offset)?;

            return Some(TrackedValue::MessageField { message, field });
        }

        let class = state.object(base)?;
        self.members.field(class as usize, offset)?;

        Some(TrackedValue::ObjectField { class, offset })
    }

    fn loaded_object(&self, instruction: &Instruction, state: &TypeState) -> Option<u32> {
        if let Some(field) = self.static_field(instruction, state) {
            return self.statics.fields[field].field_class.map(|class| class as u32);
        }

        let base = instruction.memory_base();
        let class = state.object(base)?;
        let offset = u32::try_from(instruction.memory_displacement64()).ok()?;

        self.members
            .field_class(class as usize, offset)
            .map(|class| class as u32)
    }

    fn loaded_message(&self, instruction: &Instruction, state: &TypeState) -> Option<u32> {
        let base = instruction.memory_base();
        let displacement = instruction.memory_displacement64() as i64;
        if let Some(message) = state.memory(base, displacement) {
            return Some(message);
        }

        if let Some(field) = self.static_field(instruction, state) {
            return self.static_messages[field];
        }

        let message = state.instance(base)?;
        let offset = u32::try_from(displacement).ok()?;
        let field = *self.field_by_offset[message as usize].get(&offset)?;

        self.client.messages[message as usize].fields[field as usize]
            .message_index
            .map(|index| index as u32)
    }

    /// il2cpp compiles a cast to a sealed class as a compare of the object's class pointer: `mov rcx, [obj]; cmp rcx,
    /// [Message_TypeInfo]`.
    fn step_type_check(&self, instruction: &Instruction, state: &mut TypeState) {
        let checked = match (instruction.op0_kind(), instruction.op1_kind()) {
            (OpKind::Register, OpKind::Memory) => state
                .class_of_object(instruction.op0_register())
                .zip(self.message_class_slot(instruction)),
            (OpKind::Register, OpKind::Register) => {
                let (left, right) = (instruction.op0_register(), instruction.op1_register());
                let left_check = state.class_of_object(left).zip(state.class_handle(right));
                left_check.or_else(|| state.class_of_object(right).zip(state.class_handle(left)))
            }
            (OpKind::Memory, OpKind::Register) => {
                let base = instruction.memory_base();
                let reads_class_pointer = instruction.memory_displacement64() == 0
                    && instruction.memory_index() == Register::None
                    && base.is_gpr64();
                reads_class_pointer
                    .then_some(base)
                    .zip(state.class_handle(instruction.op1_register()))
            }
            _ => None,
        };

        state.last_type_check = checked;
        if let Some((object, message)) = checked {
            state.retype(object, message);
        }
    }
}

fn class_init_check(instruction: &Instruction) -> Option<Register> {
    let is_check = instruction.op0_kind() == OpKind::Memory
        && instruction.memory_size() == iced_x86::MemorySize::UInt8
        && instruction.memory_index() == Register::None
        && !instruction.is_ip_rel_memory_operand()
        && instruction.memory_displacement64() == CCTOR_FINISHED_OFFSET;

    is_check.then(|| instruction.memory_base().full_register())
}

fn move_register(instruction: &Instruction, state: &mut TypeState) {
    let (destination, source) = (instruction.op0_register(), instruction.op1_register());
    let value = state.value(source);
    if !destination.is_gpr64() || !source.is_gpr64() {
        state.overwrite(destination, None);
        state.set_value(destination, value);
        return;
    }

    let instance = state.instance(source);
    let class = state.class_handle(source);
    let object = state.object(source);
    state.overwrite(destination, instance);
    state.set_class_handle(destination, class);
    state.set_value(destination, value);
    state.set_object(destination, object);
}

fn load_constant(instruction: &Instruction, state: &mut TypeState) {
    let destination = instruction.op0_register();
    state.overwrite(destination, None);

    if destination.full_register() == Register::R8 {
        state.r8_constant = immediate_operand(instruction).and_then(|value| u16::try_from(value).ok());
    }
}

fn store(instruction: &Instruction, state: &mut TypeState) {
    let base = instruction.memory_base();
    if instruction.memory_index() != Register::None || !base.is_gpr64() {
        return;
    }

    let source = instruction.op1_register();
    let has_register_source = instruction.op1_kind() == OpKind::Register;
    let instance = (has_register_source && source.is_gpr64())
        .then(|| state.instance(source))
        .flatten();
    let displacement = instruction.memory_displacement64() as i64;
    state.store(base, displacement, instance);

    if is_stack_base(base) {
        let value = has_register_source.then(|| state.value(source)).flatten();
        state.store_stack_value(base, displacement, value);
    }
}

/// `add reg, imm` on a class handle keeps it: `&klass->byval_arg` is how the client turns a class into a
/// RuntimeTypeHandle.
fn step_add(instruction: &Instruction, state: &mut TypeState) {
    if instruction.op0_kind() != OpKind::Register {
        return;
    }

    let destination = instruction.op0_register();
    let class = state.class_handle(destination);
    state.overwrite(destination, None);
    if immediate_operand(instruction).is_some() {
        state.set_class_handle(destination, class);
    }
}

fn step_conditional_move(instruction: &Instruction, state: &mut TypeState) {
    if instruction.op0_kind() != OpKind::Register {
        return;
    }

    let destination = instruction.op0_register();
    let source = (instruction.op1_kind() == OpKind::Register).then(|| instruction.op1_register().full_register());
    let cast = state
        .last_type_check
        .filter(|(object, _)| Some(*object) == source)
        .map(|(_, message)| message);
    state.overwrite(destination, cast);
}

fn is_conditional_move(mnemonic: Mnemonic) -> bool {
    matches!(
        mnemonic,
        Mnemonic::Cmove
            | Mnemonic::Cmovne
            | Mnemonic::Cmova
            | Mnemonic::Cmovae
            | Mnemonic::Cmovb
            | Mnemonic::Cmovbe
            | Mnemonic::Cmovg
            | Mnemonic::Cmovge
            | Mnemonic::Cmovl
            | Mnemonic::Cmovle
            | Mnemonic::Cmovo
            | Mnemonic::Cmovno
            | Mnemonic::Cmovp
            | Mnemonic::Cmovnp
            | Mnemonic::Cmovs
            | Mnemonic::Cmovns
    )
}

fn immediate_operand(instruction: &Instruction) -> Option<u64> {
    let is_immediate = matches!(
        instruction.op1_kind(),
        OpKind::Immediate8
            | OpKind::Immediate8to64
            | OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate32to64
            | OpKind::Immediate64
    );

    is_immediate.then(|| instruction.immediate(1))
}

pub(super) fn writes_first_operand(instruction: &Instruction) -> bool {
    !matches!(
        instruction.mnemonic(),
        Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Bt | Mnemonic::Push | Mnemonic::Prefetchw | Mnemonic::Prefetcht0
    )
}

fn clear_written_register(instruction: &Instruction, state: &mut TypeState) {
    if instruction.op_count() == 0 || instruction.op0_kind() != OpKind::Register {
        return;
    }

    if writes_first_operand(instruction) {
        state.overwrite(instruction.op0_register(), None);
    }
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions, Instruction, Register};

    use super::class_init_check;

    fn decode(bytes: &[u8]) -> Instruction {
        Decoder::with_ip(64, bytes, 0x1000, DecoderOptions::NONE).decode()
    }

    #[test]
    fn a_check_of_the_static_constructor_flag_names_the_class_register() {
        // cmp byte ptr [rcx+0B7h], 0
        assert_eq!(
            class_init_check(&decode(&[0x80, 0xB9, 0xB7, 0, 0, 0, 0])),
            Some(Register::RCX)
        );
        // cmp byte ptr [rcx+0B8h], 0
        assert_eq!(class_init_check(&decode(&[0x80, 0xB9, 0xB8, 0, 0, 0, 0])), None);
        // cmp dword ptr [rcx+0B7h], 0
        assert_eq!(class_init_check(&decode(&[0x83, 0xB9, 0xB7, 0, 0, 0, 0])), None);
    }
}
