//! macOS platform GPU import boundary (stub) and native file dialogs (`osascript`).
//!
//! Planned GPU implementation: zero-copy `OnAcceleratedPaint` `IOSurface` -> Metal texture import.

use std::process::Command;

use egui_wgpu::WgpuConfiguration;

/// Placeholder for future Metal/IOSurface zero-copy `WgpuConfiguration`.
/// Falls back cleanly to standard `wgpu` setup (`on_paint`).
#[allow(dead_code)]
pub fn try_create_accelerated_wgpu_config() -> (WgpuConfiguration, bool) {
    (WgpuConfiguration::default(), false)
}

/// Borrowed metadata for a zero-copy `IOSurfaceRef` delivered by CEF `OnAcceleratedPaint` on macOS.
#[allow(dead_code)]
#[derive(Copy, Clone, Debug)]
pub struct IoSurfaceFrame {
    pub iosurface_ptr: usize,
    pub width: u32,
    pub height: u32,
}

/// Validates and prepares an `IOSurfaceRef` for zero-copy Metal texture import.
///
/// Returns `Err` until the Metal/IOSurface bridge is linked on macOS builds.
#[allow(dead_code)]
pub fn import_iosurface_frame(frame: IoSurfaceFrame) -> Result<(), &'static str> {
    if frame.iosurface_ptr == 0 || frame.width == 0 || frame.height == 0 {
        return Err("invalid IOSurface frame descriptor");
    }
    Err("macOS Metal/IOSurface zero-copy backend not yet wired")
}

fn escape_applescript(input: &str) -> String {
    input.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Opens a native macOS file chooser via `osascript`.
#[must_use]
pub fn pick_open_files(
    title: &str,
    _default_path: &str,
    multiple: bool,
    _filter_label: Option<&str>,
    _filter_globs: Option<&str>,
) -> Vec<String> {
    let prompt = escape_applescript(if title.is_empty() {
        "Choose File"
    } else {
        title
    });
    let script = if multiple {
        format!(
            "set fs to choose file with prompt \"{prompt}\" with multiple selections allowed\n\
             set out to \"\"\n\
             repeat with f in fs\n\
               set out to out & (POSIX path of f) & linefeed\n\
             end repeat\n\
             return out"
        )
    } else {
        format!("POSIX path of (choose file with prompt \"{prompt}\")")
    };
    let Ok(out) = Command::new("osascript").args(["-e", &script]).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Opens a native macOS save-file dialog via `osascript`.
#[allow(dead_code)]
#[must_use]
pub fn pick_save_file(title: &str, default_path: &str) -> Option<String> {
    let prompt = escape_applescript(if title.is_empty() { "Save File" } else { title });
    let default_name = std::path::Path::new(default_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download");
    let escaped_name = escape_applescript(default_name);
    let script = format!(
        "POSIX path of (choose file name with prompt \"{prompt}\" default name \"{escaped_name}\")"
    );
    let out = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!s.is_empty()).then_some(s)
}

/// Opens a native macOS folder picker via `osascript`.
#[allow(dead_code)]
#[must_use]
pub fn pick_folder(title: &str, _default_path: &str) -> Option<String> {
    let prompt = escape_applescript(if title.is_empty() {
        "Choose Folder"
    } else {
        title
    });
    let script = format!("POSIX path of (choose folder with prompt \"{prompt}\")");
    let out = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!s.is_empty()).then_some(s)
}
