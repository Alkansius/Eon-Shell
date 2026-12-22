// EON-DE default Firefox preferences (Wayland + VA-API + EON Frame SSD + Obsidian Dark)
// Placed in /usr/lib/firefox/browser/defaults/preferences/eon-de.js

// Use EON Frame's unified 16px server-side window decoration (no duplicate CSD buttons)
pref("browser.tabs.inTitlebar", 0);
pref("browser.uidensity", 1);

// EON Obsidian dark appearance & XDG Desktop Portal integration
pref("browser.theme.toolbar-theme", 0);
pref("browser.theme.content-theme", 0);
pref("layout.css.prefers-color-scheme.content-override", 0);
pref("ui.systemUsesDarkTheme", 1);
pref("widget.use-xdg-desktop-portal.file-picker", 1);
pref("widget.use-xdg-desktop-portal.mime-handler", 1);
pref("widget.use-xdg-desktop-portal.settings", 1);

// Native Wayland fractional scaling & WebRender GPU compositing
pref("widget.wayland.fractional-scale.enabled", true);
pref("gfx.webrender.all", true);

// Out-of-the-box VA-API hardware video decoding (Intel iHD/i965 + AMD radeonsi via system FFmpeg)
// Falls back cleanly to software decoding on VMs without GPU VA-API.
pref("media.hardware-video-decoding.enabled", true);
pref("media.ffmpeg.vaapi.enabled", true);
pref("media.rdd-ffmpeg.enabled", true);
pref("media.av1.enabled", true);

// MPRIS2 media controls integration with EON Control Center
pref("media.hardwaremediakeys.enabled", true);

// Allow userChrome.css customization if desired
pref("toolkit.legacyUserProfileCustomizations.stylesheets", true);
