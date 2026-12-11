// SPDX-License-Identifier: MIT OR Apache-2.0
//! Deterministic mutation smoke test for the point cloud readers. Runs damaged LAS and PTS
//! inputs through the loaders on every platform, so a panic on hostile input fails `cargo test`.
//! The coverage-guided targets in `fuzz/` go further.
use std::io::Cursor;
use std::path::PathBuf;
use tpt_nova_viz_pointcloud::{
    load_points, AsciiLoader, LasLoader, LoadStrategy, PointCloudFormat,
};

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

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn las_reader_survives_damaged_input() {
    let seed = fixture("1.2-with-color.las");
    let mut rng = Rng(SEED);
    for _ in 0..ITERATIONS {
        let input = mutate(&seed, &mut rng);
        let _ = load_points(&LasLoader, &mut Cursor::new(input), LoadStrategy::Bulk);
    }
}

#[test]
fn pts_reader_survives_damaged_input() {
    let seed = fixture("sample.pts");
    let loader = AsciiLoader {
        format: PointCloudFormat::Pts,
    };
    let mut rng = Rng(SEED ^ 6);
    for _ in 0..ITERATIONS {
        let input = mutate(&seed, &mut rng);
        let _ = load_points(&loader, &mut Cursor::new(input), LoadStrategy::Bulk);
    }
}
