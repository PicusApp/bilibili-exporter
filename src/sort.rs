use crate::types::VideoInfo;

/// How the video cards are ordered. Newest first by default.
///
/// Pure sorting logic lives here (UI-free so tests compile without pulling
/// gpui's heavyweight derives into the test harness); the gpui action
/// plumbing stays in `export_view`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortMode {
    #[default]
    LatestFirst,
    OldestFirst,
    TitleAsc,
    TitleDesc,
}

impl SortMode {
    /// Toolbar label shown for the current mode.
    pub fn label(self) -> &'static str {
        match self {
            SortMode::LatestFirst => "最新优先",
            SortMode::OldestFirst => "最早优先",
            SortMode::TitleAsc => "标题 A → Z",
            SortMode::TitleDesc => "标题 Z → A",
        }
    }

    /// All modes in menu order.
    pub const ALL: [SortMode; 4] = [
        SortMode::LatestFirst,
        SortMode::OldestFirst,
        SortMode::TitleAsc,
        SortMode::TitleDesc,
    ];

    /// Sort the list in place according to this mode. Time-based modes key on
    /// the scanner-resolved `cached_at` (completion/create time, dir mtime
    /// fallback); ties break on title so the order is stable.
    pub fn apply(self, videos: &mut [VideoInfo]) {
        match self {
            SortMode::LatestFirst => videos.sort_by(|a, b| {
                b.cached_at
                    .cmp(&a.cached_at)
                    .then_with(|| a.title.cmp(&b.title))
            }),
            SortMode::OldestFirst => videos.sort_by(|a, b| {
                a.cached_at
                    .cmp(&b.cached_at)
                    .then_with(|| a.title.cmp(&b.title))
            }),
            SortMode::TitleAsc => videos.sort_by(|a, b| a.title.cmp(&b.title)),
            SortMode::TitleDesc => videos.sort_by(|a, b| b.title.cmp(&a.title)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(title: &str, cached_at: i64) -> VideoInfo {
        VideoInfo {
            title: title.to_string(),
            cached_at,
            ..Default::default()
        }
    }

    fn titles(videos: &[VideoInfo]) -> Vec<&str> {
        videos.iter().map(|v| v.title.as_str()).collect()
    }

    #[test]
    fn latest_first_sorts_by_cached_at_desc() {
        let mut videos = vec![video("old", 100), video("new", 300), video("mid", 200)];
        SortMode::LatestFirst.apply(&mut videos);
        assert_eq!(titles(&videos), vec!["new", "mid", "old"]);
    }

    #[test]
    fn oldest_first_sorts_by_cached_at_asc() {
        let mut videos = vec![video("old", 100), video("new", 300), video("mid", 200)];
        SortMode::OldestFirst.apply(&mut videos);
        assert_eq!(titles(&videos), vec!["old", "mid", "new"]);
    }

    #[test]
    fn equal_times_fall_back_to_title() {
        let mut videos = vec![video("b", 100), video("a", 100)];
        SortMode::LatestFirst.apply(&mut videos);
        assert_eq!(titles(&videos), vec!["a", "b"]);
        SortMode::OldestFirst.apply(&mut videos);
        assert_eq!(titles(&videos), vec!["a", "b"]);
    }

    #[test]
    fn title_modes_sort_alphabetically() {
        let mut videos = vec![video("中", 1), video("abc", 2), video("B", 3)];
        SortMode::TitleAsc.apply(&mut videos);
        assert_eq!(titles(&videos), vec!["B", "abc", "中"]);
        SortMode::TitleDesc.apply(&mut videos);
        assert_eq!(titles(&videos), vec!["中", "abc", "B"]);
    }

    #[test]
    fn default_mode_is_latest_first() {
        assert_eq!(SortMode::default(), SortMode::LatestFirst);
    }
}
