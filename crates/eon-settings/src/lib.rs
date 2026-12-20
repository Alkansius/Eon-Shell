//! Modular inline-accordion Settings widget embedded inside `eon-control`.
//! Designed as an isolated crate so settings sections can evolve independently.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use eon_core::telemetry::{self, NetKind, TelemetrySnapshot};
use gtk4::gio::prelude::AppInfoExt;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Button, Image, Label, Orientation, PolicyType, Revealer, RevealerTransitionType,
    ScrolledWindow, Switch, gio,
};

const ACCORDION_MS: u32 = 220;

#[derive(Clone)]
struct AccordionItem {
    id: &'static str,
    revealer: Revealer,
    chevron: Image,
}

#[derive(Clone)]
struct AccordionGroup {
    items: Rc<RefCell<Vec<AccordionItem>>>,
}

impl AccordionGroup {
    fn new() -> Self {
        Self {
            items: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn register(&self, item: AccordionItem) {
        self.items.borrow_mut().push(item);
    }

    fn toggle(&self, target_id: &str) {
        for item in self.items.borrow().iter() {
            if item.id == target_id {
                let next = !item.revealer.reveals_child();
                item.revealer.set_reveal_child(next);
                item.chevron.set_icon_name(Some(if next {
                    "go-down-symbolic"
                } else {
                    "go-next-symbolic"
                }));
            } else if item.revealer.reveals_child() {
                item.revealer.set_reveal_child(false);
                item.chevron.set_icon_name(Some("go-next-symbolic"));
            }
        }
    }

    fn expand(&self, target_id: &str) {
        for item in self.items.borrow().iter() {
            let open = item.id == target_id;
            item.revealer.set_reveal_child(open);
            item.chevron.set_icon_name(Some(if open {
                "go-down-symbolic"
            } else {
                "go-next-symbolic"
            }));
        }
    }

    fn collapse_all(&self) {
        for item in self.items.borrow().iter() {
            item.revealer.set_reveal_child(false);
            item.chevron.set_icon_name(Some("go-next-symbolic"));
        }
    }
}

#[derive(Clone)]
pub struct SettingsView {
    root: gtk4::Box,
    accordion: AccordionGroup,
    wifi_switch: Switch,
    bt_switch: Switch,
    sound_switch: Switch,
    internet_lbl: Label,
    bluetooth_lbl: Label,
    sound_lbl: Label,
    battery_lbl: Label,
    time_date_lbl: Label,
    updating: Rc<Cell<bool>>,
}

impl SettingsView {
    pub fn new(initial: &TelemetrySnapshot) -> Self {
        let accordion = AccordionGroup::new();
        let updating = Rc::new(Cell::new(false));

        let title = Label::new(Some("Settings"));
        title.add_css_class("eon-cc-page-title");
        title.set_halign(Align::Center);

        let list = gtk4::Box::new(Orientation::Vertical, 2);
        list.add_css_class("eon-cc-settings-list");

        let (user, host, alpine, kernel, tz) = telemetry::read_system_summary();
        let app_count = gio::AppInfo::all().into_iter().filter(|a| a.should_show()).count();
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);

        let internet_lbl = make_detail_label(&format_net_detail(initial));
        let bluetooth_lbl = make_detail_label(&format_bt_detail(initial));
        let sound_lbl = make_detail_label(&format_sound_detail(initial));
        let battery_lbl = make_detail_label(&format_battery_detail(initial));
        let time_date_lbl = make_detail_label(&format!(
            "{}  •  {}\nTimezone: {}",
            initial.time_str, initial.date_str, tz
        ));

        // 1. Internet
        let net_body = make_detail_box();
        net_body.append(&internet_lbl);
        let rescan_net = make_inline_chip("Rescan networks");
        rescan_net
            .connect_clicked(|_| telemetry::spawn_detached("nmcli", &["device", "wifi", "rescan"]));
        net_body.append(&rescan_net);
        let (internet_row, wifi_switch) = make_accordion_toggle_row(
            &accordion,
            "internet",
            "network-wireless-symbolic",
            "Internet",
            initial.wifi_enabled,
            &net_body,
        );

        // 2. Connect (Bluetooth)
        let bt_body = make_detail_box();
        bt_body.append(&bluetooth_lbl);
        let (connect_row, bt_switch) = make_accordion_toggle_row(
            &accordion,
            "connect",
            "bluetooth-symbolic",
            "Connect",
            initial.bt_enabled,
            &bt_body,
        );

        // 3. Sounds
        let snd_body = make_detail_box();
        snd_body.append(&sound_lbl);
        let (sounds_row, sound_switch) = make_accordion_toggle_row(
            &accordion,
            "sounds",
            "audio-volume-high-symbolic",
            "Sounds",
            !initial.muted,
            &snd_body,
        );

        let upd_wifi = Rc::clone(&updating);
        wifi_switch.connect_state_set(move |_, active| {
            if !upd_wifi.get() {
                telemetry::toggle_wifi(active);
            }
            glib::Propagation::Proceed
        });
        let upd_bt = Rc::clone(&updating);
        bt_switch.connect_state_set(move |_, active| {
            if !upd_bt.get() {
                telemetry::toggle_bluetooth(active);
            }
            glib::Propagation::Proceed
        });
        let upd_snd = Rc::clone(&updating);
        sound_switch.connect_state_set(move |_, active| {
            if !upd_snd.get() {
                telemetry::set_muted(!active);
            }
            glib::Propagation::Proceed
        });

        list.append(&internet_row);
        list.append(&connect_row);
        list.append(&sounds_row);

        // 4. Display
        let disp_body = make_detail_box();
        disp_body.append(&make_detail_label("Compositor: EON Frame (labwc)"));
        disp_body.append(&make_choice_row("Scale", &["100%", "125%", "150%"], 0, |_| {}));
        list.append(&make_accordion_row(
            &accordion,
            "display",
            "video-display-symbolic",
            "Display",
            &disp_body,
        ));

        // 5. Applications
        let apps_body = make_detail_box();
        apps_body.append(&make_detail_label(&format!(
            "Installed apps: {app_count}\nTerminal: foot"
        )));
        list.append(&make_accordion_row(
            &accordion,
            "applications",
            "view-app-grid-symbolic",
            "Applications",
            &apps_body,
        ));

        // 6. Battery
        let bat_body = make_detail_box();
        bat_body.append(&battery_lbl);
        bat_body.append(&make_choice_row(
            "Power profile",
            &["Saver", "Balanced", "Perf"],
            1,
            |label| {
                let profile = match label {
                    "Saver" => "power-saver",
                    "Perf" => "performance",
                    _ => "balanced",
                };
                telemetry::set_power_profile(profile);
            },
        ));
        list.append(&make_accordion_row(
            &accordion,
            "battery",
            "battery-full-symbolic",
            "Battery",
            &bat_body,
        ));

        // 7. Accounts
        let acc_body = make_detail_box();
        acc_body.append(&make_detail_label(&format!("User: {user}\nHost: {host}")));
        list.append(&make_accordion_row(
            &accordion,
            "accounts",
            "system-users-symbolic",
            "Accounts",
            &acc_body,
        ));

        // 8. Your Phone
        let phone_body = make_detail_box();
        phone_body.append(&make_detail_label("No paired devices yet."));
        list.append(&make_accordion_row(
            &accordion,
            "phone",
            "phone-symbolic",
            "Your Phone",
            &phone_body,
        ));

        // 9. Language
        let lang_body = make_detail_box();
        lang_body.append(&make_detail_label(&format!(
            "Active layout: {}",
            initial.layout
        )));
        lang_body.append(&make_choice_row("Layout", &["En", "Uk"], 0, |_| {}));
        list.append(&make_accordion_row(
            &accordion,
            "language",
            "preferences-desktop-locale-symbolic",
            "Language",
            &lang_body,
        ));

        // 10. Time & date
        let td_body = make_detail_box();
        td_body.append(&time_date_lbl);
        list.append(&make_accordion_row(
            &accordion,
            "datetime",
            "preferences-system-time-symbolic",
            "Time & date",
            &td_body,
        ));

        // 11. System
        let sys_body = make_detail_box();
        sys_body.append(&make_detail_label(&format!(
            "{alpine}\nKernel: {kernel}\nCPU threads: {cpus}"
        )));
        list.append(&make_accordion_row(
            &accordion,
            "system",
            "media-floppy-symbolic",
            "System",
            &sys_body,
        ));

        // 12. About
        let about_body = make_detail_box();
        about_body.append(&make_detail_label(
            "EON-DE 0.1.0 (Modular)\nEON Frame + Surface + Dock + Control + Drawer\nIcons: Fluent-dark",
        ));
        list.append(&make_accordion_row(
            &accordion,
            "about",
            "dialog-information-symbolic",
            "About",
            &about_body,
        ));

        let scroller = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .vexpand(true)
            .child(&list)
            .build();
        scroller.add_css_class("eon-drawer-scroll");

        let root = gtk4::Box::new(Orientation::Vertical, 0);
        root.set_vexpand(true);
        root.append(&title);
        root.append(&scroller);

        Self {
            root,
            accordion,
            wifi_switch,
            bt_switch,
            sound_switch,
            internet_lbl,
            bluetooth_lbl,
            sound_lbl,
            battery_lbl,
            time_date_lbl,
            updating,
        }
    }

    pub fn widget(&self) -> &gtk4::Box {
        &self.root
    }

    pub fn expand(&self, id: &str) {
        self.accordion.expand(id);
    }

    pub fn collapse_all(&self) {
        self.accordion.collapse_all();
    }

    pub fn update_snapshot(&self, snap: &TelemetrySnapshot) {
        self.updating.set(true);
        self.wifi_switch.set_active(snap.wifi_enabled);
        self.bt_switch.set_active(snap.bt_enabled);
        self.sound_switch.set_active(!snap.muted);
        self.internet_lbl.set_text(&format_net_detail(snap));
        self.bluetooth_lbl.set_text(&format_bt_detail(snap));
        self.sound_lbl.set_text(&format_sound_detail(snap));
        self.battery_lbl.set_text(&format_battery_detail(snap));
        let tz = std::env::var("TZ").unwrap_or_else(|_| "UTC".to_string());
        self.time_date_lbl.set_text(&format!(
            "{}  •  {}\nTimezone: {}",
            snap.time_str, snap.date_str, tz
        ));
        self.updating.set(false);
    }
}

fn format_net_detail(snap: &TelemetrySnapshot) -> String {
    match snap.net_kind {
        NetKind::Wifi(b) => format!("Wi-Fi connected ({b}/4 signal)"),
        NetKind::Ethernet => "Ethernet connected".to_string(),
        NetKind::Offline => "Offline".to_string(),
    }
}

fn format_bt_detail(snap: &TelemetrySnapshot) -> String {
    if snap.bt_connected {
        "Bluetooth connected".to_string()
    } else if snap.bt_enabled {
        "Bluetooth on — ready to pair".to_string()
    } else {
        "Bluetooth off".to_string()
    }
}

fn format_sound_detail(snap: &TelemetrySnapshot) -> String {
    let pct = (snap.volume_pct * 100.0).round() as u32;
    if snap.muted {
        "Output: Muted".to_string()
    } else {
        format!("Output volume: {pct}%")
    }
}

fn format_battery_detail(snap: &TelemetrySnapshot) -> String {
    match snap.battery_pct {
        Some(p) if snap.battery_charging => format!("Charge: {p}% (charging)"),
        Some(p) => format!("Charge: {p}% (on battery)"),
        None => "Power source: AC".to_string(),
    }
}

fn make_detail_box() -> gtk4::Box {
    let b = gtk4::Box::new(Orientation::Vertical, 8);
    b.add_css_class("eon-cc-detail");
    b
}

fn make_detail_label(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("eon-cc-detail-label");
    l.set_halign(Align::Start);
    l.set_xalign(0.0);
    l.set_wrap(true);
    l
}

fn make_inline_chip(text: &str) -> Button {
    let btn = Button::with_label(text);
    btn.add_css_class("eon-cc-chip");
    btn.set_halign(Align::Start);
    btn
}

fn make_choice_row<F: Fn(&'static str) + 'static>(
    caption: &str,
    options: &[&'static str],
    default_idx: usize,
    on_select: F,
) -> gtk4::Box {
    let wrap = gtk4::Box::new(Orientation::Vertical, 4);
    wrap.append(&make_detail_label(caption));

    let row = gtk4::Box::new(Orientation::Horizontal, 6);
    row.set_homogeneous(true);
    let cb = Rc::new(on_select);
    let buttons: Rc<RefCell<Vec<Button>>> = Rc::new(RefCell::new(Vec::new()));

    for (idx, &opt) in options.iter().enumerate() {
        let btn = Button::with_label(opt);
        btn.add_css_class("eon-cc-chip");
        if idx == default_idx {
            btn.add_css_class("is-active");
        }
        buttons.borrow_mut().push(btn.clone());
        let all_btns = Rc::clone(&buttons);
        let cb_ref = Rc::clone(&cb);
        btn.connect_clicked(move |clicked| {
            for b in all_btns.borrow().iter() {
                b.remove_css_class("is-active");
            }
            clicked.add_css_class("is-active");
            cb_ref(opt);
        });
        row.append(&btn);
    }
    wrap.append(&row);
    wrap
}

fn make_row_button(icon_name: &str, title: &str) -> (Button, Image) {
    let icon = Image::from_icon_name(icon_name);
    icon.set_pixel_size(20);
    icon.add_css_class("eon-cc-row-icon");

    let label = Label::new(Some(title));
    label.add_css_class("eon-cc-row-label");
    label.set_halign(Align::Start);
    label.set_hexpand(true);

    let chevron = Image::from_icon_name("go-next-symbolic");
    chevron.set_pixel_size(12);
    chevron.add_css_class("eon-cc-row-chevron");

    let hbox = gtk4::Box::new(Orientation::Horizontal, 16);
    hbox.set_valign(Align::Center);
    hbox.append(&icon);
    hbox.append(&label);
    hbox.append(&chevron);

    let btn = Button::builder().child(&hbox).has_frame(false).build();
    btn.add_css_class("eon-cc-row");
    btn.set_hexpand(true);
    (btn, chevron)
}

fn make_accordion_row(
    group: &AccordionGroup,
    id: &'static str,
    icon_name: &str,
    title: &str,
    body: &gtk4::Box,
) -> gtk4::Box {
    let (btn, chevron) = make_row_button(icon_name, title);
    let revealer = Revealer::builder()
        .transition_type(RevealerTransitionType::SlideDown)
        .transition_duration(ACCORDION_MS)
        .reveal_child(false)
        .child(body)
        .build();

    group.register(AccordionItem {
        id,
        revealer: revealer.clone(),
        chevron,
    });
    let g = group.clone();
    btn.connect_clicked(move |_| g.toggle(id));

    let wrap = gtk4::Box::new(Orientation::Vertical, 0);
    wrap.append(&btn);
    wrap.append(&revealer);
    wrap
}

fn make_accordion_toggle_row(
    group: &AccordionGroup,
    id: &'static str,
    icon_name: &str,
    title: &str,
    active: bool,
    body: &gtk4::Box,
) -> (gtk4::Box, Switch) {
    let (btn, chevron) = make_row_button(icon_name, title);
    let sw = Switch::builder()
        .active(active)
        .valign(Align::Center)
        .build();
    sw.add_css_class("eon-cc-switch");

    let header = gtk4::Box::new(Orientation::Horizontal, 8);
    header.add_css_class("eon-cc-toggle-row");
    header.append(&btn);
    header.append(&sw);

    let revealer = Revealer::builder()
        .transition_type(RevealerTransitionType::SlideDown)
        .transition_duration(ACCORDION_MS)
        .reveal_child(false)
        .child(body)
        .build();

    group.register(AccordionItem {
        id,
        revealer: revealer.clone(),
        chevron,
    });
    let g = group.clone();
    btn.connect_clicked(move |_| g.toggle(id));

    let wrap = gtk4::Box::new(Orientation::Vertical, 0);
    wrap.append(&header);
    wrap.append(&revealer);
    (wrap, sw)
}
