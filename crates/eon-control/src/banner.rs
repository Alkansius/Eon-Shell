//! Top-left dock slide-out banner for system/app notifications, Sailfish OS messages, and calls.
//! Unified Sailfish Ambience frosted glass seamlessly extending from the left Dock:
//! `64px` high, `64×64` accent-framed left square tile with full-color app icon (or contact photo),
//! clean single-row `App Name` + `Message` layout for system notifications, and twin vertical bar
//! `||` dismiss handle on the right edge.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use eon_core::ipc;
use gtk4::gdk::{Display, Key};
use gtk4::gio::prelude::AppInfoExt;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Button, ContentFit, DrawingArea, Entry, EventControllerKey, EventControllerMotion,
    GestureClick, IconTheme, Image, Label, Orientation, Overflow, Overlay, Picture, Revealer,
    RevealerTransitionType, Stack, StackTransitionType, Window, pango,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;

use crate::{CallItem, NotifItem};

const BANNER_HEIGHT: i32 = 64;
const BANNER_MIN_WIDTH: i32 = 360;
const BANNER_MAX_WIDTH: i32 = 680;
const BANNER_SYS_WIDTH: i32 = 388;
const BANNER_RICH_WIDTH: i32 = 420;
const SHADOW_PAD_RIGHT: i32 = 16;
const SLIDE_MS: u32 = 300;
const MSG_AUTO_HIDE_SECS: u64 = 8;

pub(crate) fn resolve_notif_icon(item: &NotifItem, pixel_size: i32) -> Image {
    let img = resolve_notif_icon_inner(item);
    img.set_pixel_size(pixel_size);
    img
}

fn resolve_notif_icon_inner(item: &NotifItem) -> Image {
    let theme = Display::default().map(|d| IconTheme::for_display(&d));

    // 1. Direct icon name from D-Bus app_icon or icon-name hint
    if let Some(ref icon_name) = item.icon {
        let trimmed = icon_name.trim();
        if !trimmed.is_empty()
            && let Some(ref th) = theme
            && th.has_icon(trimmed)
        {
            return Image::from_icon_name(trimmed);
        }
    }

    // 2. Look up matching .desktop entry via eon_core::pins
    for candidate in [item.icon.as_deref(), Some(item.app.as_str())]
        .into_iter()
        .flatten()
    {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(desktop_id) = eon_core::pins::resolve_desktop_id_for_app_id(trimmed)
            && let Some(info) = eon_core::pins::find_app_info(&desktop_id)
            && let Some(gicon) = info.icon()
        {
            return Image::from_gicon(&gicon);
        }
    }

    // 3. Keyword fallback for common apps & system notifications
    let hay = format!("{} {}", item.app, item.icon.as_deref().unwrap_or("")).to_lowercase();
    let fallback = if hay.contains("files") || hay.contains("nautilus") || hay.contains("файли") {
        "system-file-manager"
    } else if hay.contains("chromium") || hay.contains("chrome") {
        "chromium"
    } else if hay.contains("firefox")
        || hay.contains("browser")
        || hay.contains("браузер")
        || hay.contains("web")
    {
        "firefox"
    } else if hay.contains("music") || hay.contains("amberol") || hay.contains("музика") {
        "eon-music"
    } else if hay.contains("sailfish")
        || hay.contains("connect")
        || hay.contains("phone")
        || hay.contains("телефон")
    {
        "eon-sailfish"
    } else if hay.contains("terminal") || hay.contains("ptyxis") || hay.contains("термінал") {
        "utilities-terminal"
    } else if hay.contains("settings") || hay.contains("налаштування") {
        "preferences-system"
    } else if hay.contains("battery") || hay.contains("power") || hay.contains("живлення") {
        "battery-good"
    } else if hay.contains("bluetooth") {
        "bluetooth"
    } else if hay.contains("screenshot") || hay.contains("знімок") {
        "camera-photo"
    } else if hay.contains("update") || hay.contains("оновлення") {
        "system-software-update"
    } else if hay.contains("chat")
        || hay.contains("message")
        || hay.contains("telegram")
        || hay.contains("sms")
        || hay.contains("повідомл")
    {
        "mail-unread"
    } else {
        "preferences-system-notifications"
    };

    Image::from_icon_name(fallback)
}

pub(crate) fn resolve_target_desktop_id(item: &NotifItem) -> Option<String> {
    if item.source == "phone" {
        return Some("org.eonos.Phone.desktop".to_string());
    }

    for candidate in [
        item.desktop_entry.as_deref(),
        item.icon.as_deref(),
        Some(item.app.as_str()),
    ]
    .into_iter()
    .flatten()
    {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(desktop_id) = eon_core::pins::resolve_desktop_id_for_app_id(trimmed) {
            return Some(desktop_id);
        }
    }

    let hay = format!(
        "{} {} {}",
        item.app,
        item.desktop_entry.as_deref().unwrap_or(""),
        item.icon.as_deref().unwrap_or("")
    )
    .to_lowercase();
    let mapped = if hay.contains("files") || hay.contains("nautilus") || hay.contains("файли") {
        Some("org.gnome.Nautilus.desktop")
    } else if hay.contains("chromium")
        || hay.contains("chrome")
        || hay.contains("browser")
        || hay.contains("браузер")
    {
        Some("chromium.desktop")
    } else if hay.contains("firefox") {
        Some("firefox.desktop")
    } else if hay.contains("music") || hay.contains("amberol") || hay.contains("музика") {
        Some("io.bassi.Amberol.desktop")
    } else if hay.contains("terminal") || hay.contains("ptyxis") || hay.contains("термінал") {
        Some("org.gnome.Ptyxis.desktop")
    } else if hay.contains("settings") || hay.contains("налаштування") {
        Some("org.eonos.Settings.desktop")
    } else if hay.contains("phone")
        || hay.contains("sailfish")
        || hay.contains("connect")
        || hay.contains("телефон")
    {
        Some("org.eonos.Phone.desktop")
    } else if hay.contains("update") || hay.contains("оновлення") {
        Some("org.eonos.Settings.desktop")
    } else if hay.contains("screenshot") || hay.contains("знімок") {
        Some("org.eonos.Screenshot.desktop")
    } else {
        None
    };
    if let Some(id) = mapped {
        return Some(id.to_string());
    }

    for fallback in [item.desktop_entry.as_deref(), Some(item.app.as_str())]
        .into_iter()
        .flatten()
    {
        let trimmed = fallback.trim();
        let low = trimmed.to_ascii_lowercase();
        if !trimmed.is_empty() && !matches!(low.as_str(), "system" | "notify-send" | "eon os") {
            return Some(trimmed.to_string());
        }
    }

    None
}

pub(crate) fn localize_app_label(item: &NotifItem, raw_app: &str) -> String {
    if let Some(did) = resolve_target_desktop_id(item)
        && let Some(info) = eon_core::pins::find_app_info(&did)
    {
        let name = info.name().to_string();
        if !name.trim().is_empty() {
            return name;
        }
    }
    if let Some(mapped) = crate::i18n::tr_app(raw_app) {
        return mapped.to_string();
    }
    raw_app.to_string()
}

pub(crate) fn activate_notification(item: &NotifItem) {
    if let Some(dbus_id) = item.dbus_id {
        if let Some(ref key) = item.default_action {
            crate::notif_dbus::invoke_action(dbus_id, key);
        }
        crate::notif_dbus::emit_closed(dbus_id, 2);
    }
    if let Some(target) = resolve_target_desktop_id(item) {
        ipc::send(ipc::SOCK_DOCK, &format!("app:activate:{target}"));
    }
}

#[derive(Clone)]
pub struct TopBanner {
    window: Window,
    outer: gtk4::Box,
    revealer: Revealer,
    card_frame: gtk4::Box,
    ambience_bg: DrawingArea,
    stack: Stack,

    // Shared left icon/avatar slot (64x64 square tile matching dock height)
    avatar_slot: gtk4::Box,
    avatar_pic: Picture,
    avatar_fallback_box: gtk4::Box,
    avatar_fallback_icon: Image,
    avatar_initial: Label,

    // Mode 1: Call view
    call_name: Label,
    call_timer_lbl: Label,
    call_answer_btn: Button,
    call_mute_btn: Button,
    call_decline_btn: Button,
    active_call: Rc<RefCell<Option<CallItem>>>,
    call_elapsed_secs: Rc<Cell<u32>>,

    // Mode 2: Phone incoming message view (with quick-reply)
    msg_sender: Label,
    msg_body: Label,
    msg_answer_btn: Button,
    msg_reply_row: gtk4::Box,
    msg_reply_entry: Entry,
    active_notif: Rc<RefCell<Option<NotifItem>>>,

    // Mode 3: System / app notification view (compact single-row mockup layout)
    sys_app_lbl: Label,
    sys_text_lbl: Label,

    // Auto-hide & hover tracking
    hovered: Rc<Cell<bool>>,
    replying: Rc<Cell<bool>>,
    hide_gen: Rc<Cell<u64>>,
    anim_gen: Rc<Cell<u64>>,
}

impl TopBanner {
    pub fn new(app: &adw::Application) -> Self {
        let window = Window::builder()
            .application(app)
            .decorated(false)
            .visible(false)
            .build();
        window.add_css_class("eon-banner-window");

        if gtk4_layer_shell::is_supported() {
            window.init_layer_shell();
            window.set_namespace(Some("eon-banner"));
            window.set_layer(Layer::Overlay);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Left, true);
            window.set_margin(Edge::Top, 0);
            // Dock already reserves its 62px exclusive zone, so margin 0 sits flush against the dock.
            window.set_margin(Edge::Left, 0);
            window.set_exclusive_zone(0);
            window.set_keyboard_mode(KeyboardMode::None);
        }

        // Left square icon/avatar tile (64x64)
        let avatar_pic = Picture::new();
        avatar_pic.set_content_fit(ContentFit::Cover);
        avatar_pic.set_size_request(BANNER_HEIGHT, BANNER_HEIGHT);
        avatar_pic.set_visible(false);

        let avatar_fallback_icon = Image::from_icon_name("system-file-manager");
        avatar_fallback_icon.set_pixel_size(34);
        avatar_fallback_icon.set_halign(Align::Center);
        avatar_fallback_icon.set_valign(Align::Center);
        avatar_fallback_icon.set_vexpand(true);

        let avatar_initial = Label::new(None);
        avatar_initial.add_css_class("eon-banner-avatar-initial");
        avatar_initial.set_halign(Align::Center);
        avatar_initial.set_valign(Align::Center);
        avatar_initial.set_vexpand(true);
        avatar_initial.set_visible(false);

        let avatar_fallback_box = gtk4::Box::new(Orientation::Vertical, 0);
        avatar_fallback_box.add_css_class("eon-banner-avatar-fallback");
        avatar_fallback_box.set_size_request(BANNER_HEIGHT, BANNER_HEIGHT);
        avatar_fallback_box.set_halign(Align::Fill);
        avatar_fallback_box.set_valign(Align::Fill);
        avatar_fallback_box.set_vexpand(true);
        avatar_fallback_box.append(&avatar_fallback_icon);
        avatar_fallback_box.append(&avatar_initial);

        let avatar_slot = gtk4::Box::new(Orientation::Horizontal, 0);
        avatar_slot.add_css_class("eon-banner-avatar-slot");
        avatar_slot.set_size_request(BANNER_HEIGHT, BANNER_HEIGHT);
        avatar_slot.set_valign(Align::Fill);
        avatar_slot.set_overflow(Overflow::Hidden);
        avatar_slot.append(&avatar_pic);
        avatar_slot.append(&avatar_fallback_box);

        // === MODE 1: CALL VIEW (Icon/Avatar | Name | [Answer] [Decline] | ||) ===
        let call_name = Label::new(Some(crate::i18n::tr("Incoming Call")));
        call_name.add_css_class("eon-banner-name");
        call_name.set_halign(Align::Start);
        call_name.set_ellipsize(pango::EllipsizeMode::End);
        call_name.set_max_width_chars(14);

        let call_timer_lbl = Label::new(None);
        call_timer_lbl.add_css_class("eon-banner-sub");
        call_timer_lbl.set_halign(Align::Start);
        call_timer_lbl.set_visible(false);

        let call_name_col = gtk4::Box::new(Orientation::Vertical, 1);
        call_name_col.set_valign(Align::Center);
        call_name_col.set_hexpand(true);
        call_name_col.append(&call_name);
        call_name_col.append(&call_timer_lbl);

        let call_answer_btn = Button::with_label(crate::i18n::tr("Answer"));
        call_answer_btn.add_css_class("eon-banner-pill");
        call_answer_btn.add_css_class("is-answer");
        call_answer_btn.set_valign(Align::Center);

        let call_mute_btn = Button::with_label(crate::i18n::tr("Mute"));
        call_mute_btn.add_css_class("eon-banner-pill");
        call_mute_btn.add_css_class("is-muted-idle");
        call_mute_btn.set_valign(Align::Center);
        call_mute_btn.set_visible(false);

        let call_decline_btn = Button::with_label(crate::i18n::tr("Decline"));
        call_decline_btn.add_css_class("eon-banner-pill");
        call_decline_btn.add_css_class("is-decline");
        call_decline_btn.set_valign(Align::Center);

        let call_page = gtk4::Box::new(Orientation::Horizontal, 10);
        call_page.add_css_class("eon-banner-call-body");
        call_page.set_hexpand(true);
        call_page.set_valign(Align::Center);
        call_page.append(&call_name_col);
        call_page.append(&call_answer_btn);
        call_page.append(&call_mute_btn);
        call_page.append(&call_decline_btn);

        // === MODE 2: PHONE MESSAGE VIEW (Avatar | Sender + [Answer] | Message text | ||) ===
        let msg_sender = Label::new(Some(crate::i18n::tr("Message")));
        msg_sender.add_css_class("eon-banner-name");
        msg_sender.set_halign(Align::Start);
        msg_sender.set_ellipsize(pango::EllipsizeMode::End);
        msg_sender.set_max_width_chars(10);

        let msg_answer_btn = Button::with_label(crate::i18n::tr("Answer"));
        msg_answer_btn.add_css_class("eon-banner-pill");
        msg_answer_btn.add_css_class("is-answer");
        msg_answer_btn.add_css_class("is-compact");
        msg_answer_btn.set_halign(Align::Start);

        let msg_left_col = gtk4::Box::new(Orientation::Vertical, 4);
        msg_left_col.set_valign(Align::Center);
        msg_left_col.append(&msg_sender);
        msg_left_col.append(&msg_answer_btn);

        let msg_body = Label::new(None);
        msg_body.add_css_class("eon-banner-msg-text");
        msg_body.set_halign(Align::Start);
        msg_body.set_valign(Align::Start);
        msg_body.set_xalign(0.0);
        msg_body.set_wrap(true);
        msg_body.set_wrap_mode(pango::WrapMode::WordChar);
        msg_body.set_lines(4);
        msg_body.set_width_chars(24);
        msg_body.set_max_width_chars(46);
        msg_body.set_ellipsize(pango::EllipsizeMode::End);

        let msg_preview_box = gtk4::Box::new(Orientation::Vertical, 0);
        msg_preview_box.add_css_class("eon-banner-msg-box");
        msg_preview_box.set_hexpand(true);
        msg_preview_box.set_vexpand(true);
        msg_preview_box.append(&msg_body);

        let msg_top_row = gtk4::Box::new(Orientation::Horizontal, 10);
        msg_top_row.set_hexpand(true);
        msg_top_row.set_vexpand(true);
        msg_top_row.append(&msg_left_col);
        msg_top_row.append(&msg_preview_box);

        let msg_reply_entry = Entry::builder()
            .placeholder_text(crate::i18n::tr("Reply to message…"))
            .hexpand(true)
            .build();
        msg_reply_entry.add_css_class("eon-banner-reply-entry");
        let msg_send_btn = Button::with_label(crate::i18n::tr("Send"));
        msg_send_btn.add_css_class("eon-banner-pill");
        msg_send_btn.add_css_class("is-answer");
        msg_send_btn.add_css_class("is-compact");

        let msg_reply_row = gtk4::Box::new(Orientation::Horizontal, 6);
        msg_reply_row.add_css_class("eon-banner-reply-row");
        msg_reply_row.set_visible(false);
        msg_reply_row.append(&msg_reply_entry);
        msg_reply_row.append(&msg_send_btn);

        let msg_page = gtk4::Box::new(Orientation::Vertical, 4);
        msg_page.add_css_class("eon-banner-msg-wrap");
        msg_page.set_hexpand(true);
        msg_page.set_vexpand(true);
        msg_page.append(&msg_top_row);
        msg_page.append(&msg_reply_row);

        // === MODE 3: SYSTEM / APP NOTIFICATION VIEW (Icon | App Name   Message | ||) ===
        let sys_app_lbl = Label::new(None);
        sys_app_lbl.add_css_class("eon-banner-name");
        sys_app_lbl.set_halign(Align::Start);
        sys_app_lbl.set_valign(Align::Center);
        sys_app_lbl.set_ellipsize(pango::EllipsizeMode::End);
        sys_app_lbl.set_max_width_chars(24);

        let sys_text_lbl = Label::new(None);
        sys_text_lbl.add_css_class("eon-banner-sys-text");
        sys_text_lbl.set_halign(Align::Start);
        sys_text_lbl.set_valign(Align::Center);
        sys_text_lbl.set_hexpand(true);
        sys_text_lbl.set_xalign(0.0);
        sys_text_lbl.set_wrap(true);
        sys_text_lbl.set_wrap_mode(pango::WrapMode::WordChar);
        sys_text_lbl.set_lines(3);
        sys_text_lbl.set_ellipsize(pango::EllipsizeMode::End);

        let sys_page = gtk4::Box::new(Orientation::Horizontal, 18);
        sys_page.add_css_class("eon-banner-sys-body");
        sys_page.set_hexpand(true);
        sys_page.set_valign(Align::Center);
        sys_page.append(&sys_app_lbl);
        sys_page.append(&sys_text_lbl);

        let stack = Stack::builder()
            .transition_type(StackTransitionType::Crossfade)
            .transition_duration(140)
            .hexpand(true)
            .vexpand(true)
            .build();
        stack.add_named(&call_page, Some("call"));
        stack.add_named(&msg_page, Some("msg"));
        stack.add_named(&sys_page, Some("sys"));

        // Right-edge twin vertical bar dismiss handle `||`
        let grip_bar1 = gtk4::Box::new(Orientation::Vertical, 0);
        grip_bar1.add_css_class("eon-banner-grip-bar");
        let grip_bar2 = gtk4::Box::new(Orientation::Vertical, 0);
        grip_bar2.add_css_class("eon-banner-grip-bar");
        let grip_box = gtk4::Box::new(Orientation::Horizontal, 3);
        grip_box.set_halign(Align::Center);
        grip_box.set_valign(Align::Center);
        grip_box.append(&grip_bar1);
        grip_box.append(&grip_bar2);

        let dismiss_handle = Button::builder()
            .child(&grip_box)
            .has_frame(false)
            .tooltip_text(crate::i18n::tr("Hide"))
            .valign(Align::Fill)
            .build();
        dismiss_handle.add_css_class("eon-banner-grip-btn");

        let card = gtk4::Box::new(Orientation::Horizontal, 0);
        card.add_css_class("eon-banner-card");
        card.add_css_class("is-clickable");
        card.set_hexpand(true);
        card.set_vexpand(true);
        card.append(&avatar_slot);
        card.append(&stack);
        card.append(&dismiss_handle);

        avatar_slot.set_cursor_from_name(Some("pointer"));
        sys_page.set_cursor_from_name(Some("pointer"));
        msg_preview_box.set_cursor_from_name(Some("pointer"));
        call_name_col.set_cursor_from_name(Some("pointer"));

        // Unified Sailfish Ambience frosted-glass backdrop aligned seamlessly with the Dock
        let ambience_bg = crate::build_ambience_backdrop();
        let card_overlay = Overlay::new();
        card_overlay.set_overflow(Overflow::Hidden);
        card_overlay.set_hexpand(true);
        card_overlay.set_vexpand(true);
        card_overlay.set_child(Some(&ambience_bg));
        card_overlay.add_overlay(&card);

        let card_frame = gtk4::Box::new(Orientation::Horizontal, 0);
        card_frame.add_css_class("eon-banner-frame");
        card_frame.set_valign(Align::Start);
        card_frame.set_size_request(BANNER_SYS_WIDTH, BANNER_HEIGHT);
        card_frame.append(&card_overlay);

        let revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideRight)
            .transition_duration(SLIDE_MS)
            .reveal_child(false)
            .halign(Align::Start)
            .valign(Align::Start)
            .child(&card_frame)
            .build();

        // Outer frame holds width + shadow padding so the soft drop shadow renders cleanly
        // without clipping while allowing vertical expansion when long text wraps.
        let outer = gtk4::Box::new(Orientation::Horizontal, 0);
        outer.add_css_class("eon-banner-outer");
        outer.set_size_request(BANNER_SYS_WIDTH + SHADOW_PAD_RIGHT, -1);
        outer.set_halign(Align::Start);
        outer.set_valign(Align::Start);
        outer.append(&revealer);
        window.set_child(Some(&outer));

        let banner = Self {
            window,
            outer,
            revealer,
            card_frame,
            ambience_bg,
            stack,
            avatar_slot,
            avatar_pic,
            avatar_fallback_box,
            avatar_fallback_icon,
            avatar_initial,
            call_name,
            call_timer_lbl,
            call_answer_btn: call_answer_btn.clone(),
            call_mute_btn: call_mute_btn.clone(),
            call_decline_btn: call_decline_btn.clone(),
            active_call: Rc::new(RefCell::new(None)),
            call_elapsed_secs: Rc::new(Cell::new(0)),
            msg_sender,
            msg_body,
            msg_answer_btn: msg_answer_btn.clone(),
            msg_reply_row: msg_reply_row.clone(),
            msg_reply_entry: msg_reply_entry.clone(),
            active_notif: Rc::new(RefCell::new(None)),
            sys_app_lbl,
            sys_text_lbl,
            hovered: Rc::new(Cell::new(false)),
            replying: Rc::new(Cell::new(false)),
            hide_gen: Rc::new(Cell::new(0)),
            anim_gen: Rc::new(Cell::new(0)),
        };

        // Hide window completely once slide-retract animation ends
        let win_hide = banner.window.clone();
        banner.revealer.connect_child_revealed_notify(move |rev| {
            if !rev.is_child_revealed() && !rev.reveals_child() {
                if gtk4_layer_shell::is_supported() {
                    win_hide.set_keyboard_mode(KeyboardMode::None);
                }
                win_hide.set_visible(false);
            }
        });

        // Hover tracking pauses auto-hide for system & message notifications
        let motion = EventControllerMotion::new();
        let hov_enter = Rc::clone(&banner.hovered);
        motion.connect_enter(move |_, _, _| hov_enter.set(true));
        let b_leave = banner.clone();
        motion.connect_leave(move |_| {
            b_leave.hovered.set(false);
            if matches!(b_leave.stack.visible_child_name().as_deref(), Some("msg" | "sys"))
                && !b_leave.replying.get()
            {
                b_leave.schedule_msg_autohide();
            }
        });
        card.add_controller(motion);

        // Escape cancels reply / retracts banner
        let keys = EventControllerKey::new();
        let b_key = banner.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == Key::Escape {
                b_key.retract();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        banner.window.add_controller(keys);

        // Right-edge `||` handle retracts banner smoothly
        let b_dismiss = banner.clone();
        dismiss_handle.connect_clicked(move |_| {
            if let Some(n) = b_dismiss.active_notif.borrow().as_ref()
                && let Some(did) = n.dbus_id
                && matches!(b_dismiss.stack.visible_child_name().as_deref(), Some("msg" | "sys"))
            {
                crate::notif_dbus::emit_closed(did, 2);
            }
            b_dismiss.retract();
        });

        // Interactive click-to-open: clicking banner body or icon jumps straight to the
        // originating app moment (D-Bus ActionInvoked + raise/launch window).
        // Attached only to non-button regions so Answer / Mute / Decline / Reply / `||` stay clean.
        let attach_activate_click = |widget: &gtk4::Widget, is_call_region: bool| {
            let click = GestureClick::new();
            click.set_button(1);
            let b_act = banner.clone();
            click.connect_released(move |_, _, _, _| {
                let mode = b_act.stack.visible_child_name();
                if mode.as_deref() == Some("call") {
                    if is_call_region {
                        ipc::send(ipc::SOCK_DOCK, "app:activate:org.eonos.Phone.desktop");
                    }
                    return;
                }
                let maybe_item = b_act.active_notif.borrow().clone();
                if let Some(item) = maybe_item {
                    let dismiss_id = item.id.clone();
                    activate_notification(&item);
                    ipc::send(ipc::SOCK_CONTROL, &format!("notif:dismiss:{dismiss_id}"));
                    b_act.retract();
                }
            });
            widget.add_controller(click);
        };
        attach_activate_click(banner.avatar_slot.upcast_ref(), true);
        attach_activate_click(sys_page.upcast_ref(), false);
        attach_activate_click(msg_preview_box.upcast_ref(), false);
        attach_activate_click(call_name_col.upcast_ref(), true);

        // Call buttons -> EON Connect IPC
        {
            let ac = Rc::clone(&banner.active_call);
            call_answer_btn.connect_clicked(move |_| {
                if let Some(c) = ac.borrow().as_ref() {
                    ipc::send(
                        ipc::SOCK_CONNECT,
                        &format!("call:answer-laptop:{}:{}", c.device_id, c.call_id),
                    );
                }
            });
        }
        {
            let ac = Rc::clone(&banner.active_call);
            call_mute_btn.connect_clicked(move |_| {
                if let Some(c) = ac.borrow().as_ref() {
                    let act = if c.muted { "unmute" } else { "mute" };
                    ipc::send(
                        ipc::SOCK_CONNECT,
                        &format!("call:{act}:{}:{}", c.device_id, c.call_id),
                    );
                }
            });
        }
        {
            let ac = Rc::clone(&banner.active_call);
            let b_dec = banner.clone();
            call_decline_btn.connect_clicked(move |_| {
                if let Some(c) = ac.borrow().as_ref() {
                    let act = if c.state == "ringing" {
                        "reject"
                    } else {
                        "hangup"
                    };
                    ipc::send(
                        ipc::SOCK_CONNECT,
                        &format!("call:{act}:{}:{}", c.device_id, c.call_id),
                    );
                }
                b_dec.retract();
            });
        }

        // Message "Answer" pill -> opens inline quick-reply bar inside the banner
        {
            let b_ans = banner.clone();
            msg_answer_btn.connect_clicked(move |_| {
                b_ans.replying.set(true);
                b_ans.msg_reply_row.set_visible(true);
                if gtk4_layer_shell::is_supported() {
                    b_ans.window.set_keyboard_mode(KeyboardMode::OnDemand);
                }
                b_ans.msg_reply_entry.grab_focus();
            });
        }

        // Quick-reply Send handler
        let send_reply = {
            let b_send = banner.clone();
            Rc::new(move || {
                let text = b_send.msg_reply_entry.text().trim().to_string();
                if !text.is_empty() {
                    if let Some(n) = b_send.active_notif.borrow().as_ref() {
                        ipc::send(ipc::SOCK_CONNECT, &format!("reply:{}:{text}", n.id));
                    }
                    b_send.msg_reply_entry.set_text("");
                }
                b_send.retract();
            })
        };
        {
            let sr = Rc::clone(&send_reply);
            msg_send_btn.connect_clicked(move |_| sr());
        }
        {
            let sr = Rc::clone(&send_reply);
            msg_reply_entry.connect_activate(move |_| sr());
        }

        // 1-second timer to tick live call duration when in active call
        let b_tick = banner.clone();
        glib::timeout_add_seconds_local(1, move || {
            let is_active = b_tick
                .active_call
                .borrow()
                .as_ref()
                .is_some_and(|c| c.state == "active");
            if is_active {
                let next = b_tick.call_elapsed_secs.get().saturating_add(1);
                b_tick.call_elapsed_secs.set(next);
                let m = next / 60;
                let s = next % 60;
                let audio = b_tick
                    .active_call
                    .borrow()
                    .as_ref()
                    .map(|c| {
                        if c.audio_on_laptop {
                            crate::i18n::tr("Laptop Audio")
                        } else {
                            crate::i18n::tr("Phone")
                        }
                    })
                    .unwrap_or_else(|| crate::i18n::tr("Active"));
                b_tick
                    .call_timer_lbl
                    .set_text(&format!("{m:02}:{s:02} · {audio}"));
                b_tick.call_timer_lbl.set_visible(true);
            }
            glib::ControlFlow::Continue
        });

        banner
    }

    pub fn queue_ambience_redraw(&self) {
        self.ambience_bg.queue_draw();
    }

    fn set_avatar(&self, display_name: &str, avatar_path: Option<&str>) {
        if let Some(p) = avatar_path
            && !p.trim().is_empty()
            && Path::new(p).is_file()
        {
            self.avatar_pic.set_filename(Some(p));
            self.avatar_pic.set_visible(true);
            self.avatar_fallback_box.set_visible(false);
            self.avatar_fallback_box.remove_css_class("is-initial");
            self.avatar_slot.add_css_class("is-photo");
            return;
        }
        self.avatar_pic.set_visible(false);
        self.avatar_fallback_box.set_visible(true);
        self.avatar_slot.remove_css_class("is-photo");
        let initial = display_name
            .trim()
            .chars()
            .next()
            .filter(|c| c.is_alphabetic())
            .map(|c| c.to_uppercase().to_string());
        if let Some(ch) = initial {
            self.avatar_fallback_icon.set_visible(false);
            self.avatar_initial.set_text(&ch);
            self.avatar_initial.set_visible(true);
            self.avatar_fallback_box.add_css_class("is-initial");
        } else {
            self.avatar_initial.set_visible(false);
            self.avatar_fallback_box.remove_css_class("is-initial");
            self.avatar_fallback_icon.set_visible(true);
        }
    }

    fn set_app_icon_slot(&self, item: &NotifItem) {
        // Show image file if explicitly provided via avatar_path or file-path icon hint
        let image_file = item
            .avatar_path
            .as_deref()
            .filter(|p| !p.trim().is_empty() && Path::new(p).is_file())
            .or_else(|| {
                item.icon
                    .as_deref()
                    .filter(|p| p.contains('/') && Path::new(p).is_file())
            });
        if let Some(p) = image_file {
            self.avatar_pic.set_filename(Some(p));
            self.avatar_pic.set_visible(true);
            self.avatar_fallback_box.set_visible(false);
            self.avatar_fallback_box.remove_css_class("is-initial");
            self.avatar_slot.add_css_class("is-photo");
            return;
        }

        // Full-color app icon inside accent-framed 64×64 square tile (never letter initial)
        self.avatar_pic.set_visible(false);
        self.avatar_initial.set_visible(false);
        self.avatar_fallback_box.remove_css_class("is-initial");
        self.avatar_slot.remove_css_class("is-photo");

        let resolved = resolve_notif_icon(item, 36);
        if let Some(gicon) = resolved.gicon() {
            self.avatar_fallback_icon.set_from_gicon(&gicon);
        } else if let Some(name) = resolved.icon_name() {
            self.avatar_fallback_icon.set_icon_name(Some(name.as_str()));
        } else {
            self.avatar_fallback_icon
                .set_icon_name(Some("preferences-system-notifications"));
        }
        self.avatar_fallback_icon.set_pixel_size(36);
        self.avatar_fallback_icon.set_visible(true);
        self.avatar_fallback_box.set_visible(true);
    }

    fn compute_sys_banner_width(&self, app_label: &str, text: &str) -> i32 {
        let max_w = self
            .window
            .native()
            .and_then(|n| n.surface())
            .and_then(|s| Display::default().and_then(|d| d.monitor_at_surface(&s)))
            .or_else(|| {
                Display::default()
                    .and_then(|d| d.monitors().item(0))
                    .and_then(|o| o.downcast::<gtk4::gdk::Monitor>().ok())
            })
            .map(|m| (m.geometry().width() - 160).clamp(BANNER_SYS_WIDTH, BANNER_MAX_WIDTH))
            .unwrap_or(BANNER_MAX_WIDTH);
        let app_chars = app_label.chars().count().min(24) as i32;
        let text_chars = text.chars().count() as i32;
        let estimated = 64 + 22 + 28 + 18 + (app_chars * 8) + (text_chars * 8);
        estimated.clamp(BANNER_SYS_WIDTH.max(BANNER_MIN_WIDTH), max_w)
    }

    fn set_banner_width(&self, width: i32) {
        self.card_frame.set_size_request(width, BANNER_HEIGHT);
        self.outer.set_size_request(width + SHADOW_PAD_RIGHT, -1);
    }

    fn reveal(&self) {
        let token = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(token);
        self.ambience_bg.queue_draw();

        if gtk4_layer_shell::is_supported() {
            self.window.set_layer(Layer::Overlay);
        }

        if !self.window.is_visible() {
            // Start cleanly collapsed behind the clock edge and trigger `set_reveal_child(true)`
            // only AFTER Wayland maps the surface and commits the first 0px frame, so GTK4's
            // live frame clock always animates a smooth 0% -> 100% slide-out instead of snapping.
            self.revealer.set_transition_duration(0);
            self.revealer.set_reveal_child(false);
            self.revealer.set_transition_duration(SLIDE_MS);
            self.window.set_visible(true);
            self.window.present();

            let rev = self.revealer.clone();
            let anim_gen_c = Rc::clone(&self.anim_gen);
            let ticks = Cell::new(0u8);
            self.window.add_tick_callback(move |_, _| {
                if anim_gen_c.get() != token {
                    return glib::ControlFlow::Break;
                }
                let n = ticks.get().saturating_add(1);
                ticks.set(n);
                if n >= 2 {
                    rev.set_reveal_child(true);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        } else {
            self.window.present();
            self.revealer.set_reveal_child(true);
        }
    }

    pub fn retract(&self) {
        let token = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(token);
        self.replying.set(false);
        self.msg_reply_row.set_visible(false);
        if gtk4_layer_shell::is_supported() {
            self.window.set_keyboard_mode(KeyboardMode::None);
        }
        self.revealer.set_reveal_child(false);

        // Guarded fallback hide timer in case Wayland skips child_revealed notification.
        let win = self.window.clone();
        let rev = self.revealer.clone();
        let anim_gen_c = Rc::clone(&self.anim_gen);
        glib::timeout_add_local_once(Duration::from_millis(SLIDE_MS as u64 + 30), move || {
            if anim_gen_c.get() == token && !rev.reveals_child() {
                win.set_visible(false);
            }
        });
    }

    pub fn retract_message_only(&self) {
        if self.active_call.borrow().is_none()
            && matches!(self.stack.visible_child_name().as_deref(), Some("msg" | "sys"))
        {
            self.retract();
        }
    }

    fn schedule_msg_autohide(&self) {
        let token = self.hide_gen.get().wrapping_add(1);
        self.hide_gen.set(token);
        let b = self.clone();
        glib::timeout_add_seconds_local_once(MSG_AUTO_HIDE_SECS as u32, move || {
            if b.hide_gen.get() != token {
                return;
            }
            if matches!(b.stack.visible_child_name().as_deref(), Some("msg" | "sys"))
                && !b.hovered.get()
                && !b.replying.get()
            {
                b.retract();
            }
        });
    }

    pub fn show_call(&self, call: CallItem) {
        let was_active = self
            .active_call
            .borrow()
            .as_ref()
            .is_some_and(|c| c.call_id == call.call_id && c.state == "active");
        if call.state == "active" && !was_active {
            self.call_elapsed_secs.set(0);
        }

        let who = call
            .contact_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&call.number)
            .to_string();

        self.set_banner_width(BANNER_RICH_WIDTH);
        self.set_avatar(&who, call.avatar_path.as_deref());
        self.call_name.set_text(&who);

        let is_ringing = call.state == "ringing";
        self.call_answer_btn.set_visible(is_ringing);
        self.call_mute_btn.set_visible(!is_ringing);
        self.call_mute_btn.set_label(if call.muted {
            crate::i18n::tr("Unmute")
        } else {
            crate::i18n::tr("Mute")
        });
        self.call_decline_btn.set_label(if is_ringing {
            crate::i18n::tr("Decline")
        } else {
            crate::i18n::tr("End")
        });

        if is_ringing {
            self.call_timer_lbl.set_visible(false);
        } else {
            let audio = if call.audio_on_laptop {
                crate::i18n::tr("Laptop Audio")
            } else {
                crate::i18n::tr("Phone")
            };
            let s = self.call_elapsed_secs.get();
            self.call_timer_lbl
                .set_text(&format!("{:02}:{:02} · {audio}", s / 60, s % 60));
            self.call_timer_lbl.set_visible(true);
        }

        *self.active_call.borrow_mut() = Some(call);
        self.replying.set(false);
        self.msg_reply_row.set_visible(false);
        self.stack.set_visible_child_name("call");
        self.reveal();
    }

    pub fn clear_call(&self) {
        *self.active_call.borrow_mut() = None;
        self.call_elapsed_secs.set(0);
        if self.stack.visible_child_name().as_deref() == Some("call") {
            self.retract();
        }
    }

    pub fn show_message(&self, item: NotifItem) {
        // Don't interrupt an active incoming/ongoing call banner
        if self.active_call.borrow().is_some() {
            return;
        }

        let is_phone = item.source == "phone";
        if is_phone {
            let sender = if !item.title.trim().is_empty() {
                item.title.clone()
            } else if !item.app.trim().is_empty() {
                item.app.clone()
            } else {
                "Sailfish OS".to_string()
            };
            let body = if !item.body.trim().is_empty() {
                item.body.clone()
            } else {
                item.app.clone()
            };

            let body_len = body.chars().count() as i32;
            let msg_w = if body_len > 45 {
                (BANNER_RICH_WIDTH + (body_len - 45) * 4).clamp(BANNER_RICH_WIDTH, 560)
            } else {
                BANNER_RICH_WIDTH
            };
            self.set_banner_width(msg_w);
            self.avatar_fallback_icon.set_icon_name(Some("eon-sailfish"));
            self.avatar_fallback_icon.set_pixel_size(34);
            self.set_avatar(&sender, item.avatar_path.as_deref());
            self.msg_sender.set_text(&sender);
            self.msg_body.set_text(&body);
            self.msg_answer_btn.set_visible(true);
            self.msg_reply_row.set_visible(false);
            self.replying.set(false);
            *self.active_notif.borrow_mut() = Some(item);

            self.stack.set_visible_child_name("msg");
        } else {
            let raw_app = item.app.trim();
            let raw_title = item.title.trim();
            let raw_body = item.body.trim();

            let app_lower = raw_app.to_ascii_lowercase();
            let is_generic_app =
                raw_app.is_empty() || app_lower == "notify-send" || app_lower == "system";
            let app_label = if !is_generic_app {
                localize_app_label(&item, raw_app)
            } else {
                crate::i18n::tr_notif_text(raw_title)
            };

            let loc_title = crate::i18n::tr_notif_text(raw_title);
            let loc_body = crate::i18n::tr_notif_text(raw_body);
            let text = if !loc_body.is_empty()
                && !loc_title.is_empty()
                && loc_title.to_lowercase() != app_label.to_lowercase()
                && raw_title.to_lowercase() != raw_app.to_lowercase()
            {
                format!("{loc_title} — {loc_body}")
            } else if !loc_body.is_empty() {
                loc_body
            } else if !is_generic_app {
                loc_title
            } else {
                String::new()
            };

            let width = self.compute_sys_banner_width(&app_label, &text);
            self.set_banner_width(width);
            self.set_app_icon_slot(&item);
            self.sys_app_lbl.set_text(&app_label);
            self.sys_text_lbl.set_text(&text);
            self.sys_text_lbl.set_visible(!text.is_empty());
            self.msg_reply_row.set_visible(false);
            self.replying.set(false);
            *self.active_notif.borrow_mut() = Some(item);

            self.stack.set_visible_child_name("sys");
        }

        self.reveal();
        self.schedule_msg_autohide();
    }
}
