//! Bounded descriptor reader over a [`DatFile`].

use thiserror::Error;

use crate::{DatFile, DatPointerError};

/// Error parsing a typed HSD descriptor from a [`DatFile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DescriptorParseError {
    /// Descriptor extends past the end of the archive's data section.
    #[error("{descriptor} at {offset:#010x} is truncated")]
    Truncated {
        /// Descriptor type name.
        descriptor: &'static str,
        /// Data-section offset of the descriptor.
        offset: u32,
    },
    /// A relocated pointer field failed validation.
    #[error("{descriptor}.{field} pointer at {field_offset:#010x} is invalid: {source}")]
    InvalidPointer {
        /// Descriptor type name.
        descriptor: &'static str,
        /// Field name.
        field: &'static str,
        /// Data-section offset of the pointer field.
        field_offset: u32,
        /// Underlying pointer error.
        #[source]
        source: DatPointerError,
    },
    /// A field holds an enum/tag value outside its defined range.
    #[error("{descriptor}.{field} at {field_offset:#010x} holds {value}, which it cannot be")]
    InvalidValue {
        /// Descriptor type name.
        descriptor: &'static str,
        /// Field name.
        field: &'static str,
        /// Data-section offset of the invalid field.
        field_offset: u32,
        /// Raw value read from the archive.
        value: u32,
    },
}

/// Bounded reader for one serialized HSD descriptor.
#[derive(Clone, Copy)]
pub struct DescriptorReader<'a> {
    dat: &'a DatFile,
    descriptor: &'static str,
    offset: u32,
}

impl<'a> DescriptorReader<'a> {
    /// Creates a reader for `descriptor` starting at `offset` in `dat`.
    #[must_use]
    pub fn new(dat: &'a DatFile, descriptor: &'static str, offset: u32) -> Self {
        Self {
            dat,
            descriptor,
            offset,
        }
    }

    /// Verifies that `size` bytes are available from the descriptor's start.
    pub fn require_extent(self, size: usize) -> Result<Self, DescriptorParseError> {
        self.dat.data_slice(self.offset, size).ok_or_else(|| self.truncated())?;
        Ok(self)
    }

    /// Reads `len` bytes at `relative` offset within the descriptor.
    pub fn bytes(self, relative: u32, len: usize) -> Result<&'a [u8], DescriptorParseError> {
        self.dat
            .data_slice(self.absolute(relative)?, len)
            .ok_or_else(|| self.truncated())
    }

    /// Reads a fixed-size byte array at `relative` offset.
    pub fn array<const N: usize>(self, relative: u32) -> Result<[u8; N], DescriptorParseError> {
        self.bytes(relative, N)?.try_into().map_err(|_| self.truncated())
    }

    /// Reads a `u8` at `relative` offset.
    pub fn u8(self, relative: u32) -> Result<u8, DescriptorParseError> {
        self.dat
            .read_u8(self.absolute(relative)?)
            .ok_or_else(|| self.truncated())
    }

    /// Reads a big-endian `u16` at `relative` offset.
    pub fn u16(self, relative: u32) -> Result<u16, DescriptorParseError> {
        self.dat
            .read_u16(self.absolute(relative)?)
            .ok_or_else(|| self.truncated())
    }

    /// Reads a big-endian `u32` at `relative` offset.
    pub fn u32(self, relative: u32) -> Result<u32, DescriptorParseError> {
        self.dat
            .read_u32(self.absolute(relative)?)
            .ok_or_else(|| self.truncated())
    }

    /// Reads a big-endian `f32` at `relative` offset.
    pub fn f32(self, relative: u32) -> Result<f32, DescriptorParseError> {
        self.dat
            .read_f32(self.absolute(relative)?)
            .ok_or_else(|| self.truncated())
    }

    /// Resolves a nullable relocated pointer at `relative` offset.
    pub fn pointer(self, field: &'static str, relative: u32) -> Result<Option<u32>, DescriptorParseError> {
        let field_offset = self.absolute(relative)?;
        self.dat
            .resolve_pointer(field_offset)
            .map_err(|source| DescriptorParseError::InvalidPointer {
                descriptor: self.descriptor,
                field,
                field_offset,
                source,
            })
    }

    /// Builds an [`DescriptorParseError::InvalidValue`] for `field` at `relative`.
    #[must_use]
    pub fn invalid_value(self, field: &'static str, relative: u32, value: u32) -> DescriptorParseError {
        DescriptorParseError::InvalidValue {
            descriptor: self.descriptor,
            field,
            field_offset: self.offset.saturating_add(relative),
            value,
        }
    }

    fn absolute(self, relative: u32) -> Result<u32, DescriptorParseError> {
        self.offset.checked_add(relative).ok_or_else(|| self.truncated())
    }

    fn truncated(self) -> DescriptorParseError {
        DescriptorParseError::Truncated {
            descriptor: self.descriptor,
            offset: self.offset,
        }
    }
}
