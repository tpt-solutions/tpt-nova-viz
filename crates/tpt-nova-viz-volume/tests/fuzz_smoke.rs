// SPDX-License-Identifier: MIT OR Apache-2.0
//! Deterministic mutation smoke test for the volume loaders. Runs damaged DICOM and NRRD inputs
//! through the parsers on every platform, so a panic on hostile input fails `cargo test`. The
//! coverage-guided targets in `fuzz/` go further.

use std::path::PathBuf;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(seed: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut out = seed.to_vec();
    for _ in 0..1 + rng.below(8) {
        if out.is_empty() {
            out.push(rng.next() as u8);
            continue;
        }
        match rng.below(4) {
            0 => {
                let i = rng.below(out.len());
                out[i] ^= 1 << rng.below(8);
            }
            1 => {
                let i = rng.below(out.len() + 1);
                out.insert(i, rng.next() as u8);
            }
            2 => {
                let i = rng.below(out.len());
                out.remove(i);
            }
            _ => {
                let n = rng.below(out.len());
                out.truncate(n);
            }
        }
    }
    out
}

const ITERATIONS: usize = 2000;
const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

#[test]
fn dicom_loader_survives_damaged_input() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/CT_small.dcm");
    let seed = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // Damage the pixel data too, not only the headers: the front of the file is mostly preamble.
    let mut rng = Rng(SEED);
    for _ in 0..ITERATIONS {
        let input = mutate(&seed, &mut rng);
        let _ = tpt_nova_viz_volume::load_dicom_slices(&[input]);
    }
}

#[test]
fn nrrd_loader_survives_damaged_input() {
    let mut seed =
        b"NRRD0004\ntype: uchar\ndimension: 3\nsizes: 2 2 2\nencoding: raw\nendian: little\n\n"
            .to_vec();
    seed.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let mut rng = Rng(SEED ^ 5);
    for _ in 0..ITERATIONS {
        let _ = tpt_nova_viz_volume::load_nrrd(&mutate(&seed, &mut rng));
    }
}
