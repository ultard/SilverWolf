use std::collections::HashMap;

use iced_x86::Register;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrackedValue {
    MessageField { message: u32, field: u32 },
    Property(u32),
    ObjectField { class: u32, offset: u32 },
    Parameter(u8),
    StaticField(u32),
}

#[derive(Default)]
pub struct TypeState {
    instances: [Option<u32>; 16],
    class_handles: [Option<u32>; 16],
    object_class_handles: [Option<u32>; 16],
    values: [Option<TrackedValue>; 16],
    objects: [Option<u32>; 16],
    class_of_object: [Option<Register>; 16],
    class_pointers: [Option<u32>; 16],
    virtual_targets: [Option<u32>; 16],
    static_blocks: [bool; 16],
    stack_slots: HashMap<(Register, i64), u32>,
    stack_values: HashMap<(Register, i64), TrackedValue>,
    object_fields: HashMap<(Register, i64), u32>,
    pub r8_constant: Option<u16>,
    pub last_type_check: Option<(Register, u32)>,
    pub class_init_check: Option<Register>,
}

impl TypeState {
    pub fn instance(&self, register: Register) -> Option<u32> {
        register_index(register).and_then(|index| self.instances[index])
    }

    pub fn class_handle(&self, register: Register) -> Option<u32> {
        register_index(register).and_then(|index| self.class_handles[index])
    }

    pub fn object_class_handle(&self, register: Register) -> Option<u32> {
        register_index(register).and_then(|index| self.object_class_handles[index])
    }

    pub fn class_of_object(&self, register: Register) -> Option<Register> {
        register_index(register).and_then(|index| self.class_of_object[index])
    }

    pub fn class_pointer(&self, register: Register) -> Option<u32> {
        register_index(register).and_then(|index| self.class_pointers[index])
    }

    pub fn virtual_target(&self, register: Register) -> Option<u32> {
        register_index(register).and_then(|index| self.virtual_targets[index])
    }

    pub fn is_static_block(&self, register: Register) -> bool {
        register_index(register).is_some_and(|index| self.static_blocks[index])
    }

    pub fn value(&self, register: Register) -> Option<TrackedValue> {
        register_index(register).and_then(|index| self.values[index])
    }

    pub fn stack_value(&self, base: Register, displacement: i64) -> Option<TrackedValue> {
        self.stack_values.get(&(base.full_register(), displacement)).copied()
    }

    pub fn store_stack_value(&mut self, base: Register, displacement: i64, value: Option<TrackedValue>) {
        let key = (base.full_register(), displacement);
        match value {
            Some(value) => self.stack_values.insert(key, value),
            None => self.stack_values.remove(&key),
        };
    }

    pub fn object(&self, register: Register) -> Option<u32> {
        register_index(register).and_then(|index| self.objects[index])
    }

    pub fn overwrite(&mut self, register: Register, instance: Option<u32>) {
        let Some(index) = register_index(register) else { return };
        let full = register.full_register();

        self.instances[index] = instance;
        self.class_handles[index] = None;
        self.object_class_handles[index] = None;
        self.class_of_object[index] = None;
        self.class_pointers[index] = None;
        self.virtual_targets[index] = None;
        self.static_blocks[index] = false;
        self.values[index] = None;
        self.objects[index] = None;
        self.object_fields.retain(|(base, _), _| *base != full);
        for source in &mut self.class_of_object {
            if *source == Some(full) {
                *source = None;
            }
        }

        if full == Register::R8 {
            self.r8_constant = None;
        }

        if self.class_init_check == Some(full) {
            self.class_init_check = None;
        }
    }

    pub fn retype(&mut self, register: Register, instance: u32) {
        if let Some(index) = register_index(register) {
            self.instances[index] = Some(instance);
        }
    }

    pub fn set_class_handle(&mut self, register: Register, class: Option<u32>) {
        if let Some(index) = register_index(register) {
            self.class_handles[index] = class;
        }
    }

    pub fn set_object_class_handle(&mut self, register: Register, class: Option<u32>) {
        if let Some(index) = register_index(register) {
            self.object_class_handles[index] = class;
        }
    }

    pub fn set_value(&mut self, register: Register, value: Option<TrackedValue>) {
        if let Some(index) = register_index(register) {
            self.values[index] = value;
        }
    }

    pub fn set_object(&mut self, register: Register, class: Option<u32>) {
        if let Some(index) = register_index(register) {
            self.objects[index] = class;
        }
    }

    pub fn set_class_pointer(&mut self, register: Register, class: Option<u32>) {
        if let Some(index) = register_index(register) {
            self.class_pointers[index] = class;
        }
    }

    pub fn set_virtual_target(&mut self, register: Register, function: Option<u32>) {
        if let Some(index) = register_index(register) {
            self.virtual_targets[index] = function;
        }
    }

    pub fn set_static_block(&mut self, register: Register, is_static_block: bool) {
        if let Some(index) = register_index(register) {
            self.static_blocks[index] = is_static_block;
        }
    }

    pub fn set_class_of_object(&mut self, register: Register, object: Register) {
        if let Some(index) = register_index(register) {
            self.class_of_object[index] = Some(object.full_register());
        }
    }

    pub fn memory(&self, base: Register, displacement: i64) -> Option<u32> {
        let slots = if is_stack_base(base) {
            &self.stack_slots
        } else {
            &self.object_fields
        };

        slots.get(&(base.full_register(), displacement)).copied()
    }

    pub fn store(&mut self, base: Register, displacement: i64, instance: Option<u32>) {
        let slots = if is_stack_base(base) {
            &mut self.stack_slots
        } else {
            &mut self.object_fields
        };
        let key = (base.full_register(), displacement);
        match instance {
            Some(instance) => slots.insert(key, instance),
            None => slots.remove(&key),
        };
    }
}

pub fn is_stack_base(register: Register) -> bool {
    matches!(register, Register::RSP | Register::RBP)
}

fn register_index(register: Register) -> Option<usize> {
    let full = register.full_register();
    if !full.is_gpr64() {
        return None;
    }

    Some(full as usize - Register::RAX as usize)
}
