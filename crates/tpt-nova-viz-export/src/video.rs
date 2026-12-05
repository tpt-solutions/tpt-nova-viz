// SPDX-License-Identifier: MIT OR Apache-2.0
//! MP4 encoding by running an external `ffmpeg` binary. Nothing is linked.
use std::path::Path;
use std::process::Command;
use tpt_nova_viz_core::{VizError, VizResult};

/// Arguments for turning `frames_pattern` (e.g. `frame_%05d.png`) into an H.264 MP4.
pub fn ffmpeg_args(frames_pattern: &str, fps: u32, bitrate: u32, output: &Path) -> Vec<String> {
    vec![
        "-y".into(),
        "-framerate".into(),
        fps.to_string(),
        "-i".into(),
        frames_pattern.into(),
        "-c:v".into(),
        "libx264".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-b:v".into(),
        bitrate.to_string(),
        output.to_string_lossy().into_owned(),
    ]
}

/// Runs `binary` (normally `ffmpeg`) on the frame sequence. Reports `MissingTool` when the
/// binary cannot be started, and `Format` with the stderr tail when it exits with failure.
pub fn encode_mp4(
    binary: &str,
    frames_pattern: &str,
    fps: u32,
    bitrate: u32,
    output: &Path,
) -> VizResult<()> {
    if fps == 0 {
        return Err(VizError::InvalidArgument("fps must be positive".into()));
    }
    let out = Command::new(binary)
        .args(ffmpeg_args(frames_pattern, fps, bitrate, output))
        .output()
        .map_err(|_| {
            VizError::MissingTool(format!("{binary} (install ffmpeg and put it on PATH)"))
        })?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail: String = stderr
            .lines()
            .rev()
            .take(5)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        Err(VizError::Format(format!("ffmpeg failed: {tail}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_are_well_formed() {
        let a = ffmpeg_args("f_%03d.png", 30, 8_000_000, Path::new("out.mp4"));
        assert_eq!(a.last().unwrap(), "out.mp4");
        assert!(a.windows(2).any(|w| w[0] == "-framerate" && w[1] == "30"));
    }

    #[test]
    fn missing_binary_is_reported_clearly() {
        let err = encode_mp4(
            "definitely-not-a-real-binary-xyz",
            "f_%03d.png",
            30,
            1000,
            Path::new("o.mp4"),
        )
        .unwrap_err();
        assert!(matches!(err, VizError::MissingTool(_)));
        assert!(encode_mp4("x", "f.png", 0, 1, Path::new("o.mp4")).is_err());
    }
}
