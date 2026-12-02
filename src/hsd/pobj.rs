//! Polygon Object (`HSD_PObjDesc`, `0x18` bytes), `GxAttribute`, and skinning envelopes.

use thiserror::Error;

use crate::DatFile;
use crate::gx::{GxAttrName, GxAttrType, GxCompType, GxCompTypeClr, GxComponent};
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};

/// Maximum GX vertex attributes accepted in one `HSD_VtxDescList`.
pub const MAX_GX_ATTRIBUTES: usize = 64;

/// `HSD_PObjDesc.flags` bit constants.
#[allow(missing_docs)]
pub mod flags {
    pub const TYPE_MASK: u16 = 0x3000;
    pub const SKIN: u16 = 0 << 12;
    pub const SHAPEANIM: u16 = 1 << 12;
    pub const ENVELOPE: u16 = 2 << 12;
    pub const RESERVED_TYPE: u16 = 3 << 12;

    pub const CULLFRONT: u16 = 1 << 14;
    pub const CULLBACK: u16 = 1 << 15;
    pub const CULL_MASK: u16 = CULLFRONT | CULLBACK;

    /// Extracts the `PObj` deformation type (`SKIN`, `SHAPEANIM`, `ENVELOPE`).
    #[must_use]
    pub const fn pobj_type(flags: u16) -> u16 {
        flags & TYPE_MASK
    }
}

/// GX vertex attribute descriptor (`HSD_VtxDescList` entry, `0x18` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GxAttribute {
    /// Attribute name (`+0x00`).
    pub attr_name: GxAttrName,
    /// Input mode (`+0x04`).
    pub attr_type: GxAttrType,
    /// Component count enum (`+0x08`).
    pub comp_count: u32,
    /// Component format (`+0x0C`).
    pub comp_type: GxComponent,
    /// Fractional shift bits (`+0x10`).
    pub scale: u8,
    /// Byte stride between elements (`+0x12`).
    pub stride: u16,
    /// Pointer to vertex attribute buffer (`+0x14`).
    pub buffer_ptr: Option<u32>,
}

impl GxAttribute {
    /// Parses one `GxAttribute` at `offset`, returning `Ok(None)` at the `GX_VA_NULL` terminator.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Option<Self>, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "GxAttribute", offset);
        let attr_name_raw = source.u32(0x00)?;
        if attr_name_raw == GxAttrName::Null as u32 {
            return Ok(None);
        }
        let source = source.require_extent(0x18)?;
        let attr_name = GxAttrName::from_u32(attr_name_raw)
            .ok_or_else(|| source.invalid_value("attr_name", 0x00, attr_name_raw))?;
        let attr_type_raw = source.u32(0x04)?;
        let attr_type = GxAttrType::from_u32(attr_type_raw)
            .ok_or_else(|| source.invalid_value("attr_type", 0x04, attr_type_raw))?;
        let comp_count = source.u32(0x08)?;
        let comp_type_raw = source.u32(0x0C)?;
        let comp_type = if matches!(attr_name, GxAttrName::Color0 | GxAttrName::Color1) {
            GxComponent::Color(
                GxCompTypeClr::from_u32(comp_type_raw)
                    .ok_or_else(|| source.invalid_value("comp_type", 0x0C, comp_type_raw))?,
            )
        } else {
            GxComponent::Number(
                GxCompType::from_u32(comp_type_raw)
                    .ok_or_else(|| source.invalid_value("comp_type", 0x0C, comp_type_raw))?,
            )
        };
        let scale = source.u8(0x10)?;
        let stride = source.u16(0x12)?;
        let buffer_ptr = source.pointer("buffer", 0x14)?;

        Ok(Some(Self {
            attr_name,
            attr_type,
            comp_count,
            comp_type,
            scale,
            stride,
            buffer_ptr,
        }))
    }

    /// Number of scalar components per entry (`GXSetVtxAttrFmt` semantics).
    #[must_use]
    pub const fn component_count(&self) -> usize {
        match (self.attr_name, self.comp_count) {
            (GxAttrName::Position, 0) => 2,
            (GxAttrName::Position, 1) => 3,
            (GxAttrName::Normal, 0..=2) => 3,
            (name, 0) if name.is_tex_coord() => 1,
            (name, 1) if name.is_tex_coord() => 2,
            _ => 0,
        }
    }

    /// Decodes one indexed vertex attribute entry from `dat` into `f32` components.
    #[must_use]
    pub fn decode_at(&self, dat: &DatFile, index: u16) -> Vec<f32> {
        let Some(buffer_offset) = self.buffer_ptr else {
            return Vec::new();
        };
        let Some(data_offset) = u32::from(index)
            .checked_mul(u32::from(self.stride))
            .and_then(|rel| buffer_offset.checked_add(rel))
        else {
            return Vec::new();
        };

        let comp_type = match self.comp_type {
            GxComponent::Color(fmt) => return decode_color_at(dat, data_offset, fmt),
            GxComponent::Number(ct) => ct,
        };

        let size = self.component_count();
        let scale_divisor = if comp_type == GxCompType::Float {
            1.0
        } else {
            let Some(v) = 1u32.checked_shl(u32::from(self.scale)) else {
                return Vec::new();
            };
            v as f32
        };

        let bpc = comp_type.byte_len();
        let Some(byte_len) = size.checked_mul(bpc) else {
            return Vec::new();
        };
        if dat.data_slice(data_offset, byte_len).is_none() {
            return Vec::new();
        }

        let mut out = Vec::with_capacity(size);
        for i in 0..size {
            let off = data_offset + (i * bpc) as u32;
            let raw = match comp_type {
                GxCompType::UInt8 => f32::from(dat.read_u8(off).unwrap_or(0)),
                GxCompType::Int8 => f32::from(dat.read_u8(off).unwrap_or(0) as i8),
                GxCompType::UInt16 => f32::from(dat.read_u16(off).unwrap_or(0)),
                GxCompType::Int16 => f32::from(dat.read_u16(off).unwrap_or(0) as i16),
                GxCompType::Float => dat.read_f32(off).unwrap_or(0.0),
            };
            out.push(raw / scale_divisor);
        }
        out
    }

    /// Decodes an indexed `GX_VA_NBT` (`NormalBinormalTangent`) entry as `[normal, binormal, tangent]`.
    #[must_use]
    pub fn decode_nbt_at(&self, dat: &DatFile, index: u16) -> Option<[[f32; 3]; 3]> {
        if self.attr_name != GxAttrName::NormalBinormalTangent
            || self.attr_type == GxAttrType::Direct
            || self.comp_count != 1
        {
            return None;
        }
        let comp_type = self.comp_type.number()?;
        let bpc = comp_type.byte_len();
        let byte_len = 9usize.checked_mul(bpc)?;
        if usize::from(self.stride) < byte_len {
            return None;
        }
        let offset = self
            .buffer_ptr?
            .checked_add(u32::from(index).checked_mul(u32::from(self.stride))?)?;
        dat.data_slice(offset, byte_len)?;
        let divisor = if comp_type == GxCompType::Float {
            1.0
        } else {
            1u32.checked_shl(u32::from(self.scale))? as f32
        };

        let mut vals = [0.0f32; 9];
        for (i, slot) in vals.iter_mut().enumerate() {
            let off = offset.checked_add(u32::try_from(i * bpc).ok()?)?;
            let raw = match comp_type {
                GxCompType::UInt8 => f32::from(dat.read_u8(off)?),
                GxCompType::Int8 => f32::from(dat.read_u8(off)? as i8),
                GxCompType::UInt16 => f32::from(dat.read_u16(off)?),
                GxCompType::Int16 => f32::from(dat.read_u16(off)? as i16),
                GxCompType::Float => dat.read_f32(off)?,
            };
            *slot = raw / divisor;
        }
        Some([
            [vals[0], vals[1], vals[2]],
            [vals[3], vals[4], vals[5]],
            [vals[6], vals[7], vals[8]],
        ])
    }
}

fn decode_color_at(dat: &DatFile, offset: u32, format: GxCompTypeClr) -> Vec<f32> {
    let mut c = vec![1.0f32; 4];
    if dat.data_slice(offset, format.byte_len()).is_none() {
        return c;
    }
    match format {
        GxCompTypeClr::Rgb565 => {
            let pixel = dat.read_u16(offset).unwrap_or(0);
            let r = ((pixel >> 11) & 0x1F) as u8;
            let g = ((pixel >> 5) & 0x3F) as u8;
            let b = (pixel & 0x1F) as u8;
            c[0] = f32::from((r << 3) | (r >> 2)) / 255.0;
            c[1] = f32::from((g << 2) | (g >> 4)) / 255.0;
            c[2] = f32::from((b << 3) | (b >> 2)) / 255.0;
            c[3] = 1.0;
        }
        GxCompTypeClr::Rgb8 | GxCompTypeClr::Rgbx8 => {
            c[0] = f32::from(dat.read_u8(offset).unwrap_or(0)) / 255.0;
            c[1] = f32::from(dat.read_u8(offset + 1).unwrap_or(0)) / 255.0;
            c[2] = f32::from(dat.read_u8(offset + 2).unwrap_or(0)) / 255.0;
            c[3] = 1.0;
        }
        GxCompTypeClr::Rgba8 => {
            c[0] = f32::from(dat.read_u8(offset).unwrap_or(0)) / 255.0;
            c[1] = f32::from(dat.read_u8(offset + 1).unwrap_or(0)) / 255.0;
            c[2] = f32::from(dat.read_u8(offset + 2).unwrap_or(0)) / 255.0;
            c[3] = f32::from(dat.read_u8(offset + 3).unwrap_or(0)) / 255.0;
        }
        GxCompTypeClr::Rgba4 => {
            let b0 = dat.read_u8(offset).unwrap_or(0);
            let b1 = dat.read_u8(offset + 1).unwrap_or(0);
            c[0] = f32::from((b0 >> 4) * 17) / 255.0;
            c[1] = f32::from((b0 & 0xF) * 17) / 255.0;
            c[2] = f32::from((b1 >> 4) * 17) / 255.0;
            c[3] = f32::from((b1 & 0xF) * 17) / 255.0;
        }
        GxCompTypeClr::Rgba6 => {
            let p = (u32::from(dat.read_u8(offset).unwrap_or(0)) << 16)
                | (u32::from(dat.read_u8(offset + 1).unwrap_or(0)) << 8)
                | u32::from(dat.read_u8(offset + 2).unwrap_or(0));
            c[0] = ((p >> 18) & 0x3F) as f32 / 63.0;
            c[1] = ((p >> 12) & 0x3F) as f32 / 63.0;
            c[2] = ((p >> 6) & 0x3F) as f32 / 63.0;
            c[3] = (p & 0x3F) as f32 / 63.0;
        }
    }
    c
}

/// One joint/weight pair in an `HSD_EnvelopeDesc` chain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvelopeWeight {
    /// Data-section offset of the influencing `JObj`.
    pub joint_ptr: u32,
    /// Blend weight.
    pub weight: f32,
}

/// One envelope matrix entry (a list of influencing joints and weights).
#[derive(Debug, Clone, PartialEq)]
pub struct EnvelopeEntry {
    /// Data-section offset of this envelope's weight array.
    pub offset: u32,
    /// Joint weights in this envelope.
    pub weights: Vec<EnvelopeWeight>,
}

/// Error parsing a `PObj`'s envelope array.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum EnvelopeParseError {
    /// Descriptor/pointer read error.
    #[error(transparent)]
    Descriptor(#[from] DescriptorParseError),
    /// Envelope entry count exceeded `max_entries`.
    #[error("envelope list exceeds budget of {limit} entries")]
    Entries {
        /// Maximum entries permitted.
        limit: usize,
    },
    /// Total weight count exceeded `max_weights`.
    #[error("envelope weights exceed budget of {limit}")]
    Weights {
        /// Maximum total weights permitted.
        limit: usize,
    },
}

/// Polygon Object (`HSD_PObjDesc`, `0x18` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next `PObj` in the linked list (`+0x04`).
    pub next_ptr: Option<u32>,
    /// Parsed `HSD_VtxDescList` attributes (`+0x08`).
    pub attributes: Vec<GxAttribute>,
    /// `true` when the attribute array continued past [`MAX_GX_ATTRIBUTES`] without terminating.
    pub attributes_truncated: bool,
    /// `PObj` flags (`+0x0C`).
    pub flags: u16,
    /// Display list size in 32-byte units (`+0x0E`).
    pub n_display: u16,
    /// Display list byte offset (`+0x10`).
    pub display_list_offset: Option<u32>,
    /// Union pointer (`+0x14`: joint for `SKIN`, `ShapeSetDesc` for `SHAPEANIM`, `EnvelopeDesc**` for `ENVELOPE`).
    pub union_ptr: Option<u32>,
}

impl PObj {
    /// Parses a `PObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "PObj", offset).require_extent(0x18)?;
        let next_ptr = source.pointer("next", 0x04)?;
        let attrs_ptr = source.pointer("attributes", 0x08)?;
        let flags = source.u16(0x0C)?;
        let n_display = source.u16(0x0E)?;
        let display_list_offset = source.pointer("display_list", 0x10)?;
        let union_ptr = source.pointer("union", 0x14)?;

        let mut attributes = Vec::new();
        let mut attributes_truncated = false;
        if let Some(base) = attrs_ptr {
            for idx in 0..MAX_GX_ATTRIBUTES {
                let attr_off = gx_attribute_offset(base, idx)?;
                match GxAttribute::parse(dat, attr_off)? {
                    Some(attr) => attributes.push(attr),
                    None => break,
                }
            }
            if attributes.len() == MAX_GX_ATTRIBUTES {
                let probe_off = gx_attribute_offset(base, MAX_GX_ATTRIBUTES)?;
                attributes_truncated = GxAttribute::parse(dat, probe_off)?.is_some();
            }
        }

        Ok(Self {
            offset,
            next_ptr,
            attributes,
            attributes_truncated,
            flags,
            n_display,
            display_list_offset,
            union_ptr,
        })
    }

    /// Display list byte length (`n_display * 32`).
    #[must_use]
    pub const fn display_list_byte_len(&self) -> usize {
        self.n_display as usize * 32
    }

    /// Returns `true` when this `PObj` uses multi-joint `ENVELOPE` skinning.
    #[must_use]
    pub const fn has_envelope(&self) -> bool {
        flags::pobj_type(self.flags) == flags::ENVELOPE
    }

    /// Returns `union_ptr` only when this `PObj`'s type is `SKIN` (single bind joint).
    #[must_use]
    pub const fn skin_joint_ptr(&self) -> Option<u32> {
        if flags::pobj_type(self.flags) == flags::SKIN {
            self.union_ptr
        } else {
            None
        }
    }

    /// Parses the `EnvelopeEntry` list when `pobj_type(self.flags) == flags::ENVELOPE`.
    pub fn parse_envelopes(
        &self,
        dat: &DatFile,
        max_entries: usize,
        max_weights: usize,
    ) -> Result<Vec<EnvelopeEntry>, EnvelopeParseError> {
        if flags::pobj_type(self.flags) != flags::ENVELOPE {
            return Ok(Vec::new());
        }
        let Some(mut array_offset) = self.union_ptr else {
            return Ok(Vec::new());
        };
        let mut entries = Vec::new();
        let mut total_weights = 0usize;

        while let Some(envelope_ptr) = DescriptorReader::new(dat, "EnvelopeArray", array_offset).pointer("entry", 0)? {
            if entries.len() >= max_entries {
                return Err(EnvelopeParseError::Entries { limit: max_entries });
            }
            array_offset = array_offset.checked_add(4).ok_or(DescriptorParseError::Truncated {
                descriptor: "EnvelopeArray",
                offset: array_offset,
            })?;

            let mut weights = Vec::new();
            let mut entry_offset = envelope_ptr;
            while let Some(joint_ptr) =
                DescriptorReader::new(dat, "EnvelopeWeight", entry_offset).pointer("joint", 0)?
            {
                if total_weights >= max_weights {
                    return Err(EnvelopeParseError::Weights { limit: max_weights });
                }
                let weight = DescriptorReader::new(dat, "EnvelopeWeight", entry_offset).f32(4)?;
                weights.push(EnvelopeWeight { joint_ptr, weight });
                total_weights += 1;
                entry_offset = entry_offset.checked_add(8).ok_or(DescriptorParseError::Truncated {
                    descriptor: "EnvelopeWeight",
                    offset: entry_offset,
                })?;
            }

            entries.push(EnvelopeEntry {
                offset: envelope_ptr,
                weights,
            });
        }

        Ok(entries)
    }
}

fn gx_attribute_offset(base: u32, index: usize) -> Result<u32, DescriptorParseError> {
    u32::try_from(index)
        .ok()
        .and_then(|i| i.checked_mul(0x18))
        .and_then(|rel| base.checked_add(rel))
        .ok_or(DescriptorParseError::Truncated {
            descriptor: "GxAttribute",
            offset: base,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DatPointerError;

    fn dat_with_data(data: Vec<u8>) -> DatFile {
        dat_with_relocations(data, Vec::new())
    }

    fn dat_with_relocations(data: Vec<u8>, relocation_sites: Vec<u32>) -> DatFile {
        DatFile::from_parts(data, Vec::new(), relocation_sites)
    }

    fn attribute(stride: u16, scale: u8, buffer_ptr: u32) -> GxAttribute {
        GxAttribute {
            attr_name: GxAttrName::Position,
            attr_type: GxAttrType::Index16,
            comp_count: 1,
            comp_type: GxComponent::Number(GxCompType::UInt8),
            scale,
            stride,
            buffer_ptr: Some(buffer_ptr),
        }
    }

    #[test]
    fn pobj_pointer_fields_report_exact_relocation_errors() {
        for (relative, field) in [
            (0x04usize, "next"),
            (0x08, "attributes"),
            (0x10, "display_list"),
            (0x14, "union"),
        ] {
            let mut data = vec![0; 0x18];
            data[relative..relative + 4].copy_from_slice(&4u32.to_be_bytes());
            let error = PObj::parse(&dat_with_data(data), 0).unwrap_err();
            assert_eq!(
                error,
                DescriptorParseError::InvalidPointer {
                    descriptor: "PObj",
                    field,
                    field_offset: relative as u32,
                    source: DatPointerError::MissingRelocation,
                }
            );
        }

        let mut data = vec![0; 0x18];
        data[0..4].copy_from_slice(&(GxAttrName::Null as u32).to_be_bytes());
        let relocated_zero = PObj::parse(&dat_with_relocations(data, vec![0x04, 0x08, 0x10, 0x14]), 0)
            .expect("PObj with relocated zero pointers");
        assert_eq!(relocated_zero.next_ptr, Some(0));
        assert!(relocated_zero.attributes.is_empty());
        assert_eq!(relocated_zero.display_list_offset, Some(0));
        assert_eq!(relocated_zero.union_ptr, Some(0));
    }

    #[test]
    fn gx_attribute_distinguishes_terminators_from_malformed_descriptors() {
        assert!(matches!(
            GxAttribute::parse(&dat_with_data((GxAttrName::Null as u32).to_be_bytes().to_vec()), 0),
            Ok(None)
        ));

        let truncated = 9u32.to_be_bytes().to_vec();
        assert_eq!(
            GxAttribute::parse(&dat_with_data(truncated), 0).unwrap_err(),
            DescriptorParseError::Truncated {
                descriptor: "GxAttribute",
                offset: 0,
            }
        );

        let mut invalid_buffer = vec![0; 0x18];
        invalid_buffer[0..4].copy_from_slice(&9u32.to_be_bytes());
        invalid_buffer[0x14..0x18].copy_from_slice(&4u32.to_be_bytes());
        assert_eq!(
            GxAttribute::parse(&dat_with_data(invalid_buffer), 0).unwrap_err(),
            DescriptorParseError::InvalidPointer {
                descriptor: "GxAttribute",
                field: "buffer",
                field_offset: 0x14,
                source: DatPointerError::MissingRelocation,
            }
        );

        let mut unknown_name = vec![0; 0x18];
        unknown_name[0..4].copy_from_slice(&0xFEu32.to_be_bytes());
        assert_eq!(
            GxAttribute::parse(&dat_with_data(unknown_name), 0).unwrap_err(),
            DescriptorParseError::InvalidValue {
                descriptor: "GxAttribute",
                field: "attr_name",
                field_offset: 0,
                value: 0xFE,
            }
        );

        for (relative, field, value) in [(0x04, "attr_type", 4u32), (0x0C, "comp_type", 5)] {
            let mut data = vec![0; 0x18];
            data[0..4].copy_from_slice(&9u32.to_be_bytes());
            data[relative..relative + 4].copy_from_slice(&value.to_be_bytes());
            assert_eq!(
                GxAttribute::parse(&dat_with_data(data), 0).unwrap_err(),
                DescriptorParseError::InvalidValue {
                    descriptor: "GxAttribute",
                    field,
                    field_offset: relative as u32,
                    value,
                }
            );
        }
    }

    #[test]
    fn decode_at_respects_stride_and_integer_fraction_scale() {
        let mut data = vec![0; 32];
        for (index, value) in [1.0f32, 2.0, 3.0, 9.0, 4.0, 5.0, 6.0].into_iter().enumerate() {
            data[index * 4..index * 4 + 4].copy_from_slice(&value.to_be_bytes());
        }
        let dat = dat_with_data(data);
        let position = GxAttribute {
            comp_type: GxComponent::Number(GxCompType::Float),
            ..attribute(16, 4, 0)
        };
        assert_eq!(position.decode_at(&dat, 0), [1.0, 2.0, 3.0]);
        assert_eq!(position.decode_at(&dat, 1), [4.0, 5.0, 6.0]);

        let dat = dat_with_data(vec![8, 16, 24, 0]);
        assert_eq!(attribute(3, 3, 0).decode_at(&dat, 0), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn gx_attribute_limit_distinguishes_terminator_overflow_and_malformed_probe() {
        fn attribute_array(attribute_count: usize, tail: [u8; 4]) -> DatFile {
            let base = 0x20usize;
            let mut data = vec![0; base + attribute_count * 0x18 + tail.len()];
            data[0x08..0x0C].copy_from_slice(&(base as u32).to_be_bytes());
            for index in 0..attribute_count {
                let offset = base + index * 0x18;
                data[offset..offset + 4].copy_from_slice(&9u32.to_be_bytes());
            }
            let tail_offset = base + attribute_count * 0x18;
            data[tail_offset..tail_offset + tail.len()].copy_from_slice(&tail);
            dat_with_relocations(data, vec![0x08])
        }

        let terminated = PObj::parse(
            &attribute_array(MAX_GX_ATTRIBUTES, (GxAttrName::Null as u32).to_be_bytes()),
            0,
        )
        .expect("64 attributes followed by GX_VA_NULL");
        assert_eq!(terminated.attributes.len(), MAX_GX_ATTRIBUTES);
        assert!(!terminated.attributes_truncated);

        let overflow = PObj::parse(
            &attribute_array(MAX_GX_ATTRIBUTES + 1, (GxAttrName::Null as u32).to_be_bytes()),
            0,
        )
        .expect("65 complete attributes");
        assert_eq!(overflow.attributes.len(), MAX_GX_ATTRIBUTES);
        assert!(overflow.attributes_truncated);

        assert_eq!(
            PObj::parse(&attribute_array(MAX_GX_ATTRIBUTES, 9u32.to_be_bytes()), 0).unwrap_err(),
            DescriptorParseError::Truncated {
                descriptor: "GxAttribute",
                offset: 0x20 + (MAX_GX_ATTRIBUTES as u32 * 0x18),
            }
        );
    }

    #[test]
    fn pobj_type_gates_envelopes_and_skin_joint() {
        assert_eq!(flags::pobj_type(0xA001), flags::ENVELOPE);
        assert_eq!(flags::pobj_type(0xF123), flags::RESERVED_TYPE);

        let pobj_with_flags = |flags| PObj {
            offset: 0,
            next_ptr: None,
            attributes: Vec::new(),
            attributes_truncated: false,
            flags,
            n_display: 0,
            display_list_offset: None,
            union_ptr: None,
        };
        assert!(pobj_with_flags(0xA001).has_envelope());
        assert!(!pobj_with_flags(0xF123).has_envelope());

        let mut skin = pobj_with_flags(flags::SKIN);
        skin.union_ptr = Some(0x40);
        assert_eq!(skin.skin_joint_ptr(), Some(0x40));
        skin.flags = flags::SHAPEANIM;
        assert_eq!(skin.skin_joint_ptr(), None);
    }

    #[test]
    fn parse_envelopes_enforces_limits_and_relocation_checks() {
        let mut data = vec![0u8; 0x2c];
        data[0x10..0x14].copy_from_slice(&0x20u32.to_be_bytes());
        data[0x14..0x18].copy_from_slice(&0u32.to_be_bytes());
        data[0x20..0x24].copy_from_slice(&0u32.to_be_bytes());
        data[0x24..0x28].copy_from_slice(&0.5f32.to_be_bytes());
        data[0x28..0x2c].copy_from_slice(&0u32.to_be_bytes());
        let dat = dat_with_relocations(data, vec![0x10, 0x20]);
        let pobj = PObj {
            offset: 0,
            next_ptr: None,
            attributes: Vec::new(),
            attributes_truncated: false,
            flags: flags::ENVELOPE,
            n_display: 0,
            display_list_offset: None,
            union_ptr: Some(0x10),
        };

        let entries = pobj.parse_envelopes(&dat, usize::MAX, usize::MAX).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].offset, 0x20);
        assert_eq!(entries[0].weights.len(), 1);
        assert_eq!(entries[0].weights[0].joint_ptr, 0);
        assert_eq!(entries[0].weights[0].weight, 0.5);

        assert_eq!(
            pobj.parse_envelopes(&dat, 0, usize::MAX).unwrap_err(),
            EnvelopeParseError::Entries { limit: 0 }
        );
        assert_eq!(
            pobj.parse_envelopes(&dat, usize::MAX, 0).unwrap_err(),
            EnvelopeParseError::Weights { limit: 0 }
        );
    }

    #[test]
    fn attribute_decode_rejects_offset_overflow_and_invalid_scale() {
        let dat = dat_with_data(vec![0; 64]);
        assert!(attribute(u16::MAX, 0, u32::MAX - 2).decode_at(&dat, 1).is_empty());
        assert!(attribute(1, 32, 4).decode_at(&dat, 0).is_empty());
    }

    #[test]
    fn indexed_nbt_decode_preserves_basis_order_and_rejects_invalid_descriptors() {
        let expected = [[1.0_f32, -2.0, 3.5], [4.25, 5.0, -6.0], [7.0, -8.5, 9.0]];
        let data = expected.into_iter().flatten().flat_map(f32::to_be_bytes).collect();
        let dat = dat_with_data(data);
        let nbt = GxAttribute {
            attr_name: GxAttrName::NormalBinormalTangent,
            attr_type: GxAttrType::Index16,
            comp_count: 1,
            comp_type: GxComponent::Number(GxCompType::Float),
            scale: 0,
            stride: 36,
            buffer_ptr: Some(0),
        };
        assert_eq!(nbt.decode_nbt_at(&dat, 0), Some(expected));

        let mut direct = nbt.clone();
        direct.attr_type = GxAttrType::Direct;
        assert_eq!(direct.decode_nbt_at(&dat, 0), None);

        let mut wrong_count = nbt.clone();
        wrong_count.comp_count = 0;
        assert_eq!(wrong_count.decode_nbt_at(&dat, 0), None);

        let mut short_stride = nbt.clone();
        short_stride.stride = 35;
        assert_eq!(short_stride.decode_nbt_at(&dat, 0), None);

        let mut invalid_scale = nbt;
        invalid_scale.comp_type = GxComponent::Number(GxCompType::Int16);
        invalid_scale.stride = 18;
        invalid_scale.scale = 32;
        assert_eq!(invalid_scale.decode_nbt_at(&dat, 0), None);
    }
}
