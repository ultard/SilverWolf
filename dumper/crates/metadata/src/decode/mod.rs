mod definitions;
mod discover;
mod generics;
mod methods;
mod source;
mod type_refs;
mod usages;

use anyhow::{Result, bail};

use pe::Image;

use crate::model::{BinaryLayout, GenericInstanceId, Metadata, UsageTarget};

use source::Source;

pub(crate) fn decode(image: &Image<'_>, global: &[u8], startup: &[u8]) -> Result<Metadata> {
    let registration = discover::find_registration(image)?;
    let payload_offset = registration.payload_offset as usize;

    if payload_offset > global.len() {
        bail!(
            "the payload offset of global-metadata.dat, {:#x}, lies past the end of the file",
            registration.payload_offset
        );
    }

    let source = Source {
        image,
        global,
        payload_offset,
        startup,
        header: registration.header,
    };
    let type_ref_table = type_refs::decode(&source, registration.metadata_registration)?;
    let images = definitions::images(&source)?;
    let types = definitions::types(&source, &images, &type_ref_table.entries)?;
    let methods = methods::decode(&source, &types, registration.code_registration)?;
    let usages = usages::decode(&source, &methods, &type_ref_table.entries, &registration)?;
    let generics = generics::decode(
        &source,
        &types,
        &type_ref_table,
        registration.metadata_registration,
        used_instances(&usages),
    );
    let mut warnings = generics.warnings;

    warnings.extend(usages.warnings);

    Ok(Metadata {
        game_assembly: Vec::new(),
        layout: BinaryLayout {
            image_base: image.image_base(),
            time_date_stamp: image.time_date_stamp(),
            size_of_image: image.size_of_image(),
            register_function: registration.register_function,
            code_registration: registration.code_registration,
            metadata_registration: registration.metadata_registration,
            metadata_usages: registration.metadata_usages,
            header: registration.header_rva,
            payload_offset: registration.payload_offset,
            type_ref_table: type_ref_table.rva,
            type_ref_format: type_ref_table.format,
            sections: image.sections().to_vec(),
        },
        images,
        types,
        methods,
        type_refs: type_ref_table.entries,
        array_types: generics.array_types,
        generic_parameters: generics.parameters,
        generic_classes: generics.classes,
        generic_instances: generics.instances,
        generic_methods: usages.generic_methods,
        usages: usages.usages,
        wrapper_names: Default::default(),
        warnings,
        reflection_names: Vec::new(),
    })
}

fn used_instances(usages: &usages::Usages) -> impl Iterator<Item = GenericInstanceId> + '_ {
    let generic_specs = usages.generic_methods.iter().map(|generic_method| generic_method.spec);
    let usage_specs = usages.usages.iter().filter_map(|usage| match usage.target {
        UsageTarget::MethodSpec { spec, .. } => Some(spec),
        _ => None,
    });

    generic_specs
        .chain(usage_specs)
        .flat_map(|spec| [spec.class_instance, spec.method_instance])
        .flatten()
}
