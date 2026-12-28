use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gtk4::gio;
use gtk4::glib;
use gtk4::glib::prelude::ToVariant;
use gtk4::glib::variant::ObjectPath;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Image, Label, Orientation, PasswordEntry, Switch,
};

use crate::i18n::tr;
use super::{
    make_card, make_group_title, make_page_container, make_row_with_widget, run_cmd,
    run_cmd_status,
};

#[derive(Clone, Debug)]
struct WifiNetwork {
    ssid: String,
    signal: u8,
    security: String,
    in_use: bool,
}

fn wifi_signal_icon(signal: u8) -> &'static str {
    if signal >= 75 {
        "network-wireless-signal-excellent-symbolic"
    } else if signal >= 50 {
        "network-wireless-signal-good-symbolic"
    } else if signal >= 25 {
        "network-wireless-signal-ok-symbolic"
    } else {
        "network-wireless-signal-weak-symbolic"
    }
}

fn scan_wifi(rescan: bool) -> Vec<WifiNetwork> {
    let args = if rescan {
        vec![
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL,SECURITY",
            "dev",
            "wifi",
            "list",
            "--rescan",
            "yes",
        ]
    } else {
        vec!["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list"]
    };
    let Some(raw) = run_cmd("nmcli", &args) else {
        return Vec::new();
    };
    let mut best: HashMap<String, WifiNetwork> = HashMap::new();
    for line in raw.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() < 4 {
            continue;
        }
        let in_use = parts[0].trim() == "*";
        let ssid = parts[1].trim().to_string();
        if ssid.is_empty() {
            continue;
        }
        let signal = parts[2].trim().parse::<u8>().unwrap_or(0);
        let security = parts[3..].join(":").trim().to_string();
        let entry = best.entry(ssid.clone()).or_insert_with(|| WifiNetwork {
            ssid,
            signal,
            security: security.clone(),
            in_use,
        });
        if in_use {
            entry.in_use = true;
        }
        if signal > entry.signal {
            entry.signal = signal;
            entry.security = security;
        }
    }
    let mut list: Vec<WifiNetwork> = best.into_values().collect();
    list.sort_by(|a, b| {
        b.in_use
            .cmp(&a.in_use)
            .then_with(|| b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.cmp(&b.ssid))
    });
    list
}

fn saved_wifi_ssids() -> Vec<String> {
    run_cmd("nmcli", &["-t", "-f", "NAME,TYPE", "con", "show"])
        .map(|raw| {
            raw.lines()
                .filter_map(|l| {
                    let (name, kind) = l.split_once(':')?;
                    if kind.trim() == "802-11-wireless" {
                        Some(name.trim().to_string())
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn active_connections_summary() -> Vec<(String, String, String)> {
    let Some(raw) = run_cmd("nmcli", &["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "dev"]) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let p: Vec<&str> = line.split(':').collect();
        if p.len() < 4 {
            continue;
        }
        let dev = p[0].trim();
        let kind = p[1].trim();
        let state = p[2].trim();
        let conn = p[3].trim();
        if kind == "loopback" || kind == "bridge" || kind == "tun" {
            continue;
        }
        let ip = run_cmd("nmcli", &["-t", "-f", "IP4.ADDRESS", "dev", "show", dev])
            .and_then(|s| s.lines().next().and_then(|l| l.split_once(':')).map(|(_, v)| v.trim().to_string()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| state.to_string());
        out.push((
            format!("{dev} ({kind})"),
            if conn.is_empty() { state.to_string() } else { conn.to_string() },
            ip,
        ));
    }
    out
}

pub fn build_network_panel() -> GtkBox {
    let page = make_page_container();

    // 1. Active Interfaces / Ethernet summary
    page.append(&make_group_title("Network Interfaces"));
    let devs = active_connections_summary();
    if devs.is_empty() {
        let lbl = Label::new(Some(tr("NetworkManager unavailable in preview container")));
        lbl.add_css_class("eon-row-sub");
        page.append(&make_card(vec![make_row_with_widget("Status", None, &lbl)]));
    } else {
        let rows: Vec<GtkBox> = devs
            .into_iter()
            .map(|(title, sub, ip)| {
                let pill = Label::new(Some(&ip));
                pill.add_css_class(if ip.contains('.') {
                    "eon-pill-accent"
                } else {
                    "eon-pill-muted"
                });
                make_row_with_widget(&title, Some(&sub), &pill)
            })
            .collect();
        page.append(&make_card(rows));
    }

    // 2. Wi-Fi Controls + Live Scan + Built-in Inline Password Prompt
    let wifi_hdr = GtkBox::new(Orientation::Horizontal, 10);
    let wifi_title = make_group_title("Wi-Fi Networks");
    wifi_title.set_hexpand(true);

    let rescan_btn = Button::with_label(tr("Rescan"));
    rescan_btn.add_css_class("eon-btn");
    rescan_btn.set_valign(Align::End);

    let radio_enabled = run_cmd("nmcli", &["radio", "wifi"])
        .map(|s| s.trim() == "enabled")
        .unwrap_or(true);
    let wifi_sw = Switch::new();
    wifi_sw.set_active(radio_enabled);
    wifi_sw.set_valign(Align::Center);

    wifi_hdr.append(&wifi_title);
    wifi_hdr.append(&rescan_btn);
    wifi_hdr.append(&wifi_sw);
    page.append(&wifi_hdr);

    let status_lbl = Label::new(None);
    status_lbl.set_halign(Align::Start);
    status_lbl.set_margin_bottom(4);
    page.append(&status_lbl);

    let list_card = GtkBox::new(Orientation::Vertical, 0);
    list_card.add_css_class("eon-card");
    page.append(&list_card);

    let populate_wifi: Rc<RefCell<Option<Box<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));
    let populate_ref = Rc::clone(&populate_wifi);

    let do_populate = {
        let list_card = list_card.clone();
        let status_lbl = status_lbl.clone();
        let populate_ref = Rc::clone(&populate_ref);

        move |rescan: bool| {
            status_lbl.remove_css_class("eon-status-err");
            status_lbl.add_css_class("eon-status-ok");
            status_lbl.set_text(if rescan {
                "Scanning for nearby Wi-Fi networks…"
            } else {
                "Loading Wi-Fi networks…"
            });

            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let nets = scan_wifi(rescan);
                let saved = saved_wifi_ssids();
                let _ = tx.send((nets, saved));
            });

            let list_card = list_card.clone();
            let status_lbl = status_lbl.clone();
            let populate_ref = Rc::clone(&populate_ref);

            glib::timeout_add_local(Duration::from_millis(80), move || match rx.try_recv() {
                Ok((nets, saved)) => {
                    while let Some(c) = list_card.first_child() {
                        list_card.remove(&c);
                    }
                    status_lbl.set_text("");

                    if nets.is_empty() {
                        let empty = Label::new(Some("No Wi-Fi networks detected"));
                        empty.add_css_class("eon-row-sub");
                        list_card.append(&make_row_with_widget(
                            "Wi-Fi",
                            Some("Ensure your wireless adapter is enabled and in range"),
                            &empty,
                        ));
                        return glib::ControlFlow::Break;
                    }

                    for (idx, net) in nets.into_iter().enumerate() {
                        if idx > 0 {
                            let sep = GtkBox::new(Orientation::Horizontal, 0);
                            sep.add_css_class("eon-row-sep");
                            list_card.append(&sep);
                        }

                        let item_wrap = GtkBox::new(Orientation::Vertical, 0);

                        let row = GtkBox::new(Orientation::Horizontal, 12);
                        row.add_css_class("eon-row");
                        row.set_valign(Align::Center);

                        let sig_icon = Image::from_icon_name(wifi_signal_icon(net.signal));
                        sig_icon.set_pixel_size(18);
                        row.append(&sig_icon);

                        let info = GtkBox::new(Orientation::Vertical, 2);
                        info.set_hexpand(true);
                        let ssid_lbl = Label::new(Some(&net.ssid));
                        ssid_lbl.add_css_class("eon-row-title");
                        ssid_lbl.set_halign(Align::Start);

                        let is_secured = !net.security.is_empty() && net.security != "--";
                        let is_saved = saved.iter().any(|s| s == &net.ssid);
                        let sub_text = format!(
                            "{} · {}%{}",
                            if is_secured { &net.security } else { "Open" },
                            net.signal,
                            if is_saved { " · Saved" } else { "" }
                        );
                        let sub_lbl = Label::new(Some(&sub_text));
                        sub_lbl.add_css_class("eon-row-sub");
                        sub_lbl.set_halign(Align::Start);
                        info.append(&ssid_lbl);
                        info.append(&sub_lbl);
                        row.append(&info);

                        // Inline password prompt box (hidden until user clicks Connect on a secured network)
                        let pw_box = GtkBox::new(Orientation::Vertical, 8);
                        pw_box.add_css_class("eon-wifi-pw-box");
                        pw_box.set_visible(false);

                        let pw_lbl = Label::new(Some(&format!("Enter Wi-Fi password for \"{}\":", net.ssid)));
                        pw_lbl.add_css_class("eon-row-title");
                        pw_lbl.set_halign(Align::Start);

                        let pw_entry = PasswordEntry::builder()
                            .placeholder_text("Wi-Fi password")
                            .show_peek_icon(true)
                            .hexpand(true)
                            .build();

                        let pw_actions = GtkBox::new(Orientation::Horizontal, 8);
                        pw_actions.set_halign(Align::End);
                        let cancel_btn = Button::with_label("Cancel");
                        cancel_btn.add_css_class("eon-btn");
                        let join_btn = Button::with_label("Connect");
                        join_btn.add_css_class("eon-btn-primary");
                        pw_actions.append(&cancel_btn);
                        pw_actions.append(&join_btn);

                        pw_box.append(&pw_lbl);
                        pw_box.append(&pw_entry);
                        pw_box.append(&pw_actions);

                        {
                            let pw_c = pw_box.clone();
                            cancel_btn.connect_clicked(move |_| pw_c.set_visible(false));
                        }

                        // Async join closure
                        let run_join = {
                            let ssid = net.ssid.clone();
                            let pw_entry = pw_entry.clone();
                            let pw_box = pw_box.clone();
                            let status_lbl = status_lbl.clone();
                            let pop = Rc::clone(&populate_ref);
                            Rc::new(move |use_password: bool| {
                                let pw = if use_password {
                                    Some(pw_entry.text().to_string())
                                } else {
                                    None
                                };
                                status_lbl.remove_css_class("eon-status-err");
                                status_lbl.add_css_class("eon-status-ok");
                                status_lbl.set_text(&format!("Connecting to {ssid}…"));
                                pw_box.set_visible(false);

                                let (ctx, crx) = mpsc::channel();
                                let ssid_bg = ssid.clone();
                                thread::spawn(move || {
                                    let res = if let Some(ref p) = pw {
                                        if p.is_empty() {
                                            Err("Password cannot be empty".to_string())
                                        } else {
                                            // Delete stale profile first if needed so new password applies cleanly
                                            let _ = run_cmd("nmcli", &["con", "delete", "id", &ssid_bg]);
                                            run_cmd_status(
                                                "nmcli",
                                                &["dev", "wifi", "connect", &ssid_bg, "password", p],
                                            )
                                        }
                                    } else {
                                        run_cmd_status("nmcli", &["dev", "wifi", "connect", &ssid_bg])
                                    };
                                    let _ = ctx.send(res);
                                });

                                let st = status_lbl.clone();
                                let pop_c = Rc::clone(&pop);
                                let ssid_done = ssid.clone();
                                let pw_box_err = pw_box.clone();
                                glib::timeout_add_local(Duration::from_millis(100), move || {
                                    match crx.try_recv() {
                                        Ok(Ok(_)) => {
                                            st.remove_css_class("eon-status-err");
                                            st.add_css_class("eon-status-ok");
                                            st.set_text(&format!("Connected to {ssid_done}."));
                                            if let Some(f) = pop_c.borrow().as_ref() {
                                                f(false);
                                            }
                                            glib::ControlFlow::Break
                                        }
                                        Ok(Err(e)) => {
                                            st.remove_css_class("eon-status-ok");
                                            st.add_css_class("eon-status-err");
                                            st.set_text(&format!("Connection failed: {e}"));
                                            if use_password {
                                                pw_box_err.set_visible(true);
                                            }
                                            glib::ControlFlow::Break
                                        }
                                        Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                                        Err(mpsc::TryRecvError::Disconnected) => {
                                            glib::ControlFlow::Break
                                        }
                                    }
                                });
                            })
                        };

                        {
                            let rj = Rc::clone(&run_join);
                            join_btn.connect_clicked(move |_| rj(true));
                        }
                        {
                            let rj = Rc::clone(&run_join);
                            pw_entry.connect_activate(move |_| rj(true));
                        }

                        if net.in_use {
                            let pill = Label::new(Some("Connected"));
                            pill.add_css_class("eon-pill-accent");
                            row.append(&pill);

                            let disc_btn = Button::with_label("Disconnect");
                            disc_btn.add_css_class("eon-btn");
                            let ssid_d = net.ssid.clone();
                            let pop_d = Rc::clone(&populate_ref);
                            disc_btn.connect_clicked(move |_| {
                                let _ = run_cmd("nmcli", &["con", "down", "id", &ssid_d]);
                                if let Some(f) = pop_d.borrow().as_ref() {
                                    f(false);
                                }
                            });
                            row.append(&disc_btn);
                        } else {
                            let conn_btn = Button::with_label("Connect");
                            conn_btn.add_css_class("eon-btn-primary");
                            let pw_toggle = pw_box.clone();
                            let pw_focus = pw_entry.clone();
                            let rj = Rc::clone(&run_join);
                            conn_btn.connect_clicked(move |_| {
                                if is_secured && !is_saved {
                                    let vis = !pw_toggle.is_visible();
                                    pw_toggle.set_visible(vis);
                                    if vis {
                                        pw_focus.grab_focus();
                                    }
                                } else {
                                    rj(false);
                                }
                            });
                            row.append(&conn_btn);
                        }

                        if is_saved {
                            let forget_btn = Button::with_label("Forget");
                            forget_btn.add_css_class("eon-btn-danger");
                            let ssid_f = net.ssid.clone();
                            let pop_f = Rc::clone(&populate_ref);
                            forget_btn.connect_clicked(move |_| {
                                let _ = run_cmd("nmcli", &["con", "delete", "id", &ssid_f]);
                                if let Some(f) = pop_f.borrow().as_ref() {
                                    f(false);
                                }
                            });
                            row.append(&forget_btn);
                        }

                        item_wrap.append(&row);
                        item_wrap.append(&pw_box);
                        list_card.append(&item_wrap);
                    }
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            });
        }
    };

    *populate_wifi.borrow_mut() = Some(Box::new(do_populate));

    {
        let pop = Rc::clone(&populate_wifi);
        rescan_btn.connect_clicked(move |_| {
            if let Some(f) = pop.borrow().as_ref() {
                f(true);
            }
        });
    }
    {
        let pop = Rc::clone(&populate_wifi);
        wifi_sw.connect_state_set(move |_, active| {
            let _ = run_cmd("nmcli", &["radio", "wifi", if active { "on" } else { "off" }]);
            if active && let Some(f) = pop.borrow().as_ref() {
                f(true);
            }
            glib::Propagation::Proceed
        });
    }

    if let Some(f) = populate_wifi.borrow().as_ref() {
        f(false);
    }

    page
}

#[derive(Clone, PartialEq, Eq)]
struct BtDevice {
    mac: String,
    name: String,
    connected: bool,
    paired: bool,
    icon_name: &'static str,
    battery: Option<u8>,
}

fn bt_symbolic_icon(raw_icon: &str) -> &'static str {
    let low = raw_icon.trim().to_ascii_lowercase();
    if low.contains("mouse") {
        "input-mouse-symbolic"
    } else if low.contains("keyboard") {
        "input-keyboard-symbolic"
    } else if low.contains("headset") {
        "audio-headset-symbolic"
    } else if low.contains("headphone") {
        "audio-headphones-symbolic"
    } else if low.contains("audio-card") || low.contains("speaker") || low.contains("hifi") {
        "audio-speakers-symbolic"
    } else if low.contains("phone") {
        "phone-symbolic"
    } else {
        "bluetooth-active-symbolic"
    }
}

fn parse_bt_battery(info: &str) -> Option<u8> {
    for line in info.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Battery Percentage:")
            && let Some(start) = rest.find('(')
            && let Some(end) = rest[start + 1..].find(')')
        {
            let pct_str = rest[start + 1..start + 1 + end].trim();
            if let Ok(pct) = pct_str.parse::<u8>() {
                return Some(pct.min(100));
            }
        }
    }
    None
}

fn bt_system_bus() -> Option<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()
}

fn bt_find_adapter_and_device(
    conn: &gio::DBusConnection,
    mac: &str,
) -> (String, String) {
    let target_upper = mac.trim().to_ascii_uppercase();
    let fallback_adapter = "/org/bluez/hci0".to_string();
    let fallback_dev = format!(
        "{fallback_adapter}/dev_{}",
        target_upper.replace(':', "_")
    );

    let Ok(reply) = conn.call_sync(
        Some("org.bluez"),
        "/",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
        None,
        gio::DBusCallFlags::NONE,
        3000,
        gio::Cancellable::NONE,
    ) else {
        return (fallback_adapter, fallback_dev);
    };

    let objs = reply.child_value(0);
    let mut found_adapter: Option<String> = None;
    let mut found_device: Option<String> = None;

    for i in 0..objs.n_children() {
        let entry = objs.child_value(i);
        if entry.n_children() < 2 {
            continue;
        }
        let Some(path) = entry.child_value(0).get::<ObjectPath>() else {
            continue;
        };
        let path_str = path.to_string();
        let ifaces = entry.child_value(1);
        for j in 0..ifaces.n_children() {
            let iface_entry = ifaces.child_value(j);
            if iface_entry.n_children() < 2 {
                continue;
            }
            let Some(iface_name) = iface_entry.child_value(0).get::<String>() else {
                continue;
            };
            if iface_name == "org.bluez.Adapter1" && found_adapter.is_none() {
                found_adapter = Some(path_str.clone());
            } else if iface_name == "org.bluez.Device1" && !target_upper.is_empty() {
                let props = iface_entry.child_value(1);
                for k in 0..props.n_children() {
                    let pe = props.child_value(k);
                    if pe.n_children() >= 2
                        && pe.child_value(0).get::<String>().as_deref() == Some("Address")
                    {
                        let vw = pe.child_value(1);
                        let inner = vw.as_variant().unwrap_or(vw);
                        if inner
                            .get::<String>()
                            .is_some_and(|a| a.eq_ignore_ascii_case(&target_upper))
                        {
                            found_device = Some(path_str.clone());
                        }
                    }
                }
            }
        }
    }

    let adapter = found_adapter.unwrap_or(fallback_adapter);
    let dev = found_device
        .unwrap_or_else(|| format!("{adapter}/dev_{}", target_upper.replace(':', "_")));
    (adapter, dev)
}

fn bt_set_prop_sync(
    conn: &gio::DBusConnection,
    path: &str,
    iface: &str,
    prop: &str,
    value: glib::Variant,
) -> Result<(), String> {
    conn.call_sync(
        Some("org.bluez"),
        path,
        "org.freedesktop.DBus.Properties",
        "Set",
        Some(&(iface, prop, value).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        4000,
        gio::Cancellable::NONE,
    )
    .map(|_| ())
    .map_err(|e| e.message().to_string())
}

fn bt_get_bool_prop(conn: &gio::DBusConnection, path: &str, iface: &str, prop: &str) -> bool {
    let Ok(res) = conn.call_sync(
        Some("org.bluez"),
        path,
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&(iface, prop).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    ) else {
        return false;
    };
    let v = res.child_value(0);
    v.as_variant().unwrap_or(v).get::<bool>().unwrap_or(false)
}

fn bt_call_device_method(
    conn: &gio::DBusConnection,
    device_path: &str,
    method: &str,
    timeout_ms: i32,
) -> Result<(), String> {
    conn.call_sync(
        Some("org.bluez"),
        device_path,
        "org.bluez.Device1",
        method,
        None,
        None,
        gio::DBusCallFlags::NONE,
        timeout_ms,
        gio::Cancellable::NONE,
    )
    .map(|_| ())
    .map_err(|e| e.message().to_string())
}

fn bt_ensure_adapter_ready(discoverable: Option<bool>) {
    let _ = run_cmd("rfkill", &["unblock", "bluetooth"]);
    if let Some(conn) = bt_system_bus() {
        let (adapter, _) = bt_find_adapter_and_device(&conn, "");
        let _ = bt_set_prop_sync(&conn, &adapter, "org.bluez.Adapter1", "Powered", true.to_variant());
        let _ = bt_set_prop_sync(&conn, &adapter, "org.bluez.Adapter1", "PairableTimeout", 0u32.to_variant());
        let _ = bt_set_prop_sync(&conn, &adapter, "org.bluez.Adapter1", "Pairable", true.to_variant());
        if let Some(disc) = discoverable {
            let _ = bt_set_prop_sync(
                &conn,
                &adapter,
                "org.bluez.Adapter1",
                "DiscoverableTimeout",
                180u32.to_variant(),
            );
            let _ = bt_set_prop_sync(
                &conn,
                &adapter,
                "org.bluez.Adapter1",
                "Discoverable",
                disc.to_variant(),
            );
        }
    } else {
        let _ = run_cmd("bluetoothctl", &["power", "on"]);
        let _ = run_cmd("bluetoothctl", &["pairable", "on"]);
        if let Some(disc) = discoverable {
            let _ = run_cmd("bluetoothctl", &["discoverable", if disc { "on" } else { "off" }]);
        }
    }
}

fn bt_set_adapter_discoverable(discoverable: bool) {
    if let Some(conn) = bt_system_bus() {
        let (adapter, _) = bt_find_adapter_and_device(&conn, "");
        let _ = bt_set_prop_sync(
            &conn,
            &adapter,
            "org.bluez.Adapter1",
            "DiscoverableTimeout",
            180u32.to_variant(),
        );
        let _ = bt_set_prop_sync(
            &conn,
            &adapter,
            "org.bluez.Adapter1",
            "Pairable",
            true.to_variant(),
        );
        let _ = bt_set_prop_sync(
            &conn,
            &adapter,
            "org.bluez.Adapter1",
            "Discoverable",
            discoverable.to_variant(),
        );
    } else {
        let _ = run_cmd("bluetoothctl", &["pairable", "on"]);
        let _ = run_cmd(
            "bluetoothctl",
            &["discoverable", if discoverable { "on" } else { "off" }],
        );
    }
}

fn bt_is_discoverable() -> bool {
    if let Some(conn) = bt_system_bus() {
        let (adapter, _) = bt_find_adapter_and_device(&conn, "");
        return bt_get_bool_prop(&conn, &adapter, "org.bluez.Adapter1", "Discoverable");
    }
    run_cmd("bluetoothctl", &["show"])
        .map(|s| s.contains("Discoverable: yes"))
        .unwrap_or(false)
}

fn format_bt_error(mac: &str, err: &str) -> String {
    let low = err.to_ascii_lowercase();
    if low.contains("br-connection-key-missing")
        || low.contains("authenticationfailed")
        || low.contains("authenticationrejected")
    {
        return tr(
            "Bluetooth key mismatch — remove this device on both PC and phone, then pair again",
        )
        .to_string();
    }
    if low.contains("authenticationcanceled") {
        return tr("Pairing was canceled").to_string();
    }
    if low.contains("br-connection-page-timeout") {
        return tr("Device is out of range or Bluetooth is off").to_string();
    }
    format!("Failed to connect {mac}: {err}")
}

fn run_bt_pair_and_connect(mac: &str) -> Result<String, String> {
    bt_ensure_adapter_ready(Some(true));

    if let Some(conn) = bt_system_bus() {
        let (_, dev_path) = bt_find_adapter_and_device(&conn, mac);
        if !bt_get_bool_prop(&conn, &dev_path, "org.bluez.Device1", "Paired")
            && let Err(err) = bt_call_device_method(&conn, &dev_path, "Pair", 60_000)
            && !err.contains("AlreadyExists")
        {
            return Err(format_bt_error(mac, &err));
        }
        let _ = bt_set_prop_sync(
            &conn,
            &dev_path,
            "org.bluez.Device1",
            "Trusted",
            true.to_variant(),
        );
        thread::sleep(Duration::from_millis(250));
        if bt_get_bool_prop(&conn, &dev_path, "org.bluez.Device1", "Connected") {
            return Ok(format!("Connected to {mac}"));
        }
        return bt_call_device_method(&conn, &dev_path, "Connect", 25_000)
            .map(|_| format!("Connected to {mac}"))
            .map_err(|e| format_bt_error(mac, &e));
    }

    run_cmd_status("bluetoothctl", &["pair", mac]).map_err(|e| format_bt_error(mac, &e))?;
    let _ = run_cmd("bluetoothctl", &["trust", mac]);
    run_cmd_status("bluetoothctl", &["connect", mac])
        .map(|_| format!("Connected to {mac}"))
        .map_err(|e| format_bt_error(mac, &e))
}

fn bt_connect_paired(mac: &str) -> Result<String, String> {
    bt_ensure_adapter_ready(None);
    if let Some(conn) = bt_system_bus() {
        let (_, dev_path) = bt_find_adapter_and_device(&conn, mac);
        let _ = bt_set_prop_sync(
            &conn,
            &dev_path,
            "org.bluez.Device1",
            "Trusted",
            true.to_variant(),
        );
        if bt_get_bool_prop(&conn, &dev_path, "org.bluez.Device1", "Connected") {
            return Ok(format!("Connected to {mac}"));
        }
        return bt_call_device_method(&conn, &dev_path, "Connect", 25_000)
            .map(|_| format!("Connected to {mac}"))
            .map_err(|e| format_bt_error(mac, &e));
    }
    let _ = run_cmd("bluetoothctl", &["trust", mac]);
    run_cmd_status("bluetoothctl", &["connect", mac])
        .map(|_| format!("Connected to {mac}"))
        .map_err(|e| format_bt_error(mac, &e))
}

fn bt_remove_device(mac: &str) -> Result<String, String> {
    if let Some(conn) = bt_system_bus() {
        let (adapter, dev_path) = bt_find_adapter_and_device(&conn, mac);
        if let Ok(op) = ObjectPath::try_from(dev_path.as_str())
            && conn
                .call_sync(
                    Some("org.bluez"),
                    &adapter,
                    "org.bluez.Adapter1",
                    "RemoveDevice",
                    Some(&(op,).to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    5000,
                    gio::Cancellable::NONE,
                )
                .is_ok()
        {
            return Ok(format!("Removed {mac}"));
        }
    }
    run_cmd_status("bluetoothctl", &["remove", mac]).map(|_| format!("Removed {mac}"))
}

fn list_bt_devices() -> Vec<BtDevice> {
    let Some(raw) = run_cmd("bluetoothctl", &["devices"]) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let Some(rest) = line.strip_prefix("Device ") else {
            continue;
        };
        let mut parts = rest.splitn(2, ' ');
        let Some(mac) = parts.next() else {
            continue;
        };
        let name = parts.next().unwrap_or(mac).trim().to_string();
        let info = run_cmd("bluetoothctl", &["info", mac]).unwrap_or_default();
        let connected = info.contains("Connected: yes");
        let paired = info.contains("Paired: yes") || info.contains("Bonded: yes");
        let raw_icon = info
            .lines()
            .find_map(|l| l.trim().strip_prefix("Icon:"))
            .unwrap_or("");
        let icon_name = bt_symbolic_icon(raw_icon);
        let battery = parse_bt_battery(&info);
        out.push(BtDevice {
            mac: mac.to_string(),
            name,
            connected,
            paired,
            icon_name,
            battery,
        });
    }
    out.sort_by_key(|d| (!d.connected, !d.paired, d.name.to_lowercase()));
    out
}

fn spawn_bt_action<F>(
    btn: &Button,
    status_lbl: &Label,
    busy_text: &str,
    rr: &Rc<RefCell<Option<Box<dyn Fn()>>>>,
    work: F,
) where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    btn.set_sensitive(false);
    status_lbl.remove_css_class("eon-status-err");
    status_lbl.add_css_class("eon-status-ok");
    status_lbl.set_text(tr(busy_text));

    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(work());
    });

    let btn_c = btn.clone();
    let st_c = status_lbl.clone();
    let rr_c = Rc::clone(rr);
    glib::timeout_add_local(Duration::from_millis(120), move || {
        if let Ok(res) = rx.try_recv() {
            btn_c.set_sensitive(true);
            match res {
                Ok(msg) => {
                    st_c.remove_css_class("eon-status-err");
                    st_c.add_css_class("eon-status-ok");
                    st_c.set_text(&msg);
                }
                Err(err) => {
                    st_c.remove_css_class("eon-status-ok");
                    st_c.add_css_class("eon-status-err");
                    st_c.set_text(&err);
                }
            }
            if let Some(f) = rr_c.borrow().as_ref() {
                f();
            }
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

pub fn build_bluetooth_panel() -> GtkBox {
    let page = make_page_container();

    let hdr = GtkBox::new(Orientation::Horizontal, 10);
    let title = make_group_title("Bluetooth");
    title.set_hexpand(true);

    let scan_btn = Button::with_label(tr("Scan (6s)"));
    scan_btn.add_css_class("eon-btn");
    scan_btn.set_valign(Align::End);

    let powered = run_cmd("bluetoothctl", &["show"])
        .map(|s| s.contains("Powered: yes"))
        .unwrap_or(false);
    if powered {
        bt_set_adapter_discoverable(true);
    }
    let bt_sw = Switch::new();
    bt_sw.set_active(powered);
    bt_sw.set_valign(Align::Center);

    hdr.append(&title);
    hdr.append(&scan_btn);
    hdr.append(&bt_sw);
    page.append(&hdr);

    let vis_sw = Switch::new();
    vis_sw.set_active(powered && bt_is_discoverable());
    vis_sw.set_sensitive(powered);
    vis_sw.set_valign(Align::Center);
    let vis_card = make_card(vec![make_row_with_widget(
        "Visible to other devices",
        Some("Allow nearby phones and PCs to find this computer"),
        &vis_sw,
    )]);
    page.append(&vis_card);

    let list_card = GtkBox::new(Orientation::Vertical, 0);
    list_card.add_css_class("eon-card");
    list_card.set_margin_top(12);
    page.append(&list_card);

    let status_lbl = Label::new(None);
    status_lbl.add_css_class("eon-row-sub");
    status_lbl.set_halign(Align::Start);
    status_lbl.set_wrap(true);
    status_lbl.set_margin_top(6);
    page.append(&status_lbl);

    let refresh_bt: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let refresh_ref = Rc::clone(&refresh_bt);
    let last_devices: Rc<RefCell<Vec<BtDevice>>> = Rc::new(RefCell::new(Vec::new()));
    let last_devices_build = Rc::clone(&last_devices);

    let build_list = {
        let list_card = list_card.clone();
        let refresh_ref = Rc::clone(&refresh_ref);
        let status_lbl = status_lbl.clone();
        move || {
            let devs = list_bt_devices();
            *last_devices_build.borrow_mut() = devs.clone();
            while let Some(c) = list_card.first_child() {
                list_card.remove(&c);
            }
            if devs.is_empty() {
                let lbl = Label::new(Some(tr("No paired or nearby Bluetooth devices")));
                lbl.add_css_class("eon-row-sub");
                list_card.append(&make_row_with_widget(
                    "Devices",
                    Some("Turn on Bluetooth and click Scan to discover devices"),
                    &lbl,
                ));
                return;
            }
            for (idx, dev) in devs.into_iter().enumerate() {
                if idx > 0 {
                    let sep = GtkBox::new(Orientation::Horizontal, 0);
                    sep.add_css_class("eon-row-sep");
                    list_card.append(&sep);
                }

                let row = GtkBox::new(Orientation::Horizontal, 14);
                row.add_css_class("eon-row");
                row.set_valign(Align::Center);

                let icon = gtk4::Image::from_icon_name(dev.icon_name);
                icon.set_pixel_size(22);
                icon.set_valign(Align::Center);
                row.append(&icon);

                let text_col = GtkBox::new(Orientation::Vertical, 2);
                text_col.set_hexpand(true);
                text_col.set_valign(Align::Center);

                let name_lbl = Label::new(Some(&dev.name));
                name_lbl.add_css_class("eon-row-title");
                name_lbl.set_halign(Align::Start);
                name_lbl.set_wrap(true);
                text_col.append(&name_lbl);

                let state_txt = if dev.connected {
                    tr("Connected")
                } else if dev.paired {
                    tr("Paired")
                } else {
                    tr("Available")
                };
                let sub = match dev.battery {
                    Some(pct) => format!("{} · {state_txt} · {pct}%", dev.mac),
                    None => format!("{} · {state_txt}", dev.mac),
                };
                let sub_lbl = Label::new(Some(&sub));
                sub_lbl.add_css_class("eon-row-sub");
                sub_lbl.set_halign(Align::Start);
                sub_lbl.set_wrap(true);
                text_col.append(&sub_lbl);
                row.append(&text_col);

                let actions = GtkBox::new(Orientation::Horizontal, 8);
                actions.set_valign(Align::Center);

                let btn = Button::with_label(tr(if dev.connected {
                    "Disconnect"
                } else if dev.paired {
                    "Connect"
                } else {
                    "Pair & Connect"
                }));
                btn.add_css_class(if dev.connected {
                    "eon-btn"
                } else {
                    "eon-btn-primary"
                });

                let mac = dev.mac.clone();
                let conn = dev.connected;
                let paired = dev.paired;
                let rr = Rc::clone(&refresh_ref);
                let st_c = status_lbl.clone();
                btn.connect_clicked(move |b| {
                    let mac_w = mac.clone();
                    if conn {
                        spawn_bt_action(b, &st_c, "Connecting…", &rr, move || {
                            run_cmd_status("bluetoothctl", &["disconnect", &mac_w])
                                .map(|_| format!("Disconnected {mac_w}"))
                        });
                    } else if paired {
                        spawn_bt_action(b, &st_c, "Connecting…", &rr, move || {
                            bt_connect_paired(&mac_w)
                        });
                    } else {
                        spawn_bt_action(
                            b,
                            &st_c,
                            "Confirm the 6-digit PIN on both PC and phone…",
                            &rr,
                            move || run_bt_pair_and_connect(&mac_w),
                        );
                    }
                });
                actions.append(&btn);

                if dev.paired {
                    let rm_btn = Button::with_label(tr("Remove"));
                    rm_btn.add_css_class("eon-btn");
                    let mac_rm = dev.mac.clone();
                    let rr_rm = Rc::clone(&refresh_ref);
                    let st_rm = status_lbl.clone();
                    rm_btn.connect_clicked(move |b| {
                        let mac_w = mac_rm.clone();
                        spawn_bt_action(b, &st_rm, "Removing…", &rr_rm, move || {
                            bt_remove_device(&mac_w)
                        });
                    });
                    actions.append(&rm_btn);
                }

                row.append(&actions);
                list_card.append(&row);
            }
        }
    };

    *refresh_bt.borrow_mut() = Some(Box::new(build_list));

    {
        let rr = Rc::clone(&refresh_bt);
        let vis_c = vis_sw.clone();
        bt_sw.connect_state_set(move |_, active| {
            if active {
                bt_ensure_adapter_ready(Some(true));
                vis_c.set_sensitive(true);
                vis_c.set_active(true);
            } else {
                let _ = run_cmd("bluetoothctl", &["power", "off"]);
                vis_c.set_active(false);
                vis_c.set_sensitive(false);
            }
            if let Some(f) = rr.borrow().as_ref() {
                f();
            }
            glib::Propagation::Proceed
        });
    }
    vis_sw.connect_state_set(move |_, active| {
        bt_set_adapter_discoverable(active);
        glib::Propagation::Proceed
    });
    {
        let rr = Rc::clone(&refresh_bt);
        scan_btn.connect_clicked(move |b| {
            b.set_sensitive(false);
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let _ = run_cmd("bluetoothctl", &["--timeout", "6", "scan", "on"]);
                let _ = tx.send(());
            });
            let btn_c = b.clone();
            let rr_c = Rc::clone(&rr);
            glib::timeout_add_local(Duration::from_millis(150), move || {
                if rx.try_recv().is_ok() {
                    btn_c.set_sensitive(true);
                    if let Some(f) = rr_c.borrow().as_ref() {
                        f();
                    }
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        });
    }

    if let Some(f) = refresh_bt.borrow().as_ref() {
        f();
    }

    // Live refresh so phone-initiated pairings and connection flips appear automatically.
    let page_weak = page.downgrade();
    let rr_poll = Rc::clone(&refresh_bt);
    let last_poll = Rc::clone(&last_devices);
    glib::timeout_add_seconds_local(3, move || {
        let Some(p) = page_weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if p.is_mapped() {
            let devs = list_bt_devices();
            if devs != *last_poll.borrow()
                && let Some(f) = rr_poll.borrow().as_ref()
            {
                f();
            }
        }
        glib::ControlFlow::Continue
    });

    page
}
