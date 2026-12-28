//! Printing & Printers panel — native CUPS management inside System Settings.
//! Uses `lpstat`, `lpinfo`, `lpadmin`, `lpoptions`, `lp`, and `cancel` with zero standalone app icon.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Entry, Image, Label, Orientation};

use crate::i18n::tr;
use super::{
    make_card, make_group_title, make_page_container, make_row_with_widget, run_cmd,
    run_cmd_status, spawn_detached,
};

#[derive(Clone)]
struct ConfiguredPrinter {
    name: String,
    status: String,
    uri: String,
    is_default: bool,
}

#[derive(Clone)]
struct DiscoveredPrinter {
    uri: String,
    display_name: String,
    queue_name: String,
}

#[derive(Clone)]
struct PrintJob {
    id: String,
    info: String,
}

fn sanitize_queue_name(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "EON_Printer".to_string()
    } else {
        trimmed
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn printer_display_name(uri: &str) -> String {
    let decoded = percent_decode(uri);
    if let Some((_, rest)) = decoded.split_once("://") {
        let host_part = rest.split(['?', '#']).next().unwrap_or(rest);
        let clean = host_part
            .replace("._ipp._tcp.local/", "")
            .replace("._ipps._tcp.local/", "")
            .replace("._printer._tcp.local/", "")
            .replace("._pdl-datastream._tcp.local/", "")
            .replace('/', " ")
            .replace('_', " ");
        let trimmed = clean.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    decoded
}

fn is_cups_running() -> bool {
    run_cmd("lpstat", &["-r"])
        .map(|s| s.to_lowercase().contains("is running"))
        .unwrap_or(false)
}

fn list_configured_printers() -> Vec<ConfiguredPrinter> {
    let default_name = run_cmd("lpstat", &["-d"])
        .and_then(|s| s.rsplit(':').next().map(|v| v.trim().to_string()))
        .filter(|s| !s.is_empty() && !s.to_lowercase().contains("no system default"));

    let mut uris: HashMap<String, String> = HashMap::new();
    if let Some(raw_v) = run_cmd("lpstat", &["-v"]) {
        for line in raw_v.lines() {
            if let Some(rest) = line.strip_prefix("device for ")
                && let Some((name, uri)) = rest.split_once(':')
            {
                uris.insert(name.trim().to_string(), uri.trim().to_string());
            }
        }
    }

    let mut out = Vec::new();
    if let Some(raw_p) = run_cmd("lpstat", &["-p"]) {
        for line in raw_p.lines() {
            if let Some(rest) = line.strip_prefix("printer ") {
                let mut parts = rest.splitn(2, ' ');
                let Some(name) = parts.next() else {
                    continue;
                };
                let status = parts.next().unwrap_or("").trim().to_string();
                let uri = uris.get(name).cloned().unwrap_or_default();
                let is_default = default_name.as_deref() == Some(name);
                out.push(ConfiguredPrinter {
                    name: name.to_string(),
                    status,
                    uri,
                    is_default,
                });
            }
        }
    }
    out.sort_by_key(|p| (!p.is_default, p.name.to_lowercase()));
    out
}

fn list_print_jobs() -> Vec<PrintJob> {
    let Some(raw) = run_cmd("lpstat", &["-o"]) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let mut parts = trimmed.splitn(2, ' ');
            let id = parts.next()?.to_string();
            let info = parts.next().unwrap_or("").trim().to_string();
            Some(PrintJob { id, info })
        })
        .collect()
}

fn discover_printers(existing_uris: &HashSet<String>) -> Vec<DiscoveredPrinter> {
    let Some(raw) = run_cmd("lpinfo", &["-v"]) else {
        return Vec::new();
    };
    let prefixes = [
        "usb://",
        "ipp://",
        "ipps://",
        "dnssd://",
        "socket://",
        "lpd://",
        "hp:/",
        "bluetooth://",
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        let _kind = parts.next();
        let Some(uri) = parts.next() else {
            continue;
        };
        if !prefixes.iter().any(|p| uri.starts_with(p)) {
            continue;
        }
        if existing_uris.contains(uri) || !seen.insert(uri.to_string()) {
            continue;
        }
        let display_name = printer_display_name(uri);
        let queue_name = sanitize_queue_name(&display_name);
        out.push(DiscoveredPrinter {
            uri: uri.to_string(),
            display_name,
            queue_name,
        });
    }
    out
}

fn add_printer_with_fallback(queue: &str, uri: &str) -> Result<String, String> {
    let q = sanitize_queue_name(queue);
    if run_cmd_status("lpadmin", &["-p", &q, "-E", "-v", uri, "-m", "everywhere"]).is_ok() {
        let _ = run_cmd("lpadmin", &["-d", &q]);
        return Ok(format!("Added printer {q}"));
    }
    // Try matching PPD driver for USB/legacy printers if IPP Everywhere isn't supported.
    if let Some(models) = run_cmd("lpinfo", &["-m"]) {
        let tokens: Vec<String> = q
            .to_lowercase()
            .split('_')
            .filter(|t| t.len() >= 3)
            .map(|t| t.to_string())
            .collect();
        if let Some(driver) = models.lines().find_map(|line| {
            let low = line.to_lowercase();
            if tokens.iter().any(|t| low.contains(t)) {
                line.split_whitespace().next().map(|s| s.to_string())
            } else {
                None
            }
        }) && run_cmd_status("lpadmin", &["-p", &q, "-E", "-v", uri, "-m", &driver]).is_ok()
        {
            let _ = run_cmd("lpadmin", &["-d", &q]);
            return Ok(format!("Added printer {q} ({driver})"));
        }
    }
    run_cmd_status("lpadmin", &["-p", &q, "-E", "-v", uri, "-m", "raw"])
        .map(|_| {
            let _ = run_cmd("lpadmin", &["-d", &q]);
            format!("Added printer {q} (raw queue)")
        })
        .map_err(|e| format!("Failed to add printer: {e}"))
}

fn print_test_page(printer: &str) -> Result<String, String> {
    let tmp = std::env::temp_dir().join(format!("eon-test-page-{}.txt", std::process::id()));
    let body = format!(
        "EON OS Printing Test Page\n=========================\n\nPrinter: {printer}\nCUPS scheduler is working properly.\n\nКирилиця: Привіт із EON OS!\n"
    );
    fs::write(&tmp, body).map_err(|e| format!("write test page: {e}"))?;
    let path_s = tmp.to_string_lossy().to_string();
    let res = run_cmd_status("lp", &["-d", printer, &path_s]);
    let _ = fs::remove_file(&tmp);
    res.map(|out| {
        if out.is_empty() {
            format!("Sent test page to {printer}")
        } else {
            out
        }
    })
}

fn set_status(lbl: &Label, ok: bool, msg: &str) {
    lbl.remove_css_class("eon-status-ok");
    lbl.remove_css_class("eon-status-err");
    lbl.add_css_class(if ok { "eon-status-ok" } else { "eon-status-err" });
    lbl.set_text(msg);
}

fn spawn_print_op<F>(
    btn: Option<&Button>,
    status_lbl: &Label,
    busy_msg: &str,
    on_done: Rc<dyn Fn()>,
    work: F,
) where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    if let Some(b) = btn {
        b.set_sensitive(false);
    }
    set_status(status_lbl, true, busy_msg);
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    let btn_c = btn.cloned();
    let st_c = status_lbl.clone();
    glib::timeout_add_local(Duration::from_millis(120), move || {
        if let Ok(res) = rx.try_recv() {
            if let Some(b) = &btn_c {
                b.set_sensitive(true);
            }
            match res {
                Ok(msg) => set_status(&st_c, true, &msg),
                Err(err) => set_status(&st_c, false, &err),
            }
            on_done();
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

pub fn build_printing_panel() -> GtkBox {
    let page = make_page_container();

    // Header row with title + CUPS status pill + Discover & CUPS Web UI buttons
    let hdr = GtkBox::new(Orientation::Horizontal, 8);
    let title = make_group_title("Printers");
    title.set_hexpand(true);

    let running = is_cups_running();
    let svc_pill = Label::new(Some(tr(if running {
        "CUPS Active"
    } else {
        "CUPS Offline"
    })));
    svc_pill.add_css_class(if running {
        "eon-pill-accent"
    } else {
        "eon-pill-muted"
    });
    svc_pill.set_valign(Align::End);

    let discover_btn = Button::with_label(tr("Discover Printers"));
    discover_btn.add_css_class("eon-btn-primary");
    discover_btn.set_valign(Align::End);

    let web_btn = Button::with_label(tr("CUPS Web UI"));
    web_btn.add_css_class("eon-btn");
    web_btn.set_valign(Align::End);
    web_btn.connect_clicked(|_| {
        spawn_detached("xdg-open", &["http://localhost:631"]);
    });

    hdr.append(&title);
    hdr.append(&svc_pill);
    hdr.append(&discover_btn);
    hdr.append(&web_btn);
    page.append(&hdr);

    let configured_card = GtkBox::new(Orientation::Vertical, 0);
    configured_card.add_css_class("eon-card");
    page.append(&configured_card);

    let status_lbl = Label::new(None);
    status_lbl.add_css_class("eon-row-sub");
    status_lbl.set_halign(Align::Start);
    status_lbl.set_wrap(true);
    status_lbl.set_margin_top(6);
    page.append(&status_lbl);

    // Discovered printers section
    page.append(&make_group_title("Discovered Printers"));
    let discovered_card = GtkBox::new(Orientation::Vertical, 0);
    discovered_card.add_css_class("eon-card");
    page.append(&discovered_card);

    // Manual network printer card
    page.append(&make_group_title("Add Network Printer"));
    let net_entry = Entry::builder()
        .placeholder_text(tr("Printer IP or URI (e.g. 192.168.1.50)"))
        .width_chars(32)
        .build();
    net_entry.add_css_class("eon-settings-search");
    let net_add_btn = Button::with_label(tr("Add"));
    net_add_btn.add_css_class("eon-btn-primary");
    let net_box = GtkBox::new(Orientation::Horizontal, 8);
    net_box.append(&net_entry);
    net_box.append(&net_add_btn);
    page.append(&make_card(vec![make_row_with_widget(
        "Add Network Printer",
        Some("Direct IPP / AppSocket connection by IP or URI"),
        &net_box,
    )]));

    // Active print queue card
    page.append(&make_group_title("Print Queue"));
    let queue_card = GtkBox::new(Orientation::Vertical, 0);
    queue_card.add_css_class("eon-card");
    page.append(&queue_card);

    let discovered_state: Rc<RefCell<Vec<DiscoveredPrinter>>> = Rc::new(RefCell::new(Vec::new()));
    let refresh_all: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));

    let render_all: Rc<dyn Fn()> = {
        let configured_card = configured_card.clone();
        let discovered_card = discovered_card.clone();
        let queue_card = queue_card.clone();
        let svc_pill = svc_pill.clone();
        let status_lbl = status_lbl.clone();
        let discovered_state = Rc::clone(&discovered_state);
        let refresh_ref = Rc::clone(&refresh_all);

        Rc::new(move || {
            let active = is_cups_running();
            svc_pill.set_text(tr(if active {
                "CUPS Active"
            } else {
                "CUPS Offline"
            }));
            svc_pill.remove_css_class("eon-pill-accent");
            svc_pill.remove_css_class("eon-pill-muted");
            svc_pill.add_css_class(if active {
                "eon-pill-accent"
            } else {
                "eon-pill-muted"
            });

            // Configured printers
            while let Some(c) = configured_card.first_child() {
                configured_card.remove(&c);
            }
            let printers = list_configured_printers();
            if printers.is_empty() {
                let empty = Label::new(Some(tr("No printers configured yet")));
                empty.add_css_class("eon-row-sub");
                configured_card.append(&make_row_with_widget(
                    "Printers",
                    Some("Connect a USB printer or click Discover Printers for Wi-Fi / LAN"),
                    &empty,
                ));
            } else {
                for (idx, pr) in printers.iter().enumerate() {
                    if idx > 0 {
                        let sep = GtkBox::new(Orientation::Horizontal, 0);
                        sep.add_css_class("eon-row-sep");
                        configured_card.append(&sep);
                    }
                    let row = GtkBox::new(Orientation::Horizontal, 14);
                    row.add_css_class("eon-row");
                    row.set_valign(Align::Center);

                    let ic = Image::from_icon_name("printer-symbolic");
                    ic.set_pixel_size(20);
                    row.append(&ic);

                    let col = GtkBox::new(Orientation::Vertical, 2);
                    col.set_hexpand(true);
                    let name_l = Label::new(Some(&pr.name));
                    name_l.add_css_class("eon-row-title");
                    name_l.set_halign(Align::Start);
                    col.append(&name_l);
                    let sub_txt = if pr.uri.is_empty() {
                        pr.status.clone()
                    } else if pr.status.is_empty() {
                        pr.uri.clone()
                    } else {
                        format!("{} · {}", pr.uri, pr.status)
                    };
                    let sub_l = Label::new(Some(&sub_txt));
                    sub_l.add_css_class("eon-row-sub");
                    sub_l.set_halign(Align::Start);
                    sub_l.set_wrap(true);
                    col.append(&sub_l);
                    row.append(&col);

                    let actions = GtkBox::new(Orientation::Horizontal, 8);
                    actions.set_valign(Align::Center);

                    if pr.is_default {
                        let badge = Label::new(Some(tr("Default")));
                        badge.add_css_class("eon-pill-accent");
                        actions.append(&badge);
                    } else {
                        let def_btn = Button::with_label(tr("Set Default"));
                        def_btn.add_css_class("eon-btn");
                        let pname = pr.name.clone();
                        let st_c = status_lbl.clone();
                        let rr = Rc::clone(&refresh_ref);
                        def_btn.connect_clicked(move |b| {
                            let pn = pname.clone();
                            let done: Rc<dyn Fn()> = rr
                                .borrow()
                                .clone()
                                .unwrap_or_else(|| Rc::new(|| {}));
                            spawn_print_op(Some(b), &st_c, "Updating default…", done, move || {
                                let _ = run_cmd("lpoptions", &["-d", &pn]);
                                run_cmd_status("lpadmin", &["-d", &pn])
                                    .map(|_| format!("{pn} set as default"))
                            });
                        });
                        actions.append(&def_btn);
                    }

                    let test_btn = Button::with_label(tr("Test Page"));
                    test_btn.add_css_class("eon-btn");
                    let pname_t = pr.name.clone();
                    let st_t = status_lbl.clone();
                    let rr_t = Rc::clone(&refresh_ref);
                    test_btn.connect_clicked(move |b| {
                        let pn = pname_t.clone();
                        let done: Rc<dyn Fn()> = rr_t
                            .borrow()
                            .clone()
                            .unwrap_or_else(|| Rc::new(|| {}));
                        spawn_print_op(Some(b), &st_t, "Sending test page…", done, move || {
                            print_test_page(&pn)
                        });
                    });
                    actions.append(&test_btn);

                    let rm_btn = Button::with_label(tr("Remove"));
                    rm_btn.add_css_class("eon-btn");
                    let pname_r = pr.name.clone();
                    let st_r = status_lbl.clone();
                    let rr_r = Rc::clone(&refresh_ref);
                    rm_btn.connect_clicked(move |b| {
                        let pn = pname_r.clone();
                        let done: Rc<dyn Fn()> = rr_r
                            .borrow()
                            .clone()
                            .unwrap_or_else(|| Rc::new(|| {}));
                        spawn_print_op(Some(b), &st_r, "Removing printer…", done, move || {
                            run_cmd_status("lpadmin", &["-x", &pn])
                                .map(|_| format!("Removed printer {pn}"))
                        });
                    });
                    actions.append(&rm_btn);

                    row.append(&actions);
                    configured_card.append(&row);
                }
            }

            // Discovered printers
            while let Some(c) = discovered_card.first_child() {
                discovered_card.remove(&c);
            }
            let existing_uris: HashSet<String> = printers.iter().map(|p| p.uri.clone()).collect();
            let disc: Vec<DiscoveredPrinter> = discovered_state
                .borrow()
                .iter()
                .filter(|d| !existing_uris.contains(&d.uri))
                .cloned()
                .collect();
            if disc.is_empty() {
                let empty = Label::new(Some(tr("No new printers detected yet")));
                empty.add_css_class("eon-row-sub");
                discovered_card.append(&make_row_with_widget(
                    "Discovered Printers",
                    Some("Ensure printer is powered on and connected via USB or same Wi-Fi"),
                    &empty,
                ));
            } else {
                for (idx, dp) in disc.into_iter().enumerate() {
                    if idx > 0 {
                        let sep = GtkBox::new(Orientation::Horizontal, 0);
                        sep.add_css_class("eon-row-sep");
                        discovered_card.append(&sep);
                    }
                    let add_btn = Button::with_label(tr("Add"));
                    add_btn.add_css_class("eon-btn-primary");
                    let qname = dp.queue_name.clone();
                    let uri = dp.uri.clone();
                    let st_a = status_lbl.clone();
                    let rr_a = Rc::clone(&refresh_ref);
                    add_btn.connect_clicked(move |b| {
                        let q = qname.clone();
                        let u = uri.clone();
                        let done: Rc<dyn Fn()> = rr_a
                            .borrow()
                            .clone()
                            .unwrap_or_else(|| Rc::new(|| {}));
                        spawn_print_op(Some(b), &st_a, "Adding printer…", done, move || {
                            add_printer_with_fallback(&q, &u)
                        });
                    });
                    discovered_card.append(&make_row_with_widget(
                        &dp.display_name,
                        Some(&dp.uri),
                        &add_btn,
                    ));
                }
            }

            // Print queue
            while let Some(c) = queue_card.first_child() {
                queue_card.remove(&c);
            }
            let jobs = list_print_jobs();
            if jobs.is_empty() {
                let empty = Label::new(Some(tr("No active print jobs")));
                empty.add_css_class("eon-row-sub");
                queue_card.append(&make_row_with_widget("Print Queue", None, &empty));
            } else {
                for (idx, job) in jobs.into_iter().enumerate() {
                    if idx > 0 {
                        let sep = GtkBox::new(Orientation::Horizontal, 0);
                        sep.add_css_class("eon-row-sep");
                        queue_card.append(&sep);
                    }
                    let cancel_btn = Button::with_label(tr("Cancel"));
                    cancel_btn.add_css_class("eon-btn");
                    let jid = job.id.clone();
                    let st_j = status_lbl.clone();
                    let rr_j = Rc::clone(&refresh_ref);
                    cancel_btn.connect_clicked(move |b| {
                        let j = jid.clone();
                        let done: Rc<dyn Fn()> = rr_j
                            .borrow()
                            .clone()
                            .unwrap_or_else(|| Rc::new(|| {}));
                        spawn_print_op(Some(b), &st_j, "Cancelling job…", done, move || {
                            run_cmd_status("cancel", &[&j]).map(|_| format!("Cancelled {j}"))
                        });
                    });
                    queue_card.append(&make_row_with_widget(&job.id, Some(&job.info), &cancel_btn));
                }
            }
        })
    };

    *refresh_all.borrow_mut() = Some(Rc::clone(&render_all));

    let run_discovery = {
        let discover_btn = discover_btn.clone();
        let status_lbl = status_lbl.clone();
        let discovered_state = Rc::clone(&discovered_state);
        let render_all = Rc::clone(&render_all);
        move || {
            let existing: HashSet<String> =
                list_configured_printers().into_iter().map(|p| p.uri).collect();
            discover_btn.set_sensitive(false);
            set_status(&status_lbl, true, tr("Scanning for USB & network printers…"));
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let found = discover_printers(&existing);
                let _ = tx.send(found);
            });
            let btn_c = discover_btn.clone();
            let st_c = status_lbl.clone();
            let ds_c = Rc::clone(&discovered_state);
            let ra_c = Rc::clone(&render_all);
            glib::timeout_add_local(Duration::from_millis(150), move || {
                if let Ok(found) = rx.try_recv() {
                    btn_c.set_sensitive(true);
                    let n = found.len();
                    *ds_c.borrow_mut() = found;
                    if n == 0 {
                        set_status(&st_c, true, tr("No new printers detected yet"));
                    } else {
                        set_status(&st_c, true, &format!("Found {n} printer(s)"));
                    }
                    ra_c();
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    };

    {
        let rd = run_discovery.clone();
        discover_btn.connect_clicked(move |_| rd());
    }

    {
        let entry = net_entry.clone();
        let st_c = status_lbl.clone();
        let rr = Rc::clone(&render_all);
        net_add_btn.connect_clicked(move |b| {
            let raw = entry.text().trim().to_string();
            if raw.is_empty() {
                return;
            }
            let uri = if raw.contains("://") {
                raw.clone()
            } else {
                format!("ipp://{raw}/ipp/print")
            };
            let qname = sanitize_queue_name(&raw);
            let done = Rc::clone(&rr);
            entry.set_text("");
            spawn_print_op(Some(b), &st_c, "Adding network printer…", done, move || {
                add_printer_with_fallback(&qname, &uri)
            });
        });
    }

    render_all();
    run_discovery();

    page
}
