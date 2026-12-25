use std::fs;
use std::path::{Path, PathBuf};

use eon_core::accent::{current_accent, palette_for};
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, CheckButton, ContentFit, CssProvider, DropDown, FlowBox, Label,
    Orientation, Overflow, Picture, STYLE_PROVIDER_PRIORITY_USER, SelectionMode, StringList,
};

use crate::i18n::tr;
use super::{
    gsettings_get, gsettings_set, make_card, make_group_title, make_page_container,
    make_row_with_widget, make_switch_row, run_cmd, xdg_config_home,
};

fn collect_wallpapers() -> Vec<PathBuf> {
    let mut list = Vec::new();
    let dirs = [
        PathBuf::from("/usr/share/backgrounds/eon"),
        PathBuf::from("/usr/share/backgrounds/eon-os"),
        PathBuf::from("/workspace/assets/wallpapers"),
    ];
    for dir in dirs {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && matches!(
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .as_deref(),
                        Some("png" | "jpg" | "jpeg" | "webp")
                    )
            })
            .collect();
        entries.sort();
        for p in entries {
            let canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if !list.iter().any(|existing: &PathBuf| {
                fs::canonicalize(existing).unwrap_or_else(|_| existing.clone()) == canon
            }) {
                list.push(p);
            }
        }
    }
    list
}

fn current_wallpaper_path() -> Option<PathBuf> {
    let saved = xdg_config_home().join("eon-de").join("wallpaper");
    if let Ok(raw) = fs::read_to_string(&saved) {
        let s = raw.trim().strip_prefix("file://").unwrap_or(raw.trim());
        let p = PathBuf::from(s);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(uri) = gsettings_get("org.gnome.desktop.background", "picture-uri-dark")
        .or_else(|| gsettings_get("org.gnome.desktop.background", "picture-uri"))
    {
        let s = uri.strip_prefix("file://").unwrap_or(&uri);
        let p = PathBuf::from(s);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn apply_wallpaper(path: &Path) {
    let uri = format!("'file://{}'", path.display());
    gsettings_set("org.gnome.desktop.background", "picture-uri", &uri);
    gsettings_set("org.gnome.desktop.background", "picture-uri-dark", &uri);
    let saved = xdg_config_home().join("eon-de").join("wallpaper");
    if let Some(parent) = saved.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(saved, format!("{}\n", path.display()));
}

pub fn build_desktop_panel() -> GtkBox {
    let page = make_page_container();

    // 1. Live 9 GNOME Accent Colors
    page.append(&make_group_title("Accent Color"));

    let cur = current_accent().name;
    let swatch_row = GtkBox::new(Orientation::Horizontal, 12);
    swatch_row.set_halign(Align::Center);
    swatch_row.set_margin_top(14);
    swatch_row.set_margin_bottom(14);

    let accent_names = [
        "blue", "teal", "green", "yellow", "orange", "red", "pink", "purple", "slate",
    ];
    let mut swatch_btns: Vec<(String, Button)> = Vec::new();
    for name in accent_names {
        let palette = palette_for(name);
        let btn = Button::builder()
            .tooltip_text(palette.name)
            .has_frame(false)
            .build();
        btn.add_css_class("eon-swatch");
        let cls = format!("eon-swatch-{}", palette.name);
        btn.add_css_class(&cls);
        if palette.name == cur {
            btn.add_css_class("is-active");
        }

        let prov = CssProvider::new();
        prov.load_from_string(&format!(
            "button.{cls} {{ background-color: {}; }}",
            palette.primary
        ));
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &prov,
                STYLE_PROVIDER_PRIORITY_USER + 15,
            );
        }

        swatch_row.append(&btn);
        swatch_btns.push((palette.name.to_string(), btn));
    }

    let all_swatches = std::rc::Rc::new(swatch_btns);
    for (name, btn) in all_swatches.iter() {
        let name = name.clone();
        let all_ref = std::rc::Rc::clone(&all_swatches);
        btn.connect_clicked(move |_| {
            gsettings_set("org.gnome.desktop.interface", "accent-color", &format!("'{name}'"));
            for (n, b) in all_ref.iter() {
                if n == &name {
                    b.add_css_class("is-active");
                } else {
                    b.remove_css_class("is-active");
                }
            }
        });
    }

    let accent_card = GtkBox::new(Orientation::Vertical, 0);
    accent_card.add_css_class("eon-card");
    accent_card.append(&swatch_row);
    page.append(&accent_card);

    // 2. Desktop Wallpapers
    let wp_hdr = GtkBox::new(Orientation::Horizontal, 10);
    let wp_title = make_group_title("Wallpaper");
    wp_title.set_hexpand(true);
    let add_pic_btn = Button::with_label(tr("Add Picture…"));
    add_pic_btn.add_css_class("eon-btn");
    add_pic_btn.set_valign(Align::End);
    wp_hdr.append(&wp_title);
    wp_hdr.append(&add_pic_btn);
    page.append(&wp_hdr);

    let wp_flow = FlowBox::builder()
        .homogeneous(true)
        .min_children_per_line(3)
        .max_children_per_line(4)
        .column_spacing(12)
        .row_spacing(12)
        .selection_mode(SelectionMode::None)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(14)
        .margin_end(14)
        .build();

    let active_wp = current_wallpaper_path()
        .and_then(|p| fs::canonicalize(&p).ok().or(Some(p)));
    let wp_buttons: std::rc::Rc<std::cell::RefCell<Vec<(PathBuf, Button)>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    for wp in collect_wallpapers() {
        let pic = Picture::for_file(&gio::File::for_path(&wp));
        pic.set_content_fit(ContentFit::Cover);
        pic.set_can_shrink(true);
        pic.set_size_request(156, 94);

        let btn = Button::builder()
            .child(&pic)
            .has_frame(false)
            .tooltip_text(wp.file_name().and_then(|n| n.to_str()).unwrap_or("Wallpaper"))
            .build();
        btn.add_css_class("eon-wp-card");
        btn.set_size_request(156, 94);
        btn.set_overflow(Overflow::Hidden);

        let canon = fs::canonicalize(&wp).unwrap_or_else(|_| wp.clone());
        if active_wp.as_ref() == Some(&canon) {
            btn.add_css_class("is-active");
        }

        let wp_click = wp.clone();
        let all_wps = std::rc::Rc::clone(&wp_buttons);
        btn.connect_clicked(move |_| {
            apply_wallpaper(&wp_click);
            for (p, b) in all_wps.borrow().iter() {
                if p == &wp_click {
                    b.add_css_class("is-active");
                } else {
                    b.remove_css_class("is-active");
                }
            }
        });

        wp_buttons.borrow_mut().push((wp, btn.clone()));
        let child = gtk4::FlowBoxChild::new();
        child.set_focusable(false);
        child.set_child(Some(&btn));
        wp_flow.append(&child);
    }

    let wp_card = GtkBox::new(Orientation::Vertical, 0);
    wp_card.add_css_class("eon-card");
    wp_card.append(&wp_flow);
    page.append(&wp_card);

    // Custom wallpaper picker via GtkFileDialog
    add_pic_btn.connect_clicked(move |btn| {
        let filter = gtk4::FileFilter::new();
        filter.set_name(Some("Images"));
        filter.add_mime_type("image/png");
        filter.add_mime_type("image/jpeg");
        filter.add_mime_type("image/webp");
        let filters = gio::ListStore::new::<gtk4::FileFilter>();
        filters.append(&filter);

        let dialog = gtk4::FileDialog::builder()
            .title("Select Wallpaper")
            .filters(&filters)
            .build();
        let parent = btn
            .root()
            .and_then(|r| r.downcast::<gtk4::Window>().ok());
        dialog.open(parent.as_ref(), gio::Cancellable::NONE, move |res| {
            if let Ok(file) = res
                && let Some(path) = file.path()
            {
                apply_wallpaper(&path);
            }
        });
    });

    // 3. Interface preferences
    page.append(&make_group_title("Interface"));
    let anim_init = gsettings_get("org.gnome.desktop.interface", "enable-animations")
        .map(|v| v != "false")
        .unwrap_or(true);
    let rows = vec![
        make_switch_row(
            "Enable Animations",
            Some("Smooth transitions in menus, dock, and dialogs"),
            anim_init,
            |on| {
                gsettings_set(
                    "org.gnome.desktop.interface",
                    "enable-animations",
                    if on { "true" } else { "false" },
                );
            },
        ),
    ];
    page.append(&make_card(rows));

    page
}

pub fn build_applications_panel() -> GtkBox {
    let page = make_page_container();
    page.append(&make_group_title("Default Applications"));

    let slots: &[(&str, &str, &str)] = &[
        ("Web Browser", "x-scheme-handler/https", "chromium.desktop"),
        ("File Manager", "inode/directory", "org.gnome.Nautilus.desktop"),
        ("Text Editor", "text/plain", "org.gnome.TextEditor.desktop"),
        ("Music Player", "audio/mpeg", "io.bassi.Amberol.desktop"),
        ("Video Player", "video/mp4", "org.gnome.Showtime.desktop"),
        ("Image Viewer", "image/png", "org.gnome.Loupe.desktop"),
        ("PDF Documents", "application/pdf", "org.gnome.Papers.desktop"),
        ("Archives", "application/zip", "org.gnome.FileRoller.desktop"),
    ];

    let mut rows = Vec::new();
    for &(label, mime, fallback) in slots {
        let cur_desktop = run_cmd("xdg-mime", &["query", "default", mime])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback.to_string());

        let app_name = eon_core::pins::find_app_info(&cur_desktop)
            .map(|a| a.name().to_string())
            .unwrap_or_else(|| {
                cur_desktop
                    .trim_end_matches(".desktop")
                    .rsplit('.')
                    .next()
                    .unwrap_or(&cur_desktop)
                    .to_string()
            });

        let pill = Label::new(Some(&app_name));
        pill.add_css_class("eon-pill-muted");
        rows.push(make_row_with_widget(label, Some(mime), &pill));
    }

    page.append(&make_card(rows));
    page
}

pub fn build_language_panel() -> GtkBox {
    let page = make_page_container();

    page.append(&make_group_title("Keyboard Layouts"));

    let layout_choices: &[(&str, &str)] = &[
        ("us", "English (US)"),
        ("ua", "Ukrainian (Українська)"),
        ("br", "Portuguese (Brazil · ABNT2)"),
        ("pl", "Polish (Polski)"),
        ("cz", "Czech (Čeština)"),
        ("de", "German (Deutsch)"),
        ("fr", "French (Français)"),
        ("fi", "Finnish (Suomi)"),
        ("es", "Spanish (Español)"),
    ];

    let cur_sources = gsettings_get("org.gnome.desktop.input-sources", "sources")
        .unwrap_or_else(|| "[('xkb', 'us'), ('xkb', 'ua')]".to_string());

    let checks: std::rc::Rc<Vec<(String, CheckButton)>> = std::rc::Rc::new(
        layout_choices
            .iter()
            .map(|&(code, _)| {
                let cb = CheckButton::new();
                let active = cur_sources.contains(&format!("'{code}'"));
                cb.set_active(active);
                (code.to_string(), cb)
            })
            .collect(),
    );

    let save_layouts = {
        let checks = std::rc::Rc::clone(&checks);
        move || {
            let mut active: Vec<String> = checks
                .iter()
                .filter(|(_, cb)| cb.is_active())
                .map(|(code, _)| format!("('xkb', '{code}')"))
                .collect();
            if active.is_empty() {
                active.push("('xkb', 'us')".to_string());
            }
            let val = format!("[{}]", active.join(", "));
            gsettings_set("org.gnome.desktop.input-sources", "sources", &val);
        }
    };

    let mut rows = Vec::new();
    for (idx, &(_, name)) in layout_choices.iter().enumerate() {
        let cb = &checks[idx].1;
        let save = save_layouts.clone();
        cb.connect_toggled(move |_| save());
        rows.push(make_row_with_widget(name, None, cb));
    }
    page.append(&make_card(rows));

    // Layout switch shortcut
    page.append(&make_group_title("Layout Switch Shortcut"));
    let opts: &[(&str, &str)] = &[
        ("grp:win_space_toggle", "Super + Space"),
        ("grp:alt_shift_toggle", "Alt + Shift"),
        ("grp:caps_toggle", "Caps Lock"),
        ("grp:ctrl_shift_toggle", "Ctrl + Shift"),
    ];
    let cur_opt = gsettings_get("org.gnome.desktop.input-sources", "xkb-options")
        .unwrap_or_else(|| "['grp:win_space_toggle']".to_string());
    let selected_idx = opts
        .iter()
        .position(|(code, _)| cur_opt.contains(code))
        .unwrap_or(0) as u32;

    let labels: Vec<&str> = opts.iter().map(|(_, l)| *l).collect();
    let dropdown = DropDown::new(Some(StringList::new(&labels)), gtk4::Expression::NONE);
    dropdown.set_selected(selected_idx);
    dropdown.connect_selected_notify(move |dd| {
        let idx = dd.selected() as usize;
        if let Some((code, _)) = opts.get(idx) {
            gsettings_set(
                "org.gnome.desktop.input-sources",
                "xkb-options",
                &format!("['{code}']"),
            );
        }
    });

    page.append(&make_card(vec![make_row_with_widget(
        "Switch Input Source",
        Some("Applied immediately to EON Frame"),
        &dropdown,
    )]));

    // Current system locale display
    page.append(&make_group_title("Region"));
    let lang = std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".to_string());
    let lang_pill = Label::new(Some(&lang));
    lang_pill.add_css_class("eon-pill-muted");
    page.append(&make_card(vec![make_row_with_widget(
        "System Locale",
        Some("Active language & formatting environment"),
        &lang_pill,
    )]));

    let _ = glib::ExitCode::SUCCESS;
    page
}

pub fn build_notifications_panel() -> GtkBox {
    let page = make_page_container();
    page.append(&make_group_title("Notifications"));

    let banners = gsettings_get("org.gnome.desktop.notifications", "show-banners")
        .map(|v| v != "false")
        .unwrap_or(true);
    let lock = gsettings_get("org.gnome.desktop.notifications", "show-in-lock-screen")
        .map(|v| v != "false")
        .unwrap_or(true);

    let rows = vec![
        make_switch_row(
            "Do Not Disturb",
            Some("Mute incoming notification popups"),
            !banners,
            |dnd| {
                gsettings_set(
                    "org.gnome.desktop.notifications",
                    "show-banners",
                    if dnd { "false" } else { "true" },
                );
            },
        ),
        make_switch_row(
            "Lock Screen Notifications",
            Some("Allow notification indicators while locked"),
            lock,
            |on| {
                gsettings_set(
                    "org.gnome.desktop.notifications",
                    "show-in-lock-screen",
                    if on { "true" } else { "false" },
                );
            },
        ),
    ];

    page.append(&make_card(rows));
    page
}
