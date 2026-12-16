use rayon::prelude::*;

use crate::{
    model::{
        Access, Constant, FieldAttributes, GenericClassId, Metadata, MethodAttributes, TypeDefinition, TypeRefId,
        TypeRefKind, Visibility,
    },
    query::{array_brackets, strip_generic_arity},
};

const MAX_NAME_DEPTH: usize = 32;

pub struct CSharpNames {
    names: Vec<String>,
}

impl CSharpNames {
    pub fn new(metadata: &Metadata) -> Self {
        let names = (0..metadata.type_ref_count() as u32)
            .into_par_iter()
            .map(|index| name(metadata, TypeRefId(index), 0))
            .collect();

        Self { names }
    }

    pub fn of(&self, id: TypeRefId) -> &str {
        self.names.get(id.index()).map_or("", String::as_str)
    }
}

fn name(metadata: &Metadata, id: TypeRefId, depth: usize) -> String {
    let Some(type_ref) = metadata.type_ref(id).filter(|_| depth < MAX_NAME_DEPTH) else {
        return String::new();
    };
    let nested = |inner: TypeRefId| name(metadata, inner, depth + 1);
    let mut text = match type_ref.kind {
        TypeRefKind::Pointer(TypeRefId(0)) => "void*".to_owned(),
        TypeRefKind::Pointer(inner) => format!("{}*", nested(inner)),
        TypeRefKind::ByReference(inner) => nested(inner),
        TypeRefKind::ValueType(definition) | TypeRefKind::Class(definition) => {
            metadata.nested_name_or_empty(definition)
        }
        TypeRefKind::TypeParameter(parameter) | TypeRefKind::MethodParameter(parameter) => {
            metadata.generic_parameter_name(parameter).unwrap_or_default()
        }
        TypeRefKind::Array(array) => match metadata.array_type(array) {
            Some(array) => format!("{}{}", nested(array.element), array_brackets(array.rank)),
            None => String::new(),
        },
        TypeRefKind::GenericInstance(class) => generic_name(metadata, class, depth),
        TypeRefKind::SzArray(element) => format!("{}[]", nested(element)),
        kind => keyword(kind).to_owned(),
    };

    if type_ref.is_by_ref {
        text.push('&');
    }

    text
}

fn generic_name(metadata: &Metadata, id: GenericClassId, depth: usize) -> String {
    let Some(class) = metadata.generic_class(id) else {
        return String::new();
    };
    let base = strip_generic_arity(&metadata.nested_name_or_empty(class.definition));
    let Some(instance) = class.instance else { return base };
    let Some(arguments) = metadata.generic_instance(instance) else {
        return String::new();
    };
    let arguments: Vec<String> = arguments
        .iter()
        .map(|&argument| name(metadata, argument, depth + 1))
        .collect();

    format!("{base}<{}>", arguments.join(", "))
}

fn keyword(kind: TypeRefKind) -> &'static str {
    match kind {
        TypeRefKind::Void => "void",
        TypeRefKind::Boolean => "bool",
        TypeRefKind::Char => "char",
        TypeRefKind::SByte => "sbyte",
        TypeRefKind::Byte => "byte",
        TypeRefKind::Int16 => "short",
        TypeRefKind::UInt16 => "ushort",
        TypeRefKind::Int32 => "int",
        TypeRefKind::UInt32 => "uint",
        TypeRefKind::Int64 => "long",
        TypeRefKind::UInt64 => "ulong",
        TypeRefKind::Single => "float",
        TypeRefKind::Double => "double",
        TypeRefKind::String => "string",
        TypeRefKind::TypedReference => "TypedReference",
        TypeRefKind::IntPtr => "IntPtr",
        TypeRefKind::UIntPtr => "UIntPtr",
        TypeRefKind::Object(_) => "object",
        _ => "",
    }
}

fn access(access: Option<Access>) -> Option<&'static str> {
    match access? {
        Access::Public => Some("public"),
        Access::Private => Some("private"),
        Access::Family => Some("protected"),
        Access::Assembly => Some("internal"),
        Access::FamilyOrAssembly => Some("protected internal"),
        Access::FamilyAndAssembly => Some("private protected"),
        Access::CompilerControlled => None,
    }
}

pub fn field_modifiers(attributes: FieldAttributes) -> String {
    let mut words: Vec<&str> = access(attributes.access()).into_iter().collect();

    if attributes.is_literal() {
        words.push("const");
    } else {
        if attributes.is_static() {
            words.push("static");
        }

        if attributes.is_init_only() {
            words.push("readonly");
        }
    }

    words.join(" ")
}

pub fn method_modifiers(attributes: MethodAttributes) -> String {
    let mut words: Vec<&str> = access(attributes.access()).into_iter().collect();
    let reuses_slot = !attributes.is_new_slot();

    if attributes.is_static() {
        words.push("static");
    }

    if attributes.is_abstract() {
        words.push("abstract");

        if reuses_slot {
            words.push("override");
        }
    } else if attributes.is_final() {
        if reuses_slot {
            words.extend(["sealed", "override"]);
        }
    } else if attributes.is_virtual() {
        words.push(if reuses_slot { "override" } else { "virtual" });
    }

    if attributes.is_pinvoke() {
        words.push("extern");
    }

    words.join(" ")
}

pub fn type_modifiers(definition: &TypeDefinition) -> String {
    let attributes = definition.attributes;
    let visibility = match attributes.visibility() {
        Visibility::Public | Visibility::NestedPublic => "public",
        Visibility::NestedPrivate => "private",
        Visibility::NestedFamily => "protected",
        Visibility::NestedFamilyOrAssembly => "protected internal",
        Visibility::NestedFamilyAndAssembly => "private protected",
        Visibility::NotPublic | Visibility::NestedAssembly => "internal",
    };
    let is_interface = attributes.is_interface();
    let mut words = vec![visibility];

    if !is_interface && !definition.is_enum {
        words.extend(class_modifiers(attributes.is_abstract(), attributes.is_sealed()));
    }

    words.push(type_keyword(definition.is_enum, is_interface, definition.is_value_type));

    words.join(" ")
}

fn type_keyword(is_enum: bool, is_interface: bool, is_value_type: bool) -> &'static str {
    if is_enum {
        return "enum";
    }

    if is_interface {
        return "interface";
    }

    if is_value_type { "struct" } else { "class" }
}

fn class_modifiers(is_abstract: bool, is_sealed: bool) -> Vec<&'static str> {
    match (is_abstract, is_sealed) {
        (true, true) => vec!["static"],
        (true, false) => vec!["abstract"],
        (false, true) => vec!["sealed"],
        (false, false) => Vec::new(),
    }
}

pub fn with_space(modifiers: String) -> String {
    if modifiers.is_empty() {
        modifiers
    } else {
        format!("{modifiers} ")
    }
}

pub fn constant(value: &Constant) -> String {
    match value {
        Constant::Integer(integer) => integer.to_string(),
        Constant::Single(single) => float(f64::from(*single), || serde_json::to_string(single)),
        Constant::Double(double) => float(*double, || serde_json::to_string(double)),
        Constant::String(text) => format!("\"{text}\""),
    }
}

fn float(value: f64, shortest: impl FnOnce() -> serde_json::Result<String>) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }

    if value.is_infinite() {
        return if value < 0.0 { "-Infinity" } else { "Infinity" }.to_owned();
    }

    shortest().unwrap_or_else(|_| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FieldAttributes as F, MethodAttributes as M, TypeAttributes as T};

    #[test]
    fn literal_fields_are_const_only() {
        assert_eq!(field_modifiers(F(F::PUBLIC | F::LITERAL | F::STATIC)), "public const");
        assert_eq!(
            field_modifiers(F(F::PRIVATE | F::STATIC | F::INIT_ONLY)),
            "private static readonly"
        );
    }

    #[test]
    fn vtable_layout_decides_virtual_or_override() {
        assert_eq!(
            method_modifiers(M(M::PUBLIC | M::VIRTUAL | M::NEW_SLOT)),
            "public virtual"
        );
        assert_eq!(method_modifiers(M(M::PUBLIC | M::VIRTUAL)), "public override");
        assert_eq!(
            method_modifiers(M(M::FAMILY | M::FINAL | M::VIRTUAL)),
            "protected sealed override"
        );
        assert_eq!(
            method_modifiers(M(M::PUBLIC | M::ABSTRACT | M::VIRTUAL | M::NEW_SLOT)),
            "public abstract"
        );
    }

    #[test]
    fn abstract_sealed_classes_are_static() {
        let mut definition = TypeDefinition {
            namespace: String::new(),
            name: "Utility".to_owned(),
            image: crate::model::ImageId(0),
            attributes: T(T::PUBLIC | T::ABSTRACT | T::SEALED),
            is_value_type: false,
            is_enum: false,
            parent: None,
            declaring_type: None,
            interfaces: Vec::new(),
            generic_container: None,
            first_field: 0,
            fields: Vec::new(),
            methods: 0..0,
            first_property: 0,
            properties: Vec::new(),
            first_event: 0,
            events: Vec::new(),
        };

        assert_eq!(type_modifiers(&definition), "public static class");

        definition.attributes = T(T::SEALED);
        definition.is_value_type = true;
        definition.is_enum = true;

        assert_eq!(type_modifiers(&definition), "internal enum");
    }

    #[test]
    fn floats_keep_their_shortest_form() {
        assert_eq!(constant(&Constant::Single(0.1)), "0.1");
        assert_eq!(constant(&Constant::Double(f64::NEG_INFINITY)), "-Infinity");
        assert_eq!(constant(&Constant::Integer(-1)), "-1");
    }
}
