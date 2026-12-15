use std::path::{Path, PathBuf};

use crate::types::VideoInfo;

/// Resolve the cover for a cache entry. The client records the cover's
/// absolute path at download time, which goes stale when the download folder
/// moves (e.g. OneDrive known-folder move); in that case fall back to the
/// cover images stored alongside the streams.
fn resolve_cover(info: &VideoInfo) -> String {
    let recorded = PathBuf::from(&info.cover_path);
    if recorded.is_file() {
        return info.cover_path.clone();
    }
    let dir = PathBuf::from(&info.video_path);
    for name in ["image.jpg", "group.jpg"] {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return candidate.display().to_string();
        }
    }
    info.cover_path.clone()
}

/// Best-known time the entry landed in the cache (unix seconds): prefer the
/// client-recorded completion/create times; fall back to the directory mtime
/// for cache entries written by client versions that never set them.
fn resolve_cached_at(info: &VideoInfo, dir: &Path) -> i64 {
    if info.completion_time > 0 {
        return info.completion_time;
    }
    if info.create_time > 0 {
        return info.create_time;
    }
    dir.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Scan `download_path` for bilibili video cache directories (subdirectories
/// containing a `.videoInfo` file), porting the old frontend scan loop.
///
/// Per-directory problems are collected as error strings instead of aborting,
/// mirroring the old behavior of showing an error toast and continuing.
pub fn scan(download_path: &Path) -> (Vec<VideoInfo>, Vec<String>) {
    let mut infos = Vec::new();
    let mut errors = Vec::new();

    let entries = match std::fs::read_dir(download_path) {
        Ok(entries) => entries,
        Err(err) => return (infos, vec![format!("read dir failed: {}", err)]),
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::metadata(&path) else {
            errors.push(format!("stat failed: {}", path.display()));
            continue;
        };
        if !meta.is_dir() {
            continue;
        }

        let info_path = path.join(".videoInfo");
        if !info_path.is_file() {
            continue;
        }

        match std::fs::read_to_string(&info_path) {
            Ok(text) => match serde_json::from_str::<VideoInfo>(&text) {
                Ok(mut info) => {
                    info.video_path = path.display().to_string();
                    info.cover_path = resolve_cover(&info);
                    info.cached_at = resolve_cached_at(&info, &path);
                    infos.push(info);
                }
                Err(err) => errors.push(format!(
                    "parse .videoInfo failed: {}: {}",
                    path.display(),
                    err
                )),
            },
            Err(err) => errors.push(format!(
                "read .videoInfo failed: {}: {}",
                path.display(),
                err
            )),
        }
    }

    (infos, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_info(dir: &Path, json: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(".videoInfo");
        std::fs::write(&path, json).unwrap();
        dir.to_path_buf()
    }

    #[test]
    fn cached_at_prefers_completion_time() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = write_info(
            &tmp.path().join("v"),
            r#"{"title":"t","completionTime":1234,"createTime":999}"#,
        );
        let (infos, errors) = scan(tmp.path());
        assert!(errors.is_empty());
        let info = infos
            .iter()
            .find(|i| i.video_path == dir.display().to_string())
            .unwrap();
        assert_eq!(info.cached_at, 1234);
    }

    #[test]
    fn cached_at_falls_back_to_create_time() {
        let tmp = tempfile::tempdir().unwrap();
        write_info(&tmp.path().join("v"), r#"{"title":"t","createTime":999}"#);
        let (infos, errors) = scan(tmp.path());
        assert!(errors.is_empty());
        assert_eq!(infos[0].cached_at, 999);
    }

    #[test]
    fn cached_at_falls_back_to_dir_mtime() {
        let tmp = tempfile::tempdir().unwrap();
        write_info(&tmp.path().join("v"), r#"{"title":"t"}"#);
        let (infos, errors) = scan(tmp.path());
        assert!(errors.is_empty());
        // mtime of a freshly written dir is "now"; anything after 2020 counts.
        assert!(
            infos[0].cached_at > 1_577_836_800,
            "got {}",
            infos[0].cached_at
        );
    }
}
