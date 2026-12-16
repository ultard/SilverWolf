use std::ffi::{CStr, CString, c_char};
use std::ptr;
use std::slice;

use pe::Pattern;

use crate::api::Api;
use crate::handles::{Class, Domain, Image, Method};
use crate::module::LoadedModule;

const GAME_ASSEMBLY: &str = "GameAssembly.dll";
const UNITY_PLAYER: &str = "UnityPlayer.dll";

/// `mov rax, [table]; lea rcx, "IL2CPP Root Domain"; call rax`: UnityPlayer calls `il2cpp_init` through entry 0.
const API_TABLE_PATTERN: &str = "48 8B 05 ? ? ? ? 48 8D 0D ? ? ? ? FF D0";
const API_TABLE_DISPLACEMENT_OFFSET: u32 = 3;
const API_TABLE_INSTRUCTION_LENGTH: u32 = 7;

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("{0} is not loaded yet")]
    ModuleNotLoaded(&'static str),

    #[error("UnityPlayer.dll has not filled the il2cpp function table yet")]
    ApiNotFilled,

    #[error("the il2cpp function table was not found in UnityPlayer.dll")]
    ApiTableNotFound,

    #[error("the il2cpp function table pattern matches more than once in UnityPlayer.dll")]
    ApiTableAmbiguous,

    #[error("entry {index} of the il2cpp function table, {name}, points outside GameAssembly.dll at {address:#x}")]
    ApiOutsideGameAssembly {
        name: &'static str,
        index: usize,
        address: usize,
    },

    #[error("the il2cpp domain does not exist yet")]
    NoDomain,
}

impl ConnectError {
    pub fn is_not_ready(&self) -> bool {
        matches!(self, Self::ModuleNotLoaded(_) | Self::ApiNotFilled | Self::NoDomain)
    }
}

pub struct Runtime {
    api: Api,
    game_assembly: LoadedModule,
}

impl Runtime {
    pub fn connect() -> Result<Self, ConnectError> {
        let game_assembly = LoadedModule::find(GAME_ASSEMBLY).ok_or(ConnectError::ModuleNotLoaded(GAME_ASSEMBLY))?;
        let unity_player = LoadedModule::find(UNITY_PLAYER).ok_or(ConnectError::ModuleNotLoaded(UNITY_PLAYER))?;
        let table = api_table(&unity_player)?;
        let api = unsafe { Api::read(table, &game_assembly) }?;

        Ok(Self { api, game_assembly })
    }

    pub fn game_assembly(&self) -> &LoadedModule {
        &self.game_assembly
    }

    pub fn attach_current_thread(&self) -> Result<(), ConnectError> {
        let domain = self.domain()?;

        unsafe { (self.api.thread_attach)(domain) };

        Ok(())
    }

    pub fn images(&self) -> Result<Vec<Image>, ConnectError> {
        let domain = self.domain()?;
        let mut count = 0;
        let assemblies = unsafe { (self.api.domain_get_assemblies)(domain, &mut count) };

        if assemblies.is_null() {
            return Ok(Vec::new());
        }

        let assemblies = unsafe { slice::from_raw_parts(assemblies, count) };
        let images = assemblies
            .iter()
            .filter_map(|&assembly| unsafe { (self.api.assembly_get_image)(assembly) })
            .collect();

        Ok(images)
    }

    pub fn image_name(&self, image: Image) -> String {
        text(unsafe { (self.api.image_get_name)(image) })
    }

    pub fn classes(&self, image: Image) -> impl Iterator<Item = Class> + '_ {
        let count = unsafe { (self.api.image_get_class_count)(image) };

        (0..count).filter_map(move |index| unsafe { (self.api.image_get_class)(image, index) })
    }

    pub fn class_name(&self, class: Class) -> String {
        text(unsafe { (self.api.class_get_name)(class) })
    }

    pub fn class_namespace(&self, class: Class) -> String {
        text(unsafe { (self.api.class_get_namespace)(class) })
    }

    pub fn methods(&self, class: Class) -> Vec<Method> {
        let mut iterator = ptr::null_mut();
        let mut methods = Vec::new();

        while let Some(method) = unsafe { (self.api.class_get_methods)(class, &mut iterator) } {
            methods.push(method);
        }

        methods
    }

    pub fn method_name(&self, method: Method) -> String {
        text(unsafe { (self.api.method_get_name)(method) })
    }

    pub fn parameter_count(&self, method: Method) -> u32 {
        unsafe { (self.api.method_get_param_count)(method) }
    }

    pub fn field_offset(&self, class: Class, name: &str) -> Option<usize> {
        let name = CString::new(name).ok()?;
        let field = unsafe { (self.api.class_get_field_from_name)(class, name.as_ptr()) }?;

        Some(unsafe { (self.api.field_get_offset)(field) })
    }

    /// The client's builds swap `methodPointer` and `klass` at the start of `MethodInfo` from one version to the
    /// next, so the code pointer is the one of the two that points into `GameAssembly.dll`.
    pub fn code_address(&self, method: Method) -> Option<usize> {
        let words = unsafe { slice::from_raw_parts(method.address() as *const usize, 2) };
        let mut code_words = words.iter().copied().filter(|&word| self.game_assembly.contains(word));
        let address = code_words.next()?;

        code_words.next().is_none().then_some(address)
    }

    fn domain(&self) -> Result<Domain, ConnectError> {
        unsafe { (self.api.domain_get)() }.ok_or(ConnectError::NoDomain)
    }
}

fn api_table(unity_player: &LoadedModule) -> Result<*const usize, ConnectError> {
    let pattern = Pattern::parse(API_TABLE_PATTERN).expect("the api table pattern is valid");
    let image = unity_player.image();
    let mut matches = image.find_all_in_code(&pattern);
    let instruction = matches.next().ok_or(ConnectError::ApiTableNotFound)?;

    if matches.next().is_some() {
        return Err(ConnectError::ApiTableAmbiguous);
    }

    let table_rva = image
        .rip_target(instruction, API_TABLE_DISPLACEMENT_OFFSET, API_TABLE_INSTRUCTION_LENGTH)
        .ok_or(ConnectError::ApiTableNotFound)?;

    Ok((unity_player.base() + table_rva as usize) as *const usize)
}

fn text(pointer: *const c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }

    unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned()
}
