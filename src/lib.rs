//! Pure-Rust, zero-unsafe HAL HSD (`.dat`) archive parser, mutable block graph, and relocator.
//!
//! The [`raw`] module owns byte-level archive access, bounded parsing, relocation and external
//! fixup chain validation, and [`BlockGraph`] lossless editing and serialization.

pub mod raw;
#[cfg(feature = "safety")]
pub mod safety;

pub use raw::graph::{Block, BlockGraph, BlockId, BlockSite, ExternSymbol, Reloc, RootEntry, SerializeError};
pub use raw::header::{DATA_SECTION_OFFSET, DatHeader};
pub use raw::root::RootNode;
pub use raw::{DatExternError, DatFile, DatParseError, DatPointerError, DatResource};
