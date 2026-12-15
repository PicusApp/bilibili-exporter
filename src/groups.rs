use crate::sort::SortMode;
use crate::types::VideoInfo;

/// Videos stacked into one card. Multi-part videos (分P) sharing a group
/// title form one group; a video that is its own group renders as a plain
/// single-video card.
pub struct VideoGroup {
    /// Stable stacking key (group title, or the video's own key).
    pub key: String,
    /// Card title: the group title for multi-part groups, else the video title.
    pub title: String,
    /// Cover shown on the card: the group cover if recorded, else the first
    /// video's (already path-resolved) cover.
    pub cover_path: String,
    /// Videos of the group, in display order.
    pub videos: Vec<VideoInfo>,
}

impl VideoGroup {
    /// Whether this group stacks more than one video.
    pub fn is_stacked(&self) -> bool {
        self.videos.len() > 1
    }

    /// Every video's card key, for group-wide selection.
    pub fn video_keys(&self) -> Vec<String> {
        self.videos.iter().map(|v| v.card_key()).collect()
    }
}

/// Stack flat scan results into groups keyed by `groupTitle` (multi-part
/// videos share one; single videos get a group of their own). Input order is
/// preserved within groups; call [`sort_groups`] for a sorted display.
pub fn group_videos(videos: Vec<VideoInfo>) -> Vec<VideoGroup> {
    let mut groups: Vec<VideoGroup> = Vec::new();
    for video in videos {
        let key = if video.is_sub_p() {
            video.group_title.clone()
        } else {
            video.card_key()
        };
        let title = if video.is_sub_p() {
            video.group_title.clone()
        } else {
            video.title.clone()
        };
        if let Some(group) = groups.iter_mut().find(|g| g.key == key) {
            group.videos.push(video);
        } else {
            groups.push(VideoGroup {
                cover_path: video.cover_path.clone(),
                key,
                title,
                videos: vec![video],
            });
        }
    }
    groups
}

/// Sort each group's videos by `mode`, then order the groups themselves by
/// the same mode (a group sorts by its newest video for time-based modes and
/// by its title for title-based modes).
pub fn sort_groups(groups: &mut [VideoGroup], mode: SortMode) {
    for group in &mut *groups {
        mode.apply(&mut group.videos);
    }
    match mode {
        SortMode::LatestFirst | SortMode::OldestFirst => {
            let newest = |g: &VideoGroup| {
                g.videos
                    .iter()
                    .map(|v| v.cached_at)
                    .max()
                    .unwrap_or_default()
            };
            groups.sort_by(|a, b| {
                let (a, b) = ((newest(a), a.title.as_str()), (newest(b), b.title.as_str()));
                match mode {
                    SortMode::LatestFirst => b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)),
                    _ => a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)),
                }
            });
        }
        SortMode::TitleAsc | SortMode::TitleDesc => {
            groups.sort_by(|a, b| match mode {
                SortMode::TitleAsc => a.title.cmp(&b.title),
                _ => b.title.cmp(&a.title),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(title: &str, group: &str, cached_at: i64) -> VideoInfo {
        VideoInfo {
            title: title.to_string(),
            group_title: group.to_string(),
            bvid: format!("BV{title}"),
            p: 1,
            cached_at,
            ..Default::default()
        }
    }

    #[test]
    fn multi_part_videos_stack_by_group_title() {
        let groups = group_videos(vec![
            video("P2", "合集A", 200),
            video("单视频", "单视频", 300),
            video("P1", "合集A", 100),
        ]);
        assert_eq!(groups.len(), 2);
        let stacked = groups.iter().find(|g| g.key == "合集A").unwrap();
        assert!(stacked.is_stacked());
        assert_eq!(stacked.videos.len(), 2);
        assert_eq!(stacked.title, "合集A");
        let single = groups.iter().find(|g| g.key == "BV单视频1").unwrap();
        assert!(!single.is_stacked());
        assert_eq!(single.title, "单视频");
    }

    #[test]
    fn group_cover_takes_first_video() {
        let mut first = video("P1", "合集", 100);
        first.cover_path = "first.jpg".into();
        let mut second = video("P2", "合集", 200);
        second.cover_path = "second.jpg".into();
        let groups = group_videos(vec![second, first]);
        assert_eq!(groups[0].cover_path, "second.jpg"); // insertion order
    }

    #[test]
    fn sort_groups_orders_by_newest_video() {
        let mut groups = group_videos(vec![
            video("a1", "合集A", 100),
            video("a2", "合集A", 200),
            video("b1", "合集B", 150),
        ]);
        sort_groups(&mut groups, SortMode::LatestFirst);
        assert_eq!(groups[0].key, "合集A"); // newest 200 beats 150
        // Within the group, newest P first.
        assert_eq!(groups[0].videos[0].title, "a2");
    }

    #[test]
    fn sort_groups_title_mode_uses_group_title() {
        let mut groups = group_videos(vec![video("x", "合集B", 100), video("y", "合集A", 200)]);
        sort_groups(&mut groups, SortMode::TitleAsc);
        assert_eq!(groups[0].key, "合集A");
    }
}
