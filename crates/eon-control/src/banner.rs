//! Top-left dock slide-out banner for incoming Sailfish OS calls and messages.
//! Matches the EON-DE Figma design: emerges horizontally right beside the top of the
//! left dock (`height: 64px`, sharp edges, frosted obsidian glass, full-bleed left avatar,
//! emerald `Answer` & crimson `Decline` pill buttons, recessed message preview, and
//! signature double vertical bar `||` handle on the right edge).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use eon_core::ipc;
use gtk4::gdk::Key;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Button, ContentFit, Entry, EventControllerKey, EventControllerMotion, Image, Label,
    Orientation, Overflow, Picture, Revealer, RevealerTransitionType, Stack, StackTransitionType,
    Window, pango,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;

use crate::{CallItem, NotifItem};

const BANNER_HEIGHT: i32 = 64;
const BANNER_WIDTH: i32 = 416;
const SLIDE_MS: u32 = 220;
const MSG_AUTO_HIDE_SECS: u64 = 8;

#[derive(Clone)]
pub struct TopBanner {
    window: Window,
    revealer: Revealer,
    stack: Stack,

    // Shared left avatar slot (76x64 full-bleed edge-to-edge)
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

    // Mode 2: Incoming message view
    msg_sender: Label,
    msg_body: Label,
    msg_answer_btn: Button,
    msg_reply_row: gtk4::Box,
    msg_reply_entry: Entry,
    active_notif: Rc<RefCell<Option<NotifItem>>>,

    // Auto-hide & hover tracking
    hovered: Rc<Cell<bool>>,
    replying: Rc<Cell<bool>>,
    hide_gen: Rc<Cell<u64>>,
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
            // Dock already reserves its 60px exclusive zone, so margin 0 sits flush against the dock!
            window.set_margin(Edge::Left, 0);
            window.set_exclusive_zone(0);
            window.set_keyboard_mode(KeyboardMode::None);
        }

        // Full-bleed left avatar tile (76x64, crisp edge-to-edge like Figma mockup)
        let avatar_pic = Picture::new();
        avatar_pic.set_content_fit(ContentFit::Cover);
        avatar_pic.set_size_request(76, BANNER_HEIGHT);
        avatar_pic.set_visible(false);

        let avatar_fallback_icon = Image::from_icon_name("eon-sailfish");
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
        avatar_fallback_box.set_size_request(76, BANNER_HEIGHT);
        avatar_fallback_box.set_halign(Align::Fill);
        avatar_fallback_box.set_valign(Align::Fill);
        avatar_fallback_box.set_vexpand(true);
        avatar_fallback_box.append(&avatar_fallback_icon);
        avatar_fallback_box.append(&avatar_initial);

        let avatar_slot = gtk4::Box::new(Orientation::Horizontal, 0);
        avatar_slot.add_css_class("eon-banner-avatar-slot");
        avatar_slot.set_size_request(76, BANNER_HEIGHT);
        avatar_slot.set_overflow(Overflow::Hidden);
        avatar_slot.append(&avatar_pic);
        avatar_slot.append(&avatar_fallback_box);

        // === MODE 1: CALL VIEW (Avatar | Name | [Answer] [Decline] | ||) ===
        let call_name = Label::new(Some("Incoming Call"));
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

        let call_answer_btn = Button::with_label("Answer");
        call_answer_btn.add_css_class("eon-banner-pill");
        call_answer_btn.add_css_class("is-answer");
        call_answer_btn.set_valign(Align::Center);

        let call_mute_btn = Button::with_label("Mute");
        call_mute_btn.add_css_class("eon-banner-pill");
        call_mute_btn.add_css_class("is-muted-idle");
        call_mute_btn.set_valign(Align::Center);
        call_mute_btn.set_visible(false);

        let call_decline_btn = Button::with_label("Decline");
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

        // === MODE 2: MESSAGE VIEW (Avatar | Sender + [Answer] | [Message box] | ||) ===
        let msg_sender = Label::new(Some("Message"));
        msg_sender.add_css_class("eon-banner-name");
        msg_sender.set_halign(Align::Start);
        msg_sender.set_ellipsize(pango::EllipsizeMode::End);
        msg_sender.set_max_width_chars(10);

        let msg_answer_btn = Button::with_label("Answer");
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
        msg_body.set_lines(3);
        msg_body.set_width_chars(24);
        msg_body.set_max_width_chars(28);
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

        // Optional inline quick-reply bar when user clicks "Answer" on a message
        let msg_reply_entry = Entry::builder()
            .placeholder_text("Reply to message…")
            .hexpand(true)
            .build();
        msg_reply_entry.add_css_class("eon-banner-reply-entry");
        let msg_send_btn = Button::with_label("Send");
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

        let stack = Stack::builder()
            .transition_type(StackTransitionType::Crossfade)
            .transition_duration(140)
            .hexpand(true)
            .vexpand(true)
            .build();
        stack.add_named(&call_page, Some("call"));
        stack.add_named(&msg_page, Some("msg"));

        // Signature right-edge double vertical bar grip `||` (click to dismiss)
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
            .tooltip_text("Hide")
            .valign(Align::Fill)
            .build();
        dismiss_handle.add_css_class("eon-banner-grip-btn");

        let card = gtk4::Box::new(Orientation::Horizontal, 0);
        card.add_css_class("eon-banner-card");
        card.set_size_request(BANNER_WIDTH, BANNER_HEIGHT);
        card.append(&avatar_slot);
        card.append(&stack);
        card.append(&dismiss_handle);

        let revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideRight)
            .transition_duration(SLIDE_MS)
            .reveal_child(false)
            .child(&card)
            .build();

        // Outer frame with subtle drop-shadow margin so shadow renders without clipping
        let outer = gtk4::Box::new(Orientation::Horizontal, 0);
        outer.add_css_class("eon-banner-outer");
        outer.append(&revealer);
        window.set_child(Some(&outer));

        let banner = Self {
            window,
            revealer,
            stack,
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
            hovered: Rc::new(Cell::new(false)),
            replying: Rc::new(Cell::new(false)),
            hide_gen: Rc::new(Cell::new(0)),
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

        // Hover tracking pauses auto-hide for incoming messages
        let motion = EventControllerMotion::new();
        let hov_enter = Rc::clone(&banner.hovered);
        motion.connect_enter(move |_, _, _| hov_enter.set(true));
        let b_leave = banner.clone();
        motion.connect_leave(move |_| {
            b_leave.hovered.set(false);
            if b_leave.stack.visible_child_name().as_deref() == Some("msg")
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
        dismiss_handle.connect_clicked(move |_| b_dismiss.retract());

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
                            "Laptop Audio"
                        } else {
                            "Phone"
                        }
                    })
                    .unwrap_or("Active");
                b_tick
                    .call_timer_lbl
                    .set_text(&format!("{m:02}:{s:02} · {audio}"));
                b_tick.call_timer_lbl.set_visible(true);
            }
            glib::ControlFlow::Continue
        });

        banner
    }

    fn set_avatar(&self, display_name: &str, avatar_path: Option<&str>) {
        if let Some(p) = avatar_path
            && !p.trim().is_empty()
            && std::path::Path::new(p).is_file()
        {
            self.avatar_pic.set_filename(Some(p));
            self.avatar_pic.set_visible(true);
            self.avatar_fallback_box.set_visible(false);
            return;
        }
        self.avatar_pic.set_visible(false);
        self.avatar_fallback_box.set_visible(true);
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
        } else {
            self.avatar_initial.set_visible(false);
            self.avatar_fallback_icon.set_visible(true);
        }
    }

    fn reveal(&self) {
        if gtk4_layer_shell::is_supported() {
            self.window.set_layer(Layer::Overlay);
        }
        self.window.set_visible(true);
        self.window.present();
        let rev = self.revealer.clone();
        glib::idle_add_local_once(move || rev.set_reveal_child(true));
    }

    pub fn retract(&self) {
        self.replying.set(false);
        self.msg_reply_row.set_visible(false);
        if gtk4_layer_shell::is_supported() {
            self.window.set_keyboard_mode(KeyboardMode::None);
        }
        self.revealer.set_reveal_child(false);
    }

    pub fn retract_message_only(&self) {
        if self.active_call.borrow().is_none()
            && self.stack.visible_child_name().as_deref() == Some("msg")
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
            if b.stack.visible_child_name().as_deref() == Some("msg")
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

        self.set_avatar(&who, call.avatar_path.as_deref());
        self.call_name.set_text(&who);

        let is_ringing = call.state == "ringing";
        self.call_answer_btn.set_visible(is_ringing);
        self.call_mute_btn.set_visible(!is_ringing);
        self.call_mute_btn
            .set_label(if call.muted { "Unmute" } else { "Mute" });
        self.call_decline_btn
            .set_label(if is_ringing { "Decline" } else { "End" });

        if is_ringing {
            self.call_timer_lbl.set_visible(false);
        } else {
            let audio = if call.audio_on_laptop {
                "Laptop Audio"
            } else {
                "Phone"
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

        let is_phone = item.source == "phone";
        self.avatar_fallback_icon.set_icon_name(Some(if is_phone {
            "eon-sailfish"
        } else {
            "preferences-system-notifications-symbolic"
        }));
        self.set_avatar(&sender, item.avatar_path.as_deref());
        self.msg_sender.set_text(&sender);
        self.msg_body.set_text(&body);
        self.msg_answer_btn.set_visible(is_phone);
        self.msg_reply_row.set_visible(false);
        self.replying.set(false);
        *self.active_notif.borrow_mut() = Some(item);

        self.stack.set_visible_child_name("msg");
        self.reveal();
        self.schedule_msg_autohide();
    }
}
