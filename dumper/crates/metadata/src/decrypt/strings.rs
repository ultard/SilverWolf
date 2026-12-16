use super::Keystream;

/// Added to a decrypted literal offset before it is read as a signed distance into the literal bytes.
/// case 5: v37 + 0x3BD9429B + v2 + *(_DWORD *)(v1 + 8) - 0x8EEB1A7
pub const LITERAL_OFFSET_BIAS: u32 = 0x3BD9429B;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StringSpan {
    pub offset: u32,
    pub length: usize,
}

/// il2cpp_class_get_namespace: the index packs the length and the offset of the string.
pub fn locate(index: u32) -> Option<StringSpan> {
    if index == u32::MAX {
        return None;
    }

    // v16 = ((unsigned int)v1 >> 25) & 0x3F;  if ( v1 < 0 ) v16 = (unsigned __int8)((unsigned int)v1 >> 23);
    let (length, offset_mask) = if (index as i32) < 0 {
        ((index >> 23) & 0xFF, 0x7FFFFF)
    } else {
        ((index >> 25) & 0x3F, 0x1FFFFFF)
    };

    (length != 0).then_some(StringSpan {
        offset: index & offset_mask,
        length: length as usize,
    })
}

pub fn keystream(offset: u32) -> Keystream {
    // v116 = 0x907C49622D94D21AuLL * v115 + 0x75B679DAF67C3F24LL;  v116 += 0x3E693CD23A41FDEFLL;
    Keystream {
        start: u64::from(offset)
            .wrapping_mul(0x907C49622D94D21A)
            .wrapping_add(0x75B679DAF67C3F24),
        step: 0x3E693CD23A41FDEF,
    }
}

pub fn literal_offset(raw: u32, index: u32) -> u32 {
    // case 5: (unsigned int)((0x24085C9A * ((unsigned __int64)(v36 + 0x1F42A428F4C04CLL) >> 14)) >> 8)
    let seed = u64::from(index)
        .wrapping_mul(0x32C1CF25BB14)
        .wrapping_add(0x1F0FE259CF0538);
    let key = ((seed >> 14).wrapping_mul(0x24085C9A) >> 8) as u32;

    raw.wrapping_sub(key)
}

pub fn literal_keystream(index: u32) -> Keystream {
    // v4 = ((0xDE8C09C836133DBDuLL * a1) ^ 0x18D025C96EE74E86LL) + 0x2C6833CC6F0A9C48LL;
    // v4 += 0x464C46540F730312LL * v7;
    Keystream {
        start: (u64::from(index).wrapping_mul(0xDE8C09C836133DBD) ^ 0x18D025C96EE74E86)
            .wrapping_add(0x2C6833CC6F0A9C48),
        step: 0x464C46540F730312,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_and_long_string_indices_pack_differently() {
        let short = (5 << 25) | 0x10;
        let long = 0x8000_0000 | (200 << 23) | 0x20;

        assert_eq!(
            locate(short),
            Some(StringSpan {
                offset: 0x10,
                length: 5
            })
        );
        assert_eq!(
            locate(long),
            Some(StringSpan {
                offset: 0x20,
                length: 200
            })
        );
        assert_eq!(locate(0x10), None);
        assert_eq!(locate(u32::MAX), None);
    }
}
