//! Desktop notification model, in-memory store, and `org.freedesktop.Notifications`
//! D-Bus server with safe fallback to `dev.eon.Notifications` when another shell
//! already owns `org.freedesktop.Notifications`.

use chrono::Local;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use zbus::blocking::connection::Builder as ConnectionBuilder;
use zbus::blocking::Connection;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::interface;
use zbus::zvariant::OwnedValue;

const MAX_NOTIFICATIONS: usize = 20;

/// Single desktop notification displayed in the Control Center drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationItem {
    pub id: u32,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub timestamp: String,
}

/// Event pushed from the D-Bus notification server into the UI loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationEvent {
    Received(NotificationItem),
    Closed(u32),
}

/// Bounded newest-first collection of notifications.
#[derive(Debug, Default, Clone)]
pub struct NotificationStore {
    pub items: Vec<NotificationItem>,
}

impl NotificationStore {
    pub fn push(&mut self, item: NotificationItem) {
        if let Some(pos) = self.items.iter().position(|existing| existing.id == item.id) {
            self.items.remove(pos);
        }
        self.items.insert(0, item);
        self.items.truncate(MAX_NOTIFICATIONS);
    }

    pub fn dismiss(&mut self, id: u32) {
        self.items.retain(|item| item.id != id);
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// Freedesktop `org.freedesktop.Notifications` D-Bus interface implementation.
pub struct NotificationServer {
    next_id: AtomicU32,
    on_event: Arc<dyn Fn(NotificationEvent) + Send + Sync>,
}

impl NotificationServer {
    pub fn new(on_event: Arc<dyn Fn(NotificationEvent) + Send + Sync>) -> Self {
        Self {
            next_id: AtomicU32::new(1),
            on_event,
        }
    }
}

#[interface(name = "org.freedesktop.Notifications")]
impl NotificationServer {
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".to_string(), "persistence".to_string()]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app_name: String,
        replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        _actions: Vec<String>,
        _hints: HashMap<String, OwnedValue>,
        _expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id > 0 {
            replaces_id
        } else {
            self.next_id.fetch_add(1, Ordering::Relaxed)
        };
        let app_clean = if app_name.trim().is_empty() {
            "System".to_string()
        } else {
            app_name
        };
        let item = NotificationItem {
            id,
            app_name: app_clean,
            summary,
            body,
            timestamp: Local::now().format("%H:%M").to_string(),
        };
        (self.on_event)(NotificationEvent::Received(item));
        id
    }

    fn close_notification(&mut self, id: u32) {
        (self.on_event)(NotificationEvent::Closed(id));
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "Eon-Shell".to_string(),
            "Eon".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
            "1.2".to_string(),
        )
    }
}

/// Starts the session D-Bus notification daemon on `/org/freedesktop/Notifications`.
/// Attempts `org.freedesktop.Notifications` with `DoNotQueue`, falling back cleanly
/// to `dev.eon.Notifications` when another desktop shell already owns the primary name.
pub fn start_notification_server(
    on_event: Arc<dyn Fn(NotificationEvent) + Send + Sync>,
) -> Result<(Connection, String), String> {
    let server = NotificationServer::new(on_event);
    let conn = ConnectionBuilder::session()
        .map_err(|e| format!("failed to create session D-Bus builder: {e}"))?
        .serve_at("/org/freedesktop/Notifications", server)
        .map_err(|e| format!("failed to serve notification interface: {e}"))?
        .build()
        .map_err(|e| format!("failed to connect to session D-Bus: {e}"))?;

    let flags = RequestNameFlags::DoNotQueue.into();
    let primary = "org.freedesktop.Notifications";
    match conn.request_name_with_flags(primary, flags) {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            Ok((conn, primary.to_string()))
        }
        Ok(_) | Err(_) => {
            let fallback = "dev.eon.Notifications";
            let fb_reply = conn
                .request_name_with_flags(fallback, flags)
                .map_err(|e| format!("failed to request fallback bus name: {e}"))?;
            match fb_reply {
                RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => {
                    Ok((conn, fallback.to_string()))
                }
                other => Err(format!("could not claim fallback notification name: {other:?}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn notification_store_prepends_replaces_and_caps() {
        let mut store = NotificationStore::default();
        for i in 1..=25 {
            store.push(NotificationItem {
                id: i,
                app_name: "Test".into(),
                summary: format!("Item {i}"),
                body: String::new(),
                timestamp: "12:00".into(),
            });
        }
        assert_eq!(store.items.len(), MAX_NOTIFICATIONS);
        assert_eq!(store.items[0].id, 25);

        store.push(NotificationItem {
            id: 20,
            app_name: "Test".into(),
            summary: "Updated 20".into(),
            body: "Fresh".into(),
            timestamp: "12:01".into(),
        });
        assert_eq!(store.items.len(), MAX_NOTIFICATIONS);
        assert_eq!(store.items[0].id, 20);
        assert_eq!(store.items[0].summary, "Updated 20");

        store.dismiss(20);
        assert_eq!(store.items.len(), MAX_NOTIFICATIONS - 1);
        store.clear();
        assert!(store.items.is_empty());
    }

    #[test]
    fn notification_server_emits_received_and_closed_events() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = Arc::clone(&captured);
        let mut srv = NotificationServer::new(Arc::new(move |ev| {
            captured_clone.lock().unwrap().push(ev);
        }));

        let id = srv.notify(
            "Eon Mail".into(),
            0,
            String::new(),
            "New message".into(),
            "Welcome to Eon-Shell".into(),
            vec![],
            HashMap::new(),
            5000,
        );
        assert_eq!(id, 1);
        srv.close_notification(id);

        let events = captured.lock().unwrap();
        assert_eq!(events.len(), 2);
        match &events[0] {
            NotificationEvent::Received(item) => {
                assert_eq!(item.id, 1);
                assert_eq!(item.app_name, "Eon Mail");
                assert_eq!(item.summary, "New message");
            }
            other => panic!("unexpected first event: {other:?}"),
        }
        assert_eq!(events[1], NotificationEvent::Closed(1));
    }
}
