//! Typed HAL HSD descriptor parsers (`JObj`, `DObj`, `MObj`, `TObj`, `PObj`).

pub mod dobj;
pub mod edit;
pub mod jobj;
pub mod map_head;
pub mod mobj;
pub mod pobj;
pub mod reader;
pub mod tobj;

pub use dobj::DObj;
pub use edit::{EditError, replace_image, set_jobj_transform, set_material_colors};
pub use jobj::JObj;
pub use map_head::{MapGeneralPoints, MapHead, MapHeadError, MapModelGroup};
pub use mobj::{MObj, Material, PEDesc};
pub use pobj::{EnvelopeEntry, EnvelopeParseError, EnvelopeWeight, GxAttribute, PObj};
pub use reader::{DescriptorParseError, DescriptorReader};
pub use tobj::{ImageDesc, TObj, TObjTevDesc, TlutDesc};
