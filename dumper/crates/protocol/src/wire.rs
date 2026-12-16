pub enum WireValue<'a> {
    Varint(u64),
    Fixed64(u64),
    Fixed32(u32),
    Bytes(&'a [u8]),
}

pub struct WireField<'a> {
    pub number: u64,
    pub value: WireValue<'a>,
}

pub fn parse(mut bytes: &[u8]) -> Option<Vec<WireField<'_>>> {
    let mut fields = Vec::new();

    while !bytes.is_empty() {
        let key = read_varint(&mut bytes)?;
        let number = key >> 3;
        if number == 0 {
            return None;
        }

        let value = read_value(&mut bytes, key & 0b111)?;
        fields.push(WireField { number, value });
    }

    Some(fields)
}

fn read_value<'a>(bytes: &mut &'a [u8], wire_type: u64) -> Option<WireValue<'a>> {
    match wire_type {
        0 => read_varint(bytes).map(WireValue::Varint),
        1 => take_array(bytes).map(|raw| WireValue::Fixed64(u64::from_le_bytes(raw))),
        2 => {
            let length = usize::try_from(read_varint(bytes)?).ok()?;

            take(bytes, length).map(WireValue::Bytes)
        }
        5 => take_array(bytes).map(|raw| WireValue::Fixed32(u32::from_le_bytes(raw))),
        _ => None,
    }
}

fn take<'a>(bytes: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    if bytes.len() < count {
        return None;
    }

    let (taken, rest) = bytes.split_at(count);
    *bytes = rest;

    Some(taken)
}

fn take_array<const LENGTH: usize>(bytes: &mut &[u8]) -> Option<[u8; LENGTH]> {
    take(bytes, LENGTH)?.try_into().ok()
}

pub fn read_varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;

    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 0x7f) << shift;

        if byte & 0x80 == 0 {
            return Some(value);
        }
    }

    None
}
