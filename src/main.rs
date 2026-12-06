//! CC Flash Programmer for Linux: a GPUI interface programming the chips
//! through the embedded cc-tool (CC Debugger, SmartRF04EB/05EB).

#![allow(clippy::type_complexity, clippy::too_many_arguments)]

mod app;
mod chrome;
mod file_dialog;
mod i18n;
mod prompt;
mod settings;
mod text_input;
mod theme;
mod udev;
mod view;
mod widgets;
mod worker;

use std::sync::OnceLock;

use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gpui_platform::application;

static FONT: OnceLock<String> = OnceLock::new();

/// The interface font of the desktop (`Ubuntu Sans` on Ubuntu), or the one
/// named by `CC_FLASH_FONT`.
pub fn font_family() -> String {
    FONT.get_or_init(|| {
        std::env::var("CC_FLASH_FONT")
            .ok()
            .filter(|f| !f.is_empty())
            .or_else(theme::desktop_font)
            .unwrap_or_else(|| theme::FONT.to_string())
    })
    .clone()
}

fn main() {
    // The cc-tool log of all USB traffic (like `cc-tool --log`).
    if let Some(path) = std::env::var_os("CC_FLASH_LOG") {
        let _ = cc_tool::log::init_log(std::path::Path::new(&path), "cc-flash-prog");
    }
    application().run(|cx: &mut App| {
        text_input::bind_keys(cx);
        cx.set_prompt_builder(prompt::build);
        theme::read_accent();
        // The fixed dialog plus the title bar and the shadow of
        // client-side decorations (GNOME); with server-side decorations the
        // window shrinks to the dialog at the first frame.
        let content = size(
            px(view::WIDTH + 2. * 10. + 2.),
            px(view::HEIGHT + chrome::TITLE_H + 2. * 10. + 2.),
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, content, cx))),
            titlebar: Some(TitlebarOptions {
                title: Some(view::TITLE.into()),
                ..Default::default()
            }),
            is_resizable: false,
            is_minimizable: true,
            app_id: Some("cc-flash-prog".into()),
            window_decorations: Some(gpui::WindowDecorations::Server),
            ..Default::default()
        };
        let _ = app::saved_size;
        cx.open_window(options, |window, cx| {
            cx.new(|cx| app::Prog::new(window, cx))
        })
        .expect("failed to open the window");
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.activate(true);
    });
}
