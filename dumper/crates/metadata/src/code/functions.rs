use iced_x86::Instruction;

use pe::Image;

use crate::Metadata;

pub struct FunctionBounds {
    starts: Vec<u64>,
}

impl FunctionBounds {
    pub const MAX_LENGTH: usize = 0x40000;

    pub fn new(metadata: &Metadata) -> Self {
        let generic_starts = metadata.generic_methods().iter().map(|method| method.rva);
        let method_starts = metadata
            .methods()
            .iter()
            .filter(|method| method.declaring_type.is_some() && method.rva != 0)
            .map(|method| method.rva);
        let mut starts: Vec<u64> = generic_starts.chain(method_starts).collect();

        starts.sort_unstable();
        starts.dedup();

        Self { starts }
    }

    #[cfg(test)]
    pub(crate) fn from_starts(starts: Vec<u64>) -> Self {
        Self { starts }
    }

    pub fn starts(&self) -> &[u64] {
        &self.starts
    }

    pub fn length(&self, rva: u64) -> usize {
        let next_index = self.starts.partition_point(|&start| start <= rva);
        let next_start = self.starts.get(next_index).copied();
        let length = next_start.map_or(Self::MAX_LENGTH as u64, |next_start| next_start - rva);

        usize::try_from(length).map_or(Self::MAX_LENGTH, |length| length.min(Self::MAX_LENGTH))
    }

    pub fn instructions<'a>(&self, image: &Image<'a>, rva: u64) -> Box<dyn Iterator<Item = Instruction> + 'a> {
        match u32::try_from(rva) {
            Ok(rva32) => Box::new(super::instructions(image, rva32, self.length(rva))),
            Err(_) => Box::new(std::iter::empty()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_ends_where_the_next_one_starts() {
        let bounds = FunctionBounds::from_starts(vec![0x1000, 0x1040]);

        assert_eq!(bounds.length(0x1000), 0x40);
        assert_eq!(bounds.length(0x1040), FunctionBounds::MAX_LENGTH);
    }
}
