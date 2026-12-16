const HEAD_MAGIC: u32 = 0x9D74_C714;
const TAIL_MAGIC: u32 = 0xD7A1_52C8;
const FIXED_HEAD_LENGTH: usize = 12;

/// A packet as the client frames it, big-endian: head magic, cmd id `u16`, head length `u16`, body length `u32`,
/// the head, the body and the tail magic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    pub cmd_id: u16,
    pub head: &'a [u8],
    pub body: &'a [u8],
}

impl<'a> Frame<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if read_u32(bytes, 0)? != HEAD_MAGIC {
            return None;
        }

        let cmd_id = read_u16(bytes, 4)?;
        let head_length = usize::from(read_u16(bytes, 6)?);
        let body_length = usize::try_from(read_u32(bytes, 8)?).ok()?;
        let head_end = FIXED_HEAD_LENGTH.checked_add(head_length)?;
        let body_end = head_end.checked_add(body_length)?;

        if read_u32(bytes, body_end)? != TAIL_MAGIC {
            return None;
        }

        Some(Self {
            cmd_id,
            head: &bytes[FIXED_HEAD_LENGTH..head_end],
            body: &bytes[head_end..body_end],
        })
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::{Frame, HEAD_MAGIC, TAIL_MAGIC};

    fn framed(cmd_id: u16, head: &[u8], body: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();

        bytes.extend(HEAD_MAGIC.to_be_bytes());
        bytes.extend(cmd_id.to_be_bytes());
        bytes.extend((head.len() as u16).to_be_bytes());
        bytes.extend((body.len() as u32).to_be_bytes());
        bytes.extend(head);
        bytes.extend(body);
        bytes.extend(TAIL_MAGIC.to_be_bytes());

        bytes
    }

    #[test]
    fn a_frame_gives_its_cmd_id_head_and_body() {
        let bytes = framed(1234, &[1, 2, 3], &[4, 5, 6, 7]);
        let frame = Frame::parse(&bytes).unwrap();

        assert_eq!(frame.cmd_id, 1234);
        assert_eq!(frame.head, [1, 2, 3]);
        assert_eq!(frame.body, [4, 5, 6, 7]);
    }

    #[test]
    fn bytes_after_the_tail_belong_to_the_next_frame() {
        let mut bytes = framed(7, &[], &[9, 9]);
        bytes.extend(framed(8, &[], &[]));

        assert_eq!(Frame::parse(&bytes).unwrap().body, [9, 9]);
    }

    #[test]
    fn a_cut_frame_does_not_parse() {
        let bytes = framed(1, &[], &[9; 8]);

        assert!(Frame::parse(&bytes[..bytes.len() - 1]).is_none());
    }

    #[test]
    fn a_frame_without_its_magic_does_not_parse() {
        let mut bytes = framed(1, &[], &[9; 8]);
        bytes[0] ^= 0xFF;

        assert!(Frame::parse(&bytes).is_none());

        let mut bytes = framed(1, &[], &[9; 8]);
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;

        assert!(Frame::parse(&bytes).is_none());
    }
}
