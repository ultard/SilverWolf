use std::ffi::c_void;

use windows::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, PAGE_PROTECTION_FLAGS, VirtualProtect};
use windows::Win32::System::Threading::GetCurrentProcess;

#[derive(Debug, thiserror::Error)]
#[error("cannot change memory protection at {address:#x} for {length} bytes: {source}")]
pub struct ProtectError {
    pub address: usize,
    pub length: usize,
    source: windows::core::Error,
}

pub struct MemoryGuard {
    address: *mut c_void,
    length: usize,
    previous: PAGE_PROTECTION_FLAGS,
}

impl MemoryGuard {
    /// # Safety
    ///
    /// `address` through `address + length` must be one committed region of the current process.
    pub unsafe fn make_writable(address: *mut c_void, length: usize) -> Result<Self, ProtectError> {
        let mut previous = PAGE_PROTECTION_FLAGS(0);
        let result = unsafe { VirtualProtect(address, length, PAGE_EXECUTE_READWRITE, &mut previous) };

        result.map_err(|source| ProtectError {
            address: address as usize,
            length,
            source,
        })?;

        Ok(Self {
            address,
            length,
            previous,
        })
    }
}

impl Drop for MemoryGuard {
    fn drop(&mut self) {
        unsafe {
            let mut ignored = PAGE_PROTECTION_FLAGS(0);
            let _ = VirtualProtect(self.address, self.length, self.previous, &mut ignored);
            let _ = FlushInstructionCache(GetCurrentProcess(), Some(self.address), self.length);
        }
    }
}
