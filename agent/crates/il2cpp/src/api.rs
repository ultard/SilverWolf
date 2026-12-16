use std::ffi::{c_char, c_void};

use crate::handles::{Assembly, Class, Domain, Field, Image, Method, Thread};
use crate::module::LoadedModule;
use crate::runtime::ConnectError;

macro_rules! api {
    ($($name:ident = $index:literal: fn($($argument:ident: $argument_type:ty),*) $(-> $return_type:ty)?;)*) => {
        #[derive(Clone, Copy)]
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($argument_type),*) $(-> $return_type)?,)*
        }

        impl Api {
            /// # Safety
            ///
            /// `table` must point to the il2cpp function table, readable up to the largest index.
            pub unsafe fn read(table: *const usize, game_assembly: &LoadedModule) -> Result<Self, ConnectError> {
                Ok(Self {
                    $($name: unsafe {
                        let address = entry(table, game_assembly, stringify!($name), $index)?;

                        std::mem::transmute::<usize, unsafe extern "C" fn($($argument_type),*) $(-> $return_type)?>(
                            address,
                        )
                    },)*
                })
            }
        }
    };
}

api! {
    domain_get = 63: fn() -> Option<Domain>;
    domain_get_assemblies = 65: fn(domain: Domain, count: *mut usize) -> *const Assembly;
    thread_attach = 154: fn(domain: Domain) -> Option<Thread>;

    assembly_get_image = 22: fn(assembly: Assembly) -> Option<Image>;
    image_get_name = 168: fn(image: Image) -> *const c_char;
    image_get_class_count = 169: fn(image: Image) -> usize;
    image_get_class = 170: fn(image: Image, index: usize) -> Option<Class>;

    class_get_name = 37: fn(class: Class) -> *const c_char;
    class_get_namespace = 39: fn(class: Class) -> *const c_char;
    class_get_methods = 35: fn(class: Class, iterator: *mut *mut c_void) -> Option<Method>;
    class_get_field_from_name = 34: fn(class: Class, name: *const c_char) -> Option<Field>;

    method_get_name = 117: fn(method: Method) -> *const c_char;
    method_get_param_count = 123: fn(method: Method) -> u32;

    field_get_offset = 75: fn(field: Field) -> usize;
}

unsafe fn entry(
    table: *const usize,
    game_assembly: &LoadedModule,
    name: &'static str,
    index: usize,
) -> Result<usize, ConnectError> {
    let address = unsafe { table.add(index).read_volatile() };

    if address == 0 {
        return Err(ConnectError::ApiNotFilled);
    }

    if !game_assembly.contains(address) {
        return Err(ConnectError::ApiOutsideGameAssembly { name, index, address });
    }

    Ok(address)
}
