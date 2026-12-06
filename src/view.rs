//! Rendering of the main window (laid out in dialog units, 468 x 362) and
//! of the dialogs over it, in the look of the Ubuntu desktop.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, FontWeight, IntoElement, MouseButton, Render, Window, anchored,
    deferred, div, point, prelude::*, px,
};

use crate::app::{
    ACTIONS, BOOT_DEVICES, Dialog, EB_TABS, Field, IEEE_CHIP_TYPES, IeeeKind, MODES, Prog,
    SOC_TABS, SPEEDS, StatusKind, Tab, ieee_kind, page_lock_chip, write_protect_items,
};
use crate::i18n::{self, Lang, t, tf};
use crate::widgets::{self, Column, at};
use crate::worker::Device;
use crate::{chrome, theme};

/// The window title.
pub const TITLE: &str = "CC Flash Programmer";

/// Pixels per horizontal dialog unit (wide enough for the Ubuntu font).
const KX: f32 = 1.65;
/// The left part of the dialog layout that is not used.
const OX: f32 = 187.;
/// The right edge of the controls in the tab page (room for the IEEE
/// address "00 12 4B 00 28 71 F0 95").
const R: f32 = 772.;
/// The right edge of the tab page frame.
const FRAME_R: f32 = R + 12.;

/// The size of the dialog's client area.
pub const WIDTH: f32 = FRAME_R + 16. - OX;
pub const HEIGHT: f32 = 588. + BOTTOM_SHIFT + BAR_H;
/// The status bar under the tab page: the programmer and its chip.
const BAR_H: f32 = 30.;

/// The rows of the "Actions" group (room for the Ubuntu radio buttons).
const ACTION_STEP: f32 = 23.;
/// How far the bottom (Perform actions, status, progress) moves down for
/// the taller "Actions" group.
const BOTTOM_SHIFT: f32 = 32.;
/// The extra width of the "Actions" group (room for the translations);
/// the blocks right of it move by as much.
const ACTIONS_W: f32 = 222.;
const RS: f32 = 22.;
/// The left edge of the device list: the speed combo beside it has room
/// for "Медленная".
const LIST_X: f32 = 322.;

/// Columns of the device lists.
const SOC_COLUMNS: [Column; 5] = [
    Column {
        title: "EB ID",
        width: 52.,
    },
    Column {
        title: "Chip type",
        width: 72.,
    },
    Column {
        title: "EB type",
        width: 108.,
    },
    Column {
        title: "EB firmware ID",
        width: 104.,
    },
    Column {
        title: "EB firmware rev",
        width: 0.,
    },
];
const BOOT_COLUMNS: [Column; 5] = [
    Column {
        title: "EB ID",
        width: 52.,
    },
    Column {
        title: "Chip type",
        width: 72.,
    },
    Column {
        title: "EB type",
        width: 100.,
    },
    Column {
        title: "EB firmware ID",
        width: 104.,
    },
    Column {
        title: "EB firmware rev",
        width: 0.,
    },
];
const MSP_COLUMNS: [Column; 3] = [
    Column {
        title: "Status",
        width: 70.,
    },
    Column {
        title: "Port Name",
        width: 110.,
    },
    Column {
        title: "Device Name",
        width: 0.,
    },
];

/// Height of the header bar of a dialog.
const MODAL_HEADER: f32 = 42.;

type Pick = dyn Fn(&mut Prog, usize, &mut Window, &mut Context<Prog>);

/// Dialog units to pixels.
fn dx(v: f32) -> f32 {
    (v * KX).round()
}
fn dy(v: f32) -> f32 {
    (v * 1.625).round()
}

/// A control at a position in dialog units.
fn dlu(x: f32, y: f32, w: f32, h: f32) -> gpui::Div {
    at(dx(x), dy(y), dx(w), dy(h))
}

/// A box from dialog unit `x` to the right edge of the page.
fn span(x: f32, y: f32, h: f32) -> gpui::Div {
    at(dx(x), y, R - dx(x), h)
}

/// A rounded, bordered box (entries, lists, the status field).
fn sunken(d: gpui::Div, bg: gpui::Hsla) -> gpui::Div {
    d.bg(bg)
        .rounded(px(theme::RADIUS))
        .border_1()
        .border_color(theme::border())
}

/// Static text at a position in dialog units.
fn label(x: f32, y: f32, text: &'static str, enabled: bool) -> AnyElement {
    label_px(dx(x), dy(y), text, enabled)
}

/// Static text (translated) at a pixel position.
fn label_px(x: f32, y: f32, text: &'static str, enabled: bool) -> AnyElement {
    at(x, y, 420., 14.)
        .child(widgets::static_text(t(text), enabled))
        .into_any_element()
}

/// The width of a text in the dialog's font and size.
fn text_width(window: &Window, text: &str) -> f32 {
    let style = window.text_style();
    let run = gpui::TextRun {
        len: text.len(),
        font: gpui::Font {
            family: crate::font_family().into(),
            ..style.font()
        },
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        gpui::SharedString::from(text.to_string()),
        px(theme::TEXT),
        &[run],
        None,
    );
    f32::from(line.width)
}

/// The columns with their titles in the current language.
fn translated(columns: &[Column]) -> Vec<Column> {
    columns
        .iter()
        .map(|c| Column {
            title: t(c.title),
            width: c.width,
        })
        .collect()
}

/// The tooltips of the controls that need one, by element ID.
const TIP_SPEED: &str = "Speed of the debug interface (DC/DD lines) between the programmer and the chip. Slow helps with long wires, noise and communication errors. The SmartRF04EB clone (11A0:EB20) sets its own speed and ignores this.";
const TIP_PRIMARY: &str = "Factory IEEE address: written by TI into the chip's information page. It is unique and read-only.";
const TIP_SECONDARY: &str = "Own IEEE address: kept in flash, in the last 8 bytes before the lock bits. It can be written. Z-Stack uses it instead of the factory address when it is set (not FF FF FF FF FF FF FF FF).";

const TIP_LOCK_PAGES: &str = "Flash pages to protect against writing and erasing: numbers and ranges from 0, separated by commas, for example 0-3, 120-126. A page is 2 KB (page = address / 2048): F256 has pages 0-127, F128 0-63, F64 0-31, F32 0-15. Empty: no protection. The lock is written by the actions that program the chip, and only \"Erase\" (the whole chip) removes it. The last page holds the lock bits and the own IEEE address.";

fn tip_for(id: &str) -> Option<&'static str> {
    Some(match id {
        "write-protect" => {
            "The upper part of flash to protect against writing and erasing. \"No upper pages\": no protection. The lock is written by the actions that program the chip, and only \"Erase\" (the whole chip) removes it."
        }
        "boot-block" => {
            "Also protects the boot block at the start of flash against writing and erasing."
        }
        "debug-lock" => {
            "Blocks the debug interface: the chip can no longer be read or programmed (protection against copying), so \"Append and verify\" is impossible. Only \"Erase\" (the whole chip) unlocks it."
        }
        "speed" => TIP_SPEED,
        "read-ieee" => "Reads the IEEE address of the chip from the selected location.",
        "write-ieee" => {
            "Writes the IEEE address of the field into the chip. Only the own (secondary) address can be written."
        }
        "retain" => {
            "Reads the own (secondary) IEEE address before the chip is erased and writes it back after programming, so the new firmware keeps it."
        }
        "ieee-chip" => {
            "The flash size of the CC2430/CC2431: it sets the flash address of the IEEE address."
        }
        _ => return None,
    })
}

/// Items of a combo in the current language.
fn items(list: &[&'static str]) -> Vec<String> {
    list.iter().map(|s| t(s).to_string()).collect()
}

impl Prog {
    /// Drop-down list (`CBS_DROPDOWNLIST`) at a pixel position.
    #[allow(clippy::too_many_arguments)]
    fn combo(
        &self,
        id: &'static str,
        (x, y, w): (f32, f32, f32),
        items: Vec<String>,
        selected: Option<usize>,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let open = enabled && self.open == Some(id);
        let text = selected
            .and_then(|i| items.get(i).cloned())
            .unwrap_or_default();
        let mut face = widgets::combo_face(id, text, enabled);
        if let Some(tip) = tip_for(id) {
            face = face.tooltip(widgets::tip(tip));
        }
        if enabled {
            face = face.on_click(cx.listener(move |this, _, _, cx| {
                this.open = if this.open == Some(id) {
                    None
                } else {
                    Some(id)
                };
                cx.notify();
            }));
        }
        let mut b = at(x, y, w, theme::ROW_H).child(face);
        if open {
            let on_pick: Rc<Pick> = Rc::new(on_pick);
            let rows = items
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let on_pick = on_pick.clone();
                    widgets::combo_item(("item", i), t.clone(), Some(i) == selected)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open = None;
                            on_pick(this, i, window, cx);
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .collect();
            b = b.child(self.popup(w, rows, window, cx));
        }
        b.into_any_element()
    }

    /// A floating list below its parent and a layer that closes it on a
    /// click outside.
    fn popup(
        &self,
        min_width: f32,
        rows: Vec<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = window.viewport_size();
        let close = cx.listener(|this, _, _, cx| {
            this.open = None;
            cx.notify();
        });
        div()
            .absolute()
            .top(px(theme::ROW_H))
            .left(px(0.))
            .w(px(min_width))
            .child(
                deferred(
                    anchored().position(point(px(0.), px(0.))).child(
                        div()
                            .id("popup-backdrop")
                            .occlude()
                            .w(size.width)
                            .h(size.height)
                            .on_mouse_down(MouseButton::Left, close),
                    ),
                )
                .priority(1),
            )
            .child(
                deferred(
                    anchored().snap_to_window_with_margin(px(4.)).child(
                        div()
                            .id("popup-list")
                            .occlude()
                            .min_w(px(min_width))
                            .max_h(px(320.))
                            .overflow_y_scroll()
                            .mt(px(4.))
                            .p(px(5.))
                            .bg(theme::popover())
                            .rounded(px(10.))
                            .border_1()
                            .border_color(theme::light_border())
                            .shadow_lg()
                            .children(rows),
                    ),
                )
                .priority(2),
            )
            .into_any_element()
    }

    /// Text field at a pixel position.
    fn field(&self, f: Field, x: f32, y: f32, w: f32) -> AnyElement {
        let b = at(x, y, w, theme::ROW_H).child(self.input(f).clone());
        if f == Field::LockPages {
            return b
                .id("lock-pages")
                .tooltip(widgets::tip(TIP_LOCK_PAGES))
                .into_any_element();
        }
        b.into_any_element()
    }

    fn check(
        &self,
        id: &'static str,
        (x, y, w): (f32, f32, f32),
        text: &'static str,
        checked: bool,
        enabled: bool,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let mut c = widgets::checkbox(id, t(text), checked, enabled);
        if let Some(tip) = tip_for(id) {
            c = c.tooltip(widgets::tip(tip));
        }
        if enabled {
            c = c.on_click(cx.listener(move |this, _, _, cx| {
                set(this, !checked, cx);
                cx.notify();
            }));
        }
        at(x, y, w, 16.).child(c).into_any_element()
    }

    fn push_button(
        &self,
        id: &'static str,
        (x, y, w, h): (f32, f32, f32, f32),
        text: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let mut b = widgets::button(id, t(text), enabled, id == "perform");
        if let Some(tip) = tip_for(id) {
            b = b.tooltip(widgets::tip(tip));
        }
        if enabled {
            b = b.on_click(cx.listener(move |this, _, window, cx| {
                this.open = None;
                on(this, window, cx);
                cx.notify();
            }));
        }
        at(x, y, w, h).child(b).into_any_element()
    }

    // ---- the parts of the dialog --------------------------------------

    /// The device list (report view) at a pixel rectangle.
    fn device_list(
        &self,
        (x, y, w, h): (f32, f32, f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = self.tab();
        let columns = translated(match tab {
            Tab::Msp430 => &MSP_COLUMNS,
            Tab::EbBootloader => &BOOT_COLUMNS,
            _ => &SOC_COLUMNS,
        });
        let columns: &[Column] = &columns;
        let inner = w - 2.;
        let rows: Vec<AnyElement> = self
            .listed()
            .into_iter()
            .enumerate()
            .map(|(i, d)| {
                let key = (d.bus, d.address);
                let cells = vec![
                    d.eb_id.clone(),
                    d.chip.clone(),
                    d.eb_type.clone(),
                    format!("{:04X}", d.fw_id),
                    format!("{:04X}", d.fw_rev),
                ];
                widgets::list_row(
                    ("dev", i),
                    columns,
                    &cells,
                    self.selected == Some(key),
                    inner,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select_device(key, cx)))
                .into_any_element()
            })
            .collect();
        sunken(at(x, y, w, h), theme::field())
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(widgets::list_header(columns, inner))
                    .child(
                        div()
                            .id("rows")
                            .flex_1()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .children(rows),
                    ),
            )
            .into_any_element()
    }

    /// "Flash image:" with its history combo and the "..." button.
    fn flash_image_row(&self, y: f32, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let enabled = !self.busy;
        let id = "flash-image";
        let open = self.open == Some(id);
        let mut arrow = widgets::combo_button(enabled).id("flash-image-arrow");
        if enabled {
            arrow = arrow.on_click(cx.listener(move |this, _, _, cx| {
                this.open = if this.open == Some(id) {
                    None
                } else {
                    Some(id)
                };
                cx.notify();
            }));
        }
        let w = R - 36. - dx(175.);
        let mut combo = sunken(at(dx(175.), dy(y) - 3., w, theme::ROW_H), theme::field())
            .child(
                div()
                    .absolute()
                    .left(px(1.))
                    .top(px(1.))
                    .bottom(px(1.))
                    .right(px(26.))
                    .child(self.input(Field::FlashImage).clone()),
            )
            .child(arrow);
        if open {
            let rows = self
                .recent
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    widgets::combo_item(("recent", i), f.clone(), false)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| this.pick_recent(i, cx)))
                        .into_any_element()
                })
                .collect();
            combo = combo.child(self.popup(w, rows, window, cx));
        }
        vec![
            label(130., y + 1.5, "Flash image:", true),
            combo.into_any_element(),
            self.push_button(
                "browse",
                (R - 30., dy(y) - 3., 30., theme::ROW_H),
                "...",
                enabled,
                cx,
                |this, window, cx| this.browse(window, cx),
            ),
        ]
    }

    /// The "Change" row (no IEEE address).
    fn change_row(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = self.change_on;
        let count = self.change_count(cx);
        // The usual columns, moved right where a translation is wider.
        let y = dy(146.);
        let label_y = dy(148.);
        let check_w = 16. + 7. + text_width(window, t("Change"));
        let count_x = dx(175.).max(dx(130.) + check_w + 6.);
        let bytes_x = count_x + dx(20.) + 5.;
        let addr_x = dx(239.).max(bytes_x + text_width(window, t("bytes at 0x")) + 4.);
        let to_x = addr_x + dx(37.) + 5.;
        let value_x = dx(327.).max(to_x + text_width(window, t("to")) + 8.);
        vec![
            self.check(
                "change",
                (dx(130.), y + 2., check_w),
                "Change",
                on,
                !self.busy,
                cx,
                |this, v, cx| this.set_change(v, cx),
            ),
            sunken(
                at(count_x, y, dx(20.), theme::ROW_H),
                theme::field_disabled(),
            )
            .flex()
            .items_center()
            .justify_center()
            .child(widgets::label_text(count.to_string(), on))
            .into_any_element(),
            label_px(bytes_x, label_y, "bytes at 0x", on),
            self.field(Field::ChangeAddress, addr_x, y, dx(37.)),
            label_px(to_x, label_y, "to", on),
            self.field(Field::ChangeBytes, value_x, y, R - value_x),
        ]
    }

    /// The IEEE row of the ZigBee chips (and of the MSP430 tab).
    fn ieee_row(
        &self,
        kind: IeeeKind,
        retain: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let enabled = !self.busy;
        // Pixel columns of the row: two buttons, the chip type or the
        // location, the address.
        let x0 = dx(130.);
        let y = dy(150.) - 1.;
        let slot = x0 + 70. + 4. + 74. + 8.;
        let label_x = slot + 168. + 8.;
        let mut v = vec![
            self.push_button(
                "read-ieee",
                (x0, y, 70., theme::ROW_H),
                "Read IEEE",
                enabled,
                cx,
                |this, _, cx| this.read_ieee(cx),
            ),
            // The primary address of CC253x is in read-only memory.
            self.push_button(
                "write-ieee",
                (x0 + 74., y, 74., theme::ROW_H),
                "Write IEEE",
                enabled && !(kind == IeeeKind::Cc253x && self.ieee_location == 0),
                cx,
                |this, _, cx| this.write_ieee(cx),
            ),
        ];
        match kind {
            IeeeKind::Cc243x => v.push(self.combo(
                "ieee-chip",
                (slot, y, 168.),
                IEEE_CHIP_TYPES.iter().map(|c| t(c.0).to_string()).collect(),
                Some(self.ieee_chip_type),
                enabled,
                window,
                cx,
                |this, i, _, _| this.ieee_chip_type = i,
            )),
            IeeeKind::Cc253x => {
                v.push(
                    at(slot, dy(141.) - 2., 168., y + theme::ROW_H - dy(141.) + 3.)
                        .child(widgets::group_box(t("Location"), true))
                        .into_any_element(),
                );
                // "Заводской" is wider than "Primary".
                let step = (text_width(window, t("Primary")) + 32.).max(76.);
                for (i, text) in ["Primary", "Secondary"].into_iter().enumerate() {
                    let tip = if i == 0 { TIP_PRIMARY } else { TIP_SECONDARY };
                    let mut r =
                        widgets::radio(("loc", i), t(text), self.ieee_location == i, enabled)
                            .tooltip(widgets::tip(tip));
                    if enabled {
                        r = r.on_click(cx.listener(move |this, _, _, cx| {
                            this.ieee_location = i;
                            cx.notify();
                        }));
                    }
                    v.push(
                        at(slot + 6. + step * i as f32, y + 6., 84., 16.)
                            .child(r)
                            .into_any_element(),
                    );
                }
            }
            IeeeKind::None => {}
        }
        v.push(
            at(label_x, y, 46., theme::ROW_H)
                .flex()
                .items_center()
                .justify_end()
                .child(widgets::static_text("IEEE 0x", true))
                .into_any_element(),
        );
        v.push(
            at(label_x + 50., y, R - label_x - 50., theme::ROW_H)
                .id("ieee-field")
                .child(self.input(Field::Ieee).clone())
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                        this.open = None;
                        this.ieee_menu = Some(e.position);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .into_any_element(),
        );
        if retain {
            v.push(self.check(
                "retain",
                (dx(130.), dy(169.) + 4., 360.),
                "Retain IEEE address when reprogramming the chip",
                self.retain_ieee,
                enabled,
                cx,
                |this, v, _| this.retain_ieee = v,
            ));
        }
        v
    }

    /// The "Actions" group.
    fn actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut v = vec![
            at(
                dx(130.),
                dy(205.),
                ACTIONS_W,
                19. + ACTION_STEP * ACTIONS.len() as f32 + 4.,
            )
            .child(widgets::group_box(t("Actions"), true))
            .into_any_element(),
        ];
        for (i, (text, _)) in ACTIONS.iter().enumerate() {
            let enabled = self.action_enabled(i) && !self.busy;
            let mut r = widgets::radio(("action", i), t(text), self.action == i, enabled);
            if enabled {
                r = r.on_click(cx.listener(move |this, _, _, cx| {
                    this.action = i;
                    cx.notify();
                }));
            }
            v.push(
                at(
                    dx(139.),
                    dy(205.) + 19. + ACTION_STEP * i as f32,
                    ACTIONS_W - 15.,
                    ACTION_STEP,
                )
                .child(r)
                .into_any_element(),
            );
        }
        v
    }

    /// "Flash lock (effective after program/append):".
    fn flash_lock(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let chip = self.chip_id();
        let enabled = !self.busy;
        let pages = page_lock_chip(chip);
        let mut v = vec![
            label_px(
                dx(255.) + RS,
                dy(223.),
                "Flash lock (effective after program/append):",
                true,
            ),
            label_px(dx(256.) + RS, dy(235.), "Write protect:", true),
        ];
        if pages {
            v.push(self.field(Field::LockPages, dx(313.) + RS, dy(233.), dx(130.)));
        } else {
            // As wide as the longest item ("Code 7 - No chip selected" and
            // its translations), within the page.
            let items = write_protect_items(chip);
            let x = dx(313.) + RS;
            let longest = items
                .iter()
                .map(|i| text_width(window, i))
                .fold(0., f32::max);
            let w = (longest + 46.).max(dx(104.)).min(R - x);
            v.push(self.combo(
                "write-protect",
                (x, dy(233.), w),
                items,
                Some(self.write_protect),
                enabled,
                window,
                cx,
                |this, i, _, _| this.write_protect = i,
            ));
            v.push(self.check(
                "boot-block",
                (dx(256.) + RS, dy(251.), 300.),
                "Write protect boot block",
                self.boot_block,
                enabled,
                cx,
                |this, v, _| this.boot_block = v,
            ));
        }
        let y = if pages { 251. } else { 264. };
        v.push(self.check(
            "debug-lock",
            (dx(256.) + RS, dy(y), 330.),
            "Block debug commands (incl. read access)",
            self.debug_lock,
            enabled,
            cx,
            |this, v, _| this.debug_lock = v,
        ));
        v.push(label_px(
            dx(268.) + RS,
            dy(y + 12.),
            "NB: Cannot \"Append and verify\" when set!",
            true,
        ));
        v
    }

    /// "Board identification:" of the EB tabs.
    fn board_id(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            label_px(dx(255.) + RS, dy(223.), "Board identification:", true),
            label_px(dx(256.) + RS, dy(235.), "ID Number: ", true),
            self.field(Field::IdNumber, dx(304.) + RS, dy(233.), dx(48.)),
            self.check(
                "auto-increment",
                (dx(256.) + RS, dy(251.), 300.),
                "Auto-increment ID number",
                self.auto_increment,
                !self.busy,
                cx,
                |this, v, _| this.auto_increment = v,
            ),
        ]
    }

    fn interface(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            label(130., 91., "Interface:", true),
            self.combo(
                "speed",
                (dx(130.), dy(102.), LIST_X - dx(130.) - 6.),
                items(&SPEEDS),
                Some(self.speed),
                !self.busy,
                window,
                cx,
                |this, i, _, _| this.speed = i,
            ),
        ]
    }

    fn serial_port(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            label(130., 91., "Serial port:", true),
            self.combo(
                "com",
                (dx(129.), dy(102.), dx(66.)),
                (1..=30).map(|i| format!("COM{i}")).collect(),
                Some(self.serial_port),
                !self.busy,
                window,
                cx,
                |this, i, _, _| this.serial_port = i,
            ),
        ]
    }

    /// The bottom: "Perform actions", the status field, the progress bar.
    fn bottom(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (bg, fg) = match self.status_kind {
            StatusKind::Error => (theme::error_bg(), theme::accent_text()),
            StatusKind::Normal => (theme::field(), theme::text()),
        };
        vec![
            span(130., dy(291.) + BOTTOM_SHIFT, 1.)
                .child(widgets::separator())
                .into_any_element(),
            self.push_button(
                "perform",
                (dx(130.), dy(296.) + BOTTOM_SHIFT, R - dx(130.), 30.),
                "Perform actions",
                !self.busy,
                cx,
                |this, window, cx| this.perform(window, cx),
            ),
            sunken(span(130., dy(317.) + 2. + BOTTOM_SHIFT, 26.), bg)
                .when(self.status_kind == StatusKind::Error, |d| {
                    d.border_color(theme::error_bg())
                })
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(
                    div()
                        .text_color(fg)
                        .whitespace_nowrap()
                        .when(self.status_kind == StatusKind::Error, |d| {
                            d.font_weight(FontWeight::MEDIUM)
                        })
                        .child(self.status.clone()),
                )
                .into_any_element(),
            span(130., dy(334.) + 2. + BOTTOM_SHIFT, 16.)
                .child(widgets::progress_bar(self.progress))
                .into_any_element(),
        ]
    }

    /// The status bar: whether a programmer is connected, its name and ID,
    /// and whether it sees a chip.
    fn programmer_bar(&self) -> AnyElement {
        let name = |d: &Device| format!("{} · ID {}", d.eb_type, d.eb_id);
        let (color, text) = match self.devices.as_slice() {
            [] if !self.no_access_list.is_empty() => (
                theme::warning(),
                tf(
                    "Programmer found, no USB access: {}",
                    &[&self.no_access_list.join(", ")],
                ),
            ),
            [] => (
                theme::grey_text(),
                t("Programmer: not connected").to_string(),
            ),
            [d] => (theme::success(), tf("Programmer: {}", &[&name(d)])),
            list => (
                theme::success(),
                tf(
                    "Programmers: {}",
                    &[&list.iter().map(name).collect::<Vec<_>>().join(", ")],
                ),
            ),
        };
        let chip = self.selected_device().or(self.devices.first()).map(|d| {
            if d.has_chip() {
                tf("Chip: {}", &[&d.chip])
            } else {
                t("Chip: not detected").to_string()
            }
        });
        let y = HEIGHT - BAR_H - 6.;
        at(dx(123.) + 4., y, FRAME_R - dx(123.) - 8., BAR_H)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .overflow_hidden()
            .whitespace_nowrap()
            .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
            .child(div().flex_1().overflow_hidden().text_ellipsis().child(text))
            .when_some(chip, |d, chip| {
                d.child(div().flex_none().text_color(theme::dim_text()).child(chip))
            })
            .into_any_element()
    }

    fn separator(y: f32) -> AnyElement {
        span(130., dy(y), 1.)
            .child(widgets::separator())
            .into_any_element()
    }

    /// The controls of the current tab.
    fn tab_page(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut v = Vec::new();
        let chip = self.chip_id();
        let list = (LIST_X, dy(68.) - 2., R - LIST_X, 80.);
        match self.tab() {
            Tab::Soc => {
                v.extend(self.interface(window, cx));
                v.push(self.device_list(list, cx));
                v.push(Self::separator(120.));
                v.extend(self.flash_image_row(125., window, cx));
                let kind = ieee_kind(chip);
                if kind == IeeeKind::None {
                    v.extend(self.change_row(window, cx));
                } else {
                    v.extend(self.ieee_row(kind, true, window, cx));
                }
                v.push(Self::separator(182.));
                if page_lock_chip(chip) {
                    v.push(self.push_button(
                        "info-page",
                        (dx(130.), dy(187.) - 1., 140., theme::ROW_H),
                        "View Info Page",
                        !self.busy,
                        cx,
                        |this, _, cx| this.open_info_page(cx),
                    ));
                }
                v.extend(self.actions(cx));
                v.extend(self.flash_lock(window, cx));
            }
            Tab::Msp430 => {
                v.push(self.push_button(
                    "refresh",
                    (dx(130.), dy(102.), LIST_X - dx(130.) - 6., theme::ROW_H),
                    "Refresh",
                    !self.busy,
                    cx,
                    |_, _, _| {},
                ));
                v.push(self.device_list(list, cx));
                v.push(Self::separator(120.));
                v.extend(self.flash_image_row(125., window, cx));
                v.extend(self.ieee_row(IeeeKind::None, false, window, cx));
                v.push(Self::separator(182.));
                v.extend(self.actions(cx));
                v.push(
                    at(dx(255.) + RS, dy(210.), R - dx(255.) - RS, dy(80.))
                        .child(
                            div()
                                .size_full()
                                .flex()
                                .flex_col()
                                .line_height(px(13.))
                                .child(t("Notice:"))
                                .child(t("CC Flash Programmer is not recommended for use with MSP and CC430 devices."))
                                .child(div().h(px(13.)))
                                .child(t("It is recommended to use the MSP Flasher Command Line Programmer with MSP and CC430 devices: http://www.ti.com/tool/msp430-flasher")),
                        )
                        .into_any_element(),
                );
            }
            Tab::EbUsb => {
                v.push(self.device_list(list, cx));
                v.push(Self::separator(120.));
                v.extend(self.flash_image_row(125., window, cx));
                v.extend(self.change_row(window, cx));
                v.push(Self::separator(182.));
                v.extend(self.actions(cx));
            }
            Tab::EbSerial => {
                v.extend(self.serial_port(window, cx));
                v.push(Self::separator(120.));
                v.extend(self.flash_image_row(125., window, cx));
                v.push(Self::separator(182.));
                v.extend(self.actions(cx));
                v.extend(self.board_id(cx));
            }
            Tab::EbBootloader => {
                v.push(label(130., 66., "Device:", true));
                v.push(self.combo(
                    "boot-device",
                    (dx(129.), dy(76.), dx(66.) + 20.),
                    BOOT_DEVICES.map(String::from).to_vec(),
                    Some(self.boot_device),
                    !self.busy,
                    window,
                    cx,
                    |this, i, _, cx| {
                        this.boot_device = i;
                        cx.notify();
                    },
                ));
                if self.boot_device == 0 {
                    v.extend(self.serial_port(window, cx));
                } else {
                    v.extend(self.interface(window, cx));
                }
                v.push(Self::separator(120.));
                v.extend(self.flash_image_row(125., window, cx));
                if self.boot_device == 1 {
                    v.push(self.device_list((dx(130.), dy(145.) - 6., R - dx(130.), 60.), cx));
                }
                v.push(Self::separator(182.));
                v.extend(self.actions(cx));
                v.extend(self.board_id(cx));
            }
        }
        v.extend(self.bottom(cx));
        v
    }

    /// The tab control: headers and the page frame.
    fn tab_control(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let titles: Vec<&'static str> = if self.mode == 0 {
            &SOC_TABS[..]
        } else {
            &EB_TABS[..]
        }
        .iter()
        .map(|s| t(s))
        .collect();
        let active = if self.mode == 0 {
            self.soc_tab
        } else {
            self.eb_tab
        };
        let weak = cx.entity().downgrade();
        let headers = widgets::tab_headers(&titles, active, move |i, _, cx: &mut App| {
            if let Some(this) = weak.upgrade() {
                this.update(cx, |this, cx| {
                    if !this.busy {
                        this.set_tab(i, cx);
                    }
                });
            }
        });
        vec![
            at(
                dx(123.),
                88.,
                FRAME_R - dx(123.),
                HEIGHT - BAR_H - 88. - 14.,
            )
            .rounded(px(10.))
            .border_1()
            .border_color(theme::light_border())
            .into_any_element(),
            at(dx(123.) + 8., 62., 500., 26.)
                .child(headers)
                .into_any_element(),
        ]
    }

    /// The client area of the dialog.
    fn dialog_body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let outer = div()
            .id("dialog")
            .relative()
            .flex_none()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .overflow_hidden()
            .bg(theme::face())
            .text_size(px(theme::TEXT))
            .text_color(theme::text());
        // The controls keep the dialog's coordinates; the part left of the
        // tab control (the sidebar) is cut away.
        let mut body = div()
            .absolute()
            .top_0()
            .left(px(-OX))
            .w(px(WIDTH + OX))
            .h(px(HEIGHT));
        body = body.child(
            dlu(129., 9., 260., 15.).child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(14.))
                    .whitespace_nowrap()
                    .child(t("What do you want to program?")),
            ),
        );
        // Without client-side decorations the language and the main menu
        // are here.
        if !chrome::client_side(window) {
            let names: Vec<String> = Lang::ALL.iter().map(|l| l.name().to_string()).collect();
            let current = Lang::ALL.iter().position(|&l| l == i18n::lang());
            body = body.child(self.combo(
                "language",
                (R - 110., 8., 110.),
                names,
                current,
                true,
                window,
                cx,
                |this, i, _, cx| this.set_language(Lang::ALL[i], cx),
            ));
            body = body.child(at(R - 142., 9., 24., 24.).child(self.menu_button(cx)));
        }
        body = body.children(self.tab_control(cx));
        body = body.child(self.programmer_bar());
        body = body.children(self.tab_page(window, cx));
        // As wide as the longest mode in the language, so the field ends
        // with its text; "Update EB Firmware" follows it.
        let modes = items(&MODES);
        let mode_x = dx(129.);
        let mode_w = modes
            .iter()
            .map(|m| text_width(window, m))
            .fold(0., f32::max)
            + 46.;
        body = body.child(self.combo(
            "mode",
            (mode_x, dy(22.) + 1., mode_w),
            modes,
            Some(self.mode),
            !self.busy,
            window,
            cx,
            |this, i, _, cx| this.set_mode(i, cx),
        ));
        if self.mode == 1 {
            body = body.child(self.push_button(
                "update-fw",
                (mode_x + mode_w + 16., dy(22.) + 1., 170., theme::ROW_H),
                "Update EB Firmware",
                false,
                cx,
                |_, _, _| {},
            ));
        }
        outer.child(body).into_any_element()
    }

    // ---- dialogs --------------------------------------------------------

    /// A modal dialog box over the main window: caption, close box, body.
    fn modal(
        &self,
        title: &'static str,
        (w, h): (f32, f32),
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let close = cx.listener(|this, _, _, cx| {
            this.dialog = None;
            cx.notify();
        });
        div()
            .id("modal-layer")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::backdrop())
            .child(
                div()
                    .id("modal")
                    .occlude()
                    .w(px(w))
                    .h(px(h + MODAL_HEADER))
                    .relative()
                    .bg(theme::face())
                    .rounded(px(12.))
                    .border_1()
                    .border_color(theme::light_border())
                    .shadow_lg()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(MODAL_HEADER))
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_weight(FontWeight::BOLD)
                            .child(t(title)),
                    )
                    .child(
                        div()
                            .id("modal-close")
                            .absolute()
                            .top(px(9.))
                            .right(px(9.))
                            .size(px(24.))
                            .rounded_full()
                            .bg(theme::title_button()[0])
                            .hover(|s| s.bg(theme::title_button()[1]))
                            .active(|s| s.bg(theme::title_button()[2]))
                            .child(widgets::close_glyph())
                            .on_click(close),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(MODAL_HEADER))
                            .left_0()
                            .w(px(w))
                            .h(px(h))
                            .child(body),
                    ),
            )
            .into_any_element()
    }

    fn info_page_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = match &self.info_page {
            Some(page) => page
                .chunks(16)
                .enumerate()
                .map(|(i, chunk)| {
                    let bytes: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
                    div()
                        .whitespace_nowrap()
                        .child(format!("0x{:04X}  {}", i * 16, bytes.join(" ")))
                        .into_any_element()
                })
                .collect(),
            None => Vec::new(),
        };
        let buttons: [(&'static str, &'static str, bool); 3] = [
            ("info-read", "Read", !self.busy),
            (
                "info-write",
                "Write ",
                !self.busy && self.info_page.is_some(),
            ),
            ("info-exit", "Exit", true),
        ];
        let buttons = buttons.into_iter().map(|(id, text, enabled)| {
            let mut b = widgets::button(id, t(text), enabled, false)
                .h(px(32.))
                .flex_1();
            if enabled {
                b = b.on_click(cx.listener(move |this, _, window, cx| {
                    match id {
                        "info-read" => this.read_info_page(cx),
                        "info-write" => this.write_info_page(window, cx),
                        _ => this.dialog = None,
                    }
                    cx.notify();
                }));
            }
            b
        });
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(14.))
            .pb(px(14.))
            .child(
                sunken(div().relative().flex_1().min_h_0(), theme::field())
                    .overflow_hidden()
                    .child(
                        div()
                            .id("info-rows")
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .p(px(8.))
                            .overflow_y_scroll()
                            .font_family("Ubuntu Sans Mono")
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .children(rows),
                    ),
            )
            .child(div().flex().gap(px(8.)).children(buttons))
            .into_any_element();
        self.modal("Information Page", (WIDTH - 40., 440.), body, cx)
    }

    fn close_ieee_menu(
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(|this, _, _, cx| {
            this.ieee_menu = None;
            cx.notify();
        })
    }

    /// The context menu of the IEEE field: "Copy IEEE address".
    fn ieee_menu(
        &self,
        pos: gpui::Point<gpui::Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = window.viewport_size();
        let address = self.text(Field::Ieee, cx).trim().to_string();
        let enabled = !address.is_empty();
        let mut item = widgets::combo_item("ieee-copy", t("Copy IEEE address"), false)
            .h(px(32.))
            .px(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if enabled {
            item = item.on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(address.clone()));
                this.ieee_menu = None;
                cx.notify();
            }));
        } else {
            item = item.text_color(theme::grey_text());
        }
        let x = pos.x.min(size.width - px(200.));
        deferred(
            anchored().position(point(px(0.), px(0.))).child(
                div()
                    .w(size.width)
                    .h(size.height)
                    .child(
                        div()
                            .id("ieee-menu-backdrop")
                            .occlude()
                            .absolute()
                            .size_full()
                            .on_mouse_down(MouseButton::Left, Self::close_ieee_menu(cx))
                            .on_mouse_down(MouseButton::Right, Self::close_ieee_menu(cx)),
                    )
                    .child(
                        div()
                            .id("ieee-menu")
                            .occlude()
                            .absolute()
                            .left(x)
                            .top(pos.y)
                            .min_w(px(190.))
                            .p(px(6.))
                            .bg(theme::popover())
                            .rounded(px(12.))
                            .border_1()
                            .border_color(theme::light_border())
                            .shadow_lg()
                            .text_size(px(theme::TEXT))
                            .child(item),
                    ),
            ),
        )
        .priority(3)
        .into_any_element()
    }

    /// The language button of the title bar: "EN" or "RU" with a chevron.
    fn lang_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let [rest, hover, pressed] = theme::title_button();
        div()
            .id("lang")
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .h(px(24.))
            .pl(px(9.))
            .pr(px(5.))
            .rounded(px(12.))
            .bg(if self.lang_menu { pressed } else { rest })
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .text_size(px(theme::SMALL))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::text())
            // The title bar starts a move on a press; the button keeps it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.lang_menu = !this.lang_menu;
                this.open = None;
                this.ieee_menu = None;
                cx.notify();
            }))
            .child(i18n::lang().short())
            .child(div().size(px(14.)).child(widgets::chevron(true)))
            .when(self.lang_menu, |d| d.child(self.lang_menu(cx)))
    }

    /// The main menu button of the title bar (GNOME's "open menu").
    fn menu_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let [rest, hover, pressed] = theme::title_button();
        div()
            .id("main-menu")
            .relative()
            .flex_none()
            .size(px(24.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if self.main_menu { pressed } else { rest })
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .tooltip(widgets::tip("Main menu"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.main_menu = !this.main_menu;
                this.lang_menu = false;
                this.open = None;
                this.ieee_menu = None;
                cx.notify();
            }))
            .child(widgets::menu_icon())
            .when(self.main_menu, |d| d.child(self.main_menu(cx)))
    }

    fn close_main_menu(
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(|this, _, _, cx| {
            this.main_menu = false;
            cx.notify();
        })
    }

    /// The main menu: the state of the USB access rule, install, remove.
    fn main_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let installed = crate::udev::rule_installed();
        let state = div()
            .px(px(10.))
            .pt(px(6.))
            .pb(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(theme::TEXT))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::text())
                    .child(t(if installed {
                        "USB access rule: installed"
                    } else {
                        "USB access rule: not installed"
                    })),
            )
            .child(
                div()
                    .text_size(px(theme::SMALL))
                    .text_color(theme::dim_text())
                    .child(crate::udev::installed_file().unwrap_or(crate::udev::RULE_FILE)),
            );
        let item = |id: &'static str,
                    text: &'static str,
                    enabled: bool,
                    cx: &mut Context<Self>,
                    on: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            if !enabled {
                // Insensitive: grey, without hover.
                return div()
                    .id(id)
                    .flex()
                    .items_center()
                    .h(px(30.))
                    .px(px(10.))
                    .text_size(px(theme::TEXT))
                    .text_color(theme::grey_text())
                    .whitespace_nowrap()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(t(text))
                    .into_any_element();
            }
            widgets::combo_item(id, t(text), false)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    on(this, window, cx);
                }))
                .into_any_element()
        };
        let rows = vec![
            state.into_any_element(),
            div()
                .my(px(4.))
                .mx(px(6.))
                .h(px(1.))
                .bg(theme::light_border())
                .into_any_element(),
            item(
                "menu-install-rule",
                "Install USB access rule…",
                !installed,
                cx,
                Self::install_udev,
            ),
            item(
                "menu-remove-rule",
                "Remove USB access rule…",
                installed,
                cx,
                Self::remove_udev,
            ),
        ];
        div()
            .absolute()
            .top(px(28.))
            .right_0()
            .child(
                deferred(
                    anchored().position(point(px(0.), px(0.))).child(
                        div()
                            .id("main-menu-backdrop")
                            .occlude()
                            .w(px(10000.))
                            .h(px(10000.))
                            .on_mouse_down(MouseButton::Left, Self::close_main_menu(cx))
                            .on_mouse_down(MouseButton::Right, Self::close_main_menu(cx)),
                    ),
                )
                .priority(1),
            )
            .child(
                deferred(
                    anchored()
                        .anchor(gpui::Anchor::TopRight)
                        .snap_to_window_with_margin(px(4.))
                        .child(
                            div()
                                .id("main-menu-list")
                                .occlude()
                                .min_w(px(280.))
                                .p(px(5.))
                                .bg(theme::popover())
                                .rounded(px(10.))
                                .border_1()
                                .border_color(theme::light_border())
                                .shadow_lg()
                                .font_weight(FontWeight::NORMAL)
                                .children(rows),
                        ),
                )
                .priority(2),
            )
            .into_any_element()
    }

    fn close_lang_menu(
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(|this, _, _, cx| {
            this.lang_menu = false;
            cx.notify();
        })
    }

    /// The language menu below its button.
    fn lang_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = i18n::lang();
        let rows: Vec<AnyElement> = Lang::ALL
            .iter()
            .map(|&lang| {
                widgets::combo_item(("lang-item", lang as usize), lang.name(), lang == current)
                    .min_w(px(150.))
                    .font_weight(FontWeight::NORMAL)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_language(lang, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        div()
            .absolute()
            .top(px(28.))
            .left_0()
            .child(
                deferred(
                    anchored().position(point(px(0.), px(0.))).child(
                        div()
                            .id("lang-backdrop")
                            .occlude()
                            .w(px(10000.))
                            .h(px(10000.))
                            .on_mouse_down(MouseButton::Left, Self::close_lang_menu(cx))
                            .on_mouse_down(MouseButton::Right, Self::close_lang_menu(cx)),
                    ),
                )
                .priority(1),
            )
            .child(
                deferred(
                    anchored().snap_to_window_with_margin(px(4.)).child(
                        div()
                            .id("lang-menu")
                            .occlude()
                            .p(px(5.))
                            .bg(theme::popover())
                            .rounded(px(10.))
                            .border_1()
                            .border_color(theme::light_border())
                            .shadow_lg()
                            .children(rows),
                    ),
                )
                .priority(2),
            )
            .into_any_element()
    }

    /// The title bar of client-side decorations.
    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = chrome::layout(cx);
        let weak = cx.entity().downgrade();
        let on_close: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
            if let Some(this) = weak.upgrade() {
                this.update(cx, |this, cx| this.close_window(window, cx));
            }
        });
        let mut left = chrome::buttons(&layout.left, window, on_close.clone());
        let mut right = chrome::buttons(&layout.right, window, on_close);
        left.push(self.lang_button(cx));
        right.insert(0, self.menu_button(cx));
        chrome::title_bar(TITLE.into(), left, right, chrome::inner_radii(window))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, _| {
                    this.title_drag = e.click_count < 2;
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.title_drag = false),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, _| this.title_drag = false))
            .on_mouse_move(cx.listener(|this, _, window, _| {
                if this.title_drag {
                    this.title_drag = false;
                    window.start_window_move();
                }
            }))
    }
}

impl Render for Prog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let csd = chrome::client_side(window);
        let radii = chrome::inner_radii(window);
        let mut content = div()
            .id("root")
            .track_focus(&self.focus)
            .key_context("Prog")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::face())
            .font_family(crate::font_family())
            .text_color(theme::text())
            .text_size(px(theme::TEXT))
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .overflow_hidden()
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => {
                        this.open = None;
                        this.lang_menu = false;
                        this.main_menu = false;
                        this.ieee_menu = None;
                        this.dialog = None;
                        cx.notify();
                    }
                    "enter" if this.dialog.is_none() && this.open.is_none() => {
                        this.perform(window, cx)
                    }
                    _ => {}
                }
            }))
            .when(csd, |d| d.child(self.title_bar(window, cx)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.dialog_body(window, cx))
                    .when_some(self.dialog.clone(), |d, dialog| {
                        d.child(match dialog {
                            Dialog::InfoPage => self.info_page_dialog(cx),
                        })
                    }),
            );
        if let Some(pos) = self.ieee_menu {
            content = content.child(self.ieee_menu(pos, window, cx));
        }
        chrome::decorate(content, window)
    }
}
