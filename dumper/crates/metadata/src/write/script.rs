use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io::{self, Write},
};

use rayon::prelude::*;
use serde::Serialize;

use super::{
    c::{CTypes, Registry, fix_name, method_signature},
    csharp::CSharpNames,
};
use crate::{
    model::{Metadata, Method, MethodId, MethodSpecId, TypeId, TypeRefId, UsageTarget},
    query::strip_generic_arity,
};

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ScriptMethod {
    address: u64,
    name: String,
    signature: String,
    type_signature: String,
    dot_net_signature: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ScriptString<'a> {
    address: u64,
    value: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ScriptMetadata {
    address: u64,
    name: String,
    signature: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ScriptMetadataMethod {
    address: u64,
    name: String,
    method_address: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct MethodInvoker {
    address: u64,
    name: String,
    signature: String,
}

#[derive(Serialize)]
struct ScriptJson<'a> {
    #[serde(rename = "ScriptMethod")]
    methods: Vec<ScriptMethod>,
    #[serde(rename = "ScriptString")]
    strings: Vec<ScriptString<'a>>,
    #[serde(rename = "ScriptMetadata")]
    type_infos: Vec<ScriptMetadata>,
    #[serde(rename = "ScriptMetadataMethod")]
    method_usages: Vec<ScriptMetadataMethod>,
    #[serde(rename = "MethodInvokers")]
    method_invokers: Vec<MethodInvoker>,
    #[serde(rename = "Addresses")]
    addresses: Vec<u64>,
}

pub fn write(metadata: &Metadata, output: &mut dyn Write) -> io::Result<()> {
    let context = Context {
        metadata,
        registry: Registry::new(metadata),
        names: CSharpNames::new(metadata),
        groups: Groups::new(metadata),
    };
    let type_ids = metadata.type_ids_by_image();
    let mut methods: Vec<ScriptMethod> = type_ids
        .par_iter()
        .flat_map_iter(|&type_id| definition_methods(&context, type_id))
        .collect();

    let first_rva_of_spec = generic_methods(&context, &mut methods);
    let mut addresses: Vec<u64> = methods.iter().map(|method| method.address).collect();

    addresses.sort_unstable();
    addresses.dedup();

    let mut script = ScriptJson {
        methods,
        strings: Vec::new(),
        type_infos: Vec::new(),
        method_usages: Vec::new(),
        method_invokers: method_invokers(metadata, &type_ids),
        addresses,
    };

    add_usages(metadata, &first_rva_of_spec, &mut script);

    serde_json::to_writer_pretty(output, &script).map_err(io::Error::from)
}

pub struct ScriptName {
    pub address: u64,
    pub name: String,
}

pub fn names(metadata: &Metadata) -> Vec<ScriptName> {
    let definitions: Vec<ScriptName> = metadata
        .type_ids_by_image()
        .into_par_iter()
        .flat_map_iter(|type_id| definition_method_names(metadata, type_id))
        .collect();

    let mut seen = HashSet::new();
    let generics = metadata
        .generic_methods()
        .iter()
        .filter(|generic_method| seen.insert(generic_method.rva))
        .filter(|generic_method| metadata.method(generic_method.spec.method).declaring_type.is_some())
        .map(|generic_method| ScriptName {
            address: generic_method.rva,
            name: format!(
                "{}$${}",
                metadata.spec_type_name(&generic_method.spec),
                metadata.spec_method_name(&generic_method.spec)
            ),
        });
    let type_infos = metadata.usages().iter().filter_map(|usage| match usage.target {
        UsageTarget::TypeInfo(type_ref) => Some(ScriptName {
            address: usage.slot,
            name: format!("{}_TypeInfo", metadata.reflection_name(type_ref)),
        }),
        _ => None,
    });

    definitions.into_iter().chain(generics).chain(type_infos).collect()
}

fn definition_method_names(metadata: &Metadata, type_id: TypeId) -> Vec<ScriptName> {
    let type_name = metadata.full_name(type_id);

    metadata
        .methods_of(metadata.type_definition(type_id))
        .filter(|(_, method)| method.rva != 0)
        .map(|(_, method)| ScriptName {
            address: method.rva,
            name: format!("{type_name}$${}", method_name(metadata, method)),
        })
        .collect()
}

fn method_name<'a>(metadata: &Metadata, method: &'a Method) -> Cow<'a, str> {
    let recovered_name = metadata
        .wrapper_name(method.rva)
        .filter(|_| method.name.is_empty())
        .map(|wrapper_name| wrapper_name.qualified_name());

    match recovered_name {
        Some(name) => Cow::Owned(name),
        None => Cow::Borrowed(&method.name),
    }
}

struct Context<'a> {
    metadata: &'a Metadata,
    registry: Registry,
    names: CSharpNames,
    groups: Groups<'a>,
}

fn definition_methods(context: &Context<'_>, type_id: TypeId) -> Vec<ScriptMethod> {
    let metadata = context.metadata;
    let definition = metadata.type_definition(type_id);
    let type_name = metadata.full_name(type_id);
    let display_name = metadata.display_full_name(type_id);

    let group = context.groups.group(metadata, type_id);
    let mut types = CTypes::new(metadata, &context.registry);

    metadata
        .methods_of(definition)
        .filter(|(_, method)| method.rva != 0)
        .map(|(method_id, method)| {
            let method_name = method_name(metadata, method);
            let (signature, type_signature) = method_signature(&mut types, method_id, type_id, &method_name);

            types.arrays.clear();

            ScriptMethod {
                address: method.rva,
                name: format!("{type_name}$${method_name}"),
                signature,
                type_signature,
                dot_net_signature: dot_net_signature(&context.names, method, &display_name, &method_name),
                group: group.clone(),
            }
        })
        .collect()
}

fn generic_methods(context: &Context<'_>, methods: &mut Vec<ScriptMethod>) -> HashMap<MethodSpecId, u64> {
    let metadata = context.metadata;
    let mut first_rva_of_spec = HashMap::new();
    let mut seen = HashSet::new();
    let mut types = CTypes::new(metadata, &context.registry);

    for generic_method in metadata.generic_methods() {
        first_rva_of_spec
            .entry(generic_method.spec_id)
            .or_insert(generic_method.rva);

        if !seen.insert(generic_method.rva) {
            continue;
        }

        let spec = &generic_method.spec;
        let definition = metadata.method(spec.method);
        let Some(declaring_type) = definition.declaring_type else {
            continue;
        };
        let (mut signature, type_signature) =
            method_signature(&mut types, spec.method, declaring_type, &definition.name);
        let type_name = metadata.spec_type_name(spec);
        let method_name = metadata.spec_method_name(spec);

        types.arrays.clear();

        if spec.is_method_generic()
            && let Some(prefix) = signature.strip_suffix("const MethodInfo* method);")
        {
            signature = format!("{prefix}const MethodInfo_{:X}* method);", generic_method.rva);
        }

        methods.push(ScriptMethod {
            address: generic_method.rva,
            name: format!("{type_name}$${method_name}"),
            signature,
            type_signature,
            dot_net_signature: dot_net_signature(&context.names, definition, &type_name, &method_name),
            group: context.groups.group(metadata, declaring_type),
        });
    }

    first_rva_of_spec
}

fn add_usages<'a>(metadata: &'a Metadata, first_rva_of_spec: &HashMap<MethodSpecId, u64>, script: &mut ScriptJson<'a>) {
    for usage in metadata.usages() {
        let address = usage.slot;

        match &usage.target {
            UsageTarget::TypeInfo(type_ref) => script.type_infos.push(type_info(metadata, *type_ref, address)),
            UsageTarget::StringLiteral(value) => script.strings.push(ScriptString { address, value }),
            UsageTarget::Method(method_id) => script.method_usages.push(method_usage(metadata, *method_id, address)),
            UsageTarget::MethodSpec { id, spec } => {
                let method_address = first_rva_of_spec
                    .get(id)
                    .copied()
                    .unwrap_or(metadata.method(spec.method).rva);

                script.method_usages.push(ScriptMetadataMethod {
                    address,
                    name: format!(
                        "Method${}.{}()",
                        metadata.spec_type_name(spec),
                        metadata.spec_method_name(spec)
                    ),
                    method_address,
                });
            }
        }
    }
}

fn type_info(metadata: &Metadata, type_ref: TypeRefId, address: u64) -> ScriptMetadata {
    let name = metadata.reflection_name(type_ref);

    ScriptMetadata {
        address,
        name: format!("{name}_TypeInfo"),
        signature: format!("{name}_c*"),
    }
}

fn method_usage(metadata: &Metadata, method_id: MethodId, address: u64) -> ScriptMetadataMethod {
    let method = metadata.method(method_id);
    let type_name = method
        .declaring_type
        .map(|type_id| metadata.full_name(type_id))
        .unwrap_or_default();

    ScriptMetadataMethod {
        address,
        name: format!("Method${type_name}.{}()", method.name),
        method_address: method.rva,
    }
}

fn dot_net_signature(names: &CSharpNames, method: &Method, type_name: &str, method_name: &str) -> String {
    let parameters: Vec<&str> = method
        .parameters
        .iter()
        .map(|parameter| names.of(parameter.type_ref))
        .collect();

    format!(
        "{} {type_name}.{method_name}({})",
        names.of(method.return_type),
        parameters.join(", ")
    )
}

fn method_invokers(metadata: &Metadata, type_ids: &[TypeId]) -> Vec<MethodInvoker> {
    let per_type: Vec<Vec<(u64, String)>> = type_ids
        .par_iter()
        .map(|&type_id| {
            metadata
                .methods_of(metadata.type_definition(type_id))
                .filter(|(_, method)| method.rva != 0)
                .filter_map(|(_, method)| Some((method.invoker_rva?, invoker_name(metadata, method))))
                .collect()
        })
        .collect();
    let mut seen = HashSet::new();
    let mut invokers: Vec<MethodInvoker> = per_type
        .into_iter()
        .flatten()
        .filter(|(address, _)| seen.insert(*address))
        .map(|(address, name)| MethodInvoker {
            address,
            signature: format!(
                "void* {name}(Il2CppMethodPointer pointer, const MethodInfo* methodMetadata, void* obj, void** args);"
            ),
            name,
        })
        .collect();

    invokers.sort_by_key(|invoker| invoker.address);

    invokers
}

fn invoker_name(metadata: &Metadata, method: &Method) -> String {
    let is_instance = if !method.attributes.is_static() {
        "True"
    } else {
        "False"
    };
    let parameters: Vec<String> = method
        .parameters
        .iter()
        .map(|parameter| invoker_type(metadata, parameter.type_ref))
        .collect();

    format!(
        "RuntimeInvoker_{is_instance}{}_{}",
        invoker_type(metadata, method.return_type),
        parameters.join("_")
    )
}

fn invoker_type(metadata: &Metadata, type_ref: TypeRefId) -> String {
    let full_name = metadata.reflection_name(type_ref);
    let without_arguments = full_name.split('<').next().unwrap_or(full_name);
    let short_name = without_arguments
        .rsplit(['.', '/', '+'])
        .next()
        .unwrap_or(without_arguments);

    fix_name(short_name)
}

struct Groups<'a> {
    assembly_of_type: Vec<&'a str>,
}

impl<'a> Groups<'a> {
    fn new(metadata: &'a Metadata) -> Self {
        let mut assembly_of_type = vec![""; metadata.types().len()];

        for image in metadata.images() {
            for type_id in image.type_ids() {
                if let Some(assembly) = assembly_of_type.get_mut(type_id.index()) {
                    *assembly = image.assembly_name();
                }
            }
        }

        Self { assembly_of_type }
    }

    fn group(&self, metadata: &Metadata, type_id: TypeId) -> Option<String> {
        let assembly = self
            .assembly_of_type
            .get(type_id.index())
            .filter(|assembly| !assembly.is_empty())?;
        let type_path = strip_generic_arity(&metadata.full_name(type_id)).replace('.', "/");

        Some(format!("{assembly}/{type_path}"))
    }
}
