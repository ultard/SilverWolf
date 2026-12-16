const REPEATED_PREFIX: &str = "RepeatedField<";
const MAP_PREFIX: &str = "MapField<";

pub const SCALAR_TYPES: [&str; 10] = [
    "uint",
    "int",
    "ulong",
    "long",
    "bool",
    "string",
    "float",
    "double",
    "ByteString",
    "byte[]",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClientType<'a> {
    Single(&'a str),
    Repeated(&'a str),
    Map(&'a str, &'a str),
}

impl<'a> ClientType<'a> {
    pub fn parse(type_name: &'a str) -> Self {
        if let Some(element) = generic_argument(type_name, REPEATED_PREFIX) {
            return Self::Repeated(element);
        }

        let Some(arguments) = generic_argument(type_name, MAP_PREFIX) else {
            return Self::Single(type_name);
        };
        let (key, value) = arguments.split_once(',').unwrap_or((arguments, arguments));

        Self::Map(key.trim(), value.trim())
    }
}

pub fn short_name(type_name: &str) -> &str {
    type_name.rsplit('.').next().unwrap_or(type_name)
}

pub fn is_scalar(type_name: &str) -> bool {
    SCALAR_TYPES.contains(&type_name)
}

fn generic_argument<'a>(type_name: &'a str, prefix: &str) -> Option<&'a str> {
    type_name.strip_prefix(prefix)?.strip_suffix('>')
}

#[cfg(test)]
mod tests {
    use super::{ClientType, short_name};

    #[test]
    fn generic_fields_parse_into_their_element_types() {
        assert_eq!(ClientType::parse("uint"), ClientType::Single("uint"));
        assert_eq!(ClientType::parse("RepeatedField<Item>"), ClientType::Repeated("Item"));
        assert_eq!(
            ClientType::parse("MapField<uint, Item>"),
            ClientType::Map("uint", "Item")
        );
        assert_eq!(short_name("RPG.Network.Proto.Item"), "Item");
    }
}
