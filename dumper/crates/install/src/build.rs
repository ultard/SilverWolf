use pe::Image;

const PLATFORM_TAG: &[u8] = b"Win";
const DATA_SECTION: &str = ".data";
const MIN_CHANNEL_LENGTH: usize = 4;
const VERSION_PARTS: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientBuild {
    pub version: Option<String>,
    pub timestamp: u32,
}

impl ClientBuild {
    pub fn of(game_assembly: &Image<'_>) -> Self {
        let version = game_assembly
            .sections()
            .iter()
            .find(|section| section.name == DATA_SECTION)
            .and_then(|section| version_in(game_assembly.section_bytes(section)));

        Self {
            version,
            timestamp: game_assembly.time_date_stamp(),
        }
    }

    pub fn name(&self) -> String {
        match &self.version {
            Some(version) => version.clone(),
            None => format!("build-{:08X}", self.timestamp),
        }
    }
}

fn version_in(data: &[u8]) -> Option<String> {
    data.split(|&byte| byte == 0)
        .filter(|text| text.len() > MIN_CHANNEL_LENGTH + PLATFORM_TAG.len())
        .find_map(version_of_build_tag)
}

fn version_of_build_tag(text: &[u8]) -> Option<String> {
    let tag_start = text
        .windows(PLATFORM_TAG.len())
        .position(|window| window == PLATFORM_TAG)?;

    let (channel, rest) = text.split_at(tag_start);
    let version = &rest[PLATFORM_TAG.len()..];

    let is_channel = channel.len() >= MIN_CHANNEL_LENGTH && channel.iter().all(u8::is_ascii_uppercase);
    let parts: Vec<&[u8]> = version.split(|&byte| byte == b'.').collect();
    let is_version = parts.len() == VERSION_PARTS
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.iter().all(u8::is_ascii_digit));

    if !is_channel || !is_version {
        return None;
    }

    String::from_utf8(version.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::version_in;

    #[test]
    fn finds_the_version_of_the_build_tag() {
        let data = b"\0\0Windows\0OSPRODWin4.7.0\0\0CNBETAWin\0";

        assert_eq!(version_in(data).as_deref(), Some("4.7.0"));
    }

    #[test]
    fn ignores_strings_that_only_look_alike() {
        let data = b"\0osprodWin4.7.0\0OSPRODWin4.7\0WindowsWin1.2.3\0";

        assert_eq!(version_in(data), None);
    }
}
