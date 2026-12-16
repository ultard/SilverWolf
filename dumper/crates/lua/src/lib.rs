mod chunk;
mod decompile;
mod instruction;
mod print;
mod scripts;
mod syntax;

pub use chunk::{Chunk, Constant, Function};
pub use scripts::LuaScripts;

pub struct DecompiledScript {
    pub source: String,
    pub is_partial: bool,
}

pub fn decompile(chunk: &Chunk) -> DecompiledScript {
    let functions = decompile::decompile_functions(chunk);
    let is_partial = functions.iter().any(|function| function.is_partial);
    let source = print::SourcePrinter::new(&functions).print_chunk(chunk.main_function);

    DecompiledScript { source, is_partial }
}
