use serde::{Deserialize, Serialize};

/// Lenient deserializers: the `.videoInfo` format evolved over bilibili client
/// versions, so numeric fields may arrive as strings (or be null). Unparseable
/// values degrade to 0 rather than dropping the whole record.
mod lenient {
    use serde::{Deserializer, de};

    pub fn i64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        struct V;
        impl de::Visitor<'_> for V {
            type Value = i64;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("number or numeric string")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<i64, E> {
                Ok(v)
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<i64, E> {
                Ok(v as i64)
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<i64, E> {
                Ok(v as i64)
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<i64, E> {
                Ok(v.trim().parse().unwrap_or(0))
            }
            fn visit_unit<E: de::Error>(self) -> Result<i64, E> {
                Ok(0)
            }
            fn visit_none<E: de::Error>(self) -> Result<i64, E> {
                Ok(0)
            }
        }
        deserializer.deserialize_any(V)
    }

    pub fn f64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        struct V;
        impl de::Visitor<'_> for V {
            type Value = f64;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("number or numeric string")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<f64, E> {
                Ok(v as f64)
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<f64, E> {
                Ok(v as f64)
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<f64, E> {
                Ok(v)
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<f64, E> {
                Ok(v.trim().parse().unwrap_or(0.0))
            }
            fn visit_unit<E: de::Error>(self) -> Result<f64, E> {
                Ok(0.0)
            }
            fn visit_none<E: de::Error>(self) -> Result<f64, E> {
                Ok(0.0)
            }
        }
        deserializer.deserialize_any(V)
    }
}

/// Metadata written by the bilibili desktop client into each video cache
/// directory's `.videoInfo` file. Only a few fields are consumed by the UI;
/// the rest are kept so the cache format stays faithfully represented.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VideoInfo {
    /// Set by the scanner to the cache directory holding this video.
    #[serde(skip)]
    pub video_path: String,
    /// Set by the scanner: best-known time (unix seconds) this entry landed in
    /// the cache — completion_time, else create_time, else the dir mtime.
    /// Used for the default newest-first sorting.
    #[serde(skip)]
    pub cached_at: i64,
    #[serde(rename = "type")]
    pub r#type: String,
    #[serde(deserialize_with = "lenient::i64")]
    pub codecid: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub group_id: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub item_id: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub aid: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub cid: i64,
    pub bvid: String,
    #[serde(deserialize_with = "lenient::i64")]
    pub p: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub tab_p: i64,
    pub tab_name: String,
    pub uid: String,
    pub uname: String,
    pub avatar: String,
    pub cover_url: String,
    pub title: String,
    #[serde(deserialize_with = "lenient::i64")]
    pub duration: i64,
    pub group_title: String,
    pub group_cover_url: String,
    #[serde(deserialize_with = "lenient::i64")]
    pub danmaku: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub view: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub pubdate: i64,
    pub status: String,
    pub active: bool,
    pub loaded: bool,
    #[serde(deserialize_with = "lenient::i64")]
    pub qn: i64,
    #[serde(rename = "allowHEVC")]
    pub allow_hevc: bool,
    #[serde(deserialize_with = "lenient::i64")]
    pub create_time: i64,
    pub cover_path: String,
    pub group_cover_path: String,
    #[serde(deserialize_with = "lenient::i64")]
    pub update_time: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub total_size: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub loaded_size: i64,
    #[serde(deserialize_with = "lenient::f64")]
    pub progress: f64,
    #[serde(deserialize_with = "lenient::f64")]
    pub speed: f64,
    #[serde(deserialize_with = "lenient::i64")]
    pub completion_time: i64,
    #[serde(deserialize_with = "lenient::i64")]
    pub reported_size: i64,
}

impl VideoInfo {
    /// A sub-part (分P) of a multi-part video: its title differs from the group title.
    pub fn is_sub_p(&self) -> bool {
        self.group_title != self.title
    }

    /// Card title / export success message: `title - p` for sub-parts, else `title`.
    pub fn display_title(&self) -> String {
        if self.is_sub_p() {
            format!("{} - {}", self.title, self.p)
        } else {
            self.title.clone()
        }
    }

    /// Unique key for a cached video entry (matches the old React key `bvid + p`).
    pub fn card_key(&self) -> String {
        format!("{}{}", self.bvid, self.p)
    }

    /// Whether this cache entry finished downloading and can be exported.
    pub fn is_completed(&self) -> bool {
        self.status == "completed"
    }

    /// The video's bilibili web page: `https://www.bilibili.com/video/{bvid}`
    /// (with `?p=` for sub-parts), falling back to the av number.
    pub fn web_url(&self) -> String {
        if !self.bvid.is_empty() {
            let mut url = format!("https://www.bilibili.com/video/{}", self.bvid);
            if self.is_sub_p() && self.p > 1 {
                url.push_str(&format!("?p={}", self.p));
            }
            url
        } else if self.aid > 0 {
            format!("https://www.bilibili.com/video/av{}", self.aid)
        } else {
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_url_prefers_bvid_and_appends_p() {
        let mut video = VideoInfo {
            bvid: "BV1uiTest".into(),
            p: 2,
            ..Default::default()
        };
        assert_eq!(video.web_url(), "https://www.bilibili.com/video/BV1uiTest");
        video.group_title = "合集".into();
        video.title = "第二集".into(); // makes it a sub-part
        assert_eq!(
            video.web_url(),
            "https://www.bilibili.com/video/BV1uiTest?p=2"
        );
    }

    #[test]
    fn web_url_falls_back_to_aid() {
        let video = VideoInfo {
            aid: 441913102,
            ..Default::default()
        };
        assert_eq!(
            video.web_url(),
            "https://www.bilibili.com/video/av441913102"
        );
        assert_eq!(VideoInfo::default().web_url(), "");
    }

    #[test]
    fn accepts_string_numbers_in_legacy_format() {
        // Old client versions stored numeric ids as strings.
        let json = r#"{
            "bvid": "BV1hvg16GE6H",
            "cid": "1079428073",
            "aid": null,
            "p": "2",
            "title": "t",
            "groupTitle": "g",
            "uname": "u",
            "status": "completed",
            "progress": "0.5"
        }"#;
        let info: VideoInfo = serde_json::from_str(json).unwrap();
        assert_eq!(info.cid, 1079428073);
        assert_eq!(info.aid, 0);
        assert_eq!(info.p, 2);
        assert_eq!(info.progress, 0.5);
        assert_eq!(info.bvid, "BV1hvg16GE6H");
    }
}
