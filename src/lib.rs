//! Pure-Rust, zero-unsafe HAL HSD (`.dat`) archive parser, mutable block graph,
//! typed HSD descriptors, GX texture helpers, and MEP-1 cosmetic-safety verifier.

#![cfg_attr(not(feature = "c-api"), forbid(unsafe_code))]

/// Optional C99/C++17 FFI bindings (`c-api` feature).
#[cfg(feature = "c-api")]
pub mod ffi;
#[forbid(unsafe_code)]
pub mod gx;
#[forbid(unsafe_code)]
pub mod hsd;
#[forbid(unsafe_code)]
pub mod raw;
#[cfg(feature = "safety")]
#[forbid(unsafe_code)]
pub mod safety;

/// Canonical C99/C++17 header (`include/tgg_hsd.h`) bundled in the crate
/// tarball so C/C++ and Rust-bundling hosts can emit or include it directly
/// without duplicating ABI declarations.
pub const C_HEADER: &str = include_str!("../include/tgg_hsd.h");

pub use raw::graph::{Block, BlockGraph, BlockId, BlockSite, ExternSymbol, Reloc, RootEntry, SerializeError};
pub use raw::header::{DATA_SECTION_OFFSET, DatHeader};
pub use raw::root::RootNode;
pub use raw::{DatExternError, DatFile, DatParseError, DatPointerError, DatResource};
