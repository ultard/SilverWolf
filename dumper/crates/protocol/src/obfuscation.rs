//! public sealed class BKFDFLNHKIF : IMessage<BKFDFLNHKIF>
//! {
//!     public uint GBOIEBIGILE { get; set; }
//! }
//!
//! The obfuscator renames types, members and enum values to eleven upper case letters. Names it keeps, such as
//! `PlayerGetTokenCsReq` or `uid`, never have that shape.

const OBFUSCATED_NAME_LENGTH: usize = 11;

pub fn is_obfuscated_name(name: &str) -> bool {
    name.len() == OBFUSCATED_NAME_LENGTH && name.bytes().all(|byte| byte.is_ascii_uppercase())
}
