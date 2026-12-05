//! Pure-Rust borderless window manager engine for Eon-Shell.
//!
//! Designed to back a future Smithay Wayland compositor (`zxdg_decoration_manager_v1`
//! `ServerSide` with `0px` titlebar height), managing window geometry right of the
//! Eon-Shell dock, floating corner overlay controls (`×`), minimize-to-dock,
//! `Fullscreen+dock`, and true `Fullscreen` modes.

use eon_theme::Theme;

/// Unique managed window handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

/// Axis-aligned rectangle in logical output pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// Window presentation state matching the Eon-Shell `Wireframes` & `Desktop` specs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    Floating,
    MaximizedWithDock,
    Fullscreen,
    Minimized,
}

/// Wayland `xdg-decoration` negotiation policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecorationPolicy {
    /// Advertises `Mode::ServerSide` while reserving `0px` titlebar height.
    ServerSideBorderless,
    /// Client draws its own header (e.g. GTK4/Libadwaita CSD); shell skips overlay bar collision.
    ClientSideFallback,
}

/// Floating circular overlay controls rendered by the shell/compositor on top of a
/// borderless window (without any wide system titlebar).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayControls {
    pub titlebar_height: f32,
    pub minimize_button: Rect,
    pub maximize_button: Rect,
    pub close_button: Rect,
}

/// State tracked per managed Wayland toplevel window.
#[derive(Debug, Clone, PartialEq)]
pub struct ManagedWindow {
    pub id: WindowId,
    pub app_id: String,
    pub title: String,
    pub mode: WindowMode,
    pub decoration: DecorationPolicy,
    pub floating_rect: Rect,
    pub current_rect: Rect,
    pub focused: bool,
}

/// Stateful borderless window manager for a single logical output.
pub struct WindowManager {
    output_w: f32,
    output_h: f32,
    dock_exclusive_width: f32,
    next_id: u64,
    /// Ordered bottom-to-top in Z-order (last element is topmost).
    windows: Vec<ManagedWindow>,
}

impl WindowManager {
    pub fn new(output_w: f32, output_h: f32, dock_exclusive_width: f32) -> Self {
        Self {
            output_w: output_w.max(320.0),
            output_h: output_h.max(240.0),
            dock_exclusive_width: dock_exclusive_width.max(0.0),
            next_id: 1,
            windows: Vec::new(),
        }
    }

    /// Creates a `WindowManager` sized with Eon-Shell's collapsed dock width.
    pub fn with_eon_dock(output_w: u32, output_h: u32) -> Self {
        let scale = Theme::scale_for_height(output_h);
        Self::new(output_w as f32, output_h as f32, Theme::DOCK_WIDTH * scale)
    }

    pub fn open_window(
        &mut self,
        app_id: impl Into<String>,
        title: impl Into<String>,
        initial_w: f32,
        initial_h: f32,
        decoration: DecorationPolicy,
    ) -> WindowId {
        let id = WindowId(self.next_id);
        self.next_id += 1;

        let work_x = self.dock_exclusive_width;
        let work_w = (self.output_w - work_x).max(200.0);
        let w = initial_w.clamp(220.0, work_w);
        let h = initial_h.clamp(160.0, self.output_h);

        let cascade = ((self.windows.len() % 6) as f32) * 32.0;
        let base_x = work_x + ((work_w - w) * 0.5).max(16.0);
        let base_y = ((self.output_h - h) * 0.5).max(16.0);
        let x = (base_x + cascade).min((self.output_w - w - 16.0).max(work_x));
        let y = (base_y + cascade).min((self.output_h - h - 16.0).max(0.0));
        let rect = Rect::new(x, y, w, h);

        for win in &mut self.windows {
            win.focused = false;
        }
        self.windows.push(ManagedWindow {
            id,
            app_id: app_id.into(),
            title: title.into(),
            mode: WindowMode::Floating,
            decoration,
            floating_rect: rect,
            current_rect: rect,
            focused: true,
        });
        id
    }

    /// Raises `id` to topmost Z-order, restores it if minimized, and focuses it.
    pub fn focus_window(&mut self, id: WindowId) -> bool {
        let Some(pos) = self.windows.iter().position(|w| w.id == id) else {
            return false;
        };
        let mut target = self.windows.remove(pos);
        if target.mode == WindowMode::Minimized {
            target.mode = WindowMode::Floating;
            target.current_rect = target.floating_rect;
        }
        for win in &mut self.windows {
            win.focused = false;
        }
        target.focused = true;
        self.windows.push(target);
        true
    }

    /// Minimizes `id` into the dock while keeping it in `running_dock_entries()`.
    pub fn minimize_window(&mut self, id: WindowId) -> bool {
        let Some(win) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        if win.mode == WindowMode::Floating {
            win.floating_rect = win.current_rect;
        }
        win.mode = WindowMode::Minimized;
        win.focused = false;
        self.focus_topmost_visible();
        true
    }

    /// Toggles `Floating <-> MaximizedWithDock` (Figma `Fullscreen+dock`).
    pub fn toggle_maximize_with_dock(&mut self, id: WindowId) -> bool {
        let dock_w = self.dock_exclusive_width;
        let out_w = self.output_w;
        let out_h = self.output_h;
        let Some(win) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        match win.mode {
            WindowMode::MaximizedWithDock => {
                win.mode = WindowMode::Floating;
                win.current_rect = win.floating_rect;
            }
            _ => {
                if win.mode == WindowMode::Floating {
                    win.floating_rect = win.current_rect;
                }
                win.mode = WindowMode::MaximizedWithDock;
                win.current_rect = Rect::new(dock_w, 0.0, (out_w - dock_w).max(200.0), out_h);
            }
        }
        true
    }

    /// Toggles `Fullscreen` (hides dock across entire `output_w x output_h`).
    pub fn toggle_fullscreen(&mut self, id: WindowId) -> bool {
        let out_w = self.output_w;
        let out_h = self.output_h;
        let Some(win) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        match win.mode {
            WindowMode::Fullscreen => {
                win.mode = WindowMode::Floating;
                win.current_rect = win.floating_rect;
            }
            _ => {
                if win.mode == WindowMode::Floating {
                    win.floating_rect = win.current_rect;
                }
                win.mode = WindowMode::Fullscreen;
                win.current_rect = Rect::new(0.0, 0.0, out_w, out_h);
            }
        }
        true
    }

    /// Moves a floating window via `Super + Drag` without any wide titlebar,
    /// clamping its left edge right of the dock.
    pub fn move_window(&mut self, id: WindowId, dx: f32, dy: f32) -> bool {
        let dock_w = self.dock_exclusive_width;
        let out_w = self.output_w;
        let out_h = self.output_h;
        let Some(win) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        if win.mode != WindowMode::Floating {
            return false;
        }
        let max_x = (out_w - win.current_rect.w).max(dock_w);
        let max_y = (out_h - win.current_rect.h).max(0.0);
        win.current_rect.x = (win.current_rect.x + dx).clamp(dock_w, max_x);
        win.current_rect.y = (win.current_rect.y + dy).clamp(0.0, max_y);
        win.floating_rect = win.current_rect;
        true
    }

    pub fn close_window(&mut self, id: WindowId) -> bool {
        let Some(pos) = self.windows.iter().position(|w| w.id == id) else {
            return false;
        };
        self.windows.remove(pos);
        self.focus_topmost_visible();
        true
    }

    pub fn get(&self, id: WindowId) -> Option<&ManagedWindow> {
        self.windows.iter().find(|w| w.id == id)
    }

    /// Computes floating borderless corner controls (`0px` titlebar height) for a
    /// visible `ServerSideBorderless` window, matching `Desktop` `Frame 9`/`17`.
    pub fn overlay_controls(&self, id: WindowId) -> Option<OverlayControls> {
        let win = self.get(id)?;
        if win.mode == WindowMode::Minimized
            || win.decoration == DecorationPolicy::ClientSideFallback
        {
            return None;
        }
        let r = win.current_rect;
        let btn = 22.0;
        let close_button = Rect::new(r.x + r.w - btn * 0.5, r.y - btn * 0.5, btn, btn);
        let maximize_button = Rect::new(r.x + (r.w - btn) * 0.5, r.y - btn * 0.5, btn, btn);
        let minimize_button = Rect::new(r.x - btn * 0.5, r.y - btn * 0.5, btn, btn);
        Some(OverlayControls {
            titlebar_height: 0.0,
            minimize_button,
            maximize_button,
            close_button,
        })
    }

    /// Returns running windows ordered newest-first for the dynamic top dock section.
    pub fn running_dock_entries(&self) -> Vec<&ManagedWindow> {
        self.windows.iter().rev().collect()
    }

    /// True if any visible window is in `WindowMode::Fullscreen` (auto-hide dock).
    pub fn has_fullscreen_window(&self) -> bool {
        self.windows.iter().any(|w| w.mode == WindowMode::Fullscreen)
    }

    fn focus_topmost_visible(&mut self) {
        for win in &mut self.windows {
            win.focused = false;
        }
        if let Some(top) = self
            .windows
            .iter_mut()
            .rev()
            .find(|w| w.mode != WindowMode::Minimized)
        {
            top.focused = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_windows_right_of_dock_with_zero_titlebar_controls() {
        let mut wm = WindowManager::with_eon_dock(1920, 1080);
        let tg = wm.open_window(
            "telegram-desktop",
            "Telegram",
            860.0,
            640.0,
            DecorationPolicy::ServerSideBorderless,
        );
        let w = wm.get(tg).unwrap();
        assert!(w.focused);
        assert!(w.current_rect.x >= 92.0);
        let ctrls = wm.overlay_controls(tg).unwrap();
        assert_eq!(ctrls.titlebar_height, 0.0);
        assert!(ctrls.close_button.x > w.current_rect.x + w.current_rect.w - 20.0);
    }

    #[test]
    fn handles_maximize_fullscreen_minimize_drag_and_close_focus() {
        let mut wm = WindowManager::new(1920.0, 1080.0, 92.0);
        let w1 = wm.open_window(
            "tg",
            "Telegram",
            800.0,
            600.0,
            DecorationPolicy::ServerSideBorderless,
        );
        let w2 = wm.open_window(
            "calc",
            "Calculator",
            420.0,
            520.0,
            DecorationPolicy::ServerSideBorderless,
        );

        // Newest-first dock order
        assert_eq!(
            wm.running_dock_entries()
                .iter()
                .map(|w| w.id)
                .collect::<Vec<_>>(),
            vec![w2, w1]
        );

        // Super+Drag clamps left edge to dock_exclusive_width (92.0)
        assert!(wm.move_window(w2, -2000.0, 40.0));
        assert_eq!(wm.get(w2).unwrap().current_rect.x, 92.0);

        // MaximizedWithDock reserves 92px on left
        assert!(wm.toggle_maximize_with_dock(w2));
        let max_rect = wm.get(w2).unwrap().current_rect;
        assert_eq!(max_rect, Rect::new(92.0, 0.0, 1828.0, 1080.0));

        // Fullscreen covers entire output and hides dock
        assert!(wm.toggle_fullscreen(w2));
        assert!(wm.has_fullscreen_window());
        assert_eq!(wm.get(w2).unwrap().current_rect, Rect::new(0.0, 0.0, 1920.0, 1080.0));

        // Minimize restores dock and shifts focus back to w1
        assert!(wm.minimize_window(w2));
        assert!(!wm.has_fullscreen_window());
        assert!(wm.get(w1).unwrap().focused);

        // Focus from dock restores w2 from Minimized
        assert!(wm.focus_window(w2));
        assert_eq!(wm.get(w2).unwrap().mode, WindowMode::Floating);
        assert!(wm.get(w2).unwrap().focused);

        // Closing w2 passes focus back to w1
        assert!(wm.close_window(w2));
        assert!(wm.get(w1).unwrap().focused);
    }
}
