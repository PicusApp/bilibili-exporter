use std::fs;
use std::path::Path;
use std::process::Command;

use bilibili_exporter::exporter::{build_dst, export};
use bilibili_exporter::scanner::scan;
use bilibili_exporter::types::VideoInfo;

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Create one bilibili-style cache directory: a `.videoInfo` plus video/audio
/// `.m4s` segments carrying the client's 9-byte fake header.
fn make_video_dir(root: &Path, name: &str, info_json: &str) {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(".videoInfo"), info_json).unwrap();

    let plain_video = dir.join("video_plain.mp4");
    let plain_audio = dir.join("audio_plain.mp4");
    for (args, plain) in [
        (
            vec![
                "-f",
                "lavfi",
                "-i",
                "testsrc2=duration=1:size=160x120:rate=10",
                "-c:v",
                "libx264",
                "-an",
            ],
            &plain_video,
        ),
        (
            vec![
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                "aac",
                "-vn",
            ],
            &plain_audio,
        ),
    ] {
        let ok = Command::new("ffmpeg")
            .arg("-y")
            .arg("-loglevel")
            .arg("error")
            .args(&args)
            .args(["-movflags", "frag_keyframe+empty_moov"])
            .arg(plain)
            .status()
            .unwrap()
            .success();
        assert!(ok, "failed to generate fixture stream");
    }

    for (plain, m4s) in [
        (plain_video, dir.join("video.m4s")),
        (plain_audio, dir.join("audio.m4s")),
    ] {
        let mut data = b"000000000".to_vec(); // the 9 garbage bytes
        data.extend_from_slice(&fs::read(&plain).unwrap());
        fs::write(&m4s, data).unwrap();
        fs::remove_file(&plain).unwrap();
    }
}

const SINGLE_P_INFO: &str = r#"{
    "type": "video",
    "bvid": "BV1single",
    "p": 1,
    "title": "单P视频",
    "groupTitle": "单P视频",
    "uname": "UP主人",
    "coverPath": "D:/definitely-missing/cover.jpg",
    "status": "completed",
    "allowHEVC": true,
    "totalSize": 123456,
    "progress": 1.0
}"#;

const SUB_P_INFO: &str = r#"{
    "type": "video",
    "bvid": "BV1multip",
    "p": 3,
    "title": "第三集",
    "groupTitle": "多P合集",
    "uname": "UP主人",
    "status": "completed"
}"#;

#[test]
fn scan_and_export_end_to_end() {
    if !ffmpeg_available() {
        eprintln!("skipping: ffmpeg not on PATH");
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let download = tmp.path().join("bilibili");
    fs::create_dir_all(&download).unwrap();
    make_video_dir(&download, "video_single", SINGLE_P_INFO);
    make_video_dir(&download, "video_sub_p", SUB_P_INFO);
    // Noise the scanner must ignore.
    fs::create_dir_all(download.join("not_a_video")).unwrap();
    fs::write(download.join("loose_file.txt"), "x").unwrap();

    // Scan
    let (mut infos, errors) = scan(&download);
    assert!(errors.is_empty(), "unexpected scan errors: {errors:?}");
    infos.sort_by(|a, b| a.bvid.cmp(&b.bvid));
    assert_eq!(infos.len(), 2);

    let single = infos.iter().find(|v| v.bvid == "BV1single").unwrap();
    assert_eq!(
        single.video_path,
        download.join("video_single").display().to_string()
    );
    assert!(!single.is_sub_p());
    assert_eq!(single.display_title(), "单P视频");
    assert!(single.is_completed());
    assert!(single.allow_hevc); // camelCase + allowHEVC renames
    assert_eq!(single.total_size, 123456);

    let sub_p = infos.iter().find(|v| v.bvid == "BV1multip").unwrap();
    assert!(sub_p.is_sub_p());
    assert_eq!(sub_p.display_title(), "第三集 - 3");
    assert_eq!(sub_p.group_title, "多P合集");

    // Export the sub-P video: filename rules + real ffmpeg merge
    let export_dir = tmp.path().join("bilibili-export");
    let dst = build_dst(sub_p, &export_dir);
    assert_eq!(
        dst.file_name().unwrap().to_string_lossy(),
        "UP主人 - 第三集 - 3.mp4"
    );

    match export(Path::new(&sub_p.video_path), &dst) {
        Ok(_) => {
            let meta = fs::metadata(&dst).expect("exported mp4 exists");
            assert!(meta.len() > 1000, "exported file suspiciously small");
            assert_mp4_playable(&dst);
        }
        Err(err) => panic!("export failed: {err}"),
    }

    // Re-export hits the same destination (overwrite)
    assert!(export(Path::new(&sub_p.video_path), &dst).is_ok());
}

/// Assert the exported mp4 has one video + one audio stream and a sane duration
/// (requires ffprobe on PATH; skipped otherwise).
fn assert_mp4_playable(dst: &Path) {
    let Some((streams, duration)) = probe_streams_and_duration(dst) else {
        return; // ffprobe unavailable; existence check above still applies
    };
    assert_eq!(streams, vec!["video", "audio"]);
    assert!((0.5..2.5).contains(&duration), "duration: {duration}");
}

/// ffprobe the file for (codec types, duration in seconds).
/// Returns None when ffprobe is not available or fails.
fn probe_streams_and_duration(dst: &Path) -> Option<(Vec<String>, f64)> {
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-show_entries",
            "format=duration",
            "-of",
            "json",
        ])
        .arg(dst)
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let json = String::from_utf8_lossy(&probe.stdout).into_owned();
    let value: serde_json::Value = serde_json::from_str(&json).ok()?;
    let streams: Vec<String> = value["streams"]
        .as_array()?
        .iter()
        .map(|s| s["codec_type"].as_str().unwrap_or_default().to_string())
        .collect();
    let duration: f64 = value["format"]["duration"].as_str()?.parse().ok()?;
    Some((streams, duration))
}

#[test]
fn scan_reports_missing_dir() {
    let (infos, errors) = scan(Path::new("Z:/definitely/not/here"));
    assert!(infos.is_empty());
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("read dir failed"));
}

#[test]
fn export_rejects_wrong_segment_count() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("broken");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("only_one.m4s"), b"000000000").unwrap();

    let err = export(&dir, &tmp.path().join("out.mp4")).unwrap_err();
    assert_eq!(
        err.to_string(),
        format!(
            "invalid video source, src: {}, segment count: 1",
            dir.display()
        )
    );
}

#[test]
fn export_rejects_non_directory_source() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a_file");
    fs::write(&file, "x").unwrap();
    let err = export(&file, &tmp.path().join("out.mp4")).unwrap_err();
    assert!(err.to_string().contains("is not a dir"));
}

#[test]
fn build_dst_sanitizes_windows_illegal_chars() {
    let video = VideoInfo {
        uname: "UP/主:人".into(),
        title: "标题<>|*?\"".into(),
        ..Default::default()
    };
    let dst = build_dst(&video, Path::new("D:\\out"));
    let name = dst.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        !name.contains(['/', ':', '<', '>', '|', '*', '?', '"']),
        "name: {name}"
    );
    assert!(name.ends_with(".mp4"));
}

/// Remux a real bilibili cache directory. Point BILI_REAL_CACHE_DIR at a
/// single video cache dir (with its two `.m4s`) and run with --ignored.
#[test]
#[ignore]
fn export_real_cache_dir() {
    let dir = std::env::var("BILI_REAL_CACHE_DIR").expect("set BILI_REAL_CACHE_DIR");
    let dst = std::env::temp_dir().join("bilibili-exporter-real-test.mp4");
    export(Path::new(&dir), &dst).expect("export real cache");
    let Some((streams, duration)) = probe_streams_and_duration(&dst) else {
        panic!("ffprobe failed on real-cache output");
    };
    assert_eq!(streams, vec!["video", "audio"]);
    assert!(duration > 1.0, "duration: {duration}");
    println!("exported to {} ({duration}s)", dst.display());
}
