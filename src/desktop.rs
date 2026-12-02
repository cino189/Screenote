use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use eframe::egui;

pub const APP_ID: &str = "io.github.screenote";

const ICON_SVG: &str = include_str!("../assets/io.github.screenote.svg");
const ICON_PNG: &[u8] = include_bytes!("../assets/io.github.screenote.png");

#[derive(Debug, Clone)]
pub struct DesktopPaths {
    pub desktop_file: PathBuf,
    pub svg_icon: PathBuf,
    pub png_icon: PathBuf,
}

impl DesktopPaths {
    pub fn from_data_dir(data_dir: &Path) -> Self {
        Self {
            desktop_file: data_dir
                .join("applications")
                .join(format!("{APP_ID}.desktop")),
            svg_icon: data_dir
                .join("icons/hicolor/scalable/apps")
                .join(format!("{APP_ID}.svg")),
            png_icon: data_dir
                .join("icons/hicolor/256x256/apps")
                .join(format!("{APP_ID}.png")),
        }
    }
}

/// Decodes the embedded 256x256 PNG into `egui::IconData` for compositors/platforms
/// that read client-supplied window icons.
pub fn load_window_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(ICON_PNG).ok()
}

/// Ensures user-local XDG icon and `.desktop` files exist so Wayland compositors
/// (especially GNOME Shell, which resolves dock/overview icons strictly from
/// `<app_id>.desktop`) show the Screenote icon automatically—even when installed
/// via `cargo install`.
pub fn ensure_user_desktop_integration() {
    if system_desktop_entry_exists() {
        return;
    }
    let _ = install_user_desktop_integration();
}

/// Installs or updates the user-local `.desktop` entry and hicolor icons under
/// `$XDG_DATA_HOME` (`~/.local/share` by default).
pub fn install_user_desktop_integration() -> Result<DesktopPaths> {
    let data_dir = dirs::data_dir().context("Could not determine XDG data directory")?;
    let exe_path = env::current_exe().unwrap_or_else(|_| PathBuf::from("screenote"));
    install_to_data_dir(&data_dir, &exe_path)
}

/// Removes the user-local `.desktop` entry and icons created under `$XDG_DATA_HOME`.
pub fn uninstall_user_desktop_integration() -> Result<Vec<PathBuf>> {
    let data_dir = dirs::data_dir().context("Could not determine XDG data directory")?;
    uninstall_from_data_dir(&data_dir)
}

fn install_to_data_dir(data_dir: &Path, exe_path: &Path) -> Result<DesktopPaths> {
    let paths = DesktopPaths::from_data_dir(data_dir);

    let mut changed = false;
    changed |= write_if_changed(&paths.svg_icon, ICON_SVG.as_bytes())?;
    changed |= write_if_changed(&paths.png_icon, ICON_PNG)?;

    let desktop_contents = format_desktop_entry(exe_path, &paths.svg_icon);
    changed |= write_if_changed(&paths.desktop_file, desktop_contents.as_bytes())?;

    if changed {
        refresh_desktop_caches(data_dir);
    }

    Ok(paths)
}

fn uninstall_from_data_dir(data_dir: &Path) -> Result<Vec<PathBuf>> {
    let paths = DesktopPaths::from_data_dir(data_dir);
    let mut removed = Vec::new();

    for path in [&paths.desktop_file, &paths.svg_icon, &paths.png_icon] {
        if path.exists() {
            fs::remove_file(path)
                .with_context(|| format!("Failed to remove {}", path.display()))?;
            removed.push(path.clone());
        }
    }

    if !removed.is_empty() {
        refresh_desktop_caches(data_dir);
    }

    Ok(removed)
}

fn system_desktop_entry_exists() -> bool {
    let desktop_rel = format!("applications/{APP_ID}.desktop");
    let raw_dirs =
        env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned());

    raw_dirs
        .split(':')
        .filter(|dir| !dir.is_empty())
        .map(Path::new)
        .any(|dir| dir.join(&desktop_rel).is_file())
}

fn format_desktop_entry(exe_path: &Path, svg_icon_path: &Path) -> String {
    let quoted_exe = quote_desktop_exec_arg(&exe_path.to_string_lossy());
    let icon_value = svg_icon_path.to_string_lossy();

    format!(
        "[Desktop Entry]\n\
Version=1.5\n\
Type=Application\n\
Name=Screenote\n\
GenericName=Screenshot & Annotation Tool\n\
Comment=Capture and annotate screenshots on Wayland\n\
Exec={quoted_exe} %f\n\
Icon={icon_value}\n\
Terminal=false\n\
Categories=Graphics;2DGraphics;RasterGraphics;\n\
Keywords=screenshot;capture;annotate;screen;snip;wayland;\n\
MimeType=image/png;image/jpeg;image/webp;\n\
StartupNotify=true\n\
StartupWMClass={APP_ID}\n\
Actions=Fullscreen;\n\
\n\
[Desktop Action Fullscreen]\n\
Name=Capture Full Screen\n\
Exec={quoted_exe} --fullscreen\n"
    )
}

fn quote_desktop_exec_arg(arg: &str) -> String {
    const SPECIAL: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`',
    ];
    if !arg.chars().any(|c| SPECIAL.contains(&c)) {
        return arg.to_owned();
    }

    let mut escaped = String::with_capacity(arg.len() + 4);
    escaped.push('"');
    for ch in arg.chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('"');
    escaped
}

fn write_if_changed(path: &Path, contents: &[u8]) -> Result<bool> {
    if let Ok(existing) = fs::read(path)
        && existing == contents
    {
        return Ok(false);
    }

    let parent = path
        .parent()
        .with_context(|| format!("Path has no parent directory: {}", path.display()))?;
    fs::create_dir_all(parent)
        .with_context(|| format!("Failed to create directory {}", parent.display()))?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("screenote.tmp");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}", std::process::id()));

    fs::write(&tmp_path, contents)
        .with_context(|| format!("Failed to write temporary file {}", tmp_path.display()))?;
    fs::rename(&tmp_path, path).with_context(|| {
        let _ = fs::remove_file(&tmp_path);
        format!("Failed to move {} into place", path.display())
    })?;

    Ok(true)
}

fn refresh_desktop_caches(data_dir: &Path) {
    let apps_dir = data_dir.join("applications");
    let hicolor_dir = data_dir.join("icons/hicolor");

    let _ = Command::new("update-desktop-database")
        .arg("-q")
        .arg(&apps_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    for bin in ["gtk4-update-icon-cache", "gtk-update-icon-cache"] {
        if Command::new(bin)
            .args(["-q", "-t", "-f"])
            .arg(&hicolor_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
        {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_window_icon_decodes_cleanly() {
        let icon = load_window_icon().expect("embedded PNG icon must decode");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn desktop_entry_install_is_idempotent_and_uninstalls_cleanly() {
        let temp_root = env::temp_dir().join(format!(
            "screenote-desktop-test-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let exe_with_space = Path::new("/home/test user/.cargo/bin/screenote");

        let paths = install_to_data_dir(&temp_root, exe_with_space).expect("install succeeds");
        assert!(paths.desktop_file.is_file());
        assert!(paths.svg_icon.is_file());
        assert!(paths.png_icon.is_file());

        let desktop_text = fs::read_to_string(&paths.desktop_file).unwrap();
        assert!(desktop_text.contains("Exec=\"/home/test user/.cargo/bin/screenote\" %f"));
        assert!(desktop_text.contains(&format!("StartupWMClass={APP_ID}")));

        // Second call should see identical bytes and perform no rewrite
        assert!(!write_if_changed(&paths.desktop_file, desktop_text.as_bytes()).unwrap());

        let removed = uninstall_from_data_dir(&temp_root).expect("uninstall succeeds");
        assert_eq!(removed.len(), 3);
        assert!(!paths.desktop_file.exists());

        let _ = fs::remove_dir_all(&temp_root);
    }
}
