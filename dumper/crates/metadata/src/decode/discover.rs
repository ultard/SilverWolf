use anyhow::{Result, bail};
use iced_x86::{Mnemonic, OpKind, Register};

use pe::{Image, Pattern};

use crate::code;
use crate::decrypt::{Entry, Header, header, registration};

pub(crate) struct Registration {
    pub register_function: u32,
    pub code_registration: u32,
    pub metadata_registration: u32,
    pub metadata_usages: u32,
    pub header_rva: u32,
    pub header: Header,
    pub payload_offset: u32,
}

pub(crate) fn find_registration(image: &Image<'_>) -> Result<Registration> {
    let payload_offset = payload_offset(image)?;
    let pattern = Pattern::parse(registration::REGISTER_PATTERN)?;
    let candidates: Vec<u32> = image.find_all_in_code(&pattern).collect();
    let found = candidates
        .iter()
        .filter_map(|&candidate| registration_at(image, candidate, payload_offset))
        .find(|registration| is_plausible(&registration.header));

    match found {
        Some(registration) => Ok(registration),
        None => bail!(
            "none of the {} MetadataCache::Register candidates decoded a plausible metadata header, so the \
             registration layout or the header keys do not match this build",
            candidates.len()
        ),
    }
}

/// Every assembly has exactly one image, so a header decoded with the wrong keys almost never agrees on both counts.
fn is_plausible(header: &Header) -> bool {
    header.image_count != 0 && header.image_count < 10_000 && header.image_count == header.assembly_count
}

fn registration_at(image: &Image<'_>, candidate: u32, payload_offset: u32) -> Option<Registration> {
    let instructions = code::instructions_at(image, candidate, 10);

    if instructions.len() < 10 {
        return None;
    }

    let stores_five_globals = instructions.chunks(2).all(|pair| {
        let [load, store] = pair else { return false };

        load.mnemonic() == Mnemonic::Lea
            && load.is_ip_rel_memory_operand()
            && store.mnemonic() == Mnemonic::Mov
            && store.is_ip_rel_memory_operand()
    });

    if !stores_five_globals {
        return None;
    }

    let global = |index: usize| u32::try_from(instructions[index].ip_rel_memory_address()).ok();
    let header_rva = global(8)?;
    let header_bytes = image.bytes_at(header_rva, header::SIZE)?;

    Some(Registration {
        register_function: candidate,
        code_registration: global(0)?,
        metadata_registration: global(2)? + registration::METADATA_REGISTRATION_BIAS,
        metadata_usages: global(4)?,
        header_rva,
        header: header::decode(Entry::new(header_bytes)),
        payload_offset,
    })
}

fn payload_offset(image: &Image<'_>) -> Result<u32> {
    let pattern = Pattern::parse(registration::PAYLOAD_PATTERN)?;
    let Some(loader) = image.find_in_code(&pattern) else {
        return Ok(0);
    };

    let offset = code::instructions_at(image, loader, 12)
        .iter()
        .find(|instruction| {
            instruction.mnemonic() == Mnemonic::Add
                && instruction.op0_register() == Register::RSI
                && instruction.op1_kind() == OpKind::Immediate32to64
        })
        .map_or(0, |instruction| instruction.immediate(1) as u32);

    Ok(offset)
}
