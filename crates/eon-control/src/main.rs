//! EON Control: standalone slide-out Notifications + Brightness/Volume daemon.
//! Stays resident via `app.hold()` and listens on `$XDG_RUNTIME_DIR/eon-control.sock`.

mod banner;
mod mpris;
mod notif_dbus;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use eon_core::ipc;
use eon_core::telemetry::{self, NetKind, TelemetrySnapshot};
use gtk4::cairo;
use gtk4::gdk::{Key, Texture};
use gtk4::gdk_pixbuf::{InterpType, Pixbuf};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Adjustment, Align, Button, ContentFit, DrawingArea, EventControllerKey, GestureClick, Image,
    Label, Orientation, Overflow, Overlay, Picture, PolicyType, Revealer, RevealerTransitionType,
    Scale, ScrolledWindow, Window, pango,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;
use serde::Deserialize;

#[derive(Clone, Deserialize)]
pub(crate) struct CallItem {
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub call_id: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub contact_name: Option<String>,
    #[serde(default)]
    pub audio_on_laptop: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub avatar_path: Option<String>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct NotifItem {
    pub id: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub avatar_path: Option<String>,
}

#[derive(Clone, Deserialize)]
struct ConnectDeviceState {
    #[serde(default)]
    device_name: String,
    #[serde(default)]
    connected: bool,
    #[serde(default)]
    battery_pct: Option<u8>,
}

#[derive(Clone, Deserialize)]
struct ConnectStateFile {
    #[serde(default)]
    devices: Vec<ConnectDeviceState>,
}

fn query_connected_phone() -> Option<(String, Option<u8>)> {
    let rt = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    let path = std::path::PathBuf::from(rt).join("eon-connect-state.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let state: ConnectStateFile = serde_json::from_str(&raw).ok()?;
    state
        .devices
        .into_iter()
        .find(|d| d.connected)
        .map(|d| (d.device_name, d.battery_pct))
}

const APP_ID: &str = "org.eonos.Control";
const PANEL_WIDTH: i32 = 312;
const SLIDE_DURATION_MS: u32 = 240;
const CONTROL_CSS: &str = include_str!("../style.css");

struct AmbienceCache {
    mtime: Option<SystemTime>,
    pixbuf: Option<Pixbuf>,
}

fn ambience_blur_path() -> Option<PathBuf> {
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok()?;
    let p = PathBuf::from(runtime).join("eon-ambience-blur.png");
    p.is_file().then_some(p)
}

fn load_square_cover_texture(path: &str, size: i32) -> Option<Texture> {
    let pb = Pixbuf::from_file(path).ok()?;
    let w = pb.width();
    let h = pb.height();
    let side = w.min(h).max(1);
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    let cropped = pb.new_subpixbuf(x, y, side, side);
    let scaled = cropped.scale_simple(size, size, InterpType::Bilinear)?;
    Some(Texture::for_pixbuf(&scaled))
}

fn build_ambience_backdrop() -> DrawingArea {
    let area = DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_can_target(false);

    let cache = Rc::new(RefCell::new(AmbienceCache {
        mtime: None,
        pixbuf: None,
    }));

    area.set_draw_func(move |widget, cr, w, h| {
        if w <= 0 || h <= 0 {
            return;
        }
        let mut guard = cache.borrow_mut();
        if let Some(path) = ambience_blur_path() {
            let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if guard.pixbuf.is_none() || mtime != guard.mtime {
                if let Ok(pb) = Pixbuf::from_file(&path) {
                    guard.pixbuf = Some(pb);
                    guard.mtime = mtime;
                }
            }
        }

        if let Some(ref pb) = guard.pixbuf {
            let iw = pb.width() as f64;
            let ih = pb.height() as f64;
            if iw > 0.0 && ih > 0.0 {
                // Align the Ambience frosted-glass slice pixel-for-pixel with the live wallpaper
                // immediately to the right of the 62px Dock (matching eon-frame cover math).
                let (mon_w, mon_h) = widget
                    .native()
                    .and_then(|n| n.surface())
                    .and_then(|s| {
                        gtk4::gdk::Display::default().and_then(|d| d.monitor_at_surface(&s))
                    })
                    .map(|m| {
                        let g = m.geometry();
                        (g.width().max(w) as f64, g.height().max(h) as f64)
                    })
                    .unwrap_or_else(|| ((h as f64 * (16.0 / 9.0)).max(w as f64 + 62.0), h as f64));

                let scale = (mon_w / iw).max(mon_h / ih);
                let scaled_w = iw * scale;
                let scaled_h = ih * scale;
                let crop_x = (scaled_w - mon_w) * 0.5;
                let crop_y = (scaled_h - mon_h) * 0.5;
                let dock_offset = 62.0;

                cr.save().ok();
                cr.rectangle(0.0, 0.0, w as f64, h as f64);
                cr.clip();
                cr.translate(-(dock_offset + crop_x), -crop_y);
                cr.scale(scale, scale);
                cr.set_source_pixbuf(pb, 0.0, 0.0);
                cr.source().set_filter(cairo::Filter::Bilinear);
                let _ = cr.paint_with_alpha(0.95);
                cr.restore().ok();
            }
        }
    });

    area
}

#[derive(Clone)]
struct ControlApp {
    window: Window,
    revealer: Revealer,
    ambience_bg: DrawingArea,
    time_label: Label,
    date_label: Label,
    net_icon: Image,
    bt_icon: Image,
    phone_icon: Image,
    bat_icon: Image,
    brightness_scale: Scale,
    volume_scale: Scale,
    mute_btn_icon: Image,
    updating: Rc<Cell<bool>>,
    backlight_info: Rc<RefCell<(Option<String>, u64)>>,
    media_card: gtk4::Box,
    media_cover_pic: Picture,
    media_cover_fallback: Image,
    media_title: Label,
    media_artist: Label,
    media_play_icon: Image,
    media_prev_btn: Button,
    media_next_btn: Button,
    media_shuffle_btn: Button,
    media_repeat_btn: Button,
    media_repeat_icon: Image,
    media_bus: Rc<RefCell<Option<String>>>,
    media_shuffle_state: Rc<Cell<bool>>,
    media_loop_state: Rc<RefCell<String>>,
    last_art_path: Rc<RefCell<Option<String>>>,
    notif_list: gtk4::Box,
    notif_scroll: ScrolledWindow,
    empty_notifs: Label,
    clear_notifs_btn: Button,
    notifs: Rc<RefCell<Vec<NotifItem>>>,
    call_card: gtk4::Box,
    call_title: Label,
    call_sub: Label,
    call_answer_laptop_btn: Button,
    call_answer_phone_btn: Button,
    call_mute_btn: Button,
    call_mute_icon: Image,
    active_call: Rc<RefCell<Option<CallItem>>>,
}

impl ControlApp {
    fn new(app: &adw::Application) -> Self {
        let initial = TelemetrySnapshot::collect();
        let updating = Rc::new(Cell::new(false));
        let backlight_info = Rc::new(RefCell::new((
            initial.backlight_name.clone(),
            initial.backlight_max,
        )));

        let window = Window::builder()
            .application(app)
            .decorated(false)
            .visible(false)
            .build();
        window.add_css_class("eon-drawer-backdrop-window");

        if gtk4_layer_shell::is_supported() {
            window.init_layer_shell();
            window.set_namespace(Some("eon-control"));
            window.set_layer(Layer::Overlay);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Bottom, true);
            window.set_anchor(Edge::Left, true);
            window.set_anchor(Edge::Right, true);
            window.set_exclusive_zone(0);
            window.set_keyboard_mode(KeyboardMode::None);
        } else {
            window.set_default_size(PANEL_WIDTH, 720);
        }

        // 1. Header strip (clock + live status icons)
        let time_label = Label::new(Some(&initial.time_str));
        time_label.add_css_class("eon-cc-time");
        let date_label = Label::new(Some(&initial.date_str));
        date_label.add_css_class("eon-cc-date");

        let header_left = gtk4::Box::new(Orientation::Horizontal, 8);
        header_left.set_valign(Align::Center);
        header_left.append(&time_label);
        header_left.append(&date_label);

        let net_icon = make_status_icon(initial.net_icon_name());
        let bt_icon = make_status_icon(initial.bt_icon_name());
        let phone_icon = make_status_icon("phone-symbolic");
        phone_icon.set_visible(false);
        let bat_icon = make_status_icon(initial.battery_icon_name());

        let settings_btn = Button::builder()
            .child(&make_status_icon("emblem-system-symbolic"))
            .tooltip_text("Settings")
            .has_frame(false)
            .valign(Align::Center)
            .build();
        settings_btn.add_css_class("eon-cc-header-btn");

        let header_right = gtk4::Box::new(Orientation::Horizontal, 8);
        header_right.set_valign(Align::Center);
        header_right.set_hexpand(true);
        header_right.set_halign(Align::End);
        for ic in [&net_icon, &bt_icon, &phone_icon, &bat_icon] {
            header_right.append(ic);
        }
        header_right.append(&settings_btn);

        let header = gtk4::Box::new(Orientation::Horizontal, 0);
        header.add_css_class("eon-cc-header");
        header.append(&header_left);
        header.append(&header_right);

        // 2. Quick sliders card (Brightness & Volume only)
        let bright_adj = Adjustment::new(initial.brightness_pct, 0.05, 1.0, 0.02, 0.1, 0.0);
        let brightness_scale = Scale::new(Orientation::Horizontal, Some(&bright_adj));
        brightness_scale.set_draw_value(false);
        brightness_scale.set_hexpand(true);
        brightness_scale.set_valign(Align::Center);
        brightness_scale.add_css_class("eon-cc-slider");

        let upd_br = Rc::clone(&updating);
        let bl_ref = Rc::clone(&backlight_info);
        brightness_scale.connect_value_changed(move |s| {
            if !upd_br.get() {
                let (name, max_b) = bl_ref.borrow().clone();
                telemetry::apply_brightness(s.value(), name.as_deref(), max_b);
            }
        });

        let (bright_badge, _) = make_round_badge("display-brightness-symbolic", "Brightness");
        bright_badge.set_sensitive(false);

        let bright_row = gtk4::Box::new(Orientation::Horizontal, 10);
        bright_row.add_css_class("eon-cc-slider-row");
        bright_row.append(&brightness_scale);
        bright_row.append(&bright_badge);

        let vol_val = if initial.muted {
            0.0
        } else {
            initial.volume_pct
        };
        let vol_adj = Adjustment::new(vol_val, 0.0, 1.0, 0.02, 0.1, 0.0);
        let volume_scale = Scale::new(Orientation::Horizontal, Some(&vol_adj));
        volume_scale.set_draw_value(false);
        volume_scale.set_hexpand(true);
        volume_scale.set_valign(Align::Center);
        volume_scale.add_css_class("eon-cc-slider");

        let upd_vol = Rc::clone(&updating);
        volume_scale.connect_value_changed(move |s| {
            if !upd_vol.get() {
                telemetry::apply_volume(s.value());
            }
        });

        let (mute_btn, mute_btn_icon) =
            make_round_badge(initial.volume_icon_name(), "Mute / Unmute");
        mute_btn.connect_clicked(|_| telemetry::toggle_mute());

        let vol_row = gtk4::Box::new(Orientation::Horizontal, 10);
        vol_row.add_css_class("eon-cc-slider-row");
        vol_row.append(&volume_scale);
        vol_row.append(&mute_btn);

        let sliders_card = gtk4::Box::new(Orientation::Vertical, 10);
        sliders_card.add_css_class("eon-cc-card");
        sliders_card.append(&bright_row);
        sliders_card.append(&vol_row);

        // 2.5. Live MPRIS Media Playback Widget (Figma Mockup 2: flush square cover left, centered Artist/Track + Shuffle/Prev/Stop/Play/Next/Repeat right)
        let media_bus: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let media_shuffle_state = Rc::new(Cell::new(false));
        let media_loop_state: Rc<RefCell<String>> = Rc::new(RefCell::new("None".to_string()));
        let last_art_path: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

        let media_cover_pic = Picture::new();
        media_cover_pic.set_content_fit(ContentFit::Cover);
        media_cover_pic.set_can_shrink(true);
        media_cover_pic.set_size_request(58, 58);
        media_cover_pic.set_hexpand(false);
        media_cover_pic.set_vexpand(false);
        media_cover_pic.set_visible(false);

        let media_cover_fallback = Image::from_icon_name("audio-x-generic-symbolic");
        media_cover_fallback.set_pixel_size(24);
        media_cover_fallback.set_halign(Align::Center);
        media_cover_fallback.set_valign(Align::Center);
        media_cover_fallback.add_css_class("eon-cc-media-fallback");

        let cover_box = gtk4::Box::new(Orientation::Vertical, 0);
        cover_box.add_css_class("eon-cc-media-cover");
        cover_box.set_size_request(58, 58);
        cover_box.set_hexpand(false);
        cover_box.set_vexpand(false);
        cover_box.set_halign(Align::Center);
        cover_box.set_valign(Align::Center);
        cover_box.set_vexpand(false);
        cover_box.set_overflow(Overflow::Hidden);
        cover_box.append(&media_cover_pic);
        cover_box.append(&media_cover_fallback);

        let cover_btn = Button::builder()
            .child(&cover_box)
            .has_frame(false)
            .tooltip_text("Open Player")
            .build();
        cover_btn.add_css_class("eon-cc-media-raise");

        let media_artist = Label::new(Some("Artist"));
        media_artist.add_css_class("eon-cc-media-artist");
        media_artist.set_halign(Align::Center);
        media_artist.set_ellipsize(pango::EllipsizeMode::End);
        media_artist.set_max_width_chars(22);

        let media_title = Label::new(Some("Track"));
        media_title.add_css_class("eon-cc-media-title");
        media_title.set_halign(Align::Center);
        media_title.set_ellipsize(pango::EllipsizeMode::End);
        media_title.set_max_width_chars(24);

        let media_meta = gtk4::Box::new(Orientation::Vertical, 1);
        media_meta.set_hexpand(true);
        media_meta.set_halign(Align::Center);
        media_meta.append(&media_artist);
        media_meta.append(&media_title);

        let media_raise_btn = Button::builder()
            .child(&media_meta)
            .has_frame(false)
            .hexpand(true)
            .build();
        media_raise_btn.add_css_class("eon-cc-media-raise");

        let make_cc_media_ring = |icon_name: &str, tooltip: &str| -> (Button, Image) {
            let ic = Image::from_icon_name(icon_name);
            ic.set_pixel_size(11);
            let b = Button::builder()
                .child(&ic)
                .tooltip_text(tooltip)
                .has_frame(false)
                .valign(Align::Center)
                .build();
            b.add_css_class("eon-cc-media-ring-btn");
            (b, ic)
        };

        let (media_shuffle_btn, _) =
            make_cc_media_ring("media-playlist-shuffle-symbolic", "Shuffle");
        let (media_prev_btn, _) =
            make_cc_media_ring("media-skip-backward-symbolic", "Previous");
        let (media_stop_btn, _) =
            make_cc_media_ring("media-playback-stop-symbolic", "Stop");
        let (media_play_btn, media_play_icon) =
            make_cc_media_ring("media-playback-start-symbolic", "Play / Pause");
        let (media_next_btn, _) =
            make_cc_media_ring("media-skip-forward-symbolic", "Next");
        let (media_repeat_btn, media_repeat_icon) =
            make_cc_media_ring("media-playlist-repeat-symbolic", "Repeat");

        let media_center_group = gtk4::Box::new(Orientation::Horizontal, 5);
        media_center_group.set_halign(Align::Center);
        media_center_group.append(&media_prev_btn);
        media_center_group.append(&media_stop_btn);
        media_center_group.append(&media_play_btn);
        media_center_group.append(&media_next_btn);

        let media_controls = gtk4::CenterBox::new();
        media_controls.set_hexpand(true);
        media_controls.add_css_class("eon-cc-media-controls");
        media_controls.set_start_widget(Some(&media_shuffle_btn));
        media_controls.set_center_widget(Some(&media_center_group));
        media_controls.set_end_widget(Some(&media_repeat_btn));

        let media_right = gtk4::Box::new(Orientation::Vertical, 2);
        media_right.add_css_class("eon-cc-media-right");
        media_right.set_hexpand(true);
        media_right.set_valign(Align::Center);
        media_right.append(&media_raise_btn);
        media_right.append(&media_controls);

        let media_card = gtk4::Box::new(Orientation::Horizontal, 0);
        media_card.add_css_class("eon-cc-media-card");
        media_card.set_size_request(-1, 58);
        media_card.set_vexpand(false);
        media_card.set_valign(Align::Start);
        media_card.set_visible(false);
        media_card.append(&cover_btn);
        media_card.append(&media_right);

        // 2b. Live Phone Call card (Sailfish OS oFono + Bluetooth HFP hands-free)
        let call_icon = Image::from_icon_name("eon-sailfish");
        call_icon.set_pixel_size(34);
        call_icon.set_valign(Align::Center);

        let call_title = Label::new(Some("Incoming Call"));
        call_title.add_css_class("eon-cc-call-title");
        call_title.set_halign(Align::Start);
        call_title.set_ellipsize(pango::EllipsizeMode::End);

        let call_sub = Label::new(Some("Sailfish OS"));
        call_sub.add_css_class("eon-cc-call-sub");
        call_sub.set_halign(Align::Start);
        call_sub.set_ellipsize(pango::EllipsizeMode::End);

        let call_text = gtk4::Box::new(Orientation::Vertical, 2);
        call_text.set_hexpand(true);
        call_text.set_valign(Align::Center);
        call_text.append(&call_title);
        call_text.append(&call_sub);

        let call_top = gtk4::Box::new(Orientation::Horizontal, 10);
        call_top.append(&call_icon);
        call_top.append(&call_text);

        let call_answer_laptop_ic = Image::from_icon_name("audio-headset-symbolic");
        call_answer_laptop_ic.set_pixel_size(16);
        let call_answer_laptop_btn = Button::builder()
            .child(&call_answer_laptop_ic)
            .tooltip_text("Answer on Laptop (Bluetooth HFP)")
            .has_frame(false)
            .build();
        call_answer_laptop_btn.add_css_class("eon-cc-call-btn");
        call_answer_laptop_btn.add_css_class("is-accept");

        let call_answer_phone_ic = Image::from_icon_name("call-start-symbolic");
        call_answer_phone_ic.set_pixel_size(16);
        let call_answer_phone_btn = Button::builder()
            .child(&call_answer_phone_ic)
            .tooltip_text("Answer on Phone")
            .has_frame(false)
            .build();
        call_answer_phone_btn.add_css_class("eon-cc-call-btn");
        call_answer_phone_btn.add_css_class("is-accept-subtle");

        let call_mute_icon = Image::from_icon_name("microphone-sensitivity-high-symbolic");
        call_mute_icon.set_pixel_size(16);
        let call_mute_btn = Button::builder()
            .child(&call_mute_icon)
            .tooltip_text("Mute / Unmute")
            .has_frame(false)
            .visible(false)
            .build();
        call_mute_btn.add_css_class("eon-cc-call-btn");

        let call_hangup_ic = Image::from_icon_name("call-stop-symbolic");
        call_hangup_ic.set_pixel_size(16);
        let call_hangup_btn = Button::builder()
            .child(&call_hangup_ic)
            .tooltip_text("Decline / Hang Up")
            .has_frame(false)
            .build();
        call_hangup_btn.add_css_class("eon-cc-call-btn");
        call_hangup_btn.add_css_class("is-hangup");

        let call_actions = gtk4::Box::new(Orientation::Horizontal, 10);
        call_actions.set_halign(Align::Center);
        call_actions.append(&call_answer_laptop_btn);
        call_actions.append(&call_answer_phone_btn);
        call_actions.append(&call_mute_btn);
        call_actions.append(&call_hangup_btn);

        let call_card = gtk4::Box::new(Orientation::Vertical, 10);
        call_card.add_css_class("eon-cc-card");
        call_card.add_css_class("eon-cc-call-card");
        call_card.set_visible(false);
        call_card.append(&call_top);
        call_card.append(&call_actions);

        // 3. Notifications card (fills remaining height; live feed for phone & system notifications)
        let notif_title = Label::new(Some("Notifications"));
        notif_title.add_css_class("eon-cc-page-title");
        notif_title.set_halign(Align::Start);
        notif_title.set_hexpand(true);

        let clear_notifs_btn = Button::with_label("Clear");
        clear_notifs_btn.add_css_class("eon-cc-clear-btn");
        clear_notifs_btn.set_valign(Align::Center);
        clear_notifs_btn.set_visible(false);

        let notif_header = gtk4::Box::new(Orientation::Horizontal, 8);
        notif_header.add_css_class("eon-cc-notif-header");
        notif_header.append(&notif_title);
        notif_header.append(&clear_notifs_btn);

        let empty_notifs = Label::new(Some("Here is empty..."));
        empty_notifs.add_css_class("eon-cc-empty");
        empty_notifs.set_halign(Align::Center);
        empty_notifs.set_valign(Align::Center);
        empty_notifs.set_vexpand(true);

        let notif_list = gtk4::Box::new(Orientation::Vertical, 8);
        notif_list.set_valign(Align::Start);

        let notif_scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .vexpand(true)
            .child(&notif_list)
            .build();
        notif_scroll.set_visible(false);

        let bottom_card = gtk4::Box::new(Orientation::Vertical, 0);
        bottom_card.add_css_class("eon-cc-bottom-card");
        bottom_card.set_vexpand(true);
        bottom_card.append(&notif_header);
        bottom_card.append(&empty_notifs);
        bottom_card.append(&notif_scroll);

        let panel = gtk4::Box::new(Orientation::Vertical, 0);
        panel.add_css_class("eon-cc-panel");
        panel.set_size_request(PANEL_WIDTH, -1);
        panel.set_vexpand(true);
        panel.append(&header);
        panel.append(&sliders_card);
        panel.append(&call_card);
        panel.append(&media_card);
        panel.append(&bottom_card);

        let ambience_bg = build_ambience_backdrop();
        let panel_overlay = Overlay::new();
        panel_overlay.set_size_request(PANEL_WIDTH, -1);
        panel_overlay.set_vexpand(true);
        panel_overlay.set_child(Some(&ambience_bg));
        panel_overlay.add_overlay(&panel);
        panel_overlay.set_measure_overlay(&panel, true);

        let revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideRight)
            .transition_duration(SLIDE_DURATION_MS)
            .reveal_child(false)
            .halign(Align::Start)
            .vexpand(true)
            .child(&panel_overlay)
            .build();

        let backdrop = gtk4::Box::new(Orientation::Horizontal, 0);
        backdrop.add_css_class("eon-drawer-backdrop");
        backdrop.set_hexpand(true);
        backdrop.set_vexpand(true);
        backdrop.set_can_target(true);

        let container = gtk4::Box::new(Orientation::Horizontal, 0);
        container.set_hexpand(true);
        container.set_vexpand(true);
        container.append(&revealer);
        container.append(&backdrop);
        window.set_child(Some(&container));

        let cc = Self {
            window,
            revealer,
            ambience_bg,
            time_label,
            date_label,
            net_icon,
            bt_icon,
            phone_icon,
            bat_icon,
            brightness_scale,
            volume_scale,
            mute_btn_icon,
            updating,
            backlight_info,
            media_card,
            media_cover_pic,
            media_cover_fallback,
            media_title,
            media_artist,
            media_play_icon,
            media_prev_btn: media_prev_btn.clone(),
            media_next_btn: media_next_btn.clone(),
            media_shuffle_btn: media_shuffle_btn.clone(),
            media_repeat_btn: media_repeat_btn.clone(),
            media_repeat_icon,
            media_bus: Rc::clone(&media_bus),
            media_shuffle_state: Rc::clone(&media_shuffle_state),
            media_loop_state: Rc::clone(&media_loop_state),
            last_art_path,
            notif_list,
            notif_scroll,
            empty_notifs,
            clear_notifs_btn: clear_notifs_btn.clone(),
            notifs: Rc::new(RefCell::new(Vec::new())),
            call_card,
            call_title,
            call_sub,
            call_answer_laptop_btn: call_answer_laptop_btn.clone(),
            call_answer_phone_btn: call_answer_phone_btn.clone(),
            call_mute_btn: call_mute_btn.clone(),
            call_mute_icon,
            active_call: Rc::new(RefCell::new(None)),
        };

        {
            let ac = Rc::clone(&cc.active_call);
            call_answer_laptop_btn.connect_clicked(move |_| {
                if let Some(c) = ac.borrow().as_ref() {
                    ipc::send(
                        ipc::SOCK_CONNECT,
                        &format!("call:answer-laptop:{}:{}", c.device_id, c.call_id),
                    );
                }
            });
        }
        {
            let ac = Rc::clone(&cc.active_call);
            call_answer_phone_btn.connect_clicked(move |_| {
                if let Some(c) = ac.borrow().as_ref() {
                    ipc::send(
                        ipc::SOCK_CONNECT,
                        &format!("call:answer:{}:{}", c.device_id, c.call_id),
                    );
                }
            });
        }
        {
            let ac = Rc::clone(&cc.active_call);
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
            let ac = Rc::clone(&cc.active_call);
            call_hangup_btn.connect_clicked(move |_| {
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
            });
        }

        {
            let cc_clear = cc.clone();
            clear_notifs_btn.connect_clicked(move |_| {
                cc_clear.clear_notifications();
            });
        }

        {
            let bus_ref = Rc::clone(&media_bus);
            let cc_raise = cc.clone();
            cover_btn.connect_clicked(move |_| {
                if let Some(bus) = bus_ref.borrow().clone() {
                    mpris::raise_player(&bus);
                    cc_raise.close();
                }
            });
        }
        {
            let bus_ref = Rc::clone(&media_bus);
            let cc_raise = cc.clone();
            media_raise_btn.connect_clicked(move |_| {
                if let Some(bus) = bus_ref.borrow().clone() {
                    mpris::raise_player(&bus);
                    cc_raise.close();
                }
            });
        }
        {
            let bus_ref = Rc::clone(&media_bus);
            let shuf_ref = Rc::clone(&media_shuffle_state);
            let cc_ref = cc.clone();
            media_shuffle_btn.connect_clicked(move |_| {
                if let Some(bus) = bus_ref.borrow().clone() {
                    let next = !shuf_ref.get();
                    mpris::set_player_prop(&bus, "Shuffle", next.to_variant());
                    let cc_delay = cc_ref.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
                        cc_delay.refresh_media();
                    });
                }
            });
        }
        {
            let bus_ref = Rc::clone(&media_bus);
            let cc_ref = cc.clone();
            media_stop_btn.connect_clicked(move |_| {
                if let Some(bus) = bus_ref.borrow().clone() {
                    mpris::call_player(&bus, "Stop");
                    let cc_delay = cc_ref.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
                        cc_delay.refresh_media();
                    });
                }
            });
        }
        {
            let bus_ref = Rc::clone(&media_bus);
            let loop_ref = Rc::clone(&media_loop_state);
            let cc_ref = cc.clone();
            media_repeat_btn.connect_clicked(move |_| {
                if let Some(bus) = bus_ref.borrow().clone() {
                    let next = match loop_ref.borrow().as_str() {
                        "None" => "Playlist",
                        "Playlist" => "Track",
                        _ => "None",
                    };
                    mpris::set_player_prop(&bus, "LoopStatus", next.to_variant());
                    let cc_delay = cc_ref.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
                        cc_delay.refresh_media();
                    });
                }
            });
        }
        {
            let bus_ref = Rc::clone(&media_bus);
            let cc_ref = cc.clone();
            media_prev_btn.connect_clicked(move |_| {
                if let Some(bus) = bus_ref.borrow().clone() {
                    mpris::call_player(&bus, "Previous");
                    let cc_delay = cc_ref.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(160), move || {
                        cc_delay.refresh_media();
                    });
                }
            });
        }
        {
            let bus_ref = Rc::clone(&media_bus);
            let cc_ref = cc.clone();
            media_play_btn.connect_clicked(move |_| {
                if let Some(bus) = bus_ref.borrow().clone() {
                    mpris::call_player(&bus, "PlayPause");
                    let cc_delay = cc_ref.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
                        cc_delay.refresh_media();
                    });
                }
            });
        }
        {
            let bus_ref = Rc::clone(&media_bus);
            let cc_ref = cc.clone();
            media_next_btn.connect_clicked(move |_| {
                if let Some(bus) = bus_ref.borrow().clone() {
                    mpris::call_player(&bus, "Next");
                    let cc_delay = cc_ref.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(160), move || {
                        cc_delay.refresh_media();
                    });
                }
            });
        }

        let cc_settings = cc.clone();
        settings_btn.connect_clicked(move |_| {
            cc_settings.close();
            let _ = std::process::Command::new("eon-settings")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        });

        let win_hide = cc.window.clone();
        cc.revealer.connect_child_revealed_notify(move |rev| {
            if !rev.is_child_revealed() && !rev.reveals_child() {
                if gtk4_layer_shell::is_supported() {
                    win_hide.set_keyboard_mode(KeyboardMode::None);
                }
                win_hide.set_visible(false);
            }
        });

        let click_out = GestureClick::new();
        click_out.set_button(0);
        click_out.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let cc_out = cc.clone();
        click_out.connect_pressed(move |_, _, _, _| cc_out.close());
        backdrop.add_controller(click_out);

        let win_click = GestureClick::new();
        win_click.set_button(0);
        win_click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let cc_win = cc.clone();
        let rev_w = cc.revealer.clone();
        win_click.connect_pressed(move |_, _, x, _| {
            let panel_w = rev_w.width().max(PANEL_WIDTH) as f64;
            if x > panel_w {
                cc_win.close();
            }
        });
        container.add_controller(win_click);

        let keys = EventControllerKey::new();
        let cc_key = cc.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == Key::Escape {
                cc_key.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        cc.window.add_controller(keys);

        cc.update_header_icons(&initial);
        cc
    }

    fn update_call(&self, call: Option<CallItem>) {
        *self.active_call.borrow_mut() = call.clone();
        match call {
            Some(c) => {
                let who = c
                    .contact_name
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&c.number);
                self.call_title.set_text(who);
                let state_lbl = match c.state.as_str() {
                    "ringing" => format!("Incoming call · {}", c.device_name),
                    "dialing" => format!("Dialing · {}", c.device_name),
                    "active" if c.audio_on_laptop => {
                        format!("On call · Laptop Audio ({})", c.device_name)
                    }
                    "active" => format!("On call · {}", c.device_name),
                    _ => c.device_name.clone(),
                };
                self.call_sub.set_text(&state_lbl);
                let is_ringing = c.state == "ringing";
                self.call_answer_laptop_btn.set_visible(is_ringing);
                self.call_answer_phone_btn.set_visible(is_ringing);
                self.call_mute_btn.set_visible(!is_ringing);
                self.call_mute_icon.set_icon_name(Some(if c.muted {
                    "microphone-disabled-symbolic"
                } else {
                    "microphone-sensitivity-high-symbolic"
                }));
                self.call_card.set_visible(true);
            }
            None => {
                self.call_card.set_visible(false);
            }
        }
    }

    fn is_open(&self) -> bool {
        self.revealer.reveals_child()
    }

    fn toggle(&self) {
        if self.is_open() {
            self.close();
        } else {
            self.open();
        }
    }

    fn open(&self) {
        if self.revealer.reveals_child() {
            return;
        }
        ipc::send(ipc::SOCK_DRAWER, "close");
        let snap = TelemetrySnapshot::collect();
        self.update_snapshot(&snap);
        self.refresh_media();
        self.ambience_bg.queue_draw();

        if gtk4_layer_shell::is_supported() {
            self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        }
        self.window.set_visible(true);
        self.window.present();
        let rev = self.revealer.clone();
        glib::idle_add_local_once(move || rev.set_reveal_child(true));
        ipc::send(ipc::SOCK_DOCK, "control:open");
    }

    fn close(&self) {
        if !self.revealer.reveals_child() && !self.window.is_visible() {
            return;
        }
        self.revealer.set_reveal_child(false);
        ipc::send(ipc::SOCK_DOCK, "control:closed");
    }

    fn update_header_icons(&self, snap: &TelemetrySnapshot) {
        // Network: show Ethernet when wired, Wi-Fi when active/enabled, hidden otherwise.
        match snap.net_kind {
            NetKind::Ethernet => {
                self.net_icon.set_icon_name(Some("network-wired-symbolic"));
                self.net_icon.remove_css_class("is-disabled");
                self.net_icon.set_visible(true);
            }
            NetKind::Wifi(_) => {
                self.net_icon.set_icon_name(Some(snap.net_icon_name()));
                self.net_icon.remove_css_class("is-disabled");
                self.net_icon.set_visible(true);
            }
            NetKind::Offline if snap.wifi_enabled => {
                self.net_icon
                    .set_icon_name(Some("network-wireless-signal-none-symbolic"));
                self.net_icon.remove_css_class("is-disabled");
                self.net_icon.set_visible(true);
            }
            NetKind::Offline => {
                self.net_icon.set_visible(false);
            }
        }

        // Bluetooth: bright when enabled/connected, greyed out when disabled.
        if snap.bt_enabled || snap.bt_connected {
            self.bt_icon.set_icon_name(Some("bluetooth-active-symbolic"));
            self.bt_icon.remove_css_class("is-disabled");
        } else {
            self.bt_icon
                .set_icon_name(Some("bluetooth-disabled-symbolic"));
            self.bt_icon.add_css_class("is-disabled");
        }

        // Phone (EON Connect): visible only while connected, completely hidden when disconnected.
        if let Some((name, bat)) = query_connected_phone() {
            self.phone_icon.set_icon_name(Some("phone-symbolic"));
            self.phone_icon.add_css_class("is-connected");
            let tip = match bat {
                Some(pct) => format!("{name} · {pct}%"),
                None => name,
            };
            self.phone_icon.set_tooltip_text(Some(&tip));
            self.phone_icon.set_visible(true);
        } else {
            self.phone_icon.remove_css_class("is-connected");
            self.phone_icon.set_tooltip_text(None);
            self.phone_icon.set_visible(false);
        }

        self.bat_icon.set_icon_name(Some(snap.battery_icon_name()));
    }

    fn update_snapshot(&self, snap: &TelemetrySnapshot) {
        self.updating.set(true);
        self.time_label.set_text(&snap.time_str);
        self.date_label.set_text(&snap.date_str);
        self.update_header_icons(snap);
        self.brightness_scale.set_value(snap.brightness_pct);
        self.volume_scale
            .set_value(if snap.muted { 0.0 } else { snap.volume_pct });
        self.mute_btn_icon.set_icon_name(Some(snap.volume_icon_name()));
        *self.backlight_info.borrow_mut() = (snap.backlight_name.clone(), snap.backlight_max);
        self.updating.set(false);
    }

    fn refresh_media(&self) {
        match mpris::query_active() {
            Some(st) => {
                *self.media_bus.borrow_mut() = Some(st.bus_name);
                self.media_title.set_text(&st.title);
                self.media_artist.set_text(&st.artist);
                self.media_play_icon.set_icon_name(Some(if st.playing {
                    "media-playback-pause-symbolic"
                } else {
                    "media-playback-start-symbolic"
                }));
                self.media_prev_btn.set_sensitive(st.can_prev);
                self.media_next_btn.set_sensitive(st.can_next);

                self.media_shuffle_state.set(st.shuffle);
                if st.shuffle {
                    self.media_shuffle_btn.add_css_class("is-active");
                } else {
                    self.media_shuffle_btn.remove_css_class("is-active");
                }

                *self.media_loop_state.borrow_mut() = st.loop_status.clone();
                if st.loop_status != "None" {
                    self.media_repeat_btn.add_css_class("is-active");
                } else {
                    self.media_repeat_btn.remove_css_class("is-active");
                }
                self.media_repeat_icon.set_icon_name(Some(
                    if st.loop_status == "Track" {
                        "media-playlist-repeat-song-symbolic"
                    } else {
                        "media-playlist-repeat-symbolic"
                    },
                ));

                if *self.last_art_path.borrow() != st.art_path {
                    *self.last_art_path.borrow_mut() = st.art_path.clone();
                    if let Some(ref p) = st.art_path
                        && let Some(tex) = load_square_cover_texture(p, 58)
                    {
                        self.media_cover_pic.set_paintable(Some(&tex));
                        self.media_cover_pic.set_visible(true);
                        self.media_cover_fallback.set_visible(false);
                    } else {
                        self.media_cover_pic.set_paintable(None::<&Texture>);
                        self.media_cover_pic.set_visible(false);
                        self.media_cover_fallback.set_visible(true);
                    }
                }
                self.media_card.set_visible(true);
            }
            None => {
                *self.media_bus.borrow_mut() = None;
                self.media_card.set_visible(false);
            }
        }
    }

    fn add_notification(&self, item: NotifItem) {
        {
            let mut list = self.notifs.borrow_mut();
            list.retain(|n| n.id != item.id);
            list.insert(0, item);
            if list.len() > 25 {
                list.truncate(25);
            }
        }
        self.render_notifications();
    }

    fn dismiss_notification(&self, id: &str) {
        self.notifs.borrow_mut().retain(|n| n.id != id);
        self.render_notifications();
    }

    fn clear_notifications(&self) {
        self.notifs.borrow_mut().clear();
        self.render_notifications();
    }

    fn render_notifications(&self) {
        while let Some(child) = self.notif_list.first_child() {
            self.notif_list.remove(&child);
        }
        let items = self.notifs.borrow().clone();
        let has_items = !items.is_empty();
        self.empty_notifs.set_visible(!has_items);
        self.notif_scroll.set_visible(has_items);
        self.clear_notifs_btn.set_visible(has_items);

        for item in items {
            let card = gtk4::Box::new(Orientation::Vertical, 4);
            card.add_css_class("eon-cc-notif-item");
            if item.source == "phone" {
                card.add_css_class("is-phone");
            }

            let top = gtk4::Box::new(Orientation::Horizontal, 6);
            let icon_name = if item.source == "phone" {
                "phone-symbolic"
            } else {
                "preferences-system-notifications-symbolic"
            };
            let ic = Image::from_icon_name(icon_name);
            ic.set_pixel_size(13);
            ic.add_css_class("eon-cc-notif-icon");

            let app_lbl = Label::new(Some(if item.app.is_empty() {
                "Notification"
            } else {
                &item.app
            }));
            app_lbl.add_css_class("eon-cc-notif-app");
            app_lbl.set_halign(Align::Start);
            app_lbl.set_hexpand(true);
            app_lbl.set_ellipsize(pango::EllipsizeMode::End);

            let close_ic = Image::from_icon_name("window-close-symbolic");
            close_ic.set_pixel_size(12);
            let dismiss_btn = Button::builder()
                .child(&close_ic)
                .has_frame(false)
                .tooltip_text("Dismiss")
                .build();
            dismiss_btn.add_css_class("eon-cc-notif-dismiss");
            let cc_d = self.clone();
            let id_d = item.id.clone();
            dismiss_btn.connect_clicked(move |_| cc_d.dismiss_notification(&id_d));

            top.append(&ic);
            top.append(&app_lbl);
            top.append(&dismiss_btn);
            card.append(&top);

            if !item.title.is_empty() {
                let title_lbl = Label::new(Some(&item.title));
                title_lbl.add_css_class("eon-cc-notif-title");
                title_lbl.set_halign(Align::Start);
                title_lbl.set_wrap(true);
                title_lbl.set_xalign(0.0);
                card.append(&title_lbl);
            }
            if !item.body.is_empty() {
                let body_lbl = Label::new(Some(&item.body));
                body_lbl.add_css_class("eon-cc-notif-body");
                body_lbl.set_halign(Align::Start);
                body_lbl.set_wrap(true);
                body_lbl.set_xalign(0.0);
                card.append(&body_lbl);
            }

            self.notif_list.append(&card);
        }
    }
}

fn make_status_icon(name: &str) -> Image {
    let img = Image::from_icon_name(name);
    img.set_pixel_size(15);
    img.add_css_class("eon-cc-status-icon");
    img
}

fn make_round_badge(icon_name: &str, tooltip: &str) -> (Button, Image) {
    let icon = Image::from_icon_name(icon_name);
    icon.set_pixel_size(15);
    let btn = Button::builder()
        .child(&icon)
        .tooltip_text(tooltip)
        .valign(Align::Center)
        .build();
    btn.add_css_class("eon-cc-badge");
    (btn, icon)
}

fn build_ui(app: &adw::Application) {
    if !app.windows().is_empty() {
        return;
    }
    let _guard = app.hold();
    std::mem::forget(_guard);

    eon_core::init_dark_theme(CONTROL_CSS);
    if let Some(display) = gtk4::gdk::Display::default() {
        let theme = gtk4::IconTheme::for_display(&display);
        theme.add_search_path("/workspace/share/icons");
    }
    let cc = ControlApp::new(app);
    let top_banner = banner::TopBanner::new(app);

    // Register native org.freedesktop.Notifications D-Bus service so ALL system & app
    // notifications smoothly slide out on Layer::Overlay above maximized/fullscreen windows.
    {
        let cc_db = cc.clone();
        let bn_db = top_banner.clone();
        let cc_cl = cc.clone();
        notif_dbus::start_dbus_server(
            move |item| {
                bn_db.show_message(item.clone());
                cc_db.add_notification(item);
            },
            move |id| {
                cc_cl.dismiss_notification(&id);
            },
        );
    }

    let cc_poll = cc.clone();
    glib::timeout_add_seconds_local(2, move || {
        if cc_poll.is_open() {
            cc_poll.update_snapshot(&TelemetrySnapshot::collect());
            cc_poll.refresh_media();
        }
        glib::ControlFlow::Continue
    });

    let cc_ipc = cc.clone();
    let banner_ipc = top_banner.clone();
    ipc::listen(ipc::SOCK_CONTROL, move |msg| match msg.as_str() {
        "toggle" => {
            if !cc_ipc.is_open() {
                banner_ipc.retract_message_only();
            }
            cc_ipc.toggle();
        }
        "open" => {
            banner_ipc.retract_message_only();
            cc_ipc.open();
        }
        "close" => cc_ipc.close(),
        "notif:clear" => cc_ipc.clear_notifications(),
        other if other.starts_with("notif:add:") => {
            if let Some(json) = other.strip_prefix("notif:add:")
                && let Ok(item) = serde_json::from_str::<NotifItem>(json)
            {
                banner_ipc.show_message(item.clone());
                cc_ipc.add_notification(item);
            }
        }
        other if other.starts_with("notif:dismiss:") => {
            if let Some(id) = other.strip_prefix("notif:dismiss:") {
                cc_ipc.dismiss_notification(id);
            }
        }
        "call:clear" => {
            cc_ipc.update_call(None);
            banner_ipc.clear_call();
        }
        other if other.starts_with("call:update:") => {
            if let Some(json) = other.strip_prefix("call:update:")
                && let Ok(call) = serde_json::from_str::<CallItem>(json)
            {
                banner_ipc.show_call(call.clone());
                cc_ipc.update_call(Some(call));
            }
        }
        _ => {}
    });
}

fn main() -> glib::ExitCode {
    if std::env::args().any(|a| a == "--toggle") {
        ipc::send(ipc::SOCK_CONTROL, "toggle");
        return glib::ExitCode::SUCCESS;
    }
    if std::env::args().any(|a| a == "--open") {
        ipc::send(ipc::SOCK_CONTROL, "open");
        return glib::ExitCode::SUCCESS;
    }
    if std::env::args().any(|a| a == "--close") {
        ipc::send(ipc::SOCK_CONTROL, "close");
        return glib::ExitCode::SUCCESS;
    }

    let Some(_instance_lock) = ipc::acquire_single_instance("eon-control") else {
        return glib::ExitCode::SUCCESS;
    };

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}
