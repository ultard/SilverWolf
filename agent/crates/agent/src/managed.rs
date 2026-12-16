use std::slice;

/// `Il2CppArray`: the object header, `bounds`, then `max_length` and the elements.
const ARRAY_LENGTH_OFFSET: usize = 0x18;
const ARRAY_ELEMENTS_OFFSET: usize = 0x20;

/// # Safety
///
/// `object` must point to a live object with a `T` at `offset`.
pub unsafe fn read<T: Copy>(object: usize, offset: usize) -> T {
    unsafe { ((object + offset) as *const T).read_unaligned() }
}

/// # Safety
///
/// `array` must be null or point to a live `byte[]` that the game does not change while the slice lives.
pub unsafe fn byte_array<'a>(array: usize) -> Option<&'a [u8]> {
    if array == 0 {
        return None;
    }

    let length = unsafe { read::<usize>(array, ARRAY_LENGTH_OFFSET) };

    Some(unsafe { slice::from_raw_parts((array + ARRAY_ELEMENTS_OFFSET) as *const u8, length) })
}
