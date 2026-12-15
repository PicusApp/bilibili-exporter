use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants, DropdownButton};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable, Sizable as _, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::exporter;
use crate::groups::VideoGroup;
use crate::scanner;
use crate::settings::{self, AppConfig};
use crate::sort::SortMode;
use crate::types::VideoInfo;

/// Size of a video's cached streams in megabytes.
fn video_size_mb(video: Option<&VideoInfo>) -> f64 {
    video
        .map(|v| v.total_size as f64 / 1024.0 / 1024.0)
        .unwrap_or(0.0)
}

gpui_kit::actions!(
    bilibili_exporter,
    [SortLatest, SortOldest, SortTitleAsc, SortTitleDesc]
);

impl SortMode {
    /// The menu-item action carrying this mode (required by PopupMenu items;
    /// the action is dispatched on click and handled by the view's
    /// `on_action` registrations below).
    fn action(self) -> Box<dyn Action> {
        match self {
            SortMode::LatestFirst => Box::new(SortLatest),
            SortMode::OldestFirst => Box::new(SortOldest),
            SortMode::TitleAsc => Box::new(SortTitleAsc),
            SortMode::TitleDesc => Box::new(SortTitleDesc),
        }
    }
}

/// Global holder for the current settings, updated when the settings dialog saves.
pub struct SettingsGlobal(pub AppConfig);

impl Global for SettingsGlobal {}

#[derive(Clone, PartialEq, Eq)]
enum CardState {
    Idle,
    Running,
    Success,
    Failed(String),
}

/// Main screen: scan toolbar + card grid. Multi-part videos stack into one
/// group card per 视频组; settings live in a dialog opened from the toolbar.
#[derive(Default)]
pub struct ExportView {
    videos: Vec<VideoInfo>,
    scan_loading: bool,
    export_running: bool,
    card_states: HashMap<String, CardState>,
    /// Main grid selection (toolbar「导出选中」).
    selected: HashSet<String>,
    /// The group-details dialog's own selection, scoped to that dialog only.
    dialog_selected: HashSet<String>,
    auto_scan_done: bool,
    sort_mode: SortMode,
}

impl ExportView {
    /// Create a view pre-seeded with videos (skipping the auto scan); used by
    /// headless UI tests.
    pub fn with_videos(videos: Vec<VideoInfo>) -> Self {
        Self {
            videos,
            auto_scan_done: true, // suppress the startup scan
            ..Default::default()
        }
    }

    /// Scan once on startup; triggered from the first render (the only place
    /// with both `Window` and `Context`).
    fn auto_scan_once(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto_scan_done {
            return;
        }
        self.auto_scan_done = true;
        self.scan(window, cx);
    }

    fn scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scan_loading {
            return;
        }
        let download_path = cx.global::<SettingsGlobal>().0.download_path.clone();

        self.scan_loading = true;
        self.videos.clear();
        self.card_states.clear();
        self.selected.clear();
        cx.notify();
        // Match the old app, which dismissed previous toasts before announcing a scan.
        window.clear_notifications(cx);
        window.push_notification("开始扫描", cx);

        let scan_task = cx
            .background_executor()
            .spawn(async move { scanner::scan(Path::new(&download_path)) });
        cx.spawn_in(window, async move |this, cx| {
            let (infos, errors) = scan_task.await;
            this.update_in(cx, |view, window, cx| {
                for err in errors {
                    window.push_notification(Notification::error(err), cx);
                }
                view.videos = infos;
                view.scan_loading = false;
                window.push_notification("扫描完成", cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn export_one(&mut self, video: VideoInfo, window: &mut Window, cx: &mut Context<Self>) {
        let key = video.card_key();
        self.card_states.insert(key.clone(), CardState::Running);
        cx.notify();

        let config = cx.global::<SettingsGlobal>().0.clone();
        let title = video.display_title();
        let dst = exporter::build_dst(&video, Path::new(&config.export_path));
        let src = PathBuf::from(&video.video_path);

        let export_task = cx
            .background_executor()
            .spawn(async move { exporter::export(&src, &dst) });
        cx.spawn_in(window, async move |this, cx| {
            let result = export_task.await;
            this.update_in(cx, |view, window, cx| {
                Self::apply_export_result(view, &key, &title, result, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Export the currently selected videos sequentially, then clear the
    /// selection. This is the main grid's batch export.
    fn export_selected(&mut self, cx: &mut Context<Self>) {
        let selected: Vec<VideoInfo> = self
            .videos
            .iter()
            .filter(|v| self.selected.contains(&v.card_key()))
            .cloned()
            .collect();
        if selected.is_empty() {
            return;
        }
        self.selected.clear();
        self.export_videos(selected, cx);
    }

    /// Export the videos picked inside the group-details dialog. This is a
    /// dialog-local batch: it reads/writes `dialog_selected` only and never
    /// touches the main grid's selection. Returns the number queued.
    fn export_dialog_selection(&mut self, cx: &mut Context<Self>) -> usize {
        let videos: Vec<VideoInfo> = self
            .videos
            .iter()
            .filter(|v| self.dialog_selected.contains(&v.card_key()) && v.is_completed())
            .cloned()
            .collect();
        let count = videos.len();
        if count > 0 {
            self.dialog_selected.clear();
            self.export_videos(videos, cx);
        }
        count
    }

    /// Sequentially export a batch of videos, updating per-card states and
    /// toasts along the way. Spawns on the app context (never re-entering a
    /// window update from inside an event handler).
    fn export_videos(&mut self, videos: Vec<VideoInfo>, cx: &mut Context<Self>) {
        if self.export_running || videos.is_empty() {
            return;
        }
        self.export_running = true;
        cx.notify();

        let config = cx.global::<SettingsGlobal>().0.clone();
        let count = videos.len();

        cx.spawn(async move |this, cx| {
            // Sequential exports, matching the old "export all" loop.
            for video in videos {
                let key = video.card_key();
                let title = video.display_title();
                let dst = exporter::build_dst(&video, Path::new(&config.export_path));
                let src = PathBuf::from(&video.video_path);

                this.update_in(cx, |view, _window, cx| {
                    view.card_states.insert(key.clone(), CardState::Running);
                    cx.notify();
                })
                .ok();

                let result = cx
                    .background_executor()
                    .spawn(async move { exporter::export(&src, &dst) })
                    .await;

                this.update_in(cx, |view, window, cx| {
                    Self::apply_export_result(view, &key, &title, result, window, cx);
                })
                .ok();
            }
            this.update_in(cx, |view, window, cx| {
                view.export_running = false;
                window.push_notification(format!("批量导出完成，共 {count} 个"), cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn apply_export_result(
        view: &mut ExportView,
        key: &str,
        title: &str,
        result: anyhow::Result<String>,
        window: &mut Window,
        cx: &mut Context<ExportView>,
    ) {
        match result {
            Ok(_) => {
                view.card_states.insert(key.to_string(), CardState::Success);
                window.push_notification(format!("{title} 导出成功"), cx);
            }
            Err(err) => {
                view.card_states
                    .insert(key.to_string(), CardState::Failed(err.to_string()));
                window.push_notification(Notification::error(err.to_string()), cx);
            }
        }
        cx.notify();
    }

    fn open_settings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = cx.global::<SettingsGlobal>().0.clone();
        let download_path =
            cx.new(|cx| InputState::new(window, cx).default_value(config.download_path.clone()));
        let export_path =
            cx.new(|cx| InputState::new(window, cx).default_value(config.export_path.clone()));

        window.open_dialog(cx, move |dialog, _window, _cx| {
            dialog
                .title("设置")
                .child(
                    v_flex()
                        .gap_2()
                        .py_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(130.))
                                        .flex_shrink_0()
                                        .text_right()
                                        .child("Bilibili 下载路径"),
                                )
                                .child(Input::new(&download_path).w(px(380.))),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(130.))
                                        .flex_shrink_0()
                                        .text_right()
                                        .child("导出路径"),
                                )
                                .child(Input::new(&export_path).w(px(380.))),
                        ),
                )
                .footer({
                    let save_button = Button::new("settings-save")
                        .primary()
                        .icon(IconName::Save)
                        .label("保存")
                        .on_click({
                            let download_path = download_path.clone();
                            let export_path = export_path.clone();
                            move |_, window, cx| {
                                let config = AppConfig {
                                    download_path: download_path.read(cx).value().to_string(),
                                    export_path: export_path.read(cx).value().to_string(),
                                };
                                cx.set_global(SettingsGlobal(config.clone()));
                                match settings::save(&config) {
                                    Ok(()) => window.push_notification("设置保存成功", cx),
                                    Err(err) => window.push_notification(
                                        Notification::error(format!("设置保存失败: {err}")),
                                        cx,
                                    ),
                                }
                                window.close_dialog(cx);
                            }
                        });
                    gpui_kit::component::dialog::DialogFooter::new()
                        .child(Button::new("settings-cancel").label("取消").on_click(
                            |_, window, cx| {
                                window.close_dialog(cx);
                            },
                        ))
                        .child(save_button)
                })
        });
    }

    /// Render one stacked card: a multi-part group (click to open a details
    /// overlay) or a single-video card.
    fn render_group_card(&self, group: &VideoGroup, cx: &Context<Self>) -> AnyElement {
        let stacked = group.is_stacked();
        let keys = group.video_keys();
        let group_all_selected = keys.iter().all(|k| self.selected.contains(k));
        let group_busy = self.export_running
            || group
                .videos
                .iter()
                .any(|v| self.card_states.get(&v.card_key()) == Some(&CardState::Running));

        // Stable element ids keep image caches and loading states intact
        // across re-sorting.
        let card_id = SharedString::from(format!("video-card-{}", group.key));
        let cover_id = SharedString::from(format!("cover-{}", group.key));
        let checkbox_id = SharedString::from(format!("select-group-{}", group.key));

        let first = group.videos.first();

        let mut card = v_flex()
            .id(card_id)
            .flex_1()
            .min_w(px(360.))
            .max_w(px(640.))
            .mb(px(10.))
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .overflow_hidden();

        // Stacked cards open the details overlay when clicked.
        if stacked {
            let (key, title, videos) =
                (group.key.clone(), group.title.clone(), group.videos.clone());
            card = card
                .cursor_pointer()
                .hover(|style| style.border_color(cx.theme().primary))
                .on_click(cx.listener(move |view, _ev, window, cx| {
                    view.open_group_dialog(window, cx, &key, title.clone(), videos.clone());
                }));
        }

        card.child(
            v_flex()
                .w_full()
                .aspect_ratio(16.0 / 9.0)
                .overflow_hidden()
                .bg(cx.theme().secondary)
                // Top overlay row in normal flow (absolute-positioned
                // interactive elements inside an overflow_hidden container
                // get misregistered hitboxes, so we never place them there).
                .child(
                    h_flex()
                        .justify_between()
                        .px_2()
                        .py_2()
                        .child(
                            div()
                                .p(px(3.))
                                .rounded(px(4.))
                                .bg(hsla(0., 0., 1., 0.72))
                                .child(if stacked {
                                    Checkbox::new(checkbox_id)
                                        .checked(group_all_selected)
                                        .disabled(group_busy)
                                        .on_click(cx.listener(
                                            move |view, checked: &bool, _window, cx| {
                                                for key in &keys {
                                                    if *checked {
                                                        view.selected.insert(key.clone());
                                                    } else {
                                                        view.selected.remove(key);
                                                    }
                                                }
                                                cx.stop_propagation();
                                                cx.notify();
                                            },
                                        ))
                                        .into_any_element()
                                } else {
                                    self.render_video_checkbox(
                                        &group.videos[0],
                                        checkbox_id,
                                        group_busy,
                                        cx,
                                    )
                                    .into_any_element()
                                }),
                        )
                        .child(if stacked {
                            div()
                                .px_2()
                                .py(px(3.))
                                .rounded(px(4.))
                                .bg(hsla(0., 0., 1., 0.72))
                                .text_size(px(12.))
                                .child(format!("{}P", group.videos.len()))
                                .into_any_element()
                        } else {
                            div()
                                .p(px(3.))
                                .rounded(px(4.))
                                .bg(hsla(0., 0., 1., 0.72))
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .child(
                                            self.render_video_export_button(&group.videos[0], cx),
                                        )
                                        .child(
                                            self.render_video_delete_button(&group.videos[0], cx),
                                        ),
                                )
                                .into_any_element()
                        }),
                )
                .child(
                    div().flex_1().overflow_hidden().child(
                        img(PathBuf::from(&group.cover_path))
                            .id(cover_id)
                            .size_full()
                            // Non-16:9 covers keep their original aspect
                            // ratio, centered with no cropping.
                            .object_fit(ObjectFit::Contain)
                            .with_fallback(|| {
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child("暂无封面")
                                    .into_any_element()
                            }),
                    ),
                ),
        )
        // Fixed text band; card height stays uniform across a row.
        .child(
            v_flex()
                .h(px(124.))
                .p_3()
                .gap_2()
                .child(
                    h_flex()
                        .gap_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .overflow_hidden()
                                .child(group.title.clone()),
                        )
                        .child(self.render_video_link_button(&group.videos[0], cx)),
                )
                .child(
                    h_flex().gap_2().child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .overflow_hidden()
                            .child(format!(
                                "UP主  {}",
                                first.map(|v| v.uname.clone()).unwrap_or_default()
                            )),
                    ),
                )
                .child(
                    h_flex().gap_2().child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .overflow_hidden()
                            .child(if stacked {
                                format!("共 {} 个视频 · 点击查看详情", group.videos.len())
                            } else {
                                format!("大小  {:.1} MB", video_size_mb(first))
                            }),
                    ),
                ),
        )
        .into_any_element()
    }

    /// Details overlay for a stacked group: every video of the group with
    /// per-video selection and export.
    fn open_group_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        _key: &str,
        title: String,
        videos: Vec<VideoInfo>,
    ) {
        // The dialog keeps its own selection scope; it starts empty and never
        // touches the main grid's selection.
        self.dialog_selected.clear();
        let this = cx.entity().downgrade();
        let video_count = videos.len();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let rows_checked: Vec<bool> = videos
                .iter()
                .map(|v| {
                    this.update(cx, |view, _cx| view.dialog_selected.contains(&v.card_key()))
                        .unwrap_or(false)
                })
                .collect();
            let picked = rows_checked.iter().filter(|c| **c).count();

            dialog
                // The close button floats over the header's right edge, so
                // keep the long title clear of it.
                .title(
                    div()
                        .pr(px(48.))
                        .child(format!("{title}（{video_count} 个视频）")),
                )
                .max_w(px(720.))
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            h_flex()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(gpui_kit::hsla(0., 0., 0., 0.55))
                                        .child(format!("已勾选 {picked} / {video_count} 个")),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(gpui_kit::hsla(0., 0., 0., 0.55))
                                        .child("勾选后可批量导出，单行也可单独导出"),
                                ),
                        )
                        .child(
                            v_flex()
                                .max_h(px(430.))
                                .overflow_y_scrollbar()
                                .gap_1()
                                .children(videos.iter().enumerate().map(|(index, video)| {
                                    let key = video.card_key();
                                    let row_id = SharedString::from(format!("detail-row-{key}"));
                                    let checkbox_id =
                                        SharedString::from(format!("detail-select-{key}"));
                                    h_flex()
                                        .id(row_id)
                                        .px_2()
                                        .py_1p5()
                                        .gap_2()
                                        .rounded(px(4.))
                                        .hover(|style| style.bg(hsla(0., 0., 0.5, 0.08)))
                                        .child(
                                            Checkbox::new(checkbox_id)
                                                .checked(rows_checked[index])
                                                .on_click({
                                                    let this = this.clone();
                                                    let key = key.clone();
                                                    move |checked, _window, cx| {
                                                        this.update(cx, |view, cx| {
                                                            if *checked {
                                                                view.dialog_selected
                                                                    .insert(key.clone());
                                                            } else {
                                                                view.dialog_selected.remove(&key);
                                                            }
                                                            cx.notify();
                                                        })
                                                        .ok();
                                                    }
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(13.))
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .overflow_hidden()
                                                .child(video.display_title()),
                                        )
                                        .child({
                                            let this = this.clone();
                                            let video = video.clone();
                                            Button::new(SharedString::from(format!(
                                                "detail-export-{key}"
                                            )))
                                            .xsmall()
                                            .icon(IconName::Download)
                                            .tooltip("导出为 mp4")
                                            .disabled(
                                                !video.is_completed()
                                                    || this
                                                        .update(cx, |view, _cx| {
                                                            view.export_running
                                                                || view
                                                                    .card_states
                                                                    .get(&video.card_key())
                                                                    == Some(&CardState::Running)
                                                        })
                                                        .unwrap_or(true),
                                            )
                                            .on_click(move |_ev, _window, cx| {
                                                this.update_in(cx, |view, window, cx| {
                                                    view.export_one(video.clone(), window, cx);
                                                })
                                                .ok();
                                            })
                                        })
                                })),
                        ),
                )
                .footer({
                    let this = this.clone();
                    let delete_this = this.clone();
                    let delete_videos = videos.clone();
                    gpui_kit::component::dialog::DialogFooter::new()
                        .child(
                            Button::new("detail-delete-selected")
                                .danger()
                                .icon(IconName::Trash)
                                .label("删除选中")
                                .on_click(move |_ev, window, cx| {
                                    let picked: Vec<VideoInfo> = delete_this
                                        .update(cx, |view, _cx| {
                                            delete_videos
                                                .iter()
                                                .filter(|v| {
                                                    view.dialog_selected.contains(&v.card_key())
                                                })
                                                .cloned()
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    if picked.is_empty() {
                                        return;
                                    }
                                    // Close the details dialog first: a nested
                                    // confirm would render underneath it.
                                    window.close_dialog(cx);
                                    let ok_this = delete_this.clone();
                                    let ok_videos = picked.clone();
                                    let count = ok_videos.len();
                                    window.open_dialog(cx, move |dialog, _window, _cx| {
                                        dialog
                                            .title("确认删除")
                                            .child(div().max_w(px(420.)).child(format!(
                                                "将删除 {count} 个视频的缓存目录，此操作不可恢复。"
                                            )))
                                            .footer(
                                                gpui_kit::component::dialog::DialogFooter::new()
                                                    .child(
                                                        Button::new("confirm-delete-cancel")
                                                            .label("取消")
                                                            .on_click(|_, window, cx| {
                                                                window.close_dialog(cx);
                                                            }),
                                                    )
                                                    .child(
                                                        Button::new("confirm-delete-ok")
                                                            .danger()
                                                            .icon(IconName::Trash)
                                                            .label("删除")
                                                            .on_click({
                                                                let ok_this = ok_this.clone();
                                                                let ok_videos = ok_videos.clone();
                                                                move |_ev, window, cx| {
                                                                    ok_this
                                                                        .update_in(
                                                                            cx,
                                                                            |view, window, cx| {
                                                                                view.delete_videos(
                                                                                    &ok_videos,
                                                                                    window, cx,
                                                                                );
                                                                            },
                                                                        )
                                                                        .ok();
                                                                    window.close_dialog(cx);
                                                                }
                                                            }),
                                                    ),
                                            )
                                    });
                                }),
                        )
                        .child(
                            Button::new("detail-export-selected")
                                .primary()
                                .icon(IconName::Download)
                                .label("导出选中")
                                .on_click(move |_ev, window, cx| {
                                    let count = this
                                        .update(cx, |view, cx| view.export_dialog_selection(cx))
                                        .unwrap_or(0);
                                    if count > 0 {
                                        window.close_dialog(cx);
                                    }
                                }),
                        )
                })
        });
    }

    /// Small button opening the video's bilibili page (bvid/av) in the
    /// system browser. Hidden when the entry has no usable id.
    fn render_video_link_button(&self, video: &VideoInfo, _cx: &Context<Self>) -> impl IntoElement {
        let url = video.web_url();
        if url.is_empty() {
            return div().into_any_element();
        }
        Button::new(SharedString::from(format!("link-{}", video.card_key())))
            .xsmall()
            .ghost()
            .icon(IconName::ExternalLink)
            .tooltip("打开原视频页面")
            .on_click(move |_ev, _window, cx| {
                cx.stop_propagation();
                cx.open_url(&url);
            })
            .into_any_element()
    }

    /// Icon-only delete button for one video (single cards), with a confirm
    /// dialog before the cache directory is removed.
    fn render_video_delete_button(&self, video: &VideoInfo, cx: &Context<Self>) -> Button {
        let video = video.clone();
        Button::new(SharedString::from(format!("delete-{}", video.card_key())))
            .xsmall()
            .ghost()
            .icon(IconName::Trash)
            .tooltip("删除缓存视频")
            .on_click(cx.listener(move |view, _ev, window, cx| {
                tracing::info!("删除按钮点击: {}", video.card_key());
                view.confirm_delete(vec![video.clone()], window, cx);
            }))
    }

    /// Ask for confirmation, then delete the given videos' cache directories.
    /// Uses a plain dialog with direct on_click handlers (AlertDialog's OK
    /// routes through action dispatch, which can silently miss here).
    fn confirm_delete(&self, videos: Vec<VideoInfo>, window: &mut Window, cx: &mut Context<Self>) {
        tracing::info!("确认弹窗打开: {} 个视频", videos.len());
        let this = cx.entity().downgrade();
        let count = videos.len();
        let ok_videos = videos.clone();
        window.open_dialog(cx, move |dialog, _window, _cx| {
            dialog
                .title("确认删除")
                .child(div().max_w(px(420.)).child(format!(
                    "将删除 {count} 个视频的缓存目录，导出过的文件不受影响。此操作不可恢复。"
                )))
                .footer({
                    let this = this.clone();
                    let ok_videos = ok_videos.clone();
                    gpui_kit::component::dialog::DialogFooter::new()
                        .child(Button::new("confirm-delete-cancel").label("取消").on_click(
                            |_, window, cx| {
                                window.close_dialog(cx);
                            },
                        ))
                        .child(
                            Button::new("confirm-delete-ok")
                                .danger()
                                .icon(IconName::Trash)
                                .label("删除")
                                .on_click({
                                    let this = this.clone();
                                    let ok_videos = ok_videos.clone();
                                    move |_ev, window, cx| {
                                        tracing::info!("确认弹窗删除按钮点击");
                                        // Delete in the App context (no window
                                        // needed), then toast via the window.
                                        let result = this.update(cx, |view, cx| {
                                            view.delete_videos_core(&ok_videos, cx)
                                        });
                                        match result {
                                            Ok((deleted, errors)) => {
                                                tracing::info!(
                                                    "删除执行完成: {deleted} 个, {} 个失败",
                                                    errors.len()
                                                );
                                                for err in errors {
                                                    window.push_notification(
                                                        Notification::error(err),
                                                        cx,
                                                    );
                                                }
                                                if deleted > 0 {
                                                    window.push_notification(
                                                        format!("已删除 {deleted} 个视频"),
                                                        cx,
                                                    );
                                                }
                                            }
                                            Err(err) => {
                                                tracing::error!("view update 失败: {err:#}");
                                                window.push_notification(
                                                    Notification::error(format!(
                                                        "删除执行失败: {err}"
                                                    )),
                                                    cx,
                                                );
                                            }
                                        }
                                        window.close_dialog(cx);
                                    }
                                }),
                        )
                })
        });
    }

    /// Delete the cache directories of the given videos and drop them from
    /// every view state. Partial failures are reported per video.
    /// Delete the given videos from disk and every view state. Returns the
    /// number deleted plus per-video error messages (for the caller to toast —
    /// this method has no `Window`).
    fn delete_videos_core(
        &mut self,
        videos: &[VideoInfo],
        cx: &mut Context<Self>,
    ) -> (usize, Vec<String>) {
        tracing::info!("开始删除 {} 个视频", videos.len());
        let mut deleted = 0;
        let mut errors = Vec::new();
        for video in videos {
            match exporter::delete_video(video) {
                Ok(_) => {
                    tracing::info!("删除成功: {}", video.video_path);
                    let key = video.card_key();
                    self.videos.retain(|v| v.card_key() != key);
                    self.selected.remove(&key);
                    self.dialog_selected.remove(&key);
                    self.card_states.remove(&key);
                    deleted += 1;
                }
                Err(err) => errors.push(format!("删除失败 {}: {err}", video.display_title())),
            }
        }
        cx.notify();
        (deleted, errors)
    }

    fn delete_videos(&mut self, videos: &[VideoInfo], window: &mut Window, cx: &mut Context<Self>) {
        let (deleted, errors) = self.delete_videos_core(videos, cx);
        for err in errors {
            window.push_notification(Notification::error(err), cx);
        }
        if deleted > 0 {
            window.push_notification(format!("已删除 {deleted} 个视频"), cx);
            cx.notify();
        }
    }

    /// Checkbox for one video (single cards and expanded P rows).
    fn render_video_checkbox(
        &self,
        video: &VideoInfo,
        id: SharedString,
        busy: bool,
        cx: &Context<Self>,
    ) -> Checkbox {
        let key = video.card_key();
        Checkbox::new(id)
            .checked(self.selected.contains(&key))
            .disabled(busy)
            .on_click(cx.listener(move |view, checked: &bool, _window, cx| {
                if *checked {
                    view.selected.insert(key.clone());
                } else {
                    view.selected.remove(&key);
                }
                cx.notify();
            }))
    }

    /// Icon-only export button for one video, with hover tooltip.
    fn render_video_export_button(&self, video: &VideoInfo, cx: &Context<Self>) -> Button {
        let key = video.card_key();
        let state = self
            .card_states
            .get(&key)
            .cloned()
            .unwrap_or(CardState::Idle);
        let enabled = video.is_completed() && state != CardState::Running && !self.export_running;
        Button::new(SharedString::from(format!("export-{key}")))
            .xsmall()
            .icon(IconName::Download)
            .tooltip("导出为 mp4")
            .loading(state == CardState::Running)
            .disabled(!enabled)
            .on_click(cx.listener(move |view, _ev, window, cx| {
                let Some(video) = view.videos.iter().find(|v| v.card_key() == key).cloned() else {
                    return;
                };
                view.export_one(video, window, cx);
            }))
    }

    /// Toolbar dropdown for picking the card sort order. Menu items dispatch
    /// the corresponding sort action, handled by the root's on_action below.
    fn render_sort_dropdown(&self) -> impl IntoElement {
        let current = self.sort_mode;
        DropdownButton::new("sort-dropdown")
            .button(
                Button::new("sort-label")
                    .icon(IconName::ArrowDownWideNarrow)
                    .label(current.label()),
            )
            .dropdown_menu(move |menu: PopupMenu, _window, _cx| {
                let mut menu = menu;
                for mode in SortMode::ALL {
                    menu = menu.menu_with_check(mode.label(), mode == current, mode.action());
                }
                menu
            })
    }

    fn set_sort(&mut self, mode: SortMode, cx: &mut Context<Self>) {
        if self.sort_mode != mode {
            self.sort_mode = mode;
            cx.notify();
        }
    }

    /// Whether every cached video (if any) is currently selected.
    fn all_selected(&self) -> bool {
        !self.videos.is_empty() && self.selected.len() == self.videos.len()
    }
}

impl Render for ExportView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.auto_scan_once(window, cx);

        let mut sorted = self.videos.clone();
        self.sort_mode.apply(&mut sorted);
        let mut groups = crate::groups::group_videos(sorted);
        crate::groups::sort_groups(&mut groups, self.sort_mode);
        let cards: Vec<AnyElement> = groups
            .iter()
            .map(|group| self.render_group_card(group, cx))
            .collect();

        v_flex()
            .size_full()
            .font_family("Microsoft YaHei")
            .on_action(cx.listener(|view, _action: &SortLatest, _window, cx| {
                view.set_sort(SortMode::LatestFirst, cx);
            }))
            .on_action(cx.listener(|view, _action: &SortOldest, _window, cx| {
                view.set_sort(SortMode::OldestFirst, cx);
            }))
            .on_action(cx.listener(|view, _action: &SortTitleAsc, _window, cx| {
                view.set_sort(SortMode::TitleAsc, cx);
            }))
            .on_action(cx.listener(|view, _action: &SortTitleDesc, _window, cx| {
                view.set_sort(SortMode::TitleDesc, cx);
            }))
            .child(
                h_flex()
                    .p(px(10.))
                    .gap_2()
                    .child(
                        Button::new("export-selected")
                            .primary()
                            .icon(IconName::Download)
                            .label(format!("导出选中 ({})", self.selected.len()))
                            .loading(self.export_running)
                            .disabled(self.scan_loading || self.selected.is_empty())
                            .on_click(cx.listener(|view, _ev, _window, cx| {
                                view.export_selected(cx);
                            })),
                    )
                    .child(self.render_sort_dropdown())
                    .child(
                        Checkbox::new("select-all")
                            .checked(self.all_selected())
                            .disabled(self.scan_loading || self.videos.is_empty())
                            .on_click(cx.listener(|view, checked: &bool, _window, cx| {
                                if *checked {
                                    view.selected =
                                        view.videos.iter().map(|v| v.card_key()).collect();
                                } else {
                                    view.selected.clear();
                                }
                                cx.notify();
                            })),
                    )
                    .child(div().child("全选").text_color(cx.theme().muted_foreground))
                    .child(div().flex_1())
                    .child(
                        Button::new("rescan")
                            .icon(IconName::RefreshCw)
                            .label("重新扫描")
                            .loading(self.scan_loading)
                            .on_click(cx.listener(|view, _ev, window, cx| {
                                view.scan(window, cx);
                            })),
                    )
                    .child(
                        Button::new("open-settings")
                            .icon(IconName::Settings)
                            .label("设置")
                            .on_click(cx.listener(|view, _ev, window, cx| {
                                view.open_settings_dialog(window, cx);
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("video-grid")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_start()
                            .gap_x(px(10.))
                            // Right padding keeps cards clear of the overlay
                            // scrollbar (it ignores content padding).
                            .pl(px(10.))
                            .pr(px(20.))
                            .children(if cards.is_empty() {
                                vec![
                                    div()
                                        .w_full()
                                        .pt(px(120.))
                                        .flex()
                                        .justify_center()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(if self.scan_loading {
                                            "扫描中...".to_string()
                                        } else {
                                            "暂无视频，点击「重新扫描」".to_string()
                                        })
                                        .into_any_element(),
                                ]
                            } else {
                                cards
                            }),
                    ),
            )
    }
}
