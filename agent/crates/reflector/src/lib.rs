//! Finds classes, compiled methods and fields of the running client by the readable names its metadata keeps.

use il2cpp::{Class, ConnectError, Image, Runtime};

#[derive(Debug, thiserror::Error)]
pub enum LookupError {
    #[error(transparent)]
    Runtime(#[from] ConnectError),

    #[error("{0} is not loaded")]
    AssemblyMissing(String),

    #[error("{assembly} has no class {class}")]
    ClassMissing { assembly: String, class: String },

    #[error("{class} has no method {name} with {parameter_count} parameters")]
    MethodMissing {
        class: String,
        name: String,
        parameter_count: u32,
    },

    #[error("{class} has {count} methods {name} with {parameter_count} parameters")]
    MethodAmbiguous {
        class: String,
        name: String,
        parameter_count: u32,
        count: usize,
    },

    #[error("{class}.{name} has no compiled code")]
    MethodWithoutCode { class: String, name: String },

    #[error("{class} has no field {name}")]
    FieldMissing { class: String, name: String },
}

pub struct Reflector<'a> {
    runtime: &'a Runtime,
    images: Vec<(String, Image)>,
}

impl<'a> Reflector<'a> {
    pub fn new(runtime: &'a Runtime) -> Result<Self, LookupError> {
        let images = runtime
            .images()?
            .into_iter()
            .map(|image| (runtime.image_name(image), image))
            .collect();

        Ok(Self { runtime, images })
    }

    pub fn has_assembly(&self, assembly: &str) -> bool {
        self.image(assembly).is_some()
    }

    /// `assembly` as il2cpp names its image, `mscorlib.dll`, and `full_name` as `System.IO.MemoryStream`.
    pub fn class(&self, assembly: &str, full_name: &str) -> Result<ReflectedClass<'a>, LookupError> {
        let image = self
            .image(assembly)
            .ok_or_else(|| LookupError::AssemblyMissing(assembly.to_owned()))?;
        let (namespace, name) = split_full_name(full_name);
        let class = self
            .runtime
            .classes(image)
            .find(|&class| self.runtime.class_name(class) == name && self.runtime.class_namespace(class) == namespace)
            .ok_or_else(|| LookupError::ClassMissing {
                assembly: assembly.to_owned(),
                class: full_name.to_owned(),
            })?;

        Ok(ReflectedClass {
            runtime: self.runtime,
            class,
            full_name: full_name.to_owned(),
        })
    }

    fn image(&self, assembly: &str) -> Option<Image> {
        self.images
            .iter()
            .find(|(name, _)| name == assembly)
            .map(|&(_, image)| image)
    }
}

pub struct ReflectedClass<'a> {
    runtime: &'a Runtime,
    class: Class,
    full_name: String,
}

impl ReflectedClass<'_> {
    pub fn method_code(&self, name: &str, parameter_count: u32) -> Result<usize, LookupError> {
        let methods: Vec<_> = self
            .runtime
            .methods(self.class)
            .into_iter()
            .filter(|&method| {
                self.runtime.method_name(method) == name && self.runtime.parameter_count(method) == parameter_count
            })
            .collect();

        let method = match methods.as_slice() {
            [method] => *method,
            [] => return Err(self.method_missing(name, parameter_count)),
            _ => return Err(self.method_ambiguous(name, parameter_count, methods.len())),
        };

        self.runtime
            .code_address(method)
            .ok_or_else(|| LookupError::MethodWithoutCode {
                class: self.full_name.clone(),
                name: name.to_owned(),
            })
    }

    pub fn field_offset(&self, name: &str) -> Result<usize, LookupError> {
        self.runtime
            .field_offset(self.class, name)
            .ok_or_else(|| LookupError::FieldMissing {
                class: self.full_name.clone(),
                name: name.to_owned(),
            })
    }

    fn method_missing(&self, name: &str, parameter_count: u32) -> LookupError {
        LookupError::MethodMissing {
            class: self.full_name.clone(),
            name: name.to_owned(),
            parameter_count,
        }
    }

    fn method_ambiguous(&self, name: &str, parameter_count: u32, count: usize) -> LookupError {
        LookupError::MethodAmbiguous {
            class: self.full_name.clone(),
            name: name.to_owned(),
            parameter_count,
            count,
        }
    }
}

fn split_full_name(full_name: &str) -> (&str, &str) {
    full_name.rsplit_once('.').unwrap_or(("", full_name))
}

#[cfg(test)]
mod tests {
    use super::split_full_name;

    #[test]
    fn a_full_name_splits_at_its_last_dot() {
        assert_eq!(split_full_name("RPG.Client.NetPacket"), ("RPG.Client", "NetPacket"));
        assert_eq!(split_full_name("CAJMPACLKFL"), ("", "CAJMPACLKFL"));
    }
}
