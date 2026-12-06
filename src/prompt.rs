//! Message boxes: GPUI has no native dialogs
//! on Linux, so they are drawn over the content of the window: an icon by
//! the level, the text and the buttons. Enter presses the first button,
//! Escape the cancel (or the last) one. With client-side decorations the
//! title bar and the transparent frame margins stay uncovered.

use gpui::{
    App, Context, Corners, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    PromptButton, PromptHandle, PromptLevel, PromptResponse, Render, RenderablePromptHandle,
    SharedString, Window, div, prelude::*, px, rgb,
};

use crate::{chrome, theme, widgets};

/// The prompt builder for `App::set_prompt_builder`.
pub fn build(
    level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let view = cx.new(|cx| MessageBox {
        level,
        message: message.into(),
        detail: detail.map(|d| d.to_string().into()),
        actions: actions.to_vec(),
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

struct MessageBox {
    level: PromptLevel,
    message: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for MessageBox {}

impl Focusable for MessageBox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MessageBox {
    fn cancel_index(&self) -> usize {
        self.actions
            .iter()
            .position(PromptButton::is_cancel)
            .unwrap_or(self.actions.len().saturating_sub(1))
    }

    /// Answers with button `ix`. GPUI takes the prompt away without a new
    /// frame when no element had the focus before it (Enter or Escape would
    /// leave the message on the screen until the next pointer event), so
    /// the window is redrawn here.
    fn respond(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(PromptResponse(ix));
        window.refresh();
    }
}

/// The level symbol: "i" in blue, "!" in amber, "×" in red.
fn icon(level: PromptLevel) -> impl IntoElement {
    let (symbol, color) = match level {
        PromptLevel::Info => ("i", rgb(0x1c71d8)),
        PromptLevel::Warning => ("!", rgb(0xe5a50a)),
        PromptLevel::Critical => ("×", rgb(0xc01c28)),
    };
    div()
        .flex_none()
        .size(px(32.))
        .rounded_full()
        .bg(color)
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(0xffffff))
        .text_size(px(20.))
        .font_weight(FontWeight::BOLD)
        .child(symbol)
}

/// Lines of a message: one element per line, empty lines keep their height.
fn lines(text: &SharedString) -> impl Iterator<Item = gpui::Div> + '_ {
    text.split('\n').map(|line| {
        let line = line.trim_end_matches('\r').to_string();
        div().min_h(px(theme::TEXT + 4.)).child(line)
    })
}

impl Render for MessageBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut insets = chrome::content_insets(window);
        let mut radii = chrome::inner_radii(window);
        if chrome::client_side(window) {
            // The title bar stays usable (the window can be moved).
            insets.top += px(chrome::TITLE_H);
            radii = Corners {
                top_left: px(0.),
                top_right: px(0.),
                ..radii
            };
        }
        let buttons = self.actions.iter().enumerate().map(|(ix, action)| {
            div().min_w(px(80.)).child(
                widgets::button(("prompt-button", ix), action.label().clone(), true, ix == 0)
                    .h(px(32.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.respond(ix, window, cx);
                        cx.stop_propagation();
                    })),
            )
        });
        let panel = div()
            .id("prompt")
            .occlude()
            .min_w(px(300.))
            .max_w(px(520.))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(theme::face())
            .border_1()
            .border_color(theme::border())
            .rounded(px(6.))
            .shadow_lg()
            .text_size(px(theme::TEXT))
            .text_color(theme::text())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .child(icon(self.level))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .pt(px(6.))
                            .children(lines(&self.message))
                            .children(self.detail.as_ref().map(|d| {
                                div()
                                    .pt_2()
                                    .text_size(px(theme::SMALL))
                                    .flex()
                                    .flex_col()
                                    .children(lines(d))
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_center()
                    .gap_2()
                    .children(buttons),
            );
        // The root has no hitbox: what it leaves uncovered stays usable.
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "enter" | "space" if !this.actions.is_empty() => this.respond(0, window, cx),
                    "escape" if !this.actions.is_empty() => {
                        this.respond(this.cancel_index(), window, cx)
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("prompt-backdrop")
                    .absolute()
                    .top(insets.top)
                    .left(insets.left)
                    .right(insets.right)
                    .bottom(insets.bottom)
                    .rounded_tl(radii.top_left)
                    .rounded_tr(radii.top_right)
                    .rounded_bl(radii.bottom_left)
                    .rounded_br(radii.bottom_right)
                    .occlude()
                    .cursor_default()
                    .bg(gpui::hsla(0., 0., 0., 0.25))
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .child(panel),
            )
    }
}
