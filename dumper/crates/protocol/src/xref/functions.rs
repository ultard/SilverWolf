use std::collections::HashMap;

use rayon::prelude::*;

use metadata::Metadata;
use metadata::model::{TypeId, TypeRefId, TypeRefKind};
use metadata::write::csharp::CSharpNames;

use super::client_classes::compiled_rva;

pub struct FunctionTable {
    pub functions: Vec<Function>,
    index_by_rva: HashMap<u32, usize>,
    virtual_methods: VirtualMethods,
}

struct VirtualMethods {
    parents: Vec<Option<usize>>,
    function_by_slot: HashMap<(usize, u16), usize>,
}

struct DeclaredSlot {
    class: usize,
    slot: u16,
    rva: u32,
}

pub struct Function {
    pub rva: u32,
    pub name: String,
    pub signature: Option<Signature>,
}

pub struct Signature {
    pub declaring_type: usize,
    pub is_static: bool,
    pub parameter_types: Vec<String>,
    pub parameter_classes: Vec<Option<usize>>,
    pub return_type: String,
    pub return_class: Option<usize>,
}

impl Function {
    pub fn declaring_type_name(&self) -> &str {
        let method_start = self.name.rfind("..").or_else(|| self.name.rfind('.'));

        method_start.map_or("", |start| &self.name[..start])
    }

    pub fn method_name(&self) -> &str {
        self.name[self.declaring_type_name().len()..].trim_start_matches('.')
    }
}

impl FunctionTable {
    pub fn load(metadata: &Metadata, names: &CSharpNames) -> Self {
        let (declared, declared_slots): (Vec<Vec<Function>>, Vec<Vec<DeclaredSlot>>) = metadata
            .type_ids()
            .collect::<Vec<TypeId>>()
            .into_par_iter()
            .map(|class| declared_functions(metadata, names, class))
            .unzip();

        let instantiated = metadata.generic_methods().iter().filter_map(|generic_method| {
            let spec = &generic_method.spec;

            Some(Function {
                rva: compiled_rva(generic_method.rva)?,
                name: format!("{}.{}", metadata.spec_type_name(spec), metadata.spec_method_name(spec)),
                signature: None,
            })
        });

        let mut functions: Vec<Function> = declared.into_iter().flatten().chain(instantiated).collect();

        // Identical bodies are folded to one address; the declared method with a signature is the more useful name.
        functions.par_sort_by_key(|function| (function.rva, function.signature.is_none()));
        functions.dedup_by_key(|function| function.rva);

        let index_by_rva: HashMap<u32, usize> = functions
            .iter()
            .enumerate()
            .map(|(index, function)| (function.rva, index))
            .collect();
        let function_by_slot = declared_slots
            .into_iter()
            .flatten()
            .filter_map(|declared| Some(((declared.class, declared.slot), *index_by_rva.get(&declared.rva)?)))
            .collect();
        let parents = metadata.type_ids().map(|class| parent_class(metadata, class)).collect();

        Self {
            functions,
            index_by_rva,
            virtual_methods: VirtualMethods {
                parents,
                function_by_slot,
            },
        }
    }

    pub fn index_of(&self, rva: u32) -> Option<usize> {
        self.index_by_rva.get(&rva).copied()
    }

    pub fn virtual_method(&self, class: usize, slot: u16) -> Option<usize> {
        let mut current = Some(class);

        while let Some(class) = current {
            if let Some(&function) = self.virtual_methods.function_by_slot.get(&(class, slot)) {
                return Some(function);
            }

            current = *self.virtual_methods.parents.get(class)?;
        }

        None
    }

    pub fn size_of(&self, index: usize, max_size: u32) -> u32 {
        let next_rva = self.functions.get(index + 1).map_or(u32::MAX, |next| next.rva);

        (next_rva - self.functions[index].rva).min(max_size)
    }
}

fn declared_functions(metadata: &Metadata, names: &CSharpNames, class: TypeId) -> (Vec<Function>, Vec<DeclaredSlot>) {
    let definition = metadata.type_definition(class);
    let type_name = metadata.full_name(class);
    let mut functions = Vec::new();
    let mut slots = Vec::new();

    for (_, method) in metadata.methods_of(definition) {
        let Some(rva) = compiled_rva(method.rva) else { continue };

        if let Some(slot) = method.slot {
            slots.push(DeclaredSlot {
                class: class.index(),
                slot,
                rva,
            });
        }

        let wrapper_name = metadata
            .wrapper_name(method.rva)
            .filter(|_| method.name.is_empty())
            .map(|wrapper_name| wrapper_name.method_name());
        let method_name = wrapper_name.as_deref().unwrap_or(&method.name);
        let parameter_types = method
            .parameters
            .iter()
            .map(|parameter| names.of(parameter.type_ref).to_owned())
            .collect();
        let parameter_classes = method
            .parameters
            .iter()
            .map(|parameter| reference_class(metadata, parameter.type_ref))
            .collect();

        functions.push(Function {
            rva,
            name: format!("{type_name}.{method_name}"),
            signature: Some(Signature {
                declaring_type: class.index(),
                is_static: method.attributes.is_static(),
                parameter_types,
                parameter_classes,
                return_type: names.of(method.return_type).to_owned(),
                return_class: reference_class(metadata, method.return_type),
            }),
        });
    }

    (functions, slots)
}

pub fn parent_class(metadata: &Metadata, class: TypeId) -> Option<usize> {
    let parent = metadata.type_definition(class).parent?;

    definition_of(metadata, parent).map(TypeId::index)
}

pub fn definition_of(metadata: &Metadata, type_ref: TypeRefId) -> Option<TypeId> {
    match metadata.type_ref_kind(type_ref)? {
        TypeRefKind::Class(definition) | TypeRefKind::ValueType(definition) => Some(definition),
        TypeRefKind::GenericInstance(class) => Some(metadata.generic_class(class)?.definition),
        _ => None,
    }
}

pub fn reference_class(metadata: &Metadata, type_ref: TypeRefId) -> Option<usize> {
    let (TypeRefKind::Class(definition) | TypeRefKind::ValueType(definition)) = metadata.type_ref_kind(type_ref)?
    else {
        return None;
    };
    let is_value_type = metadata.type_definition(definition).is_value_type;

    (!is_value_type).then_some(definition.index())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{FunctionTable, VirtualMethods};

    #[test]
    fn a_class_inherits_the_virtual_methods_it_does_not_override() {
        let table = FunctionTable {
            functions: Vec::new(),
            index_by_rva: HashMap::new(),
            virtual_methods: VirtualMethods {
                parents: vec![None, Some(0)],
                function_by_slot: HashMap::from([((0, 5), 7), ((0, 6), 8), ((1, 6), 9)]),
            },
        };

        assert_eq!(table.virtual_method(1, 5), Some(7));
        assert_eq!(table.virtual_method(1, 6), Some(9));
        assert_eq!(table.virtual_method(0, 6), Some(8));
        assert_eq!(table.virtual_method(1, 7), None);
    }
}
