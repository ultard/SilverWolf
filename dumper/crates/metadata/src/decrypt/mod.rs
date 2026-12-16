//! Everything the game changes between versions to hide its metadata: where the registration is, the layout of the
//! registration structs and the keys of every table. Updating to a new build means finding these values again in
//! `GameAssembly.dll`. The pseudocode next to each value shows where it comes from.

mod entry;

pub(crate) mod header;
pub(crate) mod registration;
pub(crate) mod strings;
pub(crate) mod tables;
pub(crate) mod usages;

pub(crate) use entry::{Entry, Keystream};
pub(crate) use header::Header;
