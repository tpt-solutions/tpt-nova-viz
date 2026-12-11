// SPDX-License-Identifier: MIT OR Apache-2.0
//! Caps shared by the file loaders. They bound how much memory and stack a hostile or corrupt
//! file can make a loader use. Each cap is far above any real dataset the project targets.

/// Most voxels in one volume (2^28, about 1 GiB of `f32`). Sized so the byte count also fits in a
/// 32-bit `usize` (wasm32).
pub const MAX_VOXELS: usize = 1 << 28;

/// Most bytes one decoded image frame may occupy (256 MiB).
pub const MAX_FRAME_BYTES: usize = 256 << 20;

/// Deepest parenthesis or sequence nesting that the tree-shaped parsers accept.
pub const MAX_NESTING: usize = 128;

/// Multiplies sizes, returning `None` on overflow. Used before every allocation that a file
/// header controls.
pub fn checked_product(factors: &[usize]) -> Option<usize> {
    factors
        .iter()
        .try_fold(1usize, |acc, &f| acc.checked_mul(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_detects_overflow() {
        assert_eq!(checked_product(&[2, 3, 4]), Some(24));
        assert_eq!(checked_product(&[usize::MAX, 2]), None);
        assert_eq!(checked_product(&[]), Some(1));
    }
}
