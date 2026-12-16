use super::Entry;

pub const PAIR_SIZE: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawUsagePair {
    /// `Il2CppMetadataUsage`: 1 type info, 3 method definition, 5 string literal, 6 method spec.
    pub kind: u32,
    pub source: u32,
    pub slot: u32,
}

pub fn list_start(raw: u32, index: u32) -> u32 {
    // v5 = (((0x8CD81660EE8LL * (unsigned __int64)a1) >> 17) + 0x7AFCE30F) ^ 0xEF048154;
    // v7 = v4 + v5 - 0x6E8B512D;
    let key = ((u64::from(index).wrapping_mul(0x8CD81660EE8) >> 17).wrapping_add(0x7AFCE30F) as u32) ^ 0xEF048154;

    raw.wrapping_add(key).wrapping_sub(0x6E8B512D)
}

pub fn decode_pair(entry: Entry<'_>, index: u32) -> RawUsagePair {
    // v10 = (0x102533D7 * ((0x334FB2BA * ((0x87C3LL * v7) ^ 0x5FA3FAD3uLL) + 0x454D10D89E6A02ALL) >> 14)
    //       + 0x58972D9863A807LL) >> 23;
    let mixed = (u64::from(index).wrapping_mul(0x87C3) ^ 0x5FA3FAD3)
        .wrapping_mul(0x334FB2BA)
        .wrapping_add(0x454D10D89E6A02A);
    let key = ((mixed >> 14).wrapping_mul(0x102533D7).wrapping_add(0x58972D9863A807) >> 23) as u32;
    // v11 = *(_DWORD *)(v12 + 8LL * v7 + 4) - v10 - 0x54C5934B;
    // LODWORD(v12) = (*(_DWORD *)(v12 + 8LL * v7) ^ 0x6907AB9A) - v10;
    // switch ( v11 >> 29 ), source = v11 & 0x1FFFFFFF
    let high = entry.u32(4).wrapping_sub(key).wrapping_sub(0x54C5934B);
    let low = (entry.u32(0) ^ 0x6907AB9A).wrapping_sub(key);

    RawUsagePair {
        kind: high >> 29,
        source: high & 0x1FFFFFFF,
        slot: low,
    }
}
