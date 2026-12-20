//! EON Control: standalone slide-out Control Center + Notifications + eon-settings daemon.
//! Stays resident via `app.hold()` and listens on `$XDG_RUNTIME_DIR/eon-control.sock`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use eon_core::ipc;
use eon_core::telemetry::{self, TelemetrySnapshot};
use eon_settings::SettingsView;
use gtk4::gdk::Key;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Adjustment, Align, Button, EventControllerKey, GestureClick, Image, Label, Orientation,
    Revealer, RevealerTransitionType, Scale, Stack, StackTransitionType, Window,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;

const APP_ID: &str = "org.eonos.Control";
const PANEL_WIDTH: i32 = 312;
const SLIDE_DURATION_MS: u32 = 240;
const CONTROL_CSS: &str = include_str!("../style.css");

#[derive(Clone)]
struct ControlApp {
    window: Window,
    revealer: Revealer,
    tab_stack: Stack,
    tab_cc_btn: Button,
    tab_notif_btn: Button,
    settings: SettingsView,
    time_label: Label,
    date_label: Label,
    net_icon: Image,
    bt_icon: Image,
    vol_icon: Image,
    bat_icon: Image,
    brightness_scale: Scale,
    volume_scale: Scale,
    mute_btn_icon: Image,
    updating: Rc<Cell<bool>>,
    backlight_info: Rc<RefCell<(Option<String>, u64)>>,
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
            window.set_layer(Layer::Top);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Bottom, true);
            window.set_anchor(Edge::Left, true);
            window.set_anchor(Edge::Right, true);
            window.set_exclusive_zone(0);
            window.set_keyboard_mode(KeyboardMode::None);
        } else {
            window.set_default_size(PANEL_WIDTH, 720);
        }

        // 1. Header strip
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
        let disp_icon = make_status_icon("video-display-symbolic");
        let vol_icon = make_status_icon(initial.volume_icon_name());
        let bat_icon = make_status_icon(initial.battery_icon_name());

        let header_right = gtk4::Box::new(Orientation::Horizontal, 8);
        header_right.set_valign(Align::Center);
        header_right.set_hexpand(true);
        header_right.set_halign(Align::End);
        for ic in [&net_icon, &bt_icon, &disp_icon, &vol_icon, &bat_icon] {
            header_right.append(ic);
        }

        let header = gtk4::Box::new(Orientation::Horizontal, 0);
        header.add_css_class("eon-cc-header");
        header.append(&header_left);
        header.append(&header_right);

        // 2. Tabs + sliders card
        let tab_cc_btn = Button::with_label("Control center");
        tab_cc_btn.add_css_class("eon-cc-tab");
        tab_cc_btn.add_css_class("is-active");
        tab_cc_btn.set_hexpand(true);

        let tab_notif_btn = Button::with_label("Notifications");
        tab_notif_btn.add_css_class("eon-cc-tab");
        tab_notif_btn.set_hexpand(true);

        let tabs_row = gtk4::Box::new(Orientation::Horizontal, 10);
        tabs_row.set_homogeneous(true);
        tabs_row.append(&tab_cc_btn);
        tabs_row.append(&tab_notif_btn);

        let settings = SettingsView::new(&initial);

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

        let (bright_badge, _) = make_round_badge("display-brightness-symbolic", "Display");
        let settings_disp = settings.clone();
        bright_badge.connect_clicked(move |_| settings_disp.expand("display"));

        let bright_row = gtk4::Box::new(Orientation::Horizontal, 10);
        bright_row.add_css_class("eon-cc-slider-row");
        bright_row.append(&brightness_scale);
        bright_row.append(&bright_badge);

        let vol_val = if initial.muted { 0.0 } else { initial.volume_pct };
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

        let cc_card = gtk4::Box::new(Orientation::Vertical, 10);
        cc_card.add_css_class("eon-cc-card");
        cc_card.append(&tabs_row);
        cc_card.append(&bright_row);
        cc_card.append(&vol_row);

        // 3. Bottom rounded card: `eon-settings` vs `Notifications`
        let notif_title = Label::new(Some("Notifications"));
        notif_title.add_css_class("eon-cc-page-title");
        notif_title.set_halign(Align::Center);

        let empty_notifs = Label::new(Some("Here is empty..."));
        empty_notifs.add_css_class("eon-cc-empty");
        empty_notifs.set_halign(Align::Center);
        empty_notifs.set_valign(Align::Center);
        empty_notifs.set_vexpand(true);

        let notif_page = gtk4::Box::new(Orientation::Vertical, 0);
        notif_page.set_vexpand(true);
        notif_page.append(&notif_title);
        notif_page.append(&empty_notifs);

        let tab_stack = Stack::builder()
            .transition_type(StackTransitionType::Crossfade)
            .transition_duration(160)
            .vexpand(true)
            .build();
        tab_stack.add_named(settings.widget(), Some("settings"));
        tab_stack.add_named(&notif_page, Some("notifications"));
        tab_stack.set_visible_child_name("settings");

        let bottom_card = gtk4::Box::new(Orientation::Vertical, 0);
        bottom_card.add_css_class("eon-cc-bottom-card");
        bottom_card.set_vexpand(true);
        bottom_card.append(&tab_stack);

        let panel = gtk4::Box::new(Orientation::Vertical, 0);
        panel.add_css_class("eon-cc-panel");
        panel.set_size_request(PANEL_WIDTH, -1);
        panel.set_vexpand(true);
        panel.append(&header);
        panel.append(&cc_card);
        panel.append(&bottom_card);

        let revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideRight)
            .transition_duration(SLIDE_DURATION_MS)
            .reveal_child(false)
            .halign(Align::Start)
            .vexpand(true)
            .child(&panel)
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
            tab_stack,
            tab_cc_btn,
            tab_notif_btn,
            settings,
            time_label,
            date_label,
            net_icon,
            bt_icon,
            vol_icon,
            bat_icon,
            brightness_scale,
            volume_scale,
            mute_btn_icon,
            updating,
            backlight_info,
        };

        let cc_tab1 = cc.clone();
        cc.tab_cc_btn
            .connect_clicked(move |_| cc_tab1.select_tab("settings"));
        let cc_tab2 = cc.clone();
        cc.tab_notif_btn
            .connect_clicked(move |_| cc_tab2.select_tab("notifications"));

        let win_hide = cc.window.clone();
        let settings_reset = cc.settings.clone();
        cc.revealer.connect_child_revealed_notify(move |rev| {
            if !rev.is_child_revealed() && !rev.reveals_child() {
                if gtk4_layer_shell::is_supported() {
                    win_hide.set_keyboard_mode(KeyboardMode::None);
                }
                settings_reset.collapse_all();
                win_hide.set_visible(false);
            }
        });

        let click_out = GestureClick::new();
        click_out.set_button(0);
        let cc_out = cc.clone();
        click_out.connect_pressed(move |_, _, _, _| cc_out.close());
        backdrop.add_controller(click_out);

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

        cc
    }

    fn select_tab(&self, name: &str) {
        self.tab_stack.set_visible_child_name(name);
        if name == "notifications" {
            self.tab_notif_btn.add_css_class("is-active");
            self.tab_cc_btn.remove_css_class("is-active");
        } else {
            self.tab_cc_btn.add_css_class("is-active");
            self.tab_notif_btn.remove_css_class("is-active");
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
        ipc::send(ipc::SOCK_DRAWER, "close");
        let snap = TelemetrySnapshot::collect();
        self.update_snapshot(&snap);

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

    fn update_snapshot(&self, snap: &TelemetrySnapshot) {
        self.updating.set(true);
        self.time_label.set_text(&snap.time_str);
        self.date_label.set_text(&snap.date_str);
        self.net_icon.set_icon_name(Some(snap.net_icon_name()));
        self.bt_icon.set_icon_name(Some(snap.bt_icon_name()));
        self.vol_icon.set_icon_name(Some(snap.volume_icon_name()));
        self.bat_icon.set_icon_name(Some(snap.battery_icon_name()));
        self.brightness_scale.set_value(snap.brightness_pct);
        self.volume_scale
            .set_value(if snap.muted { 0.0 } else { snap.volume_pct });
        self.mute_btn_icon.set_icon_name(Some(snap.volume_icon_name()));
        *self.backlight_info.borrow_mut() = (snap.backlight_name.clone(), snap.backlight_max);
        self.settings.update_snapshot(snap);
        self.updating.set(false);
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
    // Keep daemon resident while the slide-out window is hidden.
    let _guard = app.hold();
    std::mem::forget(_guard);

    eon_core::init_dark_theme(CONTROL_CSS);
    let cc = ControlApp::new(app);

    let cc_poll = cc.clone();
    glib::timeout_add_seconds_local(2, move || {
        if cc_poll.is_open() {
            cc_poll.update_snapshot(&TelemetrySnapshot::collect());
        }
        glib::ControlFlow::Continue
    });

    let cc_ipc = cc.clone();
    ipc::listen(ipc::SOCK_CONTROL, move |msg| match msg.as_str() {
        "toggle" => cc_ipc.toggle(),
        "open" => cc_ipc.open(),
        "close" => cc_ipc.close(),
        _ => {}
    });
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}
