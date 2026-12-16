use std::ffi::c_void;
use std::ptr::NonNull;

macro_rules! handles {
    ($($name:ident),*) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(transparent)]
        pub struct $name(NonNull<c_void>);

        impl $name {
            pub fn address(self) -> usize {
                self.0.as_ptr() as usize
            }
        }
    )*};
}

handles!(Domain, Assembly, Image, Class, Method, Field, Thread);
