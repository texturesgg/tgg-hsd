//! Typed HAL HSD descriptor parsers (`JObj`, `DObj`, `MObj`, `TObj`, `PObj`).

pub mod dobj;
pub mod jobj;
pub mod mobj;
pub mod pobj;
pub mod reader;
pub mod tobj;

pub use dobj::DObj;
pub use jobj::JObj;
pub use mobj::{MObj, Material, PEDesc};
pub use pobj::{EnvelopeEntry, EnvelopeParseError, EnvelopeWeight, GxAttribute, PObj};
pub use reader::{DescriptorParseError, DescriptorReader};
pub use tobj::{ImageDesc, TObj, TObjTevDesc, TlutDesc};
