// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sources opened recently, kept in a small JSON list in the user's config folder, so the
//! viewer's sidebar can offer them again.
use std::path::{Path, PathBuf};

/// The most entries kept.
pub const MAX_RECENT: usize = 10;
/// A list file bigger than this is ignored, so a bad file cannot fill memory.
const MAX_RECENT_BYTES: u64 = 64 * 1024;

/// Puts `path` first in `list`, dropping an earlier copy of it, and keeps at most `MAX_RECENT`.
pub fn push(list: &mut Vec<String>, path: &str) {
    list.retain(|p| p != path);
    list.insert(0, path.to_owned());
    list.truncate(MAX_RECENT);
}

/// Where the list is kept: `tpt-nova-viz/recent.json` in the user's config folder (`%APPDATA%` on
/// Windows, `$XDG_CONFIG_HOME` or `~/.config` elsewhere). None when that folder is not known.
pub fn config_file() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }?;
    Some(base.join("tpt-nova-viz").join("recent.json"))
}

/// Reads the list. A missing, oversized or malformed file gives an empty list.
pub fn load(path: &Path) -> Vec<String> {
    let Ok(meta) = std::fs::metadata(path) else {
        return Vec::new();
    };
    if meta.len() > MAX_RECENT_BYTES {
        return Vec::new();
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut list: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    list.truncate(MAX_RECENT);
    list
}

/// Writes the list, creating its folder if needed.
pub fn save(path: &Path, list: &[String]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(list).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_source_comes_first_once_and_the_list_is_capped() {
        let mut list = Vec::new();
        for i in 0..(MAX_RECENT + 3) {
            push(&mut list, &format!("file-{i}.obj"));
        }
        assert_eq!(list.len(), MAX_RECENT);
        assert_eq!(list[0], format!("file-{}.obj", MAX_RECENT + 2));
        push(&mut list, "file-5.obj");
        assert_eq!(list[0], "file-5.obj");
        assert_eq!(list.iter().filter(|p| *p == "file-5.obj").count(), 1);
    }

    #[test]
    fn a_list_round_trips_and_a_bad_file_reads_as_empty() {
        let dir = std::env::temp_dir().join(format!("tpt-nova-viz-recent-{}", std::process::id()));
        let file = dir.join("recent.json");
        let list = vec!["a.obj".to_owned(), "b.nrrd".to_owned()];
        save(&file, &list).unwrap();
        assert_eq!(load(&file), list);
        std::fs::write(&file, "not json").unwrap();
        assert!(load(&file).is_empty());
        assert!(load(&dir.join("missing.json")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
