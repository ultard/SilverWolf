use retour::RawDetour;

#[derive(Debug, thiserror::Error)]
pub enum HookError {
    #[error("cannot build the hook at {target:#x}: {source}")]
    Build { target: usize, source: retour::Error },

    #[error("cannot enable the hook at {target:#x}: {source}")]
    Enable { target: usize, source: retour::Error },
}

pub struct Hook {
    detour: RawDetour,
    target: usize,
}

impl Hook {
    /// # Safety
    ///
    /// `target` and `detour` must point to real functions that share one calling convention, and `detour` must
    /// call the original only through [`Hook::original`] of this hook.
    pub unsafe fn prepare(target: *const (), detour: *const ()) -> Result<Self, HookError> {
        let address = target as usize;
        let detour = unsafe { RawDetour::new(target, detour) }.map_err(|source| HookError::Build {
            target: address,
            source,
        })?;

        Ok(Self {
            detour,
            target: address,
        })
    }

    /// # Safety
    ///
    /// The same as [`Hook::prepare`].
    pub unsafe fn attach(target: *const (), detour: *const ()) -> Result<Self, HookError> {
        let hook = unsafe { Self::prepare(target, detour) }?;

        unsafe { hook.enable() }?;

        Ok(hook)
    }

    /// # Safety
    ///
    /// Nothing may be calling the target on another thread in a way that cannot tolerate the redirect appearing.
    pub unsafe fn enable(&self) -> Result<(), HookError> {
        unsafe { self.detour.enable() }.map_err(|source| HookError::Enable {
            target: self.target,
            source,
        })
    }

    pub fn target(&self) -> usize {
        self.target
    }

    pub fn original(&self) -> *const () {
        self.detour.trampoline() as *const ()
    }
}

impl Drop for Hook {
    /// retour disables a detour on drop only inside a `debug_assert!`, so release builds would keep it.
    fn drop(&mut self) {
        let _ = unsafe { self.detour.disable() };
    }
}

#[cfg(test)]
mod tests {
    use std::{
        hint::black_box,
        mem,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::*;

    type AddFn = extern "C" fn(i32, i32) -> i32;

    #[inline(never)]
    extern "C" fn add(left: i32, right: i32) -> i32 {
        black_box(left) + black_box(right)
    }

    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn detour(left: i32, right: i32) -> i32 {
        let original = ORIGINAL.load(Ordering::Acquire);
        let original = unsafe { mem::transmute::<usize, AddFn>(original) };

        original(left, right) + 100
    }

    fn call(function: AddFn, left: i32, right: i32) -> i32 {
        black_box(function)(black_box(left), black_box(right))
    }

    #[test]
    fn routes_calls_through_the_detour_and_back() {
        assert_eq!(call(add, 2, 3), 5);

        let hook = unsafe { Hook::attach(add as *const (), detour as *const ()) }.unwrap();

        ORIGINAL.store(hook.original() as usize, Ordering::Release);

        assert_eq!(call(add, 2, 3), 105);

        drop(hook);

        assert_eq!(call(add, 2, 3), 5);
    }
}
