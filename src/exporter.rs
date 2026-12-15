use std::fs;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use crate::types::VideoInfo;

/// Build the export destination: `{uname} - {title}[- {p}].mp4` (sanitized)
/// under `dst_dir`, matching the old frontend filename rules.
pub fn build_dst(video: &VideoInfo, dst_dir: &Path) -> PathBuf {
    let name = if video.is_sub_p() {
        format!("{} - {} - {}.mp4", video.uname, video.title, video.p)
    } else {
        format!("{} - {}.mp4", video.uname, video.title)
    };
    dst_dir.join(sanitize_filename::sanitize(&name))
}

/// Merge the two `.m4s` segments (video + audio streams) in the cache
/// directory `src` into a single mp4 at `dst`, purely in Rust: the segments
/// are parsed with `re_mp4` and re-muxed with the `mp4` writer. No ffmpeg
/// involved.
pub fn export(src: &Path, dst: &Path) -> Result<String> {
    let stat = std::fs::metadata(src).context("stat failed")?;
    if !stat.is_dir() {
        bail!("src {} is not a dir", src.display());
    }

    if let Some(dst_dir) = dst.parent() {
        std::fs::create_dir_all(dst_dir)?;
    }

    let mut to_merge = vec![];
    for file in std::fs::read_dir(src).context("read dir failed")? {
        let file_name = file?.path().display().to_string();
        if file_name.ends_with(".m4s") {
            to_merge.push(file_name);
        }
    }
    if to_merge.len() != 2 {
        bail!(
            "invalid video source, src: {}, segment count: {}",
            src.display(),
            to_merge.len()
        );
    }
    to_merge.sort();

    let mut streams = to_merge
        .iter()
        .map(|path| M4s::open(Path::new(path)))
        .collect::<Result<Vec<_>>>()?;

    let video_idx = streams
        .iter()
        .position(|s| s.track_kind == re_mp4::TrackKind::Video)
        .context("no video track in segments")?;
    let audio_idx = streams
        .iter()
        .position(|s| s.track_kind == re_mp4::TrackKind::Audio)
        .context("no audio track in segments")?;

    let mut writer = mp4::Mp4Writer::write_start(
        File::create(dst).with_context(|| format!("create {} failed", dst.display()))?,
        &mp4::Mp4Config {
            major_brand: mp4::FourCC::from(*b"isom"),
            minor_version: 512,
            compatible_brands: vec![
                mp4::FourCC::from(*b"isom"),
                mp4::FourCC::from(*b"iso2"),
                mp4::FourCC::from(*b"avc1"),
                mp4::FourCC::from(*b"mp41"),
            ],
            timescale: 1000,
        },
    )
    .context("mp4 write start failed")?;

    // Track ids are assigned by add_track in call order (1, 2, ...).
    let video_track_id = add_video_track(&mut writer, &streams[video_idx])?;
    let audio_track_id = add_audio_track(&mut writer, &streams[audio_idx])?;

    copy_samples(&mut writer, video_track_id, &mut streams[video_idx])?;
    copy_samples(&mut writer, audio_track_id, &mut streams[audio_idx])?;

    writer.write_end().context("mp4 finalize failed")?;

    Ok("ok".to_string())
}

/// One opened `.m4s` segment: a parsed MP4 view over the file plus the file
/// itself for reading sample payloads.
struct M4s {
    path: PathBuf,
    file: File,
    mp4: re_mp4::Mp4,
    /// Re-muxed timestamps are shifted so the first DTS is zero.
    dts_shift: i64,
    track_kind: re_mp4::TrackKind,
    width: u16,
    height: u16,
    timescale: u32,
}

impl M4s {
    fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)
            .with_context(|| format!("open src file failed: {}", path.display()))?;
        let file_len = file.metadata()?.len();
        if file_len < 9 {
            bail!("segment too small: {}", path.display());
        }
        // The client prepends 9 garbage bytes before the real `ftyp` box;
        // parse the stream that starts after them.
        // from: 00000000: 3030 3030 3030 3030 3000 0000 2466 7479
        // to  : 00000000:                       00 0000 2466 7479
        let mut magic = [0u8; 9];
        file.read_exact(&mut magic)?;
        if magic != *b"000000000" {
            bail!("unexpected segment header in {}", path.display());
        }

        let reader = StrippedReader::new(&mut file);
        let mp4 = re_mp4::Mp4::read(reader, file_len - 9)
            .with_context(|| format!("parse segment failed: {}", path.display()))?;

        let track = mp4
            .tracks()
            .values()
            .next()
            .with_context(|| format!("no track in segment: {}", path.display()))?;
        let track_kind = track.kind.context("unknown track kind")?;
        let dts_shift = track
            .samples
            .first()
            .map(|s| s.decode_timestamp.min(0))
            .unwrap_or(0);

        Ok(Self {
            path: path.to_path_buf(),
            file,
            width: track.width,
            height: track.height,
            timescale: track.timescale as u32,
            dts_shift,
            track_kind,
            mp4,
        })
    }

    fn track(&self) -> &re_mp4::Track {
        self.mp4
            .tracks()
            .values()
            .next()
            .unwrap_or_else(|| unreachable!("validated in open"))
    }

    /// Read one sample's bytes from the segment file.
    fn read_sample(&mut self, sample: &re_mp4::Sample) -> Result<Vec<u8>> {
        // Offsets are relative to the parsed stream, i.e. past the 9-byte header.
        self.file
            .seek(SeekFrom::Start(sample.offset + 9))
            .with_context(|| format!("seek failed in {}", self.path.display()))?;
        let mut bytes = vec![0u8; sample.size as usize];
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

/// A `Read + Seek` view over a file with its first 9 bytes skipped, so MP4
/// parsing never sees the client's fake header.
struct StrippedReader<'a> {
    file: &'a mut File,
    offset: u64,
    pos: u64,
}

impl<'a> StrippedReader<'a> {
    fn new(file: &'a mut File) -> Self {
        Self {
            file,
            offset: 9,
            pos: 0,
        }
    }
}

impl Read for StrippedReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for StrippedReader<'_> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(delta) => self.pos as i64 + delta,
            SeekFrom::End(delta) => self.file_len()? as i64 - self.offset as i64 + delta,
        };
        let clamped = target.max(0) as u64;
        self.file.seek(SeekFrom::Start(clamped + self.offset))?;
        self.pos = clamped;
        Ok(clamped)
    }
}

impl StrippedReader<'_> {
    fn file_len(&mut self) -> std::io::Result<u64> {
        let current = self.file.stream_position()?;
        let len = self.file.metadata()?.len();
        self.file.seek(SeekFrom::Start(current))?;
        Ok(len)
    }
}

fn add_video_track(writer: &mut mp4::Mp4Writer<File>, stream: &M4s) -> Result<u32> {
    let track = stream.track();
    let stsd = &track.trak(&stream.mp4).mdia.minf.stbl.stsd.contents;
    let media_conf = match stsd {
        re_mp4::StsdBoxContent::Avc1(content) => {
            let (sps, pps) = parse_avcc(&content.avcc.raw).context("parse avcC failed")?;
            mp4::MediaConfig::AvcConfig(mp4::AvcConfig {
                width: stream.width,
                height: stream.height,
                seq_param_set: sps,
                pic_param_set: pps,
            })
        }
        re_mp4::StsdBoxContent::Hev1(_) | re_mp4::StsdBoxContent::Hvc1(_) => {
            bail!("暂不支持 HEVC 视频：请在 B 站客户端改用 H.264 编码的清晰度重新下载");
        }
        re_mp4::StsdBoxContent::Av01(_) => {
            bail!("暂不支持 AV1 视频：请在 B 站客户端改用 H.264 编码的清晰度重新下载");
        }
        other => bail!("unsupported video codec: {other:?}"),
    };
    writer
        .add_track(&mp4::TrackConfig {
            track_type: mp4::TrackType::Video,
            timescale: stream.timescale,
            language: "und".to_string(),
            media_conf,
        })
        .context("add video track failed")?;
    Ok(1)
}

fn add_audio_track(writer: &mut mp4::Mp4Writer<File>, stream: &M4s) -> Result<u32> {
    let track = stream.track();
    let stsd = &track.trak(&stream.mp4).mdia.minf.stbl.stsd.contents;
    let aac = match stsd {
        re_mp4::StsdBoxContent::Mp4a(mp4a) => {
            let desc = mp4a
                .esds
                .as_ref()
                .map(|esds| &esds.es_desc.dec_config.dec_specific);
            let (profile, freq_index, chan_conf) = match desc {
                Some(d) => (d.profile, d.freq_index, d.chan_conf),
                None => (2, 3, 1), // AAC-LC, 48000, mono — best effort
            };
            mp4::AacConfig {
                bitrate: 0,
                profile: mp4::AudioObjectType::try_from(profile)
                    .unwrap_or(mp4::AudioObjectType::AacLowComplexity),
                freq_index: mp4::SampleFreqIndex::try_from(freq_index)
                    .unwrap_or(mp4::SampleFreqIndex::Freq48000),
                chan_conf: mp4::ChannelConfig::try_from(chan_conf)
                    .unwrap_or(mp4::ChannelConfig::Mono),
            }
        }
        other => bail!("unsupported audio codec: {other:?}"),
    };
    writer
        .add_track(&mp4::TrackConfig {
            track_type: mp4::TrackType::Audio,
            timescale: stream.timescale,
            language: "und".to_string(),
            media_conf: mp4::MediaConfig::AacConfig(aac),
        })
        .context("add audio track failed")?;
    Ok(2)
}

fn copy_samples(writer: &mut mp4::Mp4Writer<File>, track_id: u32, stream: &mut M4s) -> Result<()> {
    // Sample metadata is Copy; snapshot it so the file can be read mutably below.
    let samples: Vec<re_mp4::Sample> = stream.track().samples.clone();
    for sample in samples {
        let bytes = stream.read_sample(&sample)?;
        writer
            .write_sample(
                track_id,
                &mp4::Mp4Sample {
                    start_time: (sample.decode_timestamp - stream.dts_shift).max(0) as u64,
                    duration: sample.duration.min(u32::MAX as u64) as u32,
                    rendering_offset: (sample.composition_timestamp - sample.decode_timestamp)
                        .clamp(i32::MIN as i64, i32::MAX as i64)
                        as i32,
                    is_sync: sample.is_sync,
                    bytes: mp4::Bytes::from(bytes),
                },
            )
            .context("write sample failed")?;
    }
    Ok(())
}

/// Delete a video's cache directory (the folder holding `.videoInfo` and the
/// `.m4s` streams). Destructive and unrecoverable; callers must confirm.
pub fn delete_video(video: &VideoInfo) -> Result<String> {
    let dir = Path::new(&video.video_path);
    if video.video_path.is_empty() || !dir.is_dir() {
        bail!("invalid video directory: {}", video.video_path);
    }
    fs::remove_dir_all(dir).with_context(|| format!("delete {} failed", dir.display()))?;
    Ok("ok".to_string())
}

/// Split an AVCDecoderConfigurationRecord into its SPS and PPS NAL units
/// (start codes not included).
fn parse_avcc(avcc: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let err = || anyhow!("malformed avcC");
    if avcc.len() < 7 {
        return Err(err());
    }
    let mut pos = 5;
    let num_sps = avcc[pos] & 0x1f;
    pos += 1;
    let mut sps = Vec::new();
    for _ in 0..num_sps {
        let len = u16::from_be_bytes([
            avcc.get(pos).copied().ok_or_else(err)?,
            avcc.get(pos + 1).copied().ok_or_else(err)?,
        ]) as usize;
        pos += 2;
        let end = pos.checked_add(len).ok_or_else(err)?;
        sps.extend_from_slice(avcc.get(pos..end).ok_or_else(err)?);
        pos = end;
    }
    let num_pps = *avcc.get(pos).ok_or_else(err)?;
    pos += 1;
    let mut pps = Vec::new();
    for _ in 0..num_pps {
        let len = u16::from_be_bytes([
            avcc.get(pos).copied().ok_or_else(err)?,
            avcc.get(pos + 1).copied().ok_or_else(err)?,
        ]) as usize;
        pos += 2;
        let end = pos.checked_add(len).ok_or_else(err)?;
        pps.extend_from_slice(avcc.get(pos..end).ok_or_else(err)?);
        pos = end;
    }
    if sps.is_empty() || pps.is_empty() {
        return Err(err());
    }
    Ok((sps, pps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_video_removes_cache_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("video");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".videoInfo"), "{}").unwrap();
        std::fs::write(dir.join("v.m4s"), b"000000000").unwrap();

        let video = VideoInfo {
            video_path: dir.display().to_string(),
            ..Default::default()
        };
        delete_video(&video).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn delete_video_rejects_missing_directory() {
        let video = VideoInfo {
            video_path: "Z:/definitely/not/here".into(),
            ..Default::default()
        };
        let err = delete_video(&video).unwrap_err();
        assert!(err.to_string().contains("invalid video directory"));
    }

    #[test]
    fn parse_avcc_splits_sps_pps() {
        // One SPS of 3 bytes, one PPS of 2 bytes.
        let avcc = [
            0x01, 0x64, 0x00, 0x1f, 0xff, 0xe1, 0x00, 0x03, 0xaa, 0xbb, 0xcc, 0x01, 0x00, 0x02,
            0xdd, 0xee,
        ];
        let (sps, pps) = parse_avcc(&avcc).unwrap();
        assert_eq!(sps, vec![0xaa, 0xbb, 0xcc]);
        assert_eq!(pps, vec![0xdd, 0xee]);
    }

    #[test]
    fn parse_avcc_rejects_garbage() {
        assert!(parse_avcc(&[0x01, 0x02]).is_err());
    }
}
