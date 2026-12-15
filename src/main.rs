use bilibili_exporter::export_view::{ExportView, SettingsGlobal};
use bilibili_exporter::settings;
use gpui_kit::assets::AllAssets;
use gpui_kit::*;

fn main() {
    tracing_subscriber::fmt::init();

    gpui_kit::application().with_assets(AllAssets).run(|cx| {
        gpui_kit::init(cx);

        // Dialog backdrops: darken the app behind every overlay (gpui has no
        // backdrop blur, so a translucent gray is the equivalent).
        gpui_kit::component::Theme::update(cx, |theme| {
            theme.overlay = gpui_kit::hsla(0., 0., 0., 0.45);
        });

        let config = settings::load();
        tracing::info!("settings: {:?}", config);
        cx.set_global(SettingsGlobal(config));

        let bounds = Bounds {
            origin: Point::default(),
            size: size(px(1000.0), px(720.0)),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Bilibili Exporter".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(|_| ExportView::default()))
            .expect("failed to open window");

        cx.activate(true);
    });
}
