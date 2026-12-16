use rayon::prelude::*;

use crate::model::{
    GenericClassId, GenericInstanceId, GenericParameterId, Metadata, MethodSpec, TypeId, TypeRefId, TypeRefKind,
};

const MAX_NAME_DEPTH: usize = 32;

impl Metadata {
    pub fn full_name(&self, id: TypeId) -> String {
        self.joined_full_name(id, '.')
    }

    pub fn runtime_full_name(&self, id: TypeId) -> String {
        self.joined_full_name(id, '+')
    }

    fn joined_full_name(&self, id: TypeId, nesting_separator: char) -> String {
        let chain = self.declaring_chain(id);
        let root = self.type_definition(chain[0]);
        let mut name = if root.namespace.is_empty() {
            root.name.clone()
        } else {
            format!("{}.{}", root.namespace, root.name)
        };

        for nested in &chain[1..] {
            name.push(nesting_separator);
            name.push_str(&self.type_definition(*nested).name);
        }

        name
    }

    pub fn nested_name(&self, id: TypeId) -> String {
        let names: Vec<&str> = self
            .declaring_chain(id)
            .into_iter()
            .map(|type_id| self.type_definition(type_id).name.as_str())
            .collect();

        names.join(".")
    }

    pub fn declaration_name(&self, id: TypeId) -> String {
        self.with_generic_parameters(id, &self.type_definition(id).name)
    }

    pub fn display_full_name(&self, id: TypeId) -> String {
        self.with_generic_parameters(id, &self.full_name(id))
    }

    pub fn generic_parameter_names(&self, id: TypeId) -> Option<Vec<String>> {
        let container = self.type_definition(id).generic_container?;

        if container.parameter_count == 0 || container.parameter_count > 64 {
            return None;
        }

        let names = (0..container.parameter_count)
            .map(|position| {
                self.generic_parameter_name(GenericParameterId(container.parameter_start + position))
                    .unwrap_or_else(|| format!("T{position}"))
            })
            .collect();

        Some(names)
    }

    pub fn generic_parameter_name(&self, id: GenericParameterId) -> Option<String> {
        let name = &self.generic_parameter(id)?.name;

        (!name.is_empty()).then(|| name.clone())
    }

    pub fn reflection_name(&self, id: TypeRefId) -> &str {
        self.reflection_names.get(id.index()).map_or("", String::as_str)
    }

    pub(crate) fn compute_reflection_names(&self) -> Vec<String> {
        (0..self.type_refs.len() as u32)
            .into_par_iter()
            .map(|index| self.compute_reflection_name(TypeRefId(index), 0))
            .collect()
    }

    pub fn spec_type_name(&self, spec: &MethodSpec) -> String {
        let Some(declaring_type) = self.method(spec.method).declaring_type else {
            return String::new();
        };
        let full_name = self.full_name(declaring_type);
        let arguments = spec
            .class_instance
            .and_then(|instance| self.reflection_arguments(instance));

        match arguments {
            Some(arguments) => format!("{}<{arguments}>", strip_generic_arity(&full_name)),
            None => full_name,
        }
    }

    pub fn spec_method_name(&self, spec: &MethodSpec) -> String {
        let name = &self.method(spec.method).name;
        let arguments = spec
            .method_instance
            .and_then(|instance| self.reflection_arguments(instance));

        match arguments {
            Some(arguments) => format!("{name}<{arguments}>"),
            None => name.clone(),
        }
    }

    pub fn reflection_arguments(&self, instance: GenericInstanceId) -> Option<String> {
        let names: Vec<&str> = self
            .generic_instance(instance)?
            .iter()
            .map(|&argument| self.reflection_name(argument))
            .collect();

        Some(names.join(","))
    }

    fn with_generic_parameters(&self, id: TypeId, name: &str) -> String {
        let leaf_name = &self.type_definition(id).name;
        let Some(arity) = generic_arity(leaf_name) else {
            return name.to_owned();
        };
        let parameters = self
            .generic_parameter_names(id)
            .filter(|parameters| parameters.len() == arity)
            .unwrap_or_else(|| fallback_generic_parameter_names(leaf_name, arity));

        format!("{}<{}>", strip_generic_arity(name), parameters.join(", "))
    }

    fn declaring_chain(&self, id: TypeId) -> Vec<TypeId> {
        let mut chain = vec![id];
        let mut current = self.type_definition(id).declaring_type;

        while let Some(declaring) = current
            && chain.len() <= MAX_NAME_DEPTH
        {
            chain.push(declaring);
            current = self.type_definition(declaring).declaring_type;
        }

        chain.reverse();

        chain
    }

    fn compute_reflection_name(&self, id: TypeRefId, depth: usize) -> String {
        let Some(type_ref) = self.type_ref(id).filter(|_| depth < MAX_NAME_DEPTH) else {
            return String::new();
        };
        let nested = |inner: TypeRefId| self.compute_reflection_name(inner, depth + 1);
        let mut name = match type_ref.kind {
            TypeRefKind::Pointer(TypeRefId(0)) => "System.Void*".to_owned(),
            TypeRefKind::Pointer(inner) => format!("{}*", nested(inner)),
            TypeRefKind::ByReference(inner) => nested(inner),
            TypeRefKind::ValueType(definition) | TypeRefKind::Class(definition) | TypeRefKind::Object(definition) => {
                self.full_name_or_empty(definition)
            }
            TypeRefKind::TypeParameter(parameter) | TypeRefKind::MethodParameter(parameter) => {
                self.generic_parameter_name(parameter).unwrap_or_default()
            }
            TypeRefKind::Array(array) => match self.array_type(array) {
                Some(array) => format!("{}{}", nested(array.element), array_brackets(array.rank)),
                None => String::new(),
            },
            TypeRefKind::GenericInstance(class) => self.generic_reflection_name(class, depth),
            TypeRefKind::SzArray(element) => format!("{}[]", nested(element)),
            kind => system_name(kind).to_owned(),
        };

        if type_ref.is_by_ref {
            name.push('&');
        }

        name
    }

    pub fn full_name_or_empty(&self, id: TypeId) -> String {
        if self.get_type_definition(id).is_some() {
            self.full_name(id)
        } else {
            String::new()
        }
    }

    pub fn nested_name_or_empty(&self, id: TypeId) -> String {
        if self.get_type_definition(id).is_some() {
            self.nested_name(id)
        } else {
            String::new()
        }
    }

    fn generic_reflection_name(&self, id: GenericClassId, depth: usize) -> String {
        let Some(class) = self.generic_class(id) else {
            return String::new();
        };
        let Some(arguments) = class.instance.and_then(|instance| self.generic_instance(instance)) else {
            return String::new();
        };
        let arguments: Vec<String> = arguments
            .iter()
            .map(|&argument| self.compute_reflection_name(argument, depth + 1))
            .collect();
        let base = strip_generic_arity(&self.full_name_or_empty(class.definition));

        format!("{base}<{}>", arguments.join(","))
    }
}

pub fn array_brackets(rank: u8) -> String {
    format!("[{}]", ",".repeat(usize::from(rank.saturating_sub(1))))
}

pub(crate) fn system_name(kind: TypeRefKind) -> &'static str {
    match kind {
        TypeRefKind::Void => "System.Void",
        TypeRefKind::Boolean => "System.Boolean",
        TypeRefKind::Char => "System.Char",
        TypeRefKind::SByte => "System.SByte",
        TypeRefKind::Byte => "System.Byte",
        TypeRefKind::Int16 => "System.Int16",
        TypeRefKind::UInt16 => "System.UInt16",
        TypeRefKind::Int32 => "System.Int32",
        TypeRefKind::UInt32 => "System.UInt32",
        TypeRefKind::Int64 => "System.Int64",
        TypeRefKind::UInt64 => "System.UInt64",
        TypeRefKind::Single => "System.Single",
        TypeRefKind::Double => "System.Double",
        TypeRefKind::String => "System.String",
        TypeRefKind::TypedReference => "System.TypedReference",
        TypeRefKind::IntPtr => "System.IntPtr",
        TypeRefKind::UIntPtr => "System.UIntPtr",
        _ => "",
    }
}

pub fn strip_generic_arity(name: &str) -> String {
    let segments: Vec<&str> = name
        .split('.')
        .map(|segment| match segment.rsplit_once('`') {
            Some((prefix, arity)) if arity.chars().all(|character| character.is_ascii_digit()) => prefix,
            _ => segment,
        })
        .collect();

    segments.join(".")
}

pub fn generic_arity(name: &str) -> Option<usize> {
    name.rsplit_once('`')?.1.parse().ok()
}

fn fallback_generic_parameter_names(type_name: &str, arity: usize) -> Vec<String> {
    if arity == 1 {
        return vec!["T".to_owned()];
    }

    let is_dictionary = type_name.contains("Dictionary") || type_name.contains("KeyValuePair");

    if arity == 2 && is_dictionary {
        return vec!["TKey".to_owned(), "TValue".to_owned()];
    }

    (1..=arity).map(|position| format!("T{position}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_arity_from_every_segment() {
        assert_eq!(
            strip_generic_arity("System.Collections.Generic.Dictionary`2"),
            "System.Collections.Generic.Dictionary"
        );
        assert_eq!(strip_generic_arity("Outer`1.Inner`2"), "Outer.Inner");
        assert_eq!(strip_generic_arity("Name`x"), "Name`x");
    }

    #[test]
    fn reads_the_arity_suffix() {
        assert_eq!(generic_arity("List`1"), Some(1));
        assert_eq!(generic_arity("List"), None);
    }

    #[test]
    fn falls_back_to_conventional_parameter_names() {
        assert_eq!(fallback_generic_parameter_names("List`1", 1), ["T"]);
        assert_eq!(fallback_generic_parameter_names("Dictionary`2", 2), ["TKey", "TValue"]);
        assert_eq!(fallback_generic_parameter_names("Tuple`3", 3), ["T1", "T2", "T3"]);
    }
}
