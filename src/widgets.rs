//! The controls of the dialog in the look of the Ubuntu desktop (Yaru /
//! GTK): rounded buttons and entries, drop-downs with a chevron, accent
//! check boxes and radio buttons, a list view, notebook tabs with an
//! accent underline, frames and a thin progress bar. They are stateless
//! builders positioned absolutely by the caller; the owner view keeps the
//! state and adds the handlers.

use gpui::{
    AnyView, App, Context, Div, ElementId, PathBuilder, Render, SharedString, Stateful, Window,
    canvas, div, point, prelude::*, px,
};

use crate::theme;

/// A box at a position of the dialog (pixels of the client area).
pub fn at(x: f32, y: f32, w: f32, h: f32) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
}

/// Text of a control: normal, or dimmed when insensitive.
pub fn label_text(text: impl Into<SharedString>, enabled: bool) -> Div {
    div()
        .whitespace_nowrap()
        .text_color(if enabled {
            theme::text()
        } else {
            theme::grey_text()
        })
        .child(text.into())
}

/// Static text.
pub fn static_text(text: impl Into<SharedString>, enabled: bool) -> Div {
    label_text(text, enabled).line_height(px(16.))
}

/// Push button; `suggested` gives the accent colour of the main action.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    suggested: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let (bg, fg) = match (enabled, suggested) {
        (true, true) => (theme::accent(), theme::accent_text()),
        (true, false) => (theme::button(), theme::text()),
        (false, _) => (theme::button_disabled(), theme::grey_text()),
    };
    let d = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size_full()
        .px(px(5.))
        .rounded(px(theme::RADIUS))
        .bg(bg)
        .text_color(fg)
        .text_size(px(theme::TEXT))
        .when(suggested, |d| d.font_weight(gpui::FontWeight::MEDIUM))
        .child(div().whitespace_nowrap().overflow_hidden().child(label));
    match (enabled, suggested) {
        (true, true) => d.hover(|s| s.opacity(0.9)).active(|s| s.opacity(0.8)),
        (true, false) => d
            .hover(|s| s.bg(theme::button_hover()))
            .active(|s| s.bg(theme::button_pressed())),
        _ => d,
    }
}

/// The check mark of a check box.
fn check_mark() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let o = b.origin;
            let p = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
            let mut path = PathBuilder::stroke(px(2.));
            path.move_to(p(4.0, 8.5));
            path.line_to(p(7.0, 11.5));
            path.line_to(p(12.5, 5.0));
            if let Ok(path) = path.build() {
                window.paint_path(path, theme::accent_text());
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Check box with a caption; the caller adds `on_click`.
pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let mark = div()
        .relative()
        .flex_none()
        .size(px(16.))
        .rounded(px(4.))
        .when(checked, |d| {
            d.bg(theme::accent())
                .when(!enabled, |d| d.opacity(0.5))
                .child(check_mark())
        })
        .when(!checked, |d| {
            d.bg(if enabled {
                theme::field()
            } else {
                theme::field_disabled()
            })
            .border_1()
            .border_color(theme::check_border())
        });
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.))
        .h_full()
        .text_size(px(theme::TEXT))
        .child(mark)
        .when(!label.is_empty(), |d| d.child(label_text(label, enabled)))
}

/// Radio button with a caption; the caller adds `on_click`.
pub fn radio(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let dot = div()
        .flex_none()
        .size(px(16.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |d| {
            d.bg(theme::accent())
                .when(!enabled, |d| d.opacity(0.5))
                .child(div().size(px(6.)).rounded_full().bg(theme::accent_text()))
        })
        .when(!checked, |d| {
            d.bg(if enabled {
                theme::field()
            } else {
                theme::field_disabled()
            })
            .border_1()
            .border_color(theme::check_border())
        });
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.))
        .h_full()
        .text_size(px(theme::TEXT))
        .child(dot)
        .child(label_text(label, enabled))
}

/// The chevron of a drop-down (`pan-down-symbolic`).
pub fn chevron(enabled: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let c = b.center();
            let mut path = PathBuilder::stroke(px(1.5));
            path.move_to(point(c.x - px(4.), c.y - px(2.)));
            path.line_to(point(c.x, c.y + px(2.)));
            path.line_to(point(c.x + px(4.), c.y - px(2.)));
            if let Ok(path) = path.build() {
                window.paint_path(
                    path,
                    if enabled {
                        theme::text()
                    } else {
                        theme::grey_text()
                    },
                );
            }
        },
    )
    .size_full()
}

/// The chevron area at the right of a drop-down or an editable combo.
pub fn combo_button(enabled: bool) -> Div {
    div()
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(26.))
        .child(chevron(enabled))
}

/// Face of a drop-down list showing `text`.
pub fn combo_face(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    let d = div()
        .id(id)
        .relative()
        .size_full()
        .rounded(px(theme::RADIUS))
        .bg(if enabled {
            theme::button()
        } else {
            theme::button_disabled()
        })
        .text_size(px(theme::TEXT))
        .child(
            div()
                .absolute()
                .left(px(9.))
                .top_0()
                .bottom_0()
                .right(px(26.))
                .flex()
                .items_center()
                .overflow_hidden()
                .child(label_text(text, enabled)),
        )
        .child(combo_button(enabled));
    if enabled {
        d.hover(|s| s.bg(theme::button_hover()))
    } else {
        d
    }
}

/// One row of an open drop-down list or menu.
pub fn combo_item(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .h(px(30.))
        .px(px(10.))
        .rounded(px(5.))
        .text_size(px(theme::TEXT))
        .text_color(theme::text())
        .whitespace_nowrap()
        .hover(|s| s.bg(theme::hover()))
        .child(if text.is_empty() {
            SharedString::from(" ")
        } else {
            text
        })
        .when(selected, |d| {
            d.child(div().size(px(16.)).relative().child(check_mark_colored()))
        })
}

/// The check mark of the selected item of a list (in the accent colour).
fn check_mark_colored() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let o = b.origin;
            let p = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
            let mut path = PathBuilder::stroke(px(2.));
            path.move_to(p(3.0, 8.5));
            path.line_to(p(6.5, 12.0));
            path.line_to(p(13.0, 4.5));
            if let Ok(path) = path.build() {
                window.paint_path(path, theme::accent());
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A frame (`GtkFrame`) with its title on the top border.
pub fn group_box(title: impl Into<SharedString>, enabled: bool) -> Div {
    div()
        .relative()
        .size_full()
        .child(
            div()
                .absolute()
                .top(px(9.))
                .left_0()
                .right_0()
                .bottom_0()
                .rounded(px(8.))
                .border_1()
                .border_color(theme::light_border()),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(8.))
                .px(px(4.))
                .bg(theme::face())
                .text_size(px(theme::TEXT))
                .line_height(px(18.))
                .child(label_text(title, enabled)),
        )
}

/// A symbolic icon drawn with strokes in the text colour, centred in its box.
fn glyph(lines: &'static [((f32, f32), (f32, f32))]) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let c = b.center();
            for &((x0, y0), (x1, y1)) in lines {
                let mut path = PathBuilder::stroke(px(1.5));
                path.move_to(point(c.x + px(x0), c.y + px(y0)));
                path.line_to(point(c.x + px(x1), c.y + px(y1)));
                if let Ok(path) = path.build() {
                    window.paint_path(path, theme::text());
                }
            }
        },
    )
    .size_full()
}

/// `window-close-symbolic`.
pub fn close_glyph() -> impl IntoElement {
    glyph(&[((-4., -4.), (4., 4.)), ((-4., 4.), (4., -4.))])
}

/// Horizontal separator.
pub fn separator() -> Div {
    div().h(px(1.)).w_full().bg(theme::light_border())
}

/// A column of the list view.
pub struct Column {
    pub title: &'static str,
    /// Width in pixels; 0 fills the rest.
    pub width: f32,
}

fn column_width(c: &Column, total: f32, used: f32) -> f32 {
    if c.width > 0. {
        c.width
    } else {
        (total - used).max(40.)
    }
}

/// The header of a list view.
pub fn list_header(columns: &[Column], total: f32) -> Div {
    let mut row = div()
        .flex()
        .flex_row()
        .h(px(26.))
        .flex_none()
        .border_b_1()
        .border_color(theme::light_border());
    let mut used = 0.;
    for (i, c) in columns.iter().enumerate() {
        let w = column_width(c, total, used);
        used += w;
        row = row.child(
            div()
                .flex_none()
                .w(px(w))
                .h_full()
                .pl(px(8.))
                .flex()
                .items_center()
                .overflow_hidden()
                .text_size(px(theme::SMALL))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme::dim_text())
                .when(i > 0, |d| {
                    d.border_l_1().border_color(theme::light_border())
                })
                .child(div().whitespace_nowrap().child(c.title)),
        );
    }
    row
}

/// One row of a list view.
pub fn list_row(
    id: impl Into<ElementId>,
    columns: &[Column],
    cells: &[String],
    selected: bool,
    total: f32,
) -> Stateful<Div> {
    let mut row = div()
        .id(id)
        .flex()
        .flex_row()
        .h(px(24.))
        .flex_none()
        .mx(px(3.))
        .rounded(px(4.))
        .text_size(px(theme::TEXT))
        .when(selected, |d| {
            d.bg(theme::selected()).text_color(theme::selected_text())
        })
        .when(!selected, |d| {
            d.text_color(theme::text()).hover(|s| s.bg(theme::hover()))
        });
    let mut used = 3.;
    for (i, c) in columns.iter().enumerate() {
        let w = column_width(c, total, used) - if i == 0 { 3. } else { 0. };
        used += w;
        let text = cells.get(i).cloned().unwrap_or_default();
        row = row.child(
            div()
                .flex_none()
                .w(px(w))
                .h_full()
                .pl(px(if i == 0 { 5. } else { 8. }))
                .flex()
                .items_center()
                .overflow_hidden()
                .child(div().whitespace_nowrap().child(text)),
        );
    }
    row
}

/// Notebook tabs: the title of the active tab in the accent colour with an
/// accent underline. `on_select` receives the tab index.
pub fn tab_headers(
    titles: &[&'static str],
    active: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let mut row = div().flex().flex_row().h_full().gap(px(2.));
    for (i, title) in titles.iter().enumerate() {
        let on = on_select.clone();
        let is_active = i == active;
        row = row.child(
            div()
                .id(("tab", i))
                .relative()
                .flex()
                .items_center()
                .h_full()
                .px(px(12.))
                .rounded_t(px(6.))
                .text_size(px(theme::TEXT))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if is_active {
                    theme::text()
                } else {
                    theme::dim_text()
                })
                .when(!is_active, |d| d.hover(|s| s.bg(theme::hover())))
                .child(div().whitespace_nowrap().child(*title))
                .when(is_active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(6.))
                            .right(px(6.))
                            .bottom_0()
                            .h(px(3.))
                            .rounded(px(2.))
                            .bg(theme::accent()),
                    )
                })
                .on_click(move |_, w, cx| on(i, w, cx)),
        );
    }
    row
}

/// A thin progress bar centred in its box.
pub fn progress_bar(fraction: f32) -> Div {
    let fraction = fraction.clamp(0., 1.);
    div().size_full().flex().items_center().child(
        div()
            .relative()
            .w_full()
            .h(px(6.))
            .rounded(px(3.))
            .bg(theme::light_border())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(gpui::relative(fraction))
                    .rounded(px(3.))
                    .bg(theme::accent()),
            ),
    )
}

/// A tooltip, GNOME style: dark, rounded, wrapped at 320 pixels.
pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font_family(crate::font_family())
            .max_w(px(320.))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(theme::tooltip())
            .text_color(theme::tooltip_text())
            .text_size(px(theme::SMALL))
            .line_height(px(17.))
            .shadow_md()
            .child(self.0.clone())
    }
}

/// The builder of a tooltip for `.tooltip(..)`: the text in the language
/// current when it shows.
pub fn tip(text: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tip(crate::i18n::t(text).into())).into()
}

/// The "open menu" symbol of GNOME header bars: three lines.
pub fn menu_icon() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let c = b.center();
            for dy in [-4.5_f32, 0., 4.5] {
                let line = gpui::Bounds::new(
                    point(c.x - px(6.), c.y + px(dy) - px(0.75)),
                    gpui::size(px(12.), px(1.5)),
                );
                window.paint_quad(gpui::fill(line, theme::text()).corner_radii(px(0.75)));
            }
        },
    )
    .size(px(16.))
}
