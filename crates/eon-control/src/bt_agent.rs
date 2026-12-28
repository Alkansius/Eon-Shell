//! Persistent native BlueZ `org.bluez.Agent1` (`DisplayYesNo`) inside `eon-control`.
//! Renders an EON Obsidian `Layer::Overlay` confirmation dialog for 6-digit numeric
//! comparison / PIN / authorization requests, trusts newly paired devices so HFP & HID
//! reconnect reliably, automatically approves services for already paired/trusted devices,
//! and re-registers whenever `org.bluez` restarts on the system bus.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk4::gdk::Key;
use gtk4::gio;
use gtk4::glib;
use gtk4::glib::prelude::ToVariant;
use gtk4::glib::variant::ObjectPath;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Entry, EventControllerKey, Image, Label, Orientation, Window,
};
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use libadwaita as adw;

use crate::i18n::tr;

const AGENT_PATH: &str = "/org/eonos/BluezAgent";
const AGENT_CAPABILITY: &str = "DisplayYesNo";

const AGENT_INTROSPECTION_XML: &str = r#"
<node>
  <interface name="org.bluez.Agent1">
    <method name="Release" />
    <method name="RequestPinCode">
      <arg direction="in" name="device" type="o" />
      <arg direction="out" name="pincode" type="s" />
    </method>
    <method name="DisplayPinCode">
      <arg direction="in" name="device" type="o" />
      <arg direction="in" name="pincode" type="s" />
    </method>
    <method name="RequestPasskey">
      <arg direction="in" name="device" type="o" />
      <arg direction="out" name="passkey" type="u" />
    </method>
    <method name="DisplayPasskey">
      <arg direction="in" name="device" type="o" />
      <arg direction="in" name="passkey" type="u" />
      <arg direction="in" name="entered" type="q" />
    </method>
    <method name="RequestConfirmation">
      <arg direction="in" name="device" type="o" />
      <arg direction="in" name="passkey" type="u" />
    </method>
    <method name="RequestAuthorization">
      <arg direction="in" name="device" type="o" />
    </method>
    <method name="AuthorizeService">
      <arg direction="in" name="device" type="o" />
      <arg direction="in" name="uuid" type="s" />
    </method>
    <method name="Cancel" />
  </interface>
</node>
"#;

type CancelFn = Box<dyn FnOnce()>;

struct ActiveDialog {
    win: Window,
    timeout_id: Option<glib::SourceId>,
    on_cancel: Option<CancelFn>,
}

impl ActiveDialog {
    fn dismiss(mut self, invoke_cancel: bool) {
        if let Some(id) = self.timeout_id.take() {
            id.remove();
        }
        if invoke_cancel && let Some(cancel) = self.on_cancel.take() {
            cancel();
        } else {
            self.on_cancel.take();
        }
        self.win.close();
    }
}

thread_local! {
    static ACTIVE_DIALOG: RefCell<Option<ActiveDialog>> = const { RefCell::new(None) };
}

pub(crate) fn format_passkey(passkey: u32) -> String {
    let clamped = passkey % 1_000_000;
    format!("{:03} {:03}", clamped / 1000, clamped % 1000)
}

fn register_agent_params() -> Option<glib::Variant> {
    let path = ObjectPath::try_from(AGENT_PATH).ok()?;
    Some((path, AGENT_CAPABILITY).to_variant())
}

fn request_default_agent_params() -> Option<glib::Variant> {
    let path = ObjectPath::try_from(AGENT_PATH).ok()?;
    Some((path,).to_variant())
}

fn set_trusted_params() -> glib::Variant {
    ("org.bluez.Device1", "Trusted", true.to_variant()).to_variant()
}

fn close_active_dialog(invoke_cancel: bool) {
    let prev = ACTIVE_DIALOG.with(|slot| slot.borrow_mut().take());
    if let Some(dlg) = prev {
        dlg.dismiss(invoke_cancel);
    }
}

fn get_device_prop(conn: &gio::DBusConnection, device_path: &str, prop: &str) -> Option<glib::Variant> {
    let res = conn
        .call_sync(
            Some("org.bluez"),
            device_path,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&("org.bluez.Device1", prop).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let inner = res.child_value(0);
    Some(inner.as_variant().unwrap_or(inner))
}

fn lookup_device_name(conn: &gio::DBusConnection, device_path: &str) -> String {
    for prop in ["Alias", "Name", "Address"] {
        if let Some(v) = get_device_prop(conn, device_path, prop)
            && let Some(s) = v.get::<String>()
        {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    "Bluetooth Device".to_string()
}

fn is_device_paired_or_trusted(conn: &gio::DBusConnection, device_path: &str) -> bool {
    let paired = get_device_prop(conn, device_path, "Paired")
        .and_then(|v| v.get::<bool>())
        .unwrap_or(false);
    let trusted = get_device_prop(conn, device_path, "Trusted")
        .and_then(|v| v.get::<bool>())
        .unwrap_or(false);
    paired || trusted
}

fn set_device_trusted(conn: &gio::DBusConnection, device_path: &str) {
    conn.call(
        Some("org.bluez"),
        device_path,
        "org.freedesktop.DBus.Properties",
        "Set",
        Some(&set_trusted_params()),
        None,
        gio::DBusCallFlags::NONE,
        3000,
        gio::Cancellable::NONE,
        |res| {
            if let Err(err) = res {
                eprintln!("[eon-control] bt-agent: failed to trust device: {err}");
            }
        },
    );
}

fn register_with_bluez(conn: &gio::DBusConnection) {
    let Some(reg_params) = register_agent_params() else {
        return;
    };
    let conn_def = conn.clone();
    conn.call(
        Some("org.bluez"),
        "/org/bluez",
        "org.bluez.AgentManager1",
        "RegisterAgent",
        Some(&reg_params),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
        move |res| {
            match res {
                Ok(_) => eprintln!("[eon-control] bt-agent: registered {AGENT_PATH} ({AGENT_CAPABILITY})"),
                Err(err) => {
                    let msg = err.message();
                    if !msg.contains("AlreadyExists") {
                        eprintln!("[eon-control] bt-agent: RegisterAgent failed: {msg}");
                        return;
                    }
                }
            }
            if let Some(def_params) = request_default_agent_params() {
                conn_def.call(
                    Some("org.bluez"),
                    "/org/bluez",
                    "org.bluez.AgentManager1",
                    "RequestDefaultAgent",
                    Some(&def_params),
                    None,
                    gio::DBusCallFlags::NONE,
                    5000,
                    gio::Cancellable::NONE,
                    |def_res| match def_res {
                        Ok(_) => eprintln!("[eon-control] bt-agent: set as default agent"),
                        Err(err) => eprintln!("[eon-control] bt-agent: RequestDefaultAgent failed: {err}"),
                    },
                );
            }
        },
    );
}

enum DialogMode {
    ConfirmPin {
        pin_text: String,
    },
    AuthorizeOnly,
    DisplayOnly {
        pin_text: String,
    },
    InputPin {
        default_pin: String,
    },
}

fn show_pairing_dialog(
    app: &adw::Application,
    device_name: &str,
    instruction: &str,
    mode: DialogMode,
    timeout_secs: u64,
    on_confirm: Option<Box<dyn FnOnce(Option<String>)>>,
    on_cancel: Option<CancelFn>,
) {
    close_active_dialog(true);

    let win = Window::builder()
        .application(app)
        .decorated(false)
        .resizable(false)
        .default_width(360)
        .build();
    win.add_css_class("eon-bt-window");

    if gtk4_layer_shell::is_supported() {
        win.init_layer_shell();
        win.set_namespace(Some("eon-bt-agent"));
        win.set_layer(Layer::Overlay);
        win.set_keyboard_mode(KeyboardMode::Exclusive);
        win.set_exclusive_zone(-1);
    }

    let card = GtkBox::new(Orientation::Vertical, 12);
    card.add_css_class("eon-bt-dialog");
    card.set_size_request(360, -1);

    let hdr = GtkBox::new(Orientation::Horizontal, 10);
    hdr.set_valign(Align::Center);
    let icon = Image::from_icon_name("bluetooth-active-symbolic");
    icon.set_pixel_size(24);
    icon.add_css_class("eon-bt-icon");
    hdr.append(&icon);

    let title_col = GtkBox::new(Orientation::Vertical, 2);
    title_col.set_hexpand(true);
    let title_lbl = Label::new(Some(tr("Bluetooth Pairing")));
    title_lbl.add_css_class("eon-bt-title");
    title_lbl.set_halign(Align::Start);
    let dev_lbl = Label::new(Some(device_name));
    dev_lbl.add_css_class("eon-bt-device");
    dev_lbl.set_halign(Align::Start);
    dev_lbl.set_wrap(true);
    title_col.append(&title_lbl);
    title_col.append(&dev_lbl);
    hdr.append(&title_col);
    card.append(&hdr);

    let instr_lbl = Label::new(Some(tr(instruction)));
    instr_lbl.add_css_class("eon-bt-sub");
    instr_lbl.set_halign(Align::Start);
    instr_lbl.set_xalign(0.0);
    instr_lbl.set_wrap(true);
    card.append(&instr_lbl);

    let mut pin_entry: Option<Entry> = None;
    let is_display_only = matches!(mode, DialogMode::DisplayOnly { .. });

    match mode {
        DialogMode::ConfirmPin { pin_text } | DialogMode::DisplayOnly { pin_text } => {
            let pin_box = GtkBox::new(Orientation::Horizontal, 0);
            pin_box.add_css_class("eon-bt-pin-box");
            pin_box.set_halign(Align::Fill);
            let pin_lbl = Label::new(Some(&pin_text));
            pin_lbl.add_css_class("eon-bt-pin");
            pin_lbl.set_hexpand(true);
            pin_lbl.set_halign(Align::Center);
            pin_box.append(&pin_lbl);
            card.append(&pin_box);
        }
        DialogMode::InputPin { default_pin } => {
            let entry = Entry::builder()
                .text(&default_pin)
                .halign(Align::Fill)
                .build();
            entry.add_css_class("eon-bt-entry");
            card.append(&entry);
            pin_entry = Some(entry);
        }
        DialogMode::AuthorizeOnly => {}
    }

    let btns = GtkBox::new(Orientation::Horizontal, 10);
    btns.set_halign(Align::End);
    btns.set_margin_top(4);

    let confirm_slot = Rc::new(RefCell::new(on_confirm));
    let cancel_slot = Rc::new(RefCell::new(on_cancel));

    let do_cancel = {
        let cancel_slot = Rc::clone(&cancel_slot);
        Rc::new(move || {
            let invoke = cancel_slot.borrow_mut().take();
            close_active_dialog(false);
            if let Some(f) = invoke {
                f();
            }
        })
    };

    let do_confirm = {
        let confirm_slot = Rc::clone(&confirm_slot);
        let cancel_slot = Rc::clone(&cancel_slot);
        let entry_c = pin_entry.clone();
        Rc::new(move || {
            let entered = entry_c.as_ref().map(|e| e.text().to_string());
            let invoke = confirm_slot.borrow_mut().take();
            cancel_slot.borrow_mut().take();
            close_active_dialog(false);
            if let Some(f) = invoke {
                f(entered);
            }
        })
    };

    if is_display_only {
        let close_btn = Button::with_label(tr("Close"));
        close_btn.add_css_class("eon-bt-btn");
        let dc = Rc::clone(&do_cancel);
        close_btn.connect_clicked(move |_| dc());
        btns.append(&close_btn);
    } else {
        let cancel_btn = Button::with_label(tr("Cancel"));
        cancel_btn.add_css_class("eon-bt-btn");
        let dc = Rc::clone(&do_cancel);
        cancel_btn.connect_clicked(move |_| dc());

        let pair_btn = Button::with_label(tr("Pair"));
        pair_btn.add_css_class("eon-bt-btn-primary");
        let df = Rc::clone(&do_confirm);
        pair_btn.connect_clicked(move |_| df());

        btns.append(&cancel_btn);
        btns.append(&pair_btn);
    }
    card.append(&btns);

    win.set_child(Some(&card));

    let key_ctrl = EventControllerKey::new();
    let dc_key = Rc::clone(&do_cancel);
    let df_key = Rc::clone(&do_confirm);
    key_ctrl.connect_key_pressed(move |_, key, _, _| match key {
        Key::Escape => {
            dc_key();
            glib::Propagation::Stop
        }
        Key::Return | Key::KP_Enter if !is_display_only => {
            df_key();
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    win.add_controller(key_ctrl);

    if let Some(ref entry) = pin_entry {
        let df_ent = Rc::clone(&do_confirm);
        entry.connect_activate(move |_| df_ent());
    }

    let timeout_id = glib::timeout_add_local_once(Duration::from_secs(timeout_secs), move || {
        close_active_dialog(true);
    });

    let cancel_for_slot: CancelFn = {
        let cancel_slot = Rc::clone(&cancel_slot);
        Box::new(move || {
            if let Some(f) = cancel_slot.borrow_mut().take() {
                f();
            }
        })
    };

    ACTIVE_DIALOG.with(|slot| {
        *slot.borrow_mut() = Some(ActiveDialog {
            win: win.clone(),
            timeout_id: Some(timeout_id),
            on_cancel: Some(cancel_for_slot),
        });
    });

    win.present();
    if let Some(ref entry) = pin_entry {
        entry.grab_focus();
    }
}

fn reject_invocation(inv: &Rc<RefCell<Option<gio::DBusMethodInvocation>>>, msg: &str) {
    if let Some(i) = inv.borrow_mut().take() {
        i.return_dbus_error("org.bluez.Error.Rejected", msg);
    }
}

fn confirm_unit(
    inv: &Rc<RefCell<Option<gio::DBusMethodInvocation>>>,
    conn: &gio::DBusConnection,
    device_path: &str,
) {
    set_device_trusted(conn, device_path);
    if let Some(i) = inv.borrow_mut().take() {
        i.return_value(None);
    }
}

pub fn show_test_dialog(app: &adw::Application) {
    show_pairing_dialog(
        app,
        "Xperia XA2",
        "Confirm that this code matches the one shown on your device",
        DialogMode::ConfirmPin {
            pin_text: format_passkey(482_915),
        },
        45,
        Some(Box::new(|_| {})),
        Some(Box::new(|| {})),
    );
}

pub fn start_bt_agent(app: &adw::Application) {
    let conn = match gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[eon-control] bt-agent: cannot connect to system D-Bus: {err}");
            return;
        }
    };
    let Ok(node_info) = gio::DBusNodeInfo::for_xml(AGENT_INTROSPECTION_XML) else {
        return;
    };
    let Some(iface_info) = node_info.lookup_interface("org.bluez.Agent1") else {
        return;
    };

    let app_cb = app.clone();
    let conn_cb = conn.clone();
    let reg = conn.register_object(AGENT_PATH, &iface_info);
    match reg
        .method_call(move |_c, _sender, _obj_path, _iface, method, params, invocation| {
            let inv_cell = Rc::new(RefCell::new(Some(invocation)));
            match method {
                "Release" => {
                    eprintln!("[eon-control] bt-agent: released by BlueZ");
                    if let Some(i) = inv_cell.borrow_mut().take() {
                        i.return_value(None);
                    }
                }
                "Cancel" => {
                    close_active_dialog(true);
                    if let Some(i) = inv_cell.borrow_mut().take() {
                        i.return_value(None);
                    }
                }
                "RequestConfirmation" => {
                    let device_path = params
                        .child_value(0)
                        .get::<ObjectPath>()
                        .map(|p| p.to_string())
                        .unwrap_or_default();
                    let passkey = params.child_value(1).get::<u32>().unwrap_or(0);
                    let dev_name = lookup_device_name(&conn_cb, &device_path);
                    let pin_text = format_passkey(passkey);

                    let inv_ok = Rc::clone(&inv_cell);
                    let conn_ok = conn_cb.clone();
                    let dev_ok = device_path.clone();
                    let inv_no = Rc::clone(&inv_cell);
                    show_pairing_dialog(
                        &app_cb,
                        &dev_name,
                        "Confirm that this code matches the one shown on your device",
                        DialogMode::ConfirmPin { pin_text },
                        45,
                        Some(Box::new(move |_| confirm_unit(&inv_ok, &conn_ok, &dev_ok))),
                        Some(Box::new(move || {
                            reject_invocation(&inv_no, "Pairing rejected by user");
                        })),
                    );
                }
                "RequestAuthorization" => {
                    let device_path = params
                        .child_value(0)
                        .get::<ObjectPath>()
                        .map(|p| p.to_string())
                        .unwrap_or_default();
                    let dev_name = lookup_device_name(&conn_cb, &device_path);

                    let inv_ok = Rc::clone(&inv_cell);
                    let conn_ok = conn_cb.clone();
                    let dev_ok = device_path.clone();
                    let inv_no = Rc::clone(&inv_cell);
                    show_pairing_dialog(
                        &app_cb,
                        &dev_name,
                        "Allow Bluetooth pairing with this device?",
                        DialogMode::AuthorizeOnly,
                        45,
                        Some(Box::new(move |_| confirm_unit(&inv_ok, &conn_ok, &dev_ok))),
                        Some(Box::new(move || {
                            reject_invocation(&inv_no, "Authorization rejected by user");
                        })),
                    );
                }
                "AuthorizeService" => {
                    let device_path = params
                        .child_value(0)
                        .get::<ObjectPath>()
                        .map(|p| p.to_string())
                        .unwrap_or_default();
                    if is_device_paired_or_trusted(&conn_cb, &device_path) {
                        if let Some(i) = inv_cell.borrow_mut().take() {
                            i.return_value(None);
                        }
                        return;
                    }
                    let dev_name = lookup_device_name(&conn_cb, &device_path);
                    let inv_ok = Rc::clone(&inv_cell);
                    let conn_ok = conn_cb.clone();
                    let dev_ok = device_path.clone();
                    let inv_no = Rc::clone(&inv_cell);
                    show_pairing_dialog(
                        &app_cb,
                        &dev_name,
                        "Allow Bluetooth pairing with this device?",
                        DialogMode::AuthorizeOnly,
                        45,
                        Some(Box::new(move |_| confirm_unit(&inv_ok, &conn_ok, &dev_ok))),
                        Some(Box::new(move || {
                            reject_invocation(&inv_no, "Service rejected by user");
                        })),
                    );
                }
                "RequestPinCode" => {
                    let device_path = params
                        .child_value(0)
                        .get::<ObjectPath>()
                        .map(|p| p.to_string())
                        .unwrap_or_default();
                    let dev_name = lookup_device_name(&conn_cb, &device_path);
                    let inv_ok = Rc::clone(&inv_cell);
                    let conn_ok = conn_cb.clone();
                    let dev_ok = device_path.clone();
                    let inv_no = Rc::clone(&inv_cell);
                    show_pairing_dialog(
                        &app_cb,
                        &dev_name,
                        "Enter the PIN code for this device",
                        DialogMode::InputPin {
                            default_pin: "0000".to_string(),
                        },
                        45,
                        Some(Box::new(move |entered| {
                            let pin = entered.unwrap_or_else(|| "0000".to_string());
                            set_device_trusted(&conn_ok, &dev_ok);
                            if let Some(i) = inv_ok.borrow_mut().take() {
                                i.return_value(Some(&(pin,).to_variant()));
                            }
                        })),
                        Some(Box::new(move || {
                            reject_invocation(&inv_no, "PIN rejected by user");
                        })),
                    );
                }
                "RequestPasskey" => {
                    let device_path = params
                        .child_value(0)
                        .get::<ObjectPath>()
                        .map(|p| p.to_string())
                        .unwrap_or_default();
                    let dev_name = lookup_device_name(&conn_cb, &device_path);
                    let inv_ok = Rc::clone(&inv_cell);
                    let conn_ok = conn_cb.clone();
                    let dev_ok = device_path.clone();
                    let inv_no = Rc::clone(&inv_cell);
                    show_pairing_dialog(
                        &app_cb,
                        &dev_name,
                        "Enter the PIN code for this device",
                        DialogMode::InputPin {
                            default_pin: "0000".to_string(),
                        },
                        45,
                        Some(Box::new(move |entered| {
                            let val = entered
                                .and_then(|s| s.trim().parse::<u32>().ok())
                                .unwrap_or(0);
                            set_device_trusted(&conn_ok, &dev_ok);
                            if let Some(i) = inv_ok.borrow_mut().take() {
                                i.return_value(Some(&(val,).to_variant()));
                            }
                        })),
                        Some(Box::new(move || {
                            reject_invocation(&inv_no, "Passkey rejected by user");
                        })),
                    );
                }
                "DisplayPinCode" => {
                    let device_path = params
                        .child_value(0)
                        .get::<ObjectPath>()
                        .map(|p| p.to_string())
                        .unwrap_or_default();
                    let pincode = params.child_value(1).get::<String>().unwrap_or_default();
                    let dev_name = lookup_device_name(&conn_cb, &device_path);
                    if let Some(i) = inv_cell.borrow_mut().take() {
                        i.return_value(None);
                    }
                    show_pairing_dialog(
                        &app_cb,
                        &dev_name,
                        "Type this code on your Bluetooth device",
                        DialogMode::DisplayOnly { pin_text: pincode },
                        30,
                        None,
                        None,
                    );
                }
                "DisplayPasskey" => {
                    let device_path = params
                        .child_value(0)
                        .get::<ObjectPath>()
                        .map(|p| p.to_string())
                        .unwrap_or_default();
                    let passkey = params.child_value(1).get::<u32>().unwrap_or(0);
                    let dev_name = lookup_device_name(&conn_cb, &device_path);
                    if let Some(i) = inv_cell.borrow_mut().take() {
                        i.return_value(None);
                    }
                    show_pairing_dialog(
                        &app_cb,
                        &dev_name,
                        "Type this code on your Bluetooth device",
                        DialogMode::DisplayOnly {
                            pin_text: format_passkey(passkey),
                        },
                        30,
                        None,
                        None,
                    );
                }
                _ => {
                    if let Some(i) = inv_cell.borrow_mut().take() {
                        i.return_dbus_error(
                            "org.bluez.Error.DoesNotExist",
                            &format!("Unknown method {method}"),
                        );
                    }
                }
            }
        })
        .build()
    {
        Ok(reg_id) => {
            std::mem::forget(reg_id);
        }
        Err(err) => {
            eprintln!("[eon-control] bt-agent: failed to export {AGENT_PATH}: {err}");
            return;
        }
    }

    let watcher = gio::bus_watch_name_on_connection(
        &conn,
        "org.bluez",
        gio::BusNameWatcherFlags::NONE,
        |c, _name, _owner| {
            register_with_bluez(&c);
        },
        |_c, _name| {
            close_active_dialog(false);
        },
    );
    std::mem::forget(watcher);
    std::mem::forget(conn);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_six_digit_passkey() {
        assert_eq!(format_passkey(7342), "007 342");
        assert_eq!(format_passkey(482_915), "482 915");
        assert_eq!(format_passkey(0), "000 000");
        assert_eq!(format_passkey(1_234_567), "234 567");
    }

    #[test]
    fn bluez_variant_signatures_match_spec() {
        let reg = register_agent_params().expect("valid object path");
        assert_eq!(reg.type_().as_str(), "(os)");
        let def = request_default_agent_params().expect("valid object path");
        assert_eq!(def.type_().as_str(), "(o)");
        let trust = set_trusted_params();
        assert_eq!(trust.type_().as_str(), "(ssv)");
    }
}
