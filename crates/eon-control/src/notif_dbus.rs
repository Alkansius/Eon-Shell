//! Native `org.freedesktop.Notifications` D-Bus server inside `eon-control`.
//! Routes all desktop & system notifications (`notify-send`, Firefox, udiskie, NetworkManager, etc.)
//! directly into the top-left `Layer::Overlay` slide-out banner and EON Control Notifications feed.

use std::cell::Cell;
use std::rc::Rc;

use gtk4::gio;
use gtk4::glib::prelude::ToVariant;

use crate::NotifItem;

const INTROSPECTION_XML: &str = r#"
<node>
  <interface name="org.freedesktop.Notifications">
    <method name="GetCapabilities">
      <arg direction="out" name="capabilities" type="as"/>
    </method>
    <method name="Notify">
      <arg direction="in" name="app_name" type="s"/>
      <arg direction="in" name="replaces_id" type="u"/>
      <arg direction="in" name="app_icon" type="s"/>
      <arg direction="in" name="summary" type="s"/>
      <arg direction="in" name="body" type="s"/>
      <arg direction="in" name="actions" type="as"/>
      <arg direction="in" name="hints" type="a{sv}"/>
      <arg direction="in" name="expire_timeout" type="i"/>
      <arg direction="out" name="id" type="u"/>
    </method>
    <method name="CloseNotification">
      <arg direction="in" name="id" type="u"/>
    </method>
    <method name="GetServerInformation">
      <arg direction="out" name="name" type="s"/>
      <arg direction="out" name="vendor" type="s"/>
      <arg direction="out" name="version" type="s"/>
      <arg direction="out" name="spec_version" type="s"/>
    </method>
    <signal name="NotificationClosed">
      <arg name="id" type="u"/>
      <arg name="reason" type="u"/>
    </signal>
  </interface>
</node>
"#;

pub fn start_dbus_server<F, G>(on_notify: F, on_close: G)
where
    F: Fn(NotifItem) + 'static,
    G: Fn(String) + 'static,
{
    let on_notify = Rc::new(on_notify);
    let on_close = Rc::new(on_close);
    let next_id = Rc::new(Cell::new(1u32));

    let _owner = gio::bus_own_name(
        gio::BusType::Session,
        "org.freedesktop.Notifications",
        gio::BusNameOwnerFlags::REPLACE | gio::BusNameOwnerFlags::ALLOW_REPLACEMENT,
        move |conn, _| {
            let Ok(node_info) = gio::DBusNodeInfo::for_xml(INTROSPECTION_XML) else {
                return;
            };
            let Some(iface_info) = node_info.lookup_interface("org.freedesktop.Notifications")
            else {
                return;
            };
            let on_notify_cb = Rc::clone(&on_notify);
            let on_close_cb = Rc::clone(&on_close);
            let next_id_cb = Rc::clone(&next_id);

            let reg = conn.register_object("/org/freedesktop/Notifications", &iface_info);
            if let Ok(builder) = reg.method_call(move |_conn, _sender, _obj_path, _iface, method, params, invocation| {
                match method {
                    "GetCapabilities" => {
                        let caps: Vec<&str> = vec!["body", "body-markup", "persistence"];
                        invocation.return_value(Some(&(caps,).to_variant()));
                    }
                    "GetServerInformation" => {
                        invocation.return_value(Some(
                            &("EON Control", "EON-DE", "1.0", "1.2").to_variant(),
                        ));
                    }
                    "CloseNotification" => {
                        if let Some(id) = params.child_value(0).get::<u32>() {
                            on_close_cb(format!("dbus:{id}"));
                        }
                        invocation.return_value(None);
                    }
                    "Notify" => {
                        let app_name = params
                            .child_value(0)
                            .get::<String>()
                            .unwrap_or_else(|| "System".to_string());
                        let replaces_id = params.child_value(1).get::<u32>().unwrap_or(0);
                        let summary = params.child_value(3).get::<String>().unwrap_or_default();
                        let body = params.child_value(4).get::<String>().unwrap_or_default();

                        let id = if replaces_id != 0 {
                            replaces_id
                        } else {
                            let cur = next_id_cb.get();
                            next_id_cb.set(cur.wrapping_add(1).max(1));
                            cur
                        };

                        if !is_suppressed_network_notif(&app_name, &summary, &body)
                            && (!summary.trim().is_empty() || !body.trim().is_empty())
                        {
                            on_notify_cb(NotifItem {
                                id: format!("dbus:{id}"),
                                source: "system".to_string(),
                                app: if app_name.trim().is_empty() {
                                    "EON OS".to_string()
                                } else {
                                    app_name
                                },
                                title: summary,
                                body,
                                avatar_path: None,
                            });
                        }

                        invocation.return_value(Some(&(id,).to_variant()));
                    }
                    _ => {
                        invocation.return_error(
                            gio::IOErrorEnum::NotSupported,
                            &format!("Unknown method {method}"),
                        );
                    }
                }
            }).build() {
                std::mem::forget(builder);
            }
        },
        |_conn, _| {},
        |_conn, _| {},
    );
    std::mem::forget(_owner);
}

/// Network offline/disconnected status is reflected silently on the Dock telemetry ring
/// instead of spamming desktop notification popups.
fn is_suppressed_network_notif(app_name: &str, summary: &str, body: &str) -> bool {
    let app = app_name.to_ascii_lowercase();
    if app == "network"
        || app == "networkmanager"
        || app == "nm-applet"
        || app.contains("networkmanager")
        || app.contains("nm-applet")
    {
        return true;
    }
    let text = format!("{summary} {body}").to_lowercase();
    text.contains("you are now offline")
        || text.contains("network disconnected")
        || text.contains("connection deactivated")
        || text.contains("no internet")
        || text.contains("відключено від мережі")
        || text.contains("немає підключення до мережі")
        || text.contains("немає інтернету")
        || text.contains("мережу відключено")
}
