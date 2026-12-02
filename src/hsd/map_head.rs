//! Stage archive `map_head` descriptor (`UnkStageDat`, `0x30` bytes) and `0x34`-byte model groups.

use thiserror::Error;

use crate::hsd::reader::{DescriptorParseError, DescriptorReader};
use crate::{DatExternError, DatFile};

/// Byte size of one `MapModelGroup` (`UnkStageDat_x8_t`) record.
pub const MODEL_GROUP_SIZE: u32 = 0x34;
/// Byte size of one `MapGeneralPoints` record.
pub const GENERAL_POINTS_SIZE: u32 = 0x0C;

/// Error reading a stage's `map_head` tables.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum MapHeadError {
    /// Descriptor/pointer read failure.
    #[error(transparent)]
    Descriptor(#[from] DescriptorParseError),
    /// Invalid external fixup chain while filtering extern-owned model groups.
    #[error(transparent)]
    ExternalFixup(#[from] DatExternError),
    /// Model group count is non-zero while its table pointer is null.
    #[error("nonempty stage descriptor table has a null pointer")]
    NullModelGroupTable,
    /// Declared model group count runs past the end of the archive data section.
    #[error("stage descriptor count exceeds its data table")]
    ModelGroupCountExceedsData,
    /// General-point count is non-zero while its table pointer is null.
    #[error("stage general-point table has a count without a pointer")]
    NullGeneralPointTable,
    /// Declared general-point count runs past the end of the archive data section.
    #[error("stage general-point count exceeds its data table")]
    GeneralPointCountExceedsData,
}

/// Stage `map_head` descriptor handle backed by a [`DatFile`].
#[derive(Clone, Copy)]
pub struct MapHead<'a> {
    dat: &'a DatFile,
    source: DescriptorReader<'a>,
}

impl<'a> MapHead<'a> {
    /// Finds the `map_head` public root in `dat`, if present.
    #[must_use]
    pub fn find(dat: &'a DatFile) -> Option<Self> {
        let root = dat.roots.iter().find(|root| root.name == "map_head")?;
        Some(Self {
            dat,
            source: DescriptorReader::new(dat, "MapHead", root.data_offset),
        })
    }

    /// Number of model groups declared by `map_head`, validated against archive bounds.
    pub fn model_group_count(&self) -> Result<usize, MapHeadError> {
        Ok(self.model_group_table()?.map_or(0, |(_, count)| count))
    }

    /// Returns every archive-owned model group in table order, skipping slots owned by external fixups.
    pub fn model_groups(&self) -> Result<Vec<MapModelGroup<'a>>, MapHeadError> {
        let Some((table, count)) = self.model_group_table()? else {
            return Ok(Vec::new());
        };
        let external_sites = self.dat.external_fixup_sites()?;
        Ok((0..count)
            .map(|index| (index, table + index as u32 * MODEL_GROUP_SIZE))
            .filter(|(_, offset)| !external_sites.contains(offset))
            .map(|(index, offset)| MapModelGroup {
                index,
                offset,
                dat: self.dat,
                source: DescriptorReader::new(self.dat, "MapModelGroup", offset),
            })
            .collect())
    }

    /// Returns `(table_offset, count)` for the `0x34`-byte model-group table, or `None` when empty.
    pub fn model_group_table(&self) -> Result<Option<(u32, usize)>, MapHeadError> {
        let count = self.source.u32(0x0C)? as usize;
        let table = self.source.pointer("model_groups", 0x08)?;
        if count == 0 {
            return Ok(None);
        }
        let table = table.ok_or(MapHeadError::NullModelGroupTable)?;
        let available = self.dat.data.len().saturating_sub(table as usize) / MODEL_GROUP_SIZE as usize;
        if count > available {
            return Err(MapHeadError::ModelGroupCountExceedsData);
        }
        Ok(Some((table, count)))
    }

    /// Declared general-point entry count.
    pub fn general_point_count(&self) -> Result<usize, MapHeadError> {
        Ok(self.source.u32(0x04)? as usize)
    }

    /// Reads all general-point records (`joint`, `pairs`, `pair_count`).
    pub fn general_points(&self) -> Result<Vec<MapGeneralPoints>, MapHeadError> {
        let count = self.general_point_count()?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let table = self
            .source
            .pointer("general_points", 0x00)?
            .ok_or(MapHeadError::NullGeneralPointTable)?;
        let available = self.dat.data.len().saturating_sub(table as usize) / GENERAL_POINTS_SIZE as usize;
        if count > available {
            return Err(MapHeadError::GeneralPointCountExceedsData);
        }
        (0..count as u32)
            .map(|index| {
                let record = DescriptorReader::new(self.dat, "MapGeneralPoints", table + index * GENERAL_POINTS_SIZE);
                Ok(MapGeneralPoints {
                    joint: record.pointer("joint", 0x00)?,
                    pairs: record.pointer("pairs", 0x04)?,
                    pair_count: record.u32(0x08)? as usize,
                })
            })
            .collect()
    }
}

/// One general-point record (`0x0C` bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapGeneralPoints {
    /// Root `JObj` pointer (`+0x00`).
    pub joint: Option<u32>,
    /// Pointer to `(joint_index, stage_joint_index)` pairs (`+0x04`).
    pub pairs: Option<u32>,
    /// Number of pairs (`+0x08`).
    pub pair_count: usize,
}

/// One `0x34`-byte stage model-group record (`UnkStageDat_x8_t`).
#[derive(Clone, Copy)]
pub struct MapModelGroup<'a> {
    /// Index in the `map_head` model-group table.
    pub index: usize,
    /// Data-section offset of this `0x34`-byte record.
    pub offset: u32,
    dat: &'a DatFile,
    source: DescriptorReader<'a>,
}

impl MapModelGroup<'_> {
    /// Root `HSD_Joint` pointer (`+0x00`).
    pub fn root(&self) -> Result<Option<u32>, DescriptorParseError> {
        self.source.pointer("root", 0x00)
    }

    /// `HSD_AnimJoint**` pointer bank (`+0x04`).
    pub fn anim_joint_bank(&self) -> Result<Option<u32>, DescriptorParseError> {
        self.source.pointer("anim_joints", 0x04)
    }

    /// `HSD_MatAnimJoint**` pointer bank (`+0x08`).
    pub fn matanim_joint_bank(&self) -> Result<Option<u32>, DescriptorParseError> {
        self.source.pointer("matanim_joints", 0x08)
    }

    /// `HSD_ShapeAnimJoint**` pointer bank (`+0x0C`).
    pub fn shapeanim_joint_bank(&self) -> Result<Option<u32>, DescriptorParseError> {
        self.source.pointer("shapeanim_joints", 0x0C)
    }

    /// `LightList**` pointer bank (`+0x18`).
    pub fn lights(&self) -> Result<Option<u32>, DescriptorParseError> {
        self.source.pointer("lights", 0x18)
    }

    /// `HSD_FogDesc*` pointer (`+0x1C`).
    pub fn fog(&self) -> Result<Option<u32>, DescriptorParseError> {
        self.source.pointer("fog", 0x1C)
    }

    /// `AnimJoint` pointer at index `animation` in the joint-animation bank.
    pub fn anim_joint(&self, animation: u32) -> Result<Option<u32>, DescriptorParseError> {
        let Some(bank) = self.anim_joint_bank()? else {
            return Ok(None);
        };
        DescriptorReader::new(self.dat, "MapAnimJointBank", bank).pointer("anim_joint", animation.saturating_mul(4))
    }

    /// Whether the stage loops animation `animation` (`+0x28` byte array).
    pub fn loops(&self, animation: u32) -> Result<bool, DescriptorParseError> {
        let Some(flags) = self.source.pointer("loop_flags", 0x28)? else {
            return Ok(false);
        };
        Ok(DescriptorReader::new(self.dat, "MapLoopFlags", flags).u8(animation)? != 0)
    }
}
