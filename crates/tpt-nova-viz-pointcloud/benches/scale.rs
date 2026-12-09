// SPDX-License-Identifier: MIT OR Apache-2.0
//! Scale run: generates a terrain file, partitions it out of core, streams it through the
//! ECS systems and times GPU frames along a camera orbit.
//!
//! Needs the `render` feature. Without a GPU adapter the partition and streaming timings are
//! still printed and the frame timings are skipped. Run with
//! `cargo bench -p tpt-nova-viz-pointcloud --features render --bench scale`.
//!
//! Environment:
//! - `TPT_SCALE_POINTS`: points to generate (default 10,000,000).
//! - `TPT_SCALE_FRAMES`: frames on the camera orbit (default 120).
//! - `TPT_SCALE_DIR`: working directory (default: a folder in the system temp directory).
//! - `TPT_SCALE_CACHE_MB`: GPU budget for cached point chunks (default 1024).
//! - `TPT_SCALE_KEEP`: set to keep the working directory afterwards.
//!
//! Timings are wall-clock on the current machine. The point count of a real LiDAR scan is a
//! parameter here, not a claim about any particular dataset.
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tpt_nova_ecs::World;
use tpt_nova_viz_core::{Color, DMat4, DVec3, ViewParams};
use tpt_nova_viz_pointcloud::{
    partition_file, pointcloud_chunks, pointcloud_cleanup_system, pointcloud_lod_system,
    pointcloud_scene_with_budget, pointcloud_stream_system, ChunkStreamer, ColorMode, LodSettings,
    PartitionOptions, PointCloud, PointCloudSource,
};
use tpt_nova_viz_render::{ChunkKey, GpuRenderer, Scene, ScenePoint};

const BACKGROUND: [u8; 4] = [16, 16, 24, 255];
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
/// Points the streamer may keep in memory at once.
const RESIDENT_POINT_BUDGET: usize = 8_000_000;
/// Points drawn in one frame.
const GPU_POINT_BUDGET: usize = 4_000_000;
/// Frames dropped from the start of the orbit, so first-use costs are not counted.
const WARM_UP_FRAMES: usize = 5;

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Writes `n` points of a deterministic terrain as `x y z` lines, 10 km square.
fn write_terrain(path: &Path, n: usize) -> io::Result<u64> {
    let mut out = BufWriter::new(File::create(path)?);
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    for _ in 0..n {
        let x = next() * 10_000.0;
        let y = next() * 10_000.0;
        let z = 30.0 * (x / 400.0).sin() * (y / 550.0).cos()
            + 40.0 * x / 10_000.0
            + 2.0 * (next() - 0.5);
        writeln!(out, "{x:.3} {y:.3} {z:.3}")?;
    }
    out.flush()?;
    Ok(fs::metadata(path)?.len())
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}

fn percentile(mut v: Vec<f64>, p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        return f64::NAN;
    }
    let i = ((v.len() - 1) as f64 * p).round() as usize;
    v[i]
}

fn main() {
    let n = env_usize("TPT_SCALE_POINTS", 10_000_000);
    let frames = env_usize("TPT_SCALE_FRAMES", 120).max(WARM_UP_FRAMES + 1);
    let dir: PathBuf = std::env::var_os("TPT_SCALE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("tpt-scale-{}", std::process::id())));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create working directory");

    // 1. Generate the input file.
    let file = dir.join("terrain.xyz");
    let t = Instant::now();
    let bytes = write_terrain(&file, n).expect("write terrain");
    println!(
        "generate  {n} points, {:.1} MB, {:.2?}",
        bytes as f64 / 1e6,
        t.elapsed()
    );

    // 2. Partition out of core, then build each bucket's octree in turn.
    let opts = PartitionOptions {
        grid: [8, 8, 1],
        max_points_per_chunk: 4096,
        max_depth: 24,
    };
    let t = Instant::now();
    let partition = partition_file(&file, opts, &dir.join("buckets")).expect("partition");
    let part_time = t.elapsed();
    println!(
        "partition {:.2?}, {:.2} M points/s, {} buckets",
        part_time,
        partition.total_points as f64 / part_time.as_secs_f64() / 1e6,
        partition.buckets.len()
    );

    let mut world = World::new();
    let mut streamer = ChunkStreamer::new(RESIDENT_POINT_BUDGET, 1 << 20);
    let chunk_root = dir.join("chunks");
    let t = Instant::now();
    for item in partition.states(&chunk_root, LodSettings::default()) {
        let (i, state) = item.expect("bucket state");
        let bucket = &partition.buckets[i];
        let entity = world.spawn();
        world.add_component(
            entity,
            PointCloud {
                source: PointCloudSource::Stream {
                    uri: format!("bucket {i}"),
                },
                total_points: bucket.points as u64,
                bounds: bucket.bounds,
                color_mode: ColorMode::ByHeight {
                    min: Color::rgb(0.2, 0.3, 0.9),
                    max: Color::rgb(0.95, 0.85, 0.3),
                },
                point_size: 2.0,
                loaded_chunks: Default::default(),
            },
        );
        streamer.insert(entity, state);
    }
    world.add_resource(streamer);
    println!("build     octrees for all buckets, {:.2?}", t.elapsed());

    // 3. GPU frames along an orbit over the terrain.
    let mut renderer = match GpuRenderer::new() {
        Ok(r) => r,
        Err(e) => {
            println!("frames    skipped: no GPU adapter ({e})");
            finish(&dir);
            return;
        }
    };
    println!("adapter   {}", renderer.adapter_name());
    let cache_mb = env_usize("TPT_SCALE_CACHE_MB", 1024);
    renderer.set_point_budget(cache_mb as u64 * 1024 * 1024);
    println!("cache     GPU point cache budget {cache_mb} MiB");

    let bounds = partition.bounds;
    let orbit = Orbit {
        centre: bounds.center(),
        radius: 0.6 * bounds.diagonal().max(1.0),
        frames,
    };
    for mode in [Mode::Immediate, Mode::Cached] {
        let stats = run_orbit(&mut world, &mut renderer, &orbit, mode);
        stats.print(mode);
        let cache = renderer.cache_stats();
        println!(
            "          GPU cache: {} chunks, {:.0} MB resident",
            cache.chunks,
            cache.bytes as f64 / 1e6
        );
    }
    finish(&dir);
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Points are rebuilt and uploaded every frame, capped at `GPU_POINT_BUDGET`.
    Immediate,
    /// Each node's points are a cached GPU chunk; no per-frame point cap.
    Cached,
}

struct Orbit {
    centre: DVec3,
    radius: f64,
    frames: usize,
}

#[derive(Default)]
struct OrbitStats {
    frame_ms: Vec<f64>,
    lod_ms: f64,
    stream_ms: f64,
    scene_ms: f64,
    render_ms: f64,
    drawn: Vec<f64>,
    max_resident: usize,
}

impl OrbitStats {
    fn print(&self, mode: Mode) {
        let label = match mode {
            Mode::Immediate => "immediate",
            Mode::Cached => "cached",
        };
        let measured = self.frame_ms.len().max(1) as f64;
        let median_frame = median(self.frame_ms.clone());
        println!(
            "frames {label:<10} {} at {WIDTH}x{HEIGHT}: median {:.2} ms ({:.1} FPS), p95 {:.2} ms, mean {:.2} ms",
            self.frame_ms.len(),
            median_frame,
            1000.0 / median_frame,
            percentile(self.frame_ms.clone(), 0.95),
            self.frame_ms.iter().sum::<f64>() / measured,
        );
        println!(
            "          per frame: LOD {:.2} ms, stream {:.2} ms, scene/chunks {:.2} ms, GPU+readback {:.2} ms",
            self.lod_ms / measured,
            self.stream_ms / measured,
            self.scene_ms / measured,
            self.render_ms / measured,
        );
        println!(
            "          drawn points median {}, peak resident points {} (budget {RESIDENT_POINT_BUDGET})",
            median(self.drawn.clone()) as usize,
            self.max_resident,
        );
    }
}

/// Runs the orbit, timing each stage. The first `WARM_UP_FRAMES` frames are not recorded.
fn run_orbit(
    world: &mut World,
    renderer: &mut GpuRenderer,
    orbit: &Orbit,
    mode: Mode,
) -> OrbitStats {
    let mut stats = OrbitStats::default();
    let fov = 60f64.to_radians();
    for f in 0..orbit.frames {
        let angle = std::f64::consts::TAU * f as f64 / orbit.frames as f64;
        let eye = orbit.centre
            + DVec3::new(
                orbit.radius * angle.cos(),
                orbit.radius * angle.sin(),
                0.25 * orbit.radius + 0.1 * orbit.radius * (3.0 * angle).sin(),
            );
        let view_proj =
            tpt_nova_viz_core::compat::perspective_rh(fov, WIDTH as f64 / HEIGHT as f64, 1.0, 1e6)
                * tpt_nova_viz_core::compat::look_at_rh(eye, orbit.centre, DVec3::Z);
        let view = ViewParams {
            eye,
            view_proj,
            fov_y: fov,
            viewport_height_px: HEIGHT as f32,
        };
        world.add_resource(view);
        let background = Scene {
            background: BACKGROUND,
            ..Default::default()
        };

        let t0 = Instant::now();
        pointcloud_lod_system(world);
        let t1 = Instant::now();
        pointcloud_stream_system(world);
        pointcloud_cleanup_system(world);
        let t2 = Instant::now();
        let (drawn, t3, t4) = match mode {
            Mode::Immediate => {
                let scene = pointcloud_scene_with_budget(world, BACKGROUND, GPU_POINT_BUDGET);
                let drawn = scene.points.len();
                let t3 = Instant::now();
                renderer
                    .render(&scene, &view, WIDTH, HEIGHT)
                    .expect("render frame");
                (drawn, t3, Instant::now())
            }
            Mode::Cached => {
                let chunks = pointcloud_chunks(world);
                let drawn: usize = chunks.iter().map(|(_, p)| p.len()).sum();
                let refs: Vec<(ChunkKey, &[ScenePoint])> =
                    chunks.iter().map(|(k, p)| (*k, p.as_slice())).collect();
                let t3 = Instant::now();
                renderer
                    .render_with_chunks(&background, &refs, &view, WIDTH, HEIGHT)
                    .expect("render frame");
                (drawn, t3, Instant::now())
            }
        };

        if f >= WARM_UP_FRAMES {
            stats.frame_ms.push((t4 - t0).as_secs_f64() * 1e3);
            stats.lod_ms += (t1 - t0).as_secs_f64() * 1e3;
            stats.stream_ms += (t2 - t1).as_secs_f64() * 1e3;
            stats.scene_ms += (t3 - t2).as_secs_f64() * 1e3;
            stats.render_ms += (t4 - t3).as_secs_f64() * 1e3;
            stats.drawn.push(drawn as f64);
        }
        if let Some(s) = world.resource::<ChunkStreamer>() {
            stats.max_resident = stats.max_resident.max(s.resident_points());
        }
    }
    stats
}

fn finish(dir: &Path) {
    if std::env::var_os("TPT_SCALE_KEEP").is_none() {
        let _ = fs::remove_dir_all(dir);
    } else {
        println!("kept      {}", dir.display());
    }
}
