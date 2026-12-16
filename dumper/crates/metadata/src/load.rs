use anyhow::{Context, Result};

use pe::{Image, Layout};

use crate::{Metadata, code, decode};

impl Metadata {
    pub fn load(game_assembly: Vec<u8>, global_metadata: &[u8], startup_metadata: &[u8]) -> Result<Self> {
        let image = Image::parse(&game_assembly, Layout::File).context("cannot read GameAssembly.dll")?;
        let mut metadata = decode::decode(&image, global_metadata, startup_metadata)?;

        metadata.game_assembly = game_assembly;
        metadata.reflection_names = metadata.compute_reflection_names();
        metadata.wrapper_names = code::recover_wrapper_names(&metadata);

        Ok(metadata)
    }
}
