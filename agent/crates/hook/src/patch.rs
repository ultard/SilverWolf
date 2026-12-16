use std::ptr;

use crate::guard::{MemoryGuard, ProtectError};

pub struct BytePatch {
    address: *mut u8,
    original: Vec<u8>,
}

impl BytePatch {
    /// # Safety
    ///
    /// `address` through `address + bytes.len()` must be committed memory that nothing else writes while the patch
    /// lives, and the bytes must be a valid replacement for the code there.
    pub unsafe fn apply(address: *mut u8, bytes: &[u8]) -> Result<Self, ProtectError> {
        let mut original = vec![0u8; bytes.len()];

        unsafe {
            let _guard = MemoryGuard::make_writable(address.cast(), bytes.len())?;

            ptr::copy_nonoverlapping(address, original.as_mut_ptr(), bytes.len());
            ptr::copy_nonoverlapping(bytes.as_ptr(), address, bytes.len());
        }

        Ok(Self { address, original })
    }

    pub fn original(&self) -> &[u8] {
        &self.original
    }

    fn restore(&self) -> Result<(), ProtectError> {
        unsafe {
            let _guard = MemoryGuard::make_writable(self.address.cast(), self.original.len())?;

            ptr::copy_nonoverlapping(self.original.as_ptr(), self.address, self.original.len());
        }

        Ok(())
    }

    pub fn revert(self) -> Result<(), ProtectError> {
        let result = self.restore();
        std::mem::forget(self);

        result
    }

    pub fn persist(self) {
        std::mem::forget(self);
    }
}

impl Drop for BytePatch {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverts_on_drop() {
        let mut buffer = [1u8, 2, 3, 4];
        let address = buffer.as_mut_ptr();

        {
            let patch = unsafe { BytePatch::apply(address, &[9, 9]) }.unwrap();

            assert_eq!(patch.original(), [1, 2]);
            assert_eq!(buffer, [9, 9, 3, 4]);
        }

        assert_eq!(buffer, [1, 2, 3, 4]);
    }

    #[test]
    fn persist_keeps_the_bytes() {
        let mut buffer = [1u8, 2, 3, 4];
        let address = buffer.as_mut_ptr();

        unsafe { BytePatch::apply(address, &[7, 8]) }.unwrap().persist();

        assert_eq!(buffer, [7, 8, 3, 4]);
    }

    #[test]
    fn revert_reports_success() {
        let mut buffer = [0u8; 3];
        let patch = unsafe { BytePatch::apply(buffer.as_mut_ptr(), &[5, 6, 7]) }.unwrap();

        assert!(patch.revert().is_ok());
        assert_eq!(buffer, [0, 0, 0]);
    }
}
