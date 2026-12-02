//! Typed HAL HSD descriptor parsers and builders (`JObj`, `DObj`, `MObj`, `TObj`, `PObj`,
//! `RObj`, `WObj`, `CObj`, `LObj`, `FogDesc`, `SceneDesc`, `MapHead`, `TexGraphicBank`,
//! and [`anim`] for `AObj`/`FObj`/`AnimJoint`/`MatAnimJoint`/`ShapeAnimJoint`/`FigaTree`/`PlXxAJ`).

pub mod anim;
pub mod cobj;
pub mod dobj;
pub mod edit;
pub mod fog;
pub mod jobj;
pub mod lobj;
pub mod map_head;
pub mod mobj;
pub mod pobj;
pub mod reader;
pub mod robj;
pub mod scene;
pub mod tex_graphic;
pub mod tobj;
pub mod wobj;

pub use anim::{
    AObj, AjBankError, AjEntry, AjEntryLayout, AnimJoint, EncodedFObj, FObj, FObjError, FigaTrack, FigaTrackInput,
    FigaTree, FigaTreeError, FigaTreeLimits, FighterAjBank, FracFormat, Interpolation, Keyframe, MatAnim, MatAnimJoint,
    RObjAnimJoint, ShapeAnim, ShapeAnimDObj, ShapeAnimJoint, TexAnim, add_anim_joint, add_aobj, add_figa_tree,
    add_fobj, decode_keyframes, encode_keyframes, evaluate_track,
};
pub use cobj::{CObj, CameraProjection};
pub use dobj::DObj;
pub use edit::{
    DObjSpec, EditError, ImagePalette, JObjSpec, MObjSpec, ReplaceImageResult, TObjSpec, add_dobj, add_image, add_jobj,
    add_material, add_mobj, add_pe_desc, add_tobj, add_tobj_tev_desc, point_image_desc, replace_image, replace_images,
    replace_palette, replace_tex_bank, set_dobj_mobj, set_dobj_next, set_dobj_pobj, set_jobj_dobj, set_jobj_transform,
    set_material_colors, set_mobj_tobj, set_tobj_next,
};
pub use fog::FogDesc;
pub use jobj::{JObj, find_model_roots};
pub use lobj::{LObj, LightData};
pub use map_head::{MapGeneralPoints, MapHead, MapHeadError, MapModelGroup};
pub use mobj::{MObj, Material, PEDesc};
pub use pobj::{EnvelopeEntry, EnvelopeParseError, EnvelopeWeight, GxAttribute, PObj};
pub use reader::{DescriptorParseError, DescriptorReader};
pub use robj::{RObj, RObjKind};
pub use scene::{DynamicModelDesc, SceneDesc};
pub use tex_graphic::{TexGraphic, TexGraphicBank, TexGraphicError};
pub use tobj::{ImageDesc, TObj, TObjTevDesc, TlutDesc};
pub use wobj::WObj;
