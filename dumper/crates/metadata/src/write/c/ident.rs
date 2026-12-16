use std::collections::HashSet;

pub fn fix_name(name: &str) -> String {
    if name.is_empty() {
        return "unk".to_owned();
    }

    let prefixed = if PREFIXED_NAMES.contains(&name) {
        format!("_{name}")
    } else if WRAPPED_NAMES.contains(&name) {
        format!("_{name}_")
    } else {
        name.to_owned()
    };
    let sanitized: String = prefixed
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();

    if sanitized.starts_with(|character: char| character.is_ascii_digit()) {
        format!("_{sanitized}")
    } else {
        sanitized
    }
}

pub fn unique_name(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }

    (1..)
        .map(|counter| format!("{base}_{counter}"))
        .find(|candidate| used.insert(candidate.clone()))
        .unwrap_or(base)
}

pub fn avoid_reserved(name: &mut String, used: &mut HashSet<String>) {
    let is_reserved = |candidate: &str| CPP_KEYWORDS.contains(&candidate);

    if !is_reserved(name) && !RESERVED_IDENTIFIERS.contains(&name.as_str()) {
        return;
    }

    if let Some(candidate) = (1..)
        .map(|counter| format!("{name}_{counter}"))
        .find(|candidate| !is_reserved(candidate) && used.insert(candidate.clone()))
    {
        *name = candidate;
    }
}

const PREFIXED_NAMES: [&str; 25] = [
    "klass",
    "monitor",
    "register",
    "_cs",
    "auto",
    "friend",
    "template",
    "flat",
    "default",
    "_ds",
    "interrupt",
    "unsigned",
    "signed",
    "asm",
    "if",
    "case",
    "break",
    "continue",
    "do",
    "new",
    "_",
    "short",
    "union",
    "class",
    "namespace",
];

const WRAPPED_NAMES: [&str; 3] = ["inline", "near", "far"];

const RESERVED_IDENTIFIERS: [&str; 16] = [
    "_int8",
    "_int16",
    "_int32",
    "_int64",
    "DEFAULT_CHARSET",
    "FILETIME",
    "NULL",
    "SYSTEMTIME",
    "stderr",
    "stdin",
    "stdout",
    "Mask",
    "Region",
    "Pointer",
    "GC",
    "Time",
];

const CPP_KEYWORDS: [&str; 106] = [
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_Bool",
    "_Complex",
    "_Generic",
    "_Imaginary",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
    "alignas",
    "alignof",
    "and",
    "and_eq",
    "asm",
    "auto",
    "bitand",
    "bitor",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "char16_t",
    "char32_t",
    "char8_t",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "compl",
    "concept",
    "const",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "continue",
    "decltype",
    "default",
    "delete",
    "do",
    "double",
    "dynamic_cast",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "false",
    "final",
    "float",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "nullptr",
    "operator",
    "or",
    "or_eq",
    "private",
    "protected",
    "public",
    "reflexpr",
    "register",
    "reinterpret_cast",
    "requires",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "static_assert",
    "static_cast",
    "struct",
    "switch",
    "synchronized",
    "template",
    "this",
    "thread_local",
    "throw",
    "true",
    "try",
    "typedef",
    "typeid",
    "typename",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "wchar_t",
    "while",
    "xor",
    "xor_eq",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_c_identifiers() {
        assert_eq!(
            fix_name("System.Collections.Generic.List<System.Int32>"),
            "System_Collections_Generic_List_System_Int32_"
        );
        assert_eq!(fix_name("klass"), "_klass");
        assert_eq!(fix_name("near"), "_near_");
        assert_eq!(fix_name("1st"), "_1st");
        assert_eq!(fix_name(""), "unk");
    }

    #[test]
    fn repeated_names_get_counters() {
        let mut used = HashSet::new();

        assert_eq!(unique_name("A".to_owned(), &mut used), "A");
        assert_eq!(unique_name("A".to_owned(), &mut used), "A_1");
        assert_eq!(unique_name("A".to_owned(), &mut used), "A_2");
    }

    #[test]
    fn reserved_field_names_are_renamed() {
        let mut used = HashSet::new();
        let mut name = "Time".to_owned();

        avoid_reserved(&mut name, &mut used);

        assert_eq!(name, "Time_1");
    }
}
