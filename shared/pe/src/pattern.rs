use std::{fmt, str::FromStr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternError {
    NoConcreteByte,
    InvalidToken(String),
}

impl fmt::Display for PatternError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoConcreteByte => formatter.write_str("pattern has no concrete byte"),
            Self::InvalidToken(token) => write!(formatter, "`{token}` is not a hex byte or a wildcard"),
        }
    }
}

impl std::error::Error for PatternError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    bytes: Vec<Option<u8>>,
    anchor_index: usize,
    anchor_byte: u8,
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Self, PatternError> {
        let bytes = text
            .split_whitespace()
            .map(parse_token)
            .collect::<Result<Vec<_>, _>>()?;

        let (anchor_index, anchor_byte) = bytes
            .iter()
            .enumerate()
            .find_map(|(index, byte)| byte.map(|byte| (index, byte)))
            .ok_or(PatternError::NoConcreteByte)?;

        Ok(Self {
            bytes,
            anchor_index,
            anchor_byte,
        })
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn find(&self, haystack: &[u8]) -> Option<usize> {
        self.find_all(haystack).next()
    }

    pub fn find_all<'a>(&'a self, haystack: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
        let window_count = (haystack.len() + 1).saturating_sub(self.bytes.len());

        (0..window_count)
            .filter(move |&start| haystack[start + self.anchor_index] == self.anchor_byte)
            .filter(move |&start| self.matches_at(&haystack[start..start + self.bytes.len()]))
    }

    fn matches_at(&self, window: &[u8]) -> bool {
        self.bytes
            .iter()
            .zip(window)
            .all(|(expected, actual)| expected.is_none_or(|expected| expected == *actual))
    }
}

impl FromStr for Pattern {
    type Err = PatternError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tokens: Vec<String> = self
            .bytes
            .iter()
            .map(|byte| byte.map_or_else(|| "?".to_owned(), |byte| format!("{byte:02X}")))
            .collect();

        formatter.write_str(&tokens.join(" "))
    }
}

fn parse_token(token: &str) -> Result<Option<u8>, PatternError> {
    if token == "?" || token == "??" {
        return Ok(None);
    }

    let is_hex_byte = token.len() == 2 && token.chars().all(|character| character.is_ascii_hexdigit());

    if !is_hex_byte {
        return Err(PatternError::InvalidToken(token.to_owned()));
    }

    u8::from_str_radix(token, 16)
        .map(Some)
        .map_err(|_| PatternError::InvalidToken(token.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_match_with_wildcards() {
        let pattern = Pattern::parse("48 8B ? ? FF").unwrap();
        let haystack = [0x00, 0x48, 0x8B, 0x01, 0x02, 0xFF, 0x48, 0x8B, 0x03, 0x04, 0xFF];

        assert_eq!(pattern.find_all(&haystack).collect::<Vec<_>>(), [1, 6]);
    }

    #[test]
    fn anchors_on_the_first_concrete_byte() {
        let pattern = Pattern::parse("?? ?? 90").unwrap();

        assert_eq!(pattern.find(&[0x11, 0x22, 0x90]), Some(0));
        assert_eq!(pattern.find(&[0x90, 0x90]), None);
    }

    #[test]
    fn finds_nothing_in_a_short_haystack() {
        let pattern = Pattern::parse("01 02 03").unwrap();

        assert_eq!(pattern.find(&[0x01, 0x02]), None);
        assert_eq!(pattern.find(&[]), None);
    }

    #[test]
    fn rejects_malformed_patterns() {
        assert_eq!(Pattern::parse("? ??"), Err(PatternError::NoConcreteByte));
        assert_eq!(
            Pattern::parse("48 8G"),
            Err(PatternError::InvalidToken("8G".to_owned()))
        );
        assert_eq!(
            Pattern::parse("488B"),
            Err(PatternError::InvalidToken("488B".to_owned()))
        );
    }

    #[test]
    fn displays_in_canonical_form() {
        assert_eq!(Pattern::parse("48 8b ?? 05").unwrap().to_string(), "48 8B ? 05");
    }
}
