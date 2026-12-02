//! Packed `HSD_FObj` keyframe codec (decoder, auto-quantizing encoder, and cubic Hermite evaluator).
//!
//! Matches SysDolphin `baselib/fobj.c`:
//! - Pack headers use a 4-bit opcode + 3-bit initial count (`count - 1`) + LEB128 continuation bit.
//! - Wait deltas are unsigned LEB128 frame deltas.
//! - Keyframe values and tangents are **little-endian** IEEE-754 `f32` or signed/unsigned
//!   8-/16-bit fixed-point values scaled by `2^shift`.

use thiserror::Error;

/// `HSD_A_OP_*` keyframe interpolation opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Interpolation {
    /// End-of-stream / no-op (`0`).
    None = 0,
    /// Step / constant hold until next key (`HSD_A_OP_CON = 1`).
    Constant = 1,
    /// Linear interpolation to next key (`HSD_A_OP_LIN = 2`).
    Linear = 2,
    /// Cubic Hermite spline with zero outgoing slope (`HSD_A_OP_SPL0 = 3`).
    Spline0 = 3,
    /// Cubic Hermite spline with explicit value + slope (`HSD_A_OP_SPL = 4`).
    Spline = 4,
    /// Explicit incoming/outgoing slope override for the following key (`HSD_A_OP_SLP = 5`).
    Slope = 5,
    /// Single constant keyframe (`HSD_A_OP_KEY = 6`).
    Key = 6,
}

impl Interpolation {
    /// Converts a raw 4-bit opcode nibble to [`Interpolation`].
    #[must_use]
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw & 0x0F {
            0 => Some(Self::None),
            1 => Some(Self::Constant),
            2 => Some(Self::Linear),
            3 => Some(Self::Spline0),
            4 => Some(Self::Spline),
            5 => Some(Self::Slope),
            6 => Some(Self::Key),
            _ => None,
        }
    }
}

/// High-3-bit scalar storage format in `frac_value` / `frac_slope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FracFormat {
    /// Little-endian IEEE-754 `f32` (`0x00`).
    Float = 0x00,
    /// Little-endian signed 16-bit fixed-point (`0x20`).
    S16 = 0x20,
    /// Little-endian unsigned 16-bit fixed-point (`0x40`).
    U16 = 0x40,
    /// Signed 8-bit fixed-point (`0x60`).
    S8 = 0x60,
    /// Unsigned 8-bit fixed-point (`0x80`).
    U8 = 0x80,
}

impl FracFormat {
    /// Decodes the format nibble and fractional shift `(0..=31)` from a raw `frac` byte.
    #[must_use]
    pub const fn from_frac_byte(raw: u8) -> Option<(Self, u8)> {
        let shift = raw & 0x1F;
        let fmt = match raw & 0xE0 {
            0x00 => Self::Float,
            0x20 => Self::S16,
            0x40 => Self::U16,
            0x60 => Self::S8,
            0x80 => Self::U8,
            _ => return None,
        };
        Some((fmt, shift))
    }

    /// Encodes `(self, shift)` into a single `frac_value` / `frac_slope` byte.
    #[must_use]
    pub const fn to_frac_byte(self, shift: u8) -> u8 {
        match self {
            Self::Float => 0,
            _ => (self as u8) | (shift & 0x1F),
        }
    }
}

/// Common joint animation track IDs (`HSD_A_J_*`).
#[allow(missing_docs)]
pub mod joint_track {
    pub const ROTX: u8 = 1;
    pub const ROTY: u8 = 2;
    pub const ROTZ: u8 = 3;
    pub const PATH: u8 = 4;
    pub const TRAX: u8 = 5;
    pub const TRAY: u8 = 6;
    pub const TRAZ: u8 = 7;
    pub const SCAX: u8 = 8;
    pub const SCAY: u8 = 9;
    pub const SCAZ: u8 = 10;
    pub const NODE: u8 = 11;
    pub const BRANCH: u8 = 12;
    pub const SETX: u8 = 20;
    pub const SETY: u8 = 21;
    pub const SETZ: u8 = 22;
    pub const PTCL: u8 = 40;
}

/// Common material animation track IDs (`HSD_A_M_*`).
#[allow(missing_docs)]
pub mod mat_track {
    pub const AMBIENT_R: u8 = 1;
    pub const AMBIENT_G: u8 = 2;
    pub const AMBIENT_B: u8 = 3;
    pub const DIFFUSE_R: u8 = 4;
    pub const DIFFUSE_G: u8 = 5;
    pub const DIFFUSE_B: u8 = 6;
    pub const SPECULAR_R: u8 = 7;
    pub const SPECULAR_G: u8 = 8;
    pub const SPECULAR_B: u8 = 9;
    pub const ALPHA: u8 = 10;
    pub const PE_REF0: u8 = 11;
    pub const PE_REF1: u8 = 12;
    pub const PE_DSTALPHA: u8 = 13;
}

/// Common texture animation track IDs (`HSD_A_T_*`).
#[allow(missing_docs)]
pub mod tex_track {
    pub const TIMG: u8 = 1;
    pub const TRAU: u8 = 2;
    pub const TRAV: u8 = 3;
    pub const SCAU: u8 = 4;
    pub const SCAV: u8 = 5;
    pub const ROTX: u8 = 6;
    pub const ROTY: u8 = 7;
    pub const ROTZ: u8 = 8;
    pub const BLEND: u8 = 9;
    pub const TCLT: u8 = 10;
    pub const LOD_BIAS: u8 = 11;
    pub const KONST_R: u8 = 12;
    pub const KONST_G: u8 = 13;
    pub const KONST_B: u8 = 14;
    pub const KONST_A: u8 = 15;
    pub const TEV0_R: u8 = 16;
    pub const TEV0_G: u8 = 17;
    pub const TEV0_B: u8 = 18;
    pub const TEV0_A: u8 = 19;
    pub const TEV1_R: u8 = 20;
    pub const TEV1_G: u8 = 21;
    pub const TEV1_B: u8 = 22;
    pub const TEV1_A: u8 = 23;
    pub const TS_BLEND: u8 = 24;
}

/// Common camera animation track IDs (`HSD_A_C_*`).
#[allow(missing_docs)]
pub mod cam_track {
    pub const EYEX: u8 = 1;
    pub const EYEY: u8 = 2;
    pub const EYEZ: u8 = 3;
    pub const EYE_PATH: u8 = 4;
    pub const INTR_X: u8 = 5;
    pub const INTR_Y: u8 = 6;
    pub const INTR_Z: u8 = 7;
    pub const INTR_PATH: u8 = 8;
    pub const ROLL: u8 = 9;
    pub const FOVY: u8 = 10;
    pub const NEAR: u8 = 11;
    pub const FAR: u8 = 12;
}

/// Common light animation track IDs (`HSD_A_L_*`).
#[allow(missing_docs)]
pub mod light_track {
    pub const LITC_R: u8 = 9;
    pub const LITC_G: u8 = 10;
    pub const LITC_B: u8 = 11;
    pub const VIS: u8 = 12;
    pub const A0: u8 = 13;
    pub const A1: u8 = 14;
    pub const A2: u8 = 15;
    pub const K0: u8 = 16;
    pub const K1: u8 = 17;
    pub const K2: u8 = 18;
    pub const CUTOFF: u8 = 19;
    pub const REFDIST: u8 = 20;
    pub const REFBRIGHT: u8 = 21;
    pub const LITC_A: u8 = 22;
}

/// One decoded or authored FObj keyframe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe {
    /// Timeline frame (relative to `start_frame` if `start_frame` is added externally).
    pub frame: f32,
    /// Keyframe scalar value (unused for [`Interpolation::Slope`]).
    pub value: f32,
    /// Tangent / slope (`dvalue / dframe`), used by [`Interpolation::Spline`] and [`Interpolation::Slope`].
    pub slope: f32,
    /// Interpolation mode into the next keyframe.
    pub interpolation: Interpolation,
}

/// Result of encoding a slice of [`Keyframe`]s into an `HSD_FObj` packed stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFObj {
    /// Quantization descriptor byte for values (`frac_value`).
    pub frac_value: u8,
    /// Quantization descriptor byte for slopes (`frac_slope`).
    pub frac_slope: u8,
    /// Packed opcode/value/delta byte stream.
    pub data: Vec<u8>,
}

/// Error decoding a packed `HSD_FObj` byte stream.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum FObjError {
    /// Stream ended unexpectedly mid-instruction.
    #[error("FObj packed stream truncated at byte {offset}")]
    Truncated {
        /// Byte offset where decoding ran out of bytes.
        offset: usize,
    },
    /// Unknown 4-bit opcode nibble encountered.
    #[error("unknown FObj opcode {opcode:#x} at byte {offset}")]
    UnknownOpcode {
        /// Raw 4-bit opcode.
        opcode: u8,
        /// Byte offset of the pack header.
        offset: usize,
    },
    /// Unrecognized `frac_value` or `frac_slope` format bits.
    #[error("invalid FObj fraction format byte {0:#x}")]
    InvalidFracFormat(u8),
    /// LEB128 varint exceeded 32 bits.
    #[error("FObj varint overflow at byte {offset}")]
    VarintOverflow {
        /// Byte offset of the varint.
        offset: usize,
    },
    /// Decoded keyframe count exceeded safety cap.
    #[error("FObj keyframe count exceeded limit {limit}")]
    TooManyKeys {
        /// Maximum allowed keys.
        limit: usize,
    },
}

/// Maximum keys decoded from a single FObj track by default.
pub const MAX_FOBJ_KEYS: usize = 65_536;

/// Decodes a packed `HSD_FObj` byte stream into [`Keyframe`]s starting at `start_frame`.
///
/// Particle event tracks (`joint_track::PTCL = 40`) use a custom byte format rather than
/// scalar keyframes; callers should skip `decode_keyframes` when `track_type == joint_track::PTCL`.
pub fn decode_keyframes(
    packed: &[u8],
    frac_value: u8,
    frac_slope: u8,
    start_frame: f32,
) -> Result<Vec<Keyframe>, FObjError> {
    let val_fmt = FracFormat::from_frac_byte(frac_value).ok_or(FObjError::InvalidFracFormat(frac_value))?;
    let slp_fmt = FracFormat::from_frac_byte(frac_slope).ok_or(FObjError::InvalidFracFormat(frac_slope))?;

    let mut pos = 0usize;
    let mut clock = start_frame;
    let mut keys = Vec::new();

    while pos < packed.len() {
        let header_pos = pos;
        let first = packed[pos];
        pos += 1;

        let op_raw = first & 0x0F;
        let Some(interp) = Interpolation::from_raw(op_raw) else {
            return Err(FObjError::UnknownOpcode {
                opcode: op_raw,
                offset: header_pos,
            });
        };
        if interp == Interpolation::None {
            break;
        }

        // Exact SysDolphin `parsePackInfo` from baselib/fobj.c.
        let mut count: u32 = u32::from((first >> 4) & 0x07) + 1;
        if first & 0x80 != 0 {
            let mut shift = 3u32;
            loop {
                let b = *packed.get(pos).ok_or(FObjError::Truncated { offset: pos })?;
                pos += 1;
                if shift >= 32 {
                    return Err(FObjError::VarintOverflow { offset: header_pos });
                }
                count = count
                    .checked_add(u32::from(b & 0x7F) << shift)
                    .ok_or(FObjError::VarintOverflow { offset: header_pos })?;
                if b & 0x80 == 0 {
                    break;
                }
                shift += 7;
            }
        }

        for _ in 0..count {
            if keys.len() >= MAX_FOBJ_KEYS {
                return Err(FObjError::TooManyKeys { limit: MAX_FOBJ_KEYS });
            }
            let (value, slope, wait) = match interp {
                Interpolation::Constant | Interpolation::Linear | Interpolation::Spline0 => {
                    let v = read_frac(packed, &mut pos, val_fmt)?;
                    let w = read_wait_optional(packed, &mut pos)?;
                    (v, 0.0, w)
                }
                Interpolation::Spline => {
                    let v = read_frac(packed, &mut pos, val_fmt)?;
                    let s = read_frac(packed, &mut pos, slp_fmt)?;
                    let w = read_wait_optional(packed, &mut pos)?;
                    (v, s, w)
                }
                Interpolation::Slope => {
                    let s = read_frac(packed, &mut pos, slp_fmt)?;
                    (0.0, s, 0)
                }
                Interpolation::Key => {
                    let v = read_frac(packed, &mut pos, val_fmt)?;
                    (v, 0.0, 0)
                }
                Interpolation::None => unreachable!(),
            };

            keys.push(Keyframe {
                frame: clock,
                value,
                slope,
                interpolation: interp,
            });
            clock += wait as f32;
        }
    }

    Ok(keys)
}

/// Evaluates a decoded keyframe track at `frame` using SysDolphin's exact interpolation rules
/// (`CON`, `LIN`, `SPL0`, `SPL`, `SLP`, `KEY`).
///
/// Returns `None` if `keys` contains no value-producing keyframes.
#[must_use]
pub fn evaluate_track(keys: &[Keyframe], frame: f32) -> Option<f32> {
    if keys.is_empty() {
        return None;
    }

    // Walk segments tracking active key state (value, outgoing slope, interpolation) and next key.
    let mut prev: Option<(f32, f32, f32, Interpolation)> = None; // (frame, value, d0, interp)
    let mut i = 0usize;

    while i < keys.len() {
        let k = keys[i];
        if k.interpolation == Interpolation::Slope {
            // Standalone slope modifies the outgoing slope of the previous key.
            if let Some(ref mut p) = prev {
                p.2 = k.slope;
            }
            i += 1;
            continue;
        }

        // First value key before or at `frame`?
        if prev.is_none() {
            if frame <= k.frame {
                return Some(k.value);
            }
            let out_slope = match k.interpolation {
                Interpolation::Spline => k.slope,
                _ => 0.0,
            };
            prev = Some((k.frame, k.value, out_slope, k.interpolation));
            i += 1;
            continue;
        }

        let (f0, v0, d0, interp) = prev.unwrap();
        // Check if an explicit `Slope` key immediately follows `k` (meaning `k`'s incoming slope is `k.slope` and outgoing is next).
        if frame < k.frame {
            let dt = k.frame - f0;
            if dt <= 0.0 {
                return Some(k.value);
            }
            let t = (frame - f0) / dt;
            let val = match interp {
                Interpolation::Constant | Interpolation::Key | Interpolation::None => v0,
                Interpolation::Linear => v0 + (k.value - v0) * t,
                Interpolation::Spline0 | Interpolation::Spline => {
                    let d1 = match k.interpolation {
                        Interpolation::Spline => k.slope,
                        _ => 0.0,
                    };
                    hermite(t, dt, v0, k.value, d0, d1)
                }
                Interpolation::Slope => v0,
            };
            return Some(val);
        }

        if frame == k.frame {
            return Some(k.value);
        }

        let out_slope = match k.interpolation {
            Interpolation::Spline => k.slope,
            _ => 0.0,
        };
        prev = Some((k.frame, k.value, out_slope, k.interpolation));
        i += 1;
    }

    prev.map(|(_, v, _, _)| v)
}

/// Evaluates cubic Hermite spline matching `HSD_SplGetHermite` (`baselib/spline.c`).
#[inline]
fn hermite(t: f32, dt: f32, p0: f32, p1: f32, d0: f32, d1: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    h00 * p0 + h10 * (d0 * dt) + h01 * p1 + h11 * (d1 * dt)
}

/// Encodes `keys` into a compact `HSD_FObj` packed stream, automatically choosing the
/// narrowest fixed-point format (`U8`, `S8`, `U16`, `S16`, or `Float`) whose maximum
/// quantization error does not exceed `tolerance` (use `0.0` for lossless float/exact int).
#[must_use]
pub fn encode_keyframes(keys: &[Keyframe], tolerance: f32) -> EncodedFObj {
    if keys.is_empty() {
        return EncodedFObj {
            frac_value: 0,
            frac_slope: 0,
            data: Vec::new(),
        };
    }

    let values: Vec<f32> = keys
        .iter()
        .filter(|k| k.interpolation != Interpolation::Slope)
        .map(|k| k.value)
        .collect();
    let slopes: Vec<f32> = keys
        .iter()
        .filter(|k| matches!(k.interpolation, Interpolation::Spline | Interpolation::Slope))
        .map(|k| k.slope)
        .collect();

    let (val_fmt, val_shift) = choose_quantization(&values, tolerance);
    let (slp_fmt, slp_shift) = choose_quantization(&slopes, tolerance);

    let mut data = Vec::new();
    let mut i = 0usize;
    while i < keys.len() {
        let mut op = keys[i].interpolation;
        if keys.len() == 1 && op != Interpolation::Slope {
            op = Interpolation::Key;
        }
        if op == Interpolation::None {
            i += 1;
            continue;
        }

        let mut run = 1usize;
        while i + run < keys.len() && keys[i + run].interpolation == op {
            run += 1;
        }

        write_pack_header(&mut data, op, run as u32);

        for idx in i..i + run {
            let k = keys[idx];
            let delta = next_frame_delta(keys, idx);
            match op {
                Interpolation::Constant | Interpolation::Linear | Interpolation::Spline0 => {
                    write_frac(&mut data, k.value, val_fmt, val_shift);
                    write_wait(&mut data, delta);
                }
                Interpolation::Spline => {
                    write_frac(&mut data, k.value, val_fmt, val_shift);
                    write_frac(&mut data, k.slope, slp_fmt, slp_shift);
                    write_wait(&mut data, delta);
                }
                Interpolation::Slope => {
                    write_frac(&mut data, k.slope, slp_fmt, slp_shift);
                }
                Interpolation::Key => {
                    write_frac(&mut data, k.value, val_fmt, val_shift);
                }
                Interpolation::None => unreachable!(),
            }
        }
        i += run;
    }

    EncodedFObj {
        frac_value: val_fmt.to_frac_byte(val_shift),
        frac_slope: slp_fmt.to_frac_byte(slp_shift),
        data,
    }
}

fn next_frame_delta(keys: &[Keyframe], idx: usize) -> u32 {
    let cur = keys[idx].frame;
    for next in &keys[idx + 1..] {
        if next.interpolation != Interpolation::Slope && next.frame >= cur {
            return (next.frame - cur).round().max(0.0) as u32;
        }
    }
    0
}

fn choose_quantization(samples: &[f32], tolerance: f32) -> (FracFormat, u8) {
    if samples.is_empty() {
        return (FracFormat::Float, 0);
    }
    let tol = tolerance.max(0.0);
    // Try narrowest formats first: U8 -> S8 -> U16 -> S16 -> Float.
    for fmt in [FracFormat::U8, FracFormat::S8, FracFormat::U16, FracFormat::S16] {
        for shift in 0u8..=15 {
            let scale = (1u32 << shift) as f64;
            let mut ok = true;
            for &v in samples {
                if !v.is_finite() {
                    ok = false;
                    break;
                }
                let q = (f64::from(v) * scale).round();
                let in_range = match fmt {
                    FracFormat::U8 => (0.0..=255.0).contains(&q),
                    FracFormat::S8 => (-128.0..=127.0).contains(&q),
                    FracFormat::U16 => (0.0..=65535.0).contains(&q),
                    FracFormat::S16 => (-32768.0..=32767.0).contains(&q),
                    FracFormat::Float => true,
                };
                if !in_range {
                    ok = false;
                    break;
                }
                let recon = (q / scale) as f32;
                if (recon - v).abs() > tol {
                    ok = false;
                    break;
                }
            }
            if ok {
                return (fmt, shift);
            }
        }
    }
    (FracFormat::Float, 0)
}

fn read_frac(buf: &[u8], pos: &mut usize, (fmt, shift): (FracFormat, u8)) -> Result<f32, FObjError> {
    if fmt == FracFormat::Float {
        let end = pos.checked_add(4).ok_or(FObjError::Truncated { offset: *pos })?;
        let slice = buf.get(*pos..end).ok_or(FObjError::Truncated { offset: *pos })?;
        *pos = end;
        return Ok(f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]));
    }
    let denom = (1u32 << shift) as f32;
    let numer = match fmt {
        FracFormat::S8 => {
            let b = *buf.get(*pos).ok_or(FObjError::Truncated { offset: *pos })?;
            *pos += 1;
            f32::from(b as i8)
        }
        FracFormat::U8 => {
            let b = *buf.get(*pos).ok_or(FObjError::Truncated { offset: *pos })?;
            *pos += 1;
            f32::from(b)
        }
        FracFormat::S16 => {
            let end = pos.checked_add(2).ok_or(FObjError::Truncated { offset: *pos })?;
            let slice = buf.get(*pos..end).ok_or(FObjError::Truncated { offset: *pos })?;
            *pos = end;
            f32::from(i16::from_le_bytes([slice[0], slice[1]]))
        }
        FracFormat::U16 => {
            let end = pos.checked_add(2).ok_or(FObjError::Truncated { offset: *pos })?;
            let slice = buf.get(*pos..end).ok_or(FObjError::Truncated { offset: *pos })?;
            *pos = end;
            f32::from(u16::from_le_bytes([slice[0], slice[1]]))
        }
        FracFormat::Float => unreachable!(),
    };
    Ok(numer / denom)
}

fn read_wait_optional(buf: &[u8], pos: &mut usize) -> Result<u32, FObjError> {
    // At end of stream SysDolphin FObjLoadWait stops cleanly without requiring a trailing wait byte.
    if *pos >= buf.len() {
        return Ok(0);
    }
    let start = *pos;
    let mut wait = 0u32;
    let mut shift = 0u32;
    loop {
        let b = *buf.get(*pos).ok_or(FObjError::Truncated { offset: *pos })?;
        *pos += 1;
        if shift >= 32 {
            return Err(FObjError::VarintOverflow { offset: start });
        }
        wait |= u32::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Ok(wait);
        }
        shift += 7;
    }
}

fn write_pack_header(out: &mut Vec<u8>, op: Interpolation, count: u32) {
    let n = count.saturating_sub(1);
    let low3 = ((n & 0x07) as u8) << 4;
    let mut rem = n >> 3;
    if rem == 0 {
        out.push((op as u8) | low3);
    } else {
        out.push((op as u8) | low3 | 0x80);
        while rem > 0 {
            let mut byte = (rem & 0x7F) as u8;
            rem >>= 7;
            if rem > 0 {
                byte |= 0x80;
            }
            out.push(byte);
        }
    }
}

fn write_wait(out: &mut Vec<u8>, mut wait: u32) {
    loop {
        let mut byte = (wait & 0x7F) as u8;
        wait >>= 7;
        if wait > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if wait == 0 {
            break;
        }
    }
}

fn write_frac(out: &mut Vec<u8>, value: f32, fmt: FracFormat, shift: u8) {
    if fmt == FracFormat::Float {
        out.extend_from_slice(&value.to_le_bytes());
        return;
    }
    let scaled = (f64::from(value) * f64::from(1u32 << shift)).round();
    match fmt {
        FracFormat::U8 => out.push(scaled.clamp(0.0, 255.0) as u8),
        FracFormat::S8 => out.push((scaled.clamp(-128.0, 127.0) as i8) as u8),
        FracFormat::U16 => out.extend_from_slice(&(scaled.clamp(0.0, 65535.0) as u16).to_le_bytes()),
        FracFormat::S16 => out.extend_from_slice(&(scaled.clamp(-32768.0, 32767.0) as i16).to_le_bytes()),
        FracFormat::Float => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_and_evaluate_linear_and_hermite_tracks() {
        let keys = vec![
            Keyframe {
                frame: 0.0,
                value: 0.0,
                slope: 0.5,
                interpolation: Interpolation::Spline,
            },
            Keyframe {
                frame: 10.0,
                value: 5.0,
                slope: 0.5,
                interpolation: Interpolation::Spline,
            },
            Keyframe {
                frame: 20.0,
                value: 5.0,
                slope: 0.0,
                interpolation: Interpolation::Linear,
            },
            Keyframe {
                frame: 30.0,
                value: 15.0,
                slope: 0.0,
                interpolation: Interpolation::Key,
            },
        ];

        let encoded = encode_keyframes(&keys, 1e-4);
        let decoded = decode_keyframes(&encoded.data, encoded.frac_value, encoded.frac_slope, 0.0).unwrap();
        assert_eq!(decoded.len(), keys.len());
        for (a, b) in keys.iter().zip(&decoded) {
            assert_eq!(a.frame, b.frame);
            assert_eq!(a.interpolation, b.interpolation);
            assert!((a.value - b.value).abs() <= 1e-3);
            assert!((a.slope - b.slope).abs() <= 1e-3);
        }

        // Straight-line Hermite from (0, 0, slope 0.5) to (10, 5, slope 0.5) evaluates to 2.5 at frame 5.
        assert!((evaluate_track(&decoded, 5.0).unwrap() - 2.5).abs() < 1e-3);
        // Linear segment from (20, 5) to (30, 15) evaluates to 10.0 at frame 25.
        assert!((evaluate_track(&decoded, 25.0).unwrap() - 10.0).abs() < 1e-3);
    }

    #[test]
    fn large_key_run_uses_multibyte_pack_header() {
        let keys: Vec<Keyframe> = (0..40)
            .map(|i| Keyframe {
                frame: (i * 2) as f32,
                value: i as f32,
                slope: 0.0,
                interpolation: Interpolation::Linear,
            })
            .collect();
        let encoded = encode_keyframes(&keys, 0.0);
        let decoded = decode_keyframes(&encoded.data, encoded.frac_value, encoded.frac_slope, 0.0).unwrap();
        assert_eq!(decoded.len(), 40);
        assert_eq!(decoded[39].frame, 78.0);
        assert_eq!(decoded[39].value, 39.0);
    }
}
