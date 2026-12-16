//! The il2cpp runtime of the running client, reached through the function table `UnityPlayer.dll` keeps, since
//! `GameAssembly.dll` exports none of the il2cpp functions by name.

mod api;
mod handles;
mod module;
mod runtime;

pub use handles::{Assembly, Class, Domain, Field, Image, Method, Thread};
pub use module::LoadedModule;
pub use runtime::{ConnectError, Runtime};
