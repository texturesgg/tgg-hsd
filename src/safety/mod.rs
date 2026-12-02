//! MEP-1 deterministic cosmetic-safety verification for HSD `.dat` archives.
//!
//! This module compares a modded `.dat` archive against its vanilla disc counterpart
//! and classifies whether every difference is strictly cosmetic (cannot affect gameplay
//! simulation) or may affect gameplay. Anything the verifier cannot read or recognize
//! fails closed as [`SafetyVerdict::Gameplay`].
//!
//! - **Tier A ([`check_costume`]):** Fighter costume archives (`PlXxNr.dat`, etc.) whose
//!   roots are exclusively `*_joint` trees and `*_matanim_joint` material animations.
//! - **Tier B ([`check_archive`]):** General HSD archives (stages, effects, HUD, menus,
//!   and costumes), comparing all non-draw objects structurally byte-for-byte while
//!   allowing draw-only roots, `HSD_Joint` meshes/render flags, and particle texture
//!   bank pixel/palette payloads to differ.

pub mod costume;
pub mod fingerprint;
pub mod looks;

pub use fingerprint::{
    ArchiveFingerprint, CostumeFingerprint, FingerprintBundle, FingerprintError, GameplayFingerprint, JointDigest,
    RootDigest, canonical_stem, fingerprint_archive, fingerprint_costume,
};

/// Result of an MEP-1 cosmetic-safety check comparing a modded archive against vanilla.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SafetyVerdict {
    /// Every difference from the vanilla archive is strictly cosmetic.
    Cosmetic,
    /// The modded archive may affect gameplay, or could not be safely verified.
    Gameplay {
        /// Short phrase describing what differed or failed validation.
        reason: String,
        /// Optional root or node path where the difference was found.
        path: Option<String>,
    },
    /// The vanilla archive is not applicable to this specific check (for example,
    /// passing a non-costume archive to [`check_costume`]).
    NotApplicable,
}

impl SafetyVerdict {
    /// Returns `true` if the verdict is [`SafetyVerdict::Cosmetic`].
    #[must_use]
    pub fn is_cosmetic(&self) -> bool {
        matches!(self, Self::Cosmetic)
    }
}

/// Runs the MEP-1 Tier A costume cosmetic-safety check.
#[must_use]
pub fn check_costume(vanilla: &[u8], modded: &[u8]) -> SafetyVerdict {
    costume::check(vanilla, modded)
}

/// Runs the MEP-1 Tier B general archive cosmetic-safety check (stages, effects, HUD,
/// menus, and costumes).
#[must_use]
pub fn check_archive(vanilla: &[u8], modded: &[u8]) -> SafetyVerdict {
    looks::check(vanilla, modded)
}
