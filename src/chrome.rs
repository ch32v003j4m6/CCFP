//! The window frame on Wayland. When the compositor leaves the decorations
//! to the application (GNOME's Mutter has no server-side decorations), the
//! window draws its own: a title bar with the title and the minimize,
//! maximize/restore and close buttons, a border with rounded corners and a
//! shadow, moving by the title bar and resizing by the edges (the approach of
//! Zed's `client_side_decorations`). With server-side decorations (KDE,
//! wlroots compositors) the compositor draws the frame and nothing is added.

use std::rc::Rc;

use gpui::{
    App, Bounds, Corners, CursorStyle, Decorations, Div, HitboxBehavior, Hsla, MouseButton,
    PathBuilder, Pixels, Point, ResizeEdge, SharedString, Size, Stateful, Tiling, Window,
    WindowButton, WindowButtonLayout, canvas, div, point, prelude::*, px, size, transparent_black,
};

use crate::theme;

/// Corner radius of the window.
pub const ROUNDING: Pixels = px(10.0);
/// Transparent margin around the window for the shadow and the resize handles.
pub const SHADOW: Pixels = px(10.0);
/// Width of the window border.
pub const BORDER: Pixels = px(1.0);
/// Height of the title bar.
pub const TITLE_H: f32 = 36.0;

/// Whether the application draws the frame.
pub fn client_side(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// Corner radii of the frame: rounded where the window is not tiled.
pub fn radii(window: &Window) -> Corners<Pixels> {
    match window.window_decorations() {
        Decorations::Server => Corners::default(),
        Decorations::Client { tiling } => {
            let round = |on: bool| if on { ROUNDING } else { px(0.0) };
            Corners {
                top_left: round(!tiling.top && !tiling.left),
                top_right: round(!tiling.top && !tiling.right),
                bottom_left: round(!tiling.bottom && !tiling.left),
                bottom_right: round(!tiling.bottom && !tiling.right),
            }
        }
    }
}

/// Inner radii (inside the border) for the content of the frame.
pub fn inner_radii(window: &Window) -> Corners<Pixels> {
    let r = radii(window);
    let inner = |v: Pixels| if v > px(0.0) { v - BORDER } else { v };
    Corners {
        top_left: inner(r.top_left),
        top_right: inner(r.top_right),
        bottom_left: inner(r.bottom_left),
        bottom_right: inner(r.bottom_right),
    }
}

/// The transparent margins plus the border on each side: where the content
/// of the window starts. Zero with server-side decorations.
pub fn content_insets(window: &Window) -> gpui::Edges<Pixels> {
    match window.window_decorations() {
        Decorations::Server => gpui::Edges::default(),
        Decorations::Client { tiling } => {
            let side = |tiled: bool| if tiled { px(0.0) } else { SHADOW + BORDER };
            gpui::Edges {
                top: side(tiling.top),
                right: side(tiling.right),
                bottom: side(tiling.bottom),
                left: side(tiling.left),
            }
        }
    }
}

/// Wraps the content of the window: inset, shadow, border, rounded corners
/// and resize handles when the decorations are client-side.
pub fn decorate(element: impl IntoElement, window: &mut Window) -> Stateful<Div> {
    let decorations = window.window_decorations();
    let resizable = window.is_resizable();
    let tiling = match decorations {
        Decorations::Server => Tiling::default(),
        Decorations::Client { tiling } => tiling,
    };
    let radii = radii(window);
    match decorations {
        Decorations::Client { .. } => {
            window.set_client_inset(SHADOW);
            window.set_client_corner_radii(radii);
        }
        Decorations::Server => {
            window.set_client_inset(px(0.0));
            window.set_client_corner_radii(Corners::default());
        }
    }
    let frame = div()
        .cursor(CursorStyle::Arrow)
        .size_full()
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .map(|d| match decorations {
            Decorations::Server => d,
            Decorations::Client { .. } => with_radii(d, radii)
                .border_color(theme::window_border())
                .when(!tiling.top, |d| d.border_t(BORDER))
                .when(!tiling.bottom, |d| d.border_b(BORDER))
                .when(!tiling.left, |d| d.border_l(BORDER))
                .when(!tiling.right, |d| d.border_r(BORDER))
                .when(!tiling.is_tiled(), |d| {
                    d.shadow(vec![
                        gpui::BoxShadow::new(
                            px(0.),
                            px(0.),
                            Hsla {
                                h: 0.,
                                s: 0.,
                                l: 0.,
                                a: 0.35,
                            },
                        )
                        .blur_radius(SHADOW / 2.),
                    ])
                }),
        })
        .child(element);
    div()
        .id("window-backdrop")
        .bg(transparent_black())
        .size_full()
        .map(|d| match decorations {
            Decorations::Server => d,
            Decorations::Client { .. } => with_radii(d, radii)
                .when(!tiling.top, |d| d.pt(SHADOW))
                .when(!tiling.bottom, |d| d.pb(SHADOW))
                .when(!tiling.left, |d| d.pl(SHADOW))
                .when(!tiling.right, |d| d.pr(SHADOW))
                .when(resizable, |d| {
                    d.on_mouse_down(MouseButton::Left, move |e, window, _| {
                        let size = window.viewport_size();
                        if let Some(edge) = resize_edge(e.position, size, tiling) {
                            window.start_window_resize(edge);
                        }
                    })
                }),
        })
        .child(frame)
        .map(|d| match decorations {
            Decorations::Client { tiling } if resizable => d.child(
                // One hitbox per resize region, so that the cursor follows the pointer.
                canvas(
                    move |_, window, _| {
                        let size = window.viewport_size();
                        resize_regions(size, tiling)
                            .map(|(bounds, edge)| {
                                (
                                    window.insert_hitbox(bounds, HitboxBehavior::Normal),
                                    cursor(edge),
                                )
                            })
                            .collect::<Vec<_>>()
                    },
                    |_, hitboxes, window, _| {
                        for (hitbox, cursor) in hitboxes {
                            window.set_cursor_style(cursor, &hitbox);
                        }
                    },
                )
                .size_full()
                .absolute(),
            ),
            _ => d,
        })
}

/// Rounds the corners of an element.
pub fn with_radii<E: Styled>(e: E, r: Corners<Pixels>) -> E {
    e.rounded_tl(r.top_left)
        .rounded_tr(r.top_right)
        .rounded_bl(r.bottom_left)
        .rounded_br(r.bottom_right)
}

fn cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

fn resize_edge(pos: Point<Pixels>, size: Size<Pixels>, tiling: Tiling) -> Option<ResizeEdge> {
    resize_regions(size, tiling)
        .rfind(|(b, _)| b.contains(&pos))
        .map(|(_, e)| e)
}

/// The resize regions in the transparent margin; the corners come last and win.
fn resize_regions(
    win: Size<Pixels>,
    tiling: Tiling,
) -> impl DoubleEndedIterator<Item = (Bounds<Pixels>, ResizeEdge)> {
    let s = SHADOW;
    let c = size(s * 1.5, s * 1.5);
    [
        (ResizeEdge::Top, !tiling.top),
        (ResizeEdge::Bottom, !tiling.bottom),
        (ResizeEdge::Left, !tiling.left),
        (ResizeEdge::Right, !tiling.right),
        (ResizeEdge::TopLeft, !tiling.top),
        (ResizeEdge::TopRight, !tiling.top),
        (ResizeEdge::BottomLeft, !tiling.bottom),
        (ResizeEdge::BottomRight, !tiling.bottom),
    ]
    .into_iter()
    .filter(|(_, on)| *on)
    .map(move |(edge, _)| {
        let b = match edge {
            ResizeEdge::Top => Bounds::new(Point::default(), size(win.width, s)),
            ResizeEdge::Bottom => Bounds::new(point(px(0.), win.height - s), size(win.width, s)),
            ResizeEdge::Left => Bounds::new(Point::default(), size(s, win.height)),
            ResizeEdge::Right => Bounds::new(point(win.width - s, px(0.)), size(s, win.height)),
            ResizeEdge::TopLeft => Bounds::new(Point::default(), c),
            ResizeEdge::TopRight => Bounds::new(point(win.width - c.width, px(0.)), c),
            ResizeEdge::BottomLeft => Bounds::new(point(px(0.), win.height - c.height), c),
            ResizeEdge::BottomRight => {
                Bounds::new(point(win.width - c.width, win.height - c.height), c)
            }
        };
        (b, edge)
    })
}

/// The buttons of the title bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// A round button with a drawn symbol, GNOME style.
pub fn button(
    id: &'static str,
    kind: Button,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(24.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::title_button()[0])
        .hover(|s| s.bg(theme::title_button()[1]))
        .active(|s| s.bg(theme::title_button()[2]))
        // The title bar starts a move on a press; the buttons keep theirs.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_symbol(kind, bounds, window),
            )
            .size(px(16.)),
        )
}

fn paint_symbol(kind: Button, bounds: Bounds<Pixels>, window: &mut Window) {
    let c = bounds.center();
    let p = |x: f32, y: f32| point(c.x + px(x), c.y + px(y));
    let mut path = PathBuilder::stroke(px(1.5));
    match kind {
        Button::Minimize => {
            path.move_to(p(-4.5, 3.5));
            path.line_to(p(4.5, 3.5));
        }
        Button::Maximize => {
            path.move_to(p(-4.5, -4.5));
            path.line_to(p(4.5, -4.5));
            path.line_to(p(4.5, 4.5));
            path.line_to(p(-4.5, 4.5));
            path.close();
        }
        Button::Restore => {
            // A window in front of another.
            path.move_to(p(-4.5, -2.0));
            path.line_to(p(2.0, -2.0));
            path.line_to(p(2.0, 4.5));
            path.line_to(p(-4.5, 4.5));
            path.close();
            path.move_to(p(-2.0, -2.0));
            path.line_to(p(-2.0, -4.5));
            path.line_to(p(4.5, -4.5));
            path.line_to(p(4.5, 2.0));
            path.line_to(p(2.0, 2.0));
        }
        Button::Close => {
            path.move_to(p(-4.0, -4.0));
            path.line_to(p(4.0, 4.0));
            path.move_to(p(4.0, -4.0));
            path.line_to(p(-4.0, 4.0));
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, theme::text());
    }
}

/// The buttons of one side of the title bar, in the order of the desktop's
/// `button-layout` (GNOME's `org.gnome.desktop.wm.preferences`), without
/// the ones the compositor does not support.
pub fn buttons(
    side: &[Option<WindowButton>],
    window: &Window,
    on_close: Rc<dyn Fn(&mut Window, &mut App)>,
) -> Vec<Stateful<Div>> {
    let controls = window.window_controls();
    let maximized = window.is_maximized();
    let resizable = window.is_resizable();
    side.iter()
        .flatten()
        .filter_map(|b| match b {
            WindowButton::Minimize if controls.minimize => {
                Some(button("wc.minimize", Button::Minimize, |window, _| {
                    window.minimize_window()
                }))
            }
            WindowButton::Maximize if controls.maximize && resizable => Some(button(
                "wc.maximize",
                if maximized {
                    Button::Restore
                } else {
                    Button::Maximize
                },
                |window, _| window.zoom_window(),
            )),
            WindowButton::Close => {
                let on_close = on_close.clone();
                Some(button("wc.close", Button::Close, move |window, cx| {
                    on_close(window, cx)
                }))
            }
            _ => None,
        })
        .collect()
}

/// The desktop's button layout, or minimize, maximize and close on the right.
pub fn layout(cx: &App) -> WindowButtonLayout {
    cx.button_layout()
        .unwrap_or_else(WindowButtonLayout::linux_default)
}

/// The title bar (without its move handlers): the title centered over the
/// whole width, the buttons at the sides.
pub fn title_bar(
    title: SharedString,
    left: Vec<Stateful<Div>>,
    right: Vec<Stateful<Div>>,
    radii: Corners<Pixels>,
) -> Stateful<Div> {
    let side = |buttons: Vec<Stateful<Div>>| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .children(buttons)
    };
    div()
        .id("titlebar")
        .relative()
        .flex_none()
        .w_full()
        .h(px(TITLE_H))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(7.))
        .rounded_tl(radii.top_left)
        .rounded_tr(radii.top_right)
        .bg(theme::title_bar())
        .border_b_1()
        .border_color(theme::title_bar_border())
        .child(
            div()
                .absolute()
                .left(px(110.))
                .right(px(110.))
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(theme::TEXT + 0.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme::text())
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(title),
                ),
        )
        .child(side(left))
        .child(side(right))
}
