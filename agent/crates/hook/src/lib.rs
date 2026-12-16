mod guard;
mod intercept;
mod patch;

pub use guard::{MemoryGuard, ProtectError};
pub use intercept::{Hook, HookError};
pub use patch::BytePatch;
