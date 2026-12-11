// SPDX-License-Identifier: MIT OR Apache-2.0
//! Deterministic mutation smoke test for the CAD parsers. It runs a fixed set of damaged inputs
//! through each parser on every platform, so a panic on hostile input fails `cargo test`. The
//! coverage-guided targets in `fuzz/` go further; this test keeps the basic guarantee in CI.
use std::path::PathBuf;

/// Small deterministic xorshift generator, so a failing input can be reproduced.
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

/// Applies 1 to 8 random edits to `seed`: bit flips, byte inserts, deletes and truncation.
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
fn step_parser_survives_damaged_input() {
    let seed = fixture("cube_tessellated.stp");
    let mut rng = Rng(SEED);
    for _ in 0..ITERATIONS {
        let _ = tpt_nova_viz_cad::parse_step(&mutate(&seed, &mut rng));
    }
}

#[test]
fn gltf_parser_survives_damaged_input() {
    let seed = fixture("plate.gltf");
    let mut rng = Rng(SEED ^ 1);
    for _ in 0..ITERATIONS {
        let _ = tpt_nova_viz_cad::parse_gltf(&mutate(&seed, &mut rng), None);
    }
}

#[test]
fn obj_parser_survives_damaged_input() {
    let seed = fixture("cube.obj");
    let mut rng = Rng(SEED ^ 2);
    for _ in 0..ITERATIONS {
        let input = mutate(&seed, &mut rng);
        if let Ok(text) = std::str::from_utf8(&input) {
            let _ = tpt_nova_viz_cad::parse_obj(text, None);
        }
    }
}

#[test]
fn stl_parser_survives_damaged_input() {
    // A two-facet binary STL: 80-byte header, facet count, then 50 bytes per facet.
    let mut seed = vec![0u8; 80];
    seed.extend_from_slice(&2u32.to_le_bytes());
    for _ in 0..2 {
        seed.extend_from_slice(&[0u8; 12]);
        for v in [0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            seed.extend_from_slice(&v.to_le_bytes());
        }
        seed.extend_from_slice(&[0u8; 2]);
    }
    let mut rng = Rng(SEED ^ 3);
    for _ in 0..ITERATIONS {
        let _ = tpt_nova_viz_cad::parse_stl(&mutate(&seed, &mut rng));
    }
}

#[test]
fn ifc_parser_survives_damaged_input() {
    let seed = b"ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n\
#1=IFCCARTESIANPOINT((0.,0.,0.));\n#2=IFCCARTESIANPOINT((1.,0.,0.));\n\
#3=IFCCARTESIANPOINT((0.,1.,0.));\nENDSEC;\nEND-ISO-10303-21;\n"
        .to_vec();
    let mut rng = Rng(SEED ^ 4);
    for _ in 0..ITERATIONS {
        let _ = tpt_nova_viz_cad::parse_ifc(&mutate(&seed, &mut rng));
    }
}
