mod app;
mod assets;
mod text_input;
mod theme;

use app::TarbinApp;
use assets::{register_fonts, TarbinAssets};
use gpui::{
    px, size, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions,
};

fn main() {
    gpui_platform::application()
        .with_assets(TarbinAssets)
        .run(|cx| {
            register_fonts(cx);

            let bounds = Bounds::centered(None, size(px(940.0), px(620.0)), cx);
            let window_task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Tarbin".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    window_decorations: Some(WindowDecorations::Client),
                    app_id: Some("tarbin".to_string()),
                    ..Default::default()
                },
                |window, cx| {
                    window.activate_window();
                    cx.new(TarbinApp::new)
                },
            );

            cx.spawn(async move |_cx| {
                if let Err(err) = window_task.await {
                    eprintln!("tarbin-gui: failed to open window: {err:?}");
                    std::process::exit(1);
                }
            })
            .detach();
        });
}
