//! Pure-Rust, zero-unsafe HAL HSD (`.dat`) archive parser, mutable block graph,
//! typed HSD descriptors, GX texture helpers, and MEP-1 cosmetic-safety verifier.

pub mod gx;
pub mod hsd;
pub mod raw;
#[cfg(feature = "safety")]
pub mod safety;

pub use raw::graph::{Block, BlockGraph, BlockId, BlockSite, ExternSymbol, Reloc, RootEntry, SerializeError};
pub use raw::header::{DATA_SECTION_OFFSET, DatHeader};
pub use raw::root::RootNode;
pub use raw::{DatExternError, DatFile, DatParseError, DatPointerError, DatResource};
