//! Windows platform GPU import boundary (stub) and native file dialogs (PowerShell WinForms).
//!
//! Planned GPU implementation: zero-copy `OnAcceleratedPaint` D3D11 shared handle import
//! using `ID3D11Device1::OpenSharedResource1` (not `OpenSharedResource`).

use std::process::Command;

use egui_wgpu::WgpuConfiguration;

/// Placeholder for future D3D11 zero-copy `WgpuConfiguration`.
/// Falls back cleanly to standard `wgpu` setup (`on_paint`).
#[allow(dead_code)]
pub fn try_create_accelerated_wgpu_config() -> (WgpuConfiguration, bool) {
    (WgpuConfiguration::default(), false)
}

/// Borrowed metadata for a zero-copy D3D11 NT shared handle delivered by CEF `OnAcceleratedPaint`.
///
/// Always import via `ID3D11Device1::OpenSharedResource1` (NOT legacy `OpenSharedResource`).
#[allow(dead_code)]
#[derive(Copy, Clone, Debug)]
pub struct D3d11SharedHandle {
    pub handle: usize,
    pub width: u32,
    pub height: u32,
}

/// Validates and prepares a D3D11 shared handle for import via `OpenSharedResource1`.
///
/// Returns `Err` until the `windows` crate D3D11 device bridge is linked on Windows builds.
#[allow(dead_code)]
pub fn import_d3d11_shared_handle(frame: D3d11SharedHandle) -> Result<(), &'static str> {
    if frame.handle == 0 || frame.width == 0 || frame.height == 0 {
        return Err("invalid D3D11 shared handle descriptor");
    }
    Err("D3D11 OpenSharedResource1 backend not yet wired")
}

/// Opens a native Windows file chooser via PowerShell `System.Windows.Forms.OpenFileDialog`.
/// Strings are passed via environment variables to avoid shell escaping issues.
#[must_use]
pub fn pick_open_files(
    title: &str,
    default_path: &str,
    multiple: bool,
    filter_label: Option<&str>,
    filter_globs: Option<&str>,
) -> Vec<String> {
    let filter = match (filter_label, filter_globs) {
        (Some(label), Some(globs)) => {
            let win_globs = globs.split_whitespace().collect::<Vec<_>>().join(";");
            format!("{label}|{win_globs}|All Files|*.*")
        }
        _ => "All Files|*.*".to_owned(),
    };
    let script = concat!(
        "Add-Type -AssemblyName System.Windows.Forms; ",
        "$d = New-Object System.Windows.Forms.OpenFileDialog; ",
        "if ($env:SHIZU_DLG_TITLE) { $d.Title = $env:SHIZU_DLG_TITLE }; ",
        "if ($env:SHIZU_DLG_FILTER) { $d.Filter = $env:SHIZU_DLG_FILTER }; ",
        "if ($env:SHIZU_DLG_MULTI -eq '1') { $d.Multiselect = $true }; ",
        "if ($env:SHIZU_DLG_PATH) { $d.InitialDirectory = $env:SHIZU_DLG_PATH }; ",
        "if ($d.ShowDialog() -eq 'OK') { $d.FileNames | ForEach-Object { [Console]::WriteLine($_) } }"
    );
    let Ok(out) = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
        .env("SHIZU_DLG_TITLE", title)
        .env("SHIZU_DLG_FILTER", filter)
        .env("SHIZU_DLG_MULTI", if multiple { "1" } else { "0" })
        .env("SHIZU_DLG_PATH", default_path)
        .output()
    else {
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

/// Opens a native Windows save-file dialog via PowerShell `System.Windows.Forms.SaveFileDialog`.
#[allow(dead_code)]
#[must_use]
pub fn pick_save_file(title: &str, default_path: &str) -> Option<String> {
    let script = concat!(
        "Add-Type -AssemblyName System.Windows.Forms; ",
        "$d = New-Object System.Windows.Forms.SaveFileDialog; ",
        "if ($env:SHIZU_DLG_TITLE) { $d.Title = $env:SHIZU_DLG_TITLE }; ",
        "if ($env:SHIZU_DLG_PATH) { $d.FileName = $env:SHIZU_DLG_PATH }; ",
        "if ($d.ShowDialog() -eq 'OK') { [Console]::WriteLine($d.FileName) }"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
        .env("SHIZU_DLG_TITLE", title)
        .env("SHIZU_DLG_PATH", default_path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!s.is_empty()).then_some(s)
}

/// Opens a native Windows folder picker via PowerShell `System.Windows.Forms.FolderBrowserDialog`.
#[allow(dead_code)]
#[must_use]
pub fn pick_folder(title: &str, default_path: &str) -> Option<String> {
    let script = concat!(
        "Add-Type -AssemblyName System.Windows.Forms; ",
        "$d = New-Object System.Windows.Forms.FolderBrowserDialog; ",
        "if ($env:SHIZU_DLG_TITLE) { $d.Description = $env:SHIZU_DLG_TITLE }; ",
        "if ($env:SHIZU_DLG_PATH) { $d.SelectedPath = $env:SHIZU_DLG_PATH }; ",
        "if ($d.ShowDialog() -eq 'OK') { [Console]::WriteLine($d.SelectedPath) }"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
        .env("SHIZU_DLG_TITLE", title)
        .env("SHIZU_DLG_PATH", default_path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!s.is_empty()).then_some(s)
}
