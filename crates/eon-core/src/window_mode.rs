//! Shared EON-DE Window Mode (`eon` sharp auto-hiding corner buttons vs `standard` native CSD).
//! Single source of truth used by `eon-core` (live CSS/visibility in EON apps),
//! `eon-settings` (Personalization toggle), and `labwc` (`rc.xml` reconfigure).

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use gtk4::gio;
use gtk4::gio::prelude::FileMonitorExt;
use gtk4::prelude::FileExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMode {
    /// Original EON style: sharp 0px corners + EON Frame auto-hiding corner buttons.
    Eon,
    /// Standard desktop style: rounded corners + native client-side headerbar buttons.
    Standard,
}

impl WindowMode {
    pub fn parse(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("standard") {
            Self::Standard
        } else {
            Self::Eon
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Eon => "eon",
            Self::Standard => "standard",
        }
    }

    pub fn button_layout(self) -> &'static str {
        match self {
            Self::Eon => ":",
            Self::Standard => ":minimize,maximize,close",
        }
    }
}

pub fn xdg_config_home() -> PathBuf {
    if let Ok(cfg) = std::env::var("XDG_CONFIG_HOME")
        && !cfg.trim().is_empty()
    {
        return PathBuf::from(cfg);
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".config");
    }
    PathBuf::from("/tmp")
}

pub fn state_file_path() -> PathBuf {
    xdg_config_home().join("eon-de").join("window-mode")
}

pub fn current_window_mode() -> WindowMode {
    fs::read_to_string(state_file_path())
        .map(|s| WindowMode::parse(&s))
        .unwrap_or(WindowMode::Eon)
}

pub fn gtk4_window_css(mode: WindowMode) -> &'static str {
    match mode {
        WindowMode::Eon => {
            r#"/* EON Window Mode: eon (sharp 0px corners + EON Frame auto-hiding buttons) */
:root {
    --window-radius: 0px;
}

window,
window.background,
window.csd,
window.csd > decoration,
window.csd.tiled,
window.csd.tiled > decoration,
window.csd.maximized,
window.csd.fullscreen,
window.solid-csd,
window.eon-settings-window,
window.eon-phone-window {
    --window-radius: 0px;
    border-radius: 0px;
    box-shadow: none;
    outline: none;
}

window.csd headerbar,
window.csd .top-bar,
window.csd .bottom-bar {
    border-radius: 0px;
}

window.csd headerbar windowcontrols,
window.csd headerbar windowcontrols > button {
    min-width: 0;
    min-height: 0;
    margin: 0;
    padding: 0;
    border: none;
    background: transparent;
    color: transparent;
    box-shadow: none;
    opacity: 0;
}

sheet windowcontrols,
sheet windowcontrols > button,
dialog headerbar windowcontrols,
dialog headerbar windowcontrols > button,
window.dialog headerbar windowcontrols,
window.dialog headerbar windowcontrols > button {
    min-width: 24px;
    min-height: 24px;
    padding: 2px;
    color: var(--headerbar-fg-color);
    opacity: 1;
}
"#
        }
        WindowMode::Standard => {
            r#"/* EON Window Mode: standard (rounded 12px corners + native headerbar buttons) */
:root {
    --window-radius: 12px;
}

window.csd,
window.csd > decoration,
window.eon-settings-window,
window.eon-phone-window {
    --window-radius: 12px;
    border-radius: 12px;
    outline: none;
}

window.csd.tiled,
window.csd.tiled > decoration,
window.csd.maximized,
window.csd.fullscreen,
window.eon-settings-window.maximized,
window.eon-settings-window.fullscreen,
window.eon-phone-window.maximized,
window.eon-phone-window.fullscreen {
    --window-radius: 0px;
    border-radius: 0px;
}

window.csd headerbar windowcontrols,
window.csd headerbar windowcontrols > button,
windowcontrols,
windowcontrols > button {
    min-width: 24px;
    min-height: 24px;
    padding: 2px;
    color: var(--headerbar-fg-color);
    opacity: 1;
}
"#
        }
    }
}

pub fn gtk3_window_css(mode: WindowMode) -> &'static str {
    match mode {
        WindowMode::Eon => {
            r#"/* EON Window Mode: eon (sharp 0px corners + EON Frame auto-hiding buttons) */
window,
window.background,
window.csd,
window.csd decoration,
window.csd.tiled,
window.csd.tiled decoration,
window.csd.maximized,
window.csd.fullscreen,
window.ssd,
window.solid-csd,
headerbar,
.titlebar {
    border-radius: 0;
    box-shadow: none;
    margin: 0;
}

headerbar button.titlebutton,
.titlebar button.titlebutton {
    min-width: 0;
    min-height: 0;
    padding: 0;
    margin: 0;
    border: none;
    background: transparent;
    color: transparent;
    opacity: 0;
}
"#
        }
        WindowMode::Standard => {
            r#"/* EON Window Mode: standard (rounded 12px corners + native titlebar buttons) */
window.csd,
window.csd decoration {
    border-radius: 12px;
    margin: 0;
}

window.csd.tiled,
window.csd.tiled decoration,
window.csd.maximized,
window.csd.fullscreen {
    border-radius: 0;
    box-shadow: none;
    margin: 0;
}

headerbar button.titlebutton,
.titlebar button.titlebutton {
    min-width: 24px;
    min-height: 24px;
    padding: 2px;
    color: #edf2f7;
    opacity: 1;
}
"#
        }
    }
}

fn replace_xml_tag(xml: &str, tag: &str, new_val: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    if let (Some(s), Some(e_rel)) = (xml.find(&open), xml.find(&close)) {
        let start = s + open.len();
        if e_rel >= start {
            return format!("{}{}{}", &xml[..start], new_val, &xml[e_rel..]);
        }
    }
    xml.to_string()
}

/// Update `labwc/rc.xml` `<decoration>`, `<cornerRadius>`, and wildcard `serverDecoration` rule.
pub fn update_rc_xml(xml: &str, mode: WindowMode) -> String {
    let (deco, radius) = match mode {
        WindowMode::Eon => ("server", "0"),
        WindowMode::Standard => ("client", "8"),
    };
    let mut out = replace_xml_tag(xml, "decoration", deco);
    out = replace_xml_tag(&out, "cornerRadius", radius);

    let wildcard_rule = r#"<windowRule identifier="*" serverDecoration="yes" />"#;
    match mode {
        WindowMode::Eon => {
            if !out.contains(wildcard_rule) {
                if let Some(close_idx) = out.find("</windowRules>") {
                    out = format!(
                        "{}  {}\n  {}",
                        &out[..close_idx],
                        wildcard_rule,
                        &out[close_idx..]
                    );
                } else if let Some(cfg_close) = out.rfind("</labwc_config>") {
                    out = format!(
                        "{}  <windowRules>\n    {}\n  </windowRules>\n{}",
                        &out[..cfg_close],
                        wildcard_rule,
                        &out[cfg_close..]
                    );
                }
            }
        }
        WindowMode::Standard => {
            let mut filtered = Vec::new();
            for line in out.lines() {
                if line.trim() == wildcard_rule {
                    continue;
                }
                filtered.push(line);
            }
            let trailing_nl = out.ends_with('\n');
            out = filtered.join("\n");
            if trailing_nl {
                out.push('\n');
            }
        }
    }
    out
}

/// Watch `$XDG_CONFIG_HOME/eon-de/window-mode` for live updates across EON apps.
pub fn watch_window_mode<F: Fn(WindowMode) + 'static>(on_change: F) {
    let path = state_file_path();
    let Some(parent) = path.parent() else {
        return;
    };
    let _ = fs::create_dir_all(parent);
    let dir_file = gio::File::for_path(parent);
    let Ok(monitor) = dir_file.monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
    else {
        return;
    };
    let last = std::cell::Cell::new(current_window_mode());
    monitor.connect_changed(move |_, file, other, _| {
        let touches_target = |f: &gio::File| {
            f.basename()
                .and_then(|b| b.to_str().map(|s| s == "window-mode"))
                .unwrap_or(false)
        };
        if !touches_target(file) && !other.is_some_and(touches_target) {
            return;
        }
        let next = current_window_mode();
        if last.replace(next) != next {
            on_change(next);
        }
    });
    // Keep directory monitor rooted for the lifetime of the app process.
    let _ = Box::leak(Box::new(monitor));
    static INITIALIZED: OnceLock<()> = OnceLock::new();
    let _ = INITIALIZED.get_or_init(|| ());
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RC: &str = r#"<?xml version="1.0"?>
<labwc_config>
  <core>
    <decoration>server</decoration>
  </core>
  <theme>
    <cornerRadius>0</cornerRadius>
  </theme>
  <windowRules>
    <windowRule identifier="*" serverDecoration="yes" />
  </windowRules>
</labwc_config>
"#;

    #[test]
    fn parses_window_mode_values() {
        assert_eq!(WindowMode::parse("standard"), WindowMode::Standard);
        assert_eq!(WindowMode::parse(" Standard \n"), WindowMode::Standard);
        assert_eq!(WindowMode::parse("eon"), WindowMode::Eon);
        assert_eq!(WindowMode::parse(""), WindowMode::Eon);
    }

    #[test]
    fn rc_xml_round_trips_between_eon_and_standard() {
        let std_xml = update_rc_xml(SAMPLE_RC, WindowMode::Standard);
        assert!(std_xml.contains("<decoration>client</decoration>"));
        assert!(std_xml.contains("<cornerRadius>8</cornerRadius>"));
        assert!(!std_xml.contains(r#"serverDecoration="yes""#));

        // Idempotent in standard mode
        assert_eq!(update_rc_xml(&std_xml, WindowMode::Standard), std_xml);

        let eon_xml = update_rc_xml(&std_xml, WindowMode::Eon);
        assert!(eon_xml.contains("<decoration>server</decoration>"));
        assert!(eon_xml.contains("<cornerRadius>0</cornerRadius>"));
        assert!(eon_xml.contains(r#"<windowRule identifier="*" serverDecoration="yes" />"#));

        // Idempotent in eon mode
        assert_eq!(update_rc_xml(&eon_xml, WindowMode::Eon), eon_xml);
    }

    #[test]
    fn css_snippets_match_mode_geometry() {
        let eon4 = gtk4_window_css(WindowMode::Eon);
        assert!(eon4.contains("--window-radius: 0px;"));
        assert!(eon4.contains("border-radius: 0px;"));
        assert!(eon4.contains("opacity: 0;"));

        let std4 = gtk4_window_css(WindowMode::Standard);
        assert!(std4.contains("--window-radius: 12px;"));
        assert!(std4.contains("border-radius: 12px;"));
        assert!(std4.contains("opacity: 1;"));

        let eon3 = gtk3_window_css(WindowMode::Eon);
        assert!(eon3.contains("border-radius: 0;"));
        assert!(eon3.contains("opacity: 0;"));

        let std3 = gtk3_window_css(WindowMode::Standard);
        assert!(std3.contains("border-radius: 12px;"));
        assert!(std3.contains("opacity: 1;"));
    }
}
