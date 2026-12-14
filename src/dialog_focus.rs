// SPDX-License-Identifier: GPL-3.0-or-later

//! Keeps a native file or message dialog focused when the user alt-tabs back.
//!
//! Those dialogs run their own loop, so the editor window stops answering
//! input while one is open. On WSLg, alt-tab activates the editor window
//! instead of the dialog, and the editor looks frozen. This watches the
//! Windows foreground window and moves focus back to the dialog.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct DialogFocusGuard {
    child: Option<Child>,
    stop_file: Option<PathBuf>,
    script_file: Option<PathBuf>,
}

impl DialogFocusGuard {
    pub fn start(app_title: &str) -> Self {
        match spawn_guard(app_title) {
            Some((child, stop_file, script_file)) => Self {
                child: Some(child),
                stop_file: Some(stop_file),
                script_file: Some(script_file),
            },
            None => Self {
                child: None,
                stop_file: None,
                script_file: None,
            },
        }
    }
}

impl Drop for DialogFocusGuard {
    fn drop(&mut self) {
        if let Some(path) = self.stop_file.take() {
            let _ = fs::remove_file(path);
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(path) = self.script_file.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn spawn_guard(app_title: &str) -> Option<(Child, PathBuf, PathBuf)> {
    let powershell = powershell_path()?;
    let (stop_file, windows_stop) = stop_file_paths()?;
    let script_file = stop_file.with_extension("ps1");
    let windows_script = windows_path_for(&script_file)?;
    if let Some(parent) = stop_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::write(&stop_file, b"1").is_err() {
        return None;
    }
    if fs::write(&script_file, FOCUS_SCRIPT).is_err() {
        let _ = fs::remove_file(&stop_file);
        return None;
    }
    let mut wslenv = std::env::var("WSLENV").unwrap_or_default();
    if !wslenv.is_empty() {
        wslenv.push(':');
    }
    wslenv.push_str("DDREAM_DIALOG_APP_TITLE/w:DDREAM_DIALOG_STOP_FILE/w");
    let child = Command::new(powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-File",
            &windows_script,
        ])
        .env("WSLENV", wslenv)
        .env("DDREAM_DIALOG_APP_TITLE", app_title)
        .env("DDREAM_DIALOG_STOP_FILE", windows_stop)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(child) => Some((child, stop_file, script_file)),
        Err(_) => {
            let _ = fs::remove_file(&stop_file);
            let _ = fs::remove_file(&script_file);
            None
        }
    }
}

fn windows_path_for(linux_path: &Path) -> Option<String> {
    let text = linux_path.to_str()?;
    if let Some(distro) = std::env::var("WSL_DISTRO_NAME")
        .ok()
        .filter(|distro| !distro.is_empty())
    {
        if text.starts_with('/') && !text.starts_with("/mnt/") {
            return Some(wsl_unc_path(&distro, text));
        }
    }
    let rest = text.strip_prefix("/mnt/c/")?;
    Some(format!(r"C:\{}", rest.replace('/', r"\")))
}

fn powershell_path() -> Option<PathBuf> {
    [
        PathBuf::from(r"/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe"),
        PathBuf::from(r"/mnt/c/Windows/Sysnative/WindowsPowerShell/v1.0/powershell.exe"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

fn stop_file_paths() -> Option<(PathBuf, String)> {
    temp_ipc_file("ddream-dialog-focus")
}

fn temp_ipc_file(prefix: &str) -> Option<(PathBuf, String)> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let name = format!("{prefix}-{}-{nanos}", std::process::id());
    if let Some(distro) = std::env::var("WSL_DISTRO_NAME")
        .ok()
        .filter(|distro| !distro.is_empty())
    {
        let linux = PathBuf::from(format!("/tmp/{name}"));
        return Some((linux, wsl_unc_path(&distro, &format!("/tmp/{name}"))));
    }
    let public = Path::new("/mnt/c/Users/Public");
    if public.is_dir() {
        let linux = public.join(&name);
        return Some((linux, format!(r"C:\Users\Public\{name}")));
    }
    None
}

fn wsl_unc_path(distro: &str, linux_absolute: &str) -> String {
    let rest = linux_absolute.trim_start_matches('/').replace('/', r"\");
    format!(r"\\wsl$\{distro}\{rest}")
}

/// True when Windows' foreground window is some other program.
/// An empty or missing title is unknown, so a drag is left alone.
pub(crate) fn editor_lost_foreground(title: Option<&str>, app_title: &str) -> bool {
    title.is_some_and(|title| {
        let title = title.trim().trim_start_matches('\u{feff}');
        !title.is_empty() && !editor_window_is_foreground(title, app_title)
    })
}

pub(crate) fn editor_window_is_foreground(title: &str, app_title: &str) -> bool {
    title == app_title
        || title.strip_prefix(app_title).is_some_and(|rest| {
            rest.starts_with(' ') || rest.starts_with(" -") || rest.starts_with('-')
        })
}

const FOCUS_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
Add-Type @"
using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class DialogFocus {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    public static string Title(IntPtr hWnd) {
        var sb = new StringBuilder(512);
        GetWindowText(hWnd, sb, sb.Capacity);
        return sb.ToString();
    }
    public static List<long> Visible() {
        var list = new List<long>();
        EnumProc proc = (h, l) => {
            if (IsWindowVisible(h) && Title(h).Length > 0) list.Add(h.ToInt64());
            return true;
        };
        EnumWindows(proc, IntPtr.Zero);
        GC.KeepAlive(proc);
        return list;
    }
    public static void Focus(IntPtr hWnd) {
        var fg = GetForegroundWindow();
        uint ignored;
        uint fgThread = GetWindowThreadProcessId(fg, out ignored);
        uint targetThread = GetWindowThreadProcessId(hWnd, out ignored);
        uint cur = GetCurrentThreadId();
        AttachThreadInput(cur, fgThread, true);
        AttachThreadInput(cur, targetThread, true);
        ShowWindow(hWnd, 9);
        BringWindowToTop(hWnd);
        SetForegroundWindow(hWnd);
        AttachThreadInput(cur, fgThread, false);
        AttachThreadInput(cur, targetThread, false);
    }
}
"@
$app = $env:DDREAM_DIALOG_APP_TITLE
$stop = $env:DDREAM_DIALOG_STOP_FILE
$before = @{}
foreach ($id in [DialogFocus]::Visible()) { $before[$id] = $true }
while (Test-Path -LiteralPath $stop) {
    Start-Sleep -Milliseconds 150
    if (-not (Test-Path -LiteralPath $stop)) { break }
    $fg = [DialogFocus]::GetForegroundWindow()
    $title = [DialogFocus]::Title($fg)
    $isApp = ($title -eq $app) -or ($title.StartsWith("$app ")) -or ($title.StartsWith("$app-"))
    if (-not $isApp) { continue }
    foreach ($id in [DialogFocus]::Visible()) {
        if ($before.ContainsKey($id)) { continue }
        if ($id -eq $fg.ToInt64()) { continue }
        [DialogFocus]::Focus([IntPtr]$id)
        break
    }
}
"#;

/// Polls the Windows foreground window while a pointer drag is active.
///
/// Alt+Tab is handled by Windows before WSLg delivers a focus event, so the
/// editor keeps the mouse button down. This asks Windows which window is in
/// front instead.
pub struct ForegroundMonitor {
    child: Option<Child>,
    stop_file: Option<PathBuf>,
    title_file: Option<PathBuf>,
    script_file: Option<PathBuf>,
}

impl ForegroundMonitor {
    pub fn inactive() -> Self {
        Self {
            child: None,
            stop_file: None,
            title_file: None,
            script_file: None,
        }
    }

    pub fn ensure_started(&mut self) {
        if self.child.is_some() || self.stop_file.is_some() {
            return;
        }
        let Some(running) = spawn_foreground_monitor() else {
            // Remember the failure so a missing Windows host is not retried.
            self.stop_file = Some(PathBuf::new());
            return;
        };
        self.child = Some(running.0);
        self.stop_file = Some(running.1);
        self.title_file = Some(running.2);
        self.script_file = Some(running.3);
    }

    pub fn foreground_title(&self) -> Option<String> {
        let path = self.title_file.as_ref()?;
        let text = fs::read_to_string(path).ok()?;
        let title = text.trim().trim_start_matches('\u{feff}');
        if title.is_empty() {
            None
        } else {
            Some(title.to_owned())
        }
    }
}

impl Drop for ForegroundMonitor {
    fn drop(&mut self) {
        if let Some(path) = self.stop_file.take() {
            let _ = fs::remove_file(path);
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(path) = self.script_file.take() {
            let _ = fs::remove_file(path);
        }
        if let Some(path) = self.title_file.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn spawn_foreground_monitor() -> Option<(Child, PathBuf, PathBuf, PathBuf)> {
    let powershell = powershell_path()?;
    let (stop_file, _) = temp_ipc_file("ddream-foreground-stop")?;
    let (title_file, _) = temp_ipc_file("ddream-foreground-title")?;
    let script_file = stop_file.with_extension("ps1");
    if let Some(parent) = stop_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::write(&stop_file, b"1").is_err() || fs::write(&script_file, FOREGROUND_SCRIPT).is_err() {
        let _ = fs::remove_file(&stop_file);
        let _ = fs::remove_file(&script_file);
        return None;
    }
    let windows_script = windows_path_for(&script_file)?;
    let mut wslenv = std::env::var("WSLENV").unwrap_or_default();
    if !wslenv.is_empty() {
        wslenv.push(':');
    }
    wslenv.push_str("DDREAM_FOREGROUND_STOP/w:DDREAM_FOREGROUND_FILE/w");
    let child = Command::new(powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-File",
            &windows_script,
        ])
        .env("WSLENV", wslenv)
        .env(
            "DDREAM_FOREGROUND_STOP",
            stop_file.to_str().unwrap_or_default(),
        )
        .env(
            "DDREAM_FOREGROUND_FILE",
            title_file.to_str().unwrap_or_default(),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(child) => Some((child, stop_file, title_file, script_file)),
        Err(_) => {
            let _ = fs::remove_file(&stop_file);
            let _ = fs::remove_file(&title_file);
            let _ = fs::remove_file(&script_file);
            None
        }
    }
}

const FOREGROUND_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class DragFocus {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
    public static string Title() {
        var sb = new StringBuilder(512);
        GetWindowText(GetForegroundWindow(), sb, sb.Capacity);
        return sb.ToString();
    }
}
"@
$stop = $env:DDREAM_FOREGROUND_STOP
$out = $env:DDREAM_FOREGROUND_FILE
while (Test-Path -LiteralPath $stop) {
    $title = [DragFocus]::Title()
    $tmp = "$out.tmp"
    [System.IO.File]::WriteAllText($tmp, $title)
    Move-Item -LiteralPath $tmp -Destination $out -Force
    Start-Sleep -Milliseconds 20
    if (-not (Test-Path -LiteralPath $stop)) { break }
}
"#;

#[cfg(test)]
mod tests {
    use super::editor_lost_foreground;
    use super::editor_window_is_foreground;
    use super::wsl_unc_path;

    #[test]
    fn another_windows_window_counts_as_losing_the_editor() {
        assert!(!editor_lost_foreground(None, "DDReam Plus"));
        assert!(!editor_lost_foreground(Some("   "), "DDReam Plus"));
        assert!(!editor_lost_foreground(Some("DDReam Plus"), "DDReam Plus"));
        assert!(!editor_lost_foreground(
            Some("DDReam Plus - song.sm"),
            "DDReam Plus"
        ));
        assert!(editor_lost_foreground(
            Some("Task Switching"),
            "DDReam Plus"
        ));
    }

    #[test]
    fn editor_title_matches_the_foreground_window() {
        assert!(editor_window_is_foreground("DDReam Plus", "DDReam Plus"));
        assert!(editor_window_is_foreground(
            "DDReam Plus - song.sm",
            "DDReam Plus"
        ));
        assert!(!editor_window_is_foreground("Open File", "DDReam Plus"));
        assert!(!editor_window_is_foreground(
            "Not DDReam Plus",
            "DDReam Plus"
        ));
    }

    #[test]
    fn wsl_stop_file_uses_a_windows_unc_path() {
        assert_eq!(
            wsl_unc_path("Ubuntu", "/tmp/ddream-dialog-focus-1"),
            r"\\wsl$\Ubuntu\tmp\ddream-dialog-focus-1"
        );
    }
}
