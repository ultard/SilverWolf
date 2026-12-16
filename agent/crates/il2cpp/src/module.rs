use std::slice;

use pe::Layout;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::HSTRING;

pub struct LoadedModule {
    name: &'static str,
    bytes: &'static [u8],
    image: pe::Image<'static>,
}

impl LoadedModule {
    pub fn find(name: &'static str) -> Option<Self> {
        let module = unsafe { GetModuleHandleW(&HSTRING::from(name)) }.ok()?;
        let mut info = MODULEINFO::default();
        let info_size = size_of::<MODULEINFO>() as u32;

        unsafe { GetModuleInformation(GetCurrentProcess(), module, &mut info, info_size) }.ok()?;

        let bytes = unsafe { slice::from_raw_parts(module.0 as *const u8, info.SizeOfImage as usize) };
        let image = pe::Image::parse(bytes, Layout::Mapped).ok()?;

        Some(Self { name, bytes, image })
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn image(&self) -> &pe::Image<'static> {
        &self.image
    }

    pub fn base(&self) -> usize {
        self.bytes.as_ptr() as usize
    }

    pub fn contains(&self, address: usize) -> bool {
        address
            .checked_sub(self.base())
            .is_some_and(|offset| offset < self.bytes.len())
    }
}
