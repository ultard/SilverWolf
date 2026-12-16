use metadata::model::TypeId;

use crate::program::Program;
use crate::shape::{Shape, shape};

const READ_INFO_FUNCTION_MARKER: &str = "<FromBinary_DynamicValueLookup>";

pub fn find_lookup_type(program: &Program) -> Option<TypeId> {
    let metadata = program.metadata;
    let read_info = metadata
        .methods()
        .iter()
        .find(|method| method.name.contains(READ_INFO_FUNCTION_MARKER) && method.rva != 0)?;
    let declaring_type = program.metadata.type_definition(read_info.declaring_type?);
    let lookup_readers = program.code.callers(read_info.rva);

    metadata
        .methods_of(declaring_type)
        .filter(|(_, method)| method.parameters.len() == 2 && lookup_readers.contains(&method.rva))
        .find_map(
            |(_, method)| match shape(program.metadata, method.parameters[1].type_ref) {
                Shape::Definition(lookup_type) => Some(lookup_type),
                _ => None,
            },
        )
}
