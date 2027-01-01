// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window draws on: the session, the GPU and its outputs. Shown
//! under Settings › About, so a rendering problem can be reported with the
//! output it happened on. The renderer in use comes from iced instead: it may
//! have fallen back to drawing on the CPU, which nothing here would show.
//!
//! Nothing here asks the compositor: HDR and refresh-rate (VRR) state
//! are not exposed to a client, so they are left out rather than guessed.
//! The outputs and GPU come from the DRM sysfs, which only Linux has;
//! elsewhere the fields stay "not reported".

use std::path::Path;

/// One connected output, as the kernel names it (`HDMI-A-1`, `DP-1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    /// The mode in force, such as `2560x1440@165.00Hz`, if the kernel says.
    pub mode: Option<String>,
}

/// What the window draws on, as far as the process can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayInfo {
    /// `Wayland` or `X11`, from the session's variables.
    pub session: String,
    /// The desktop environment's name, such as `KDE`, if it says.
    pub desktop: Option<String>,
    /// The GPU's driver and PCI ids, such as `amdgpu (vendor 0x1002,
    /// device 0x747f)`, if the DRM sysfs has them.
    pub gpu: Option<String>,
    /// The connected outputs, by name.
    pub outputs: Vec<Output>,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|text| text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// The connector part of a DRM entry name: `card0-HDMI-A-1` -> `HDMI-A-1`.
fn connector(entry: &str) -> Option<&str> {
    entry.split_once('-').map(|(_, name)| name).filter(|name| !name.is_empty())
}

/// The mode in force: the first line of a `modes` file.
fn current_mode(modes: &str) -> Option<String> {
    modes.lines().next().map(str::trim).filter(|mode| !mode.is_empty()).map(str::to_owned)
}

fn outputs() -> Vec<Output> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let mut outputs: Vec<Output> = entries.flatten().filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        let connector = connector(&name)?;
        if read(&entry.path().join("status")).as_deref() != Some("connected") {
            return None;
        }
        let mode = std::fs::read_to_string(entry.path().join("modes")).ok().and_then(|modes| current_mode(&modes));
        Some(Output { name: connector.to_owned(), mode })
    }).collect();
    outputs.sort_by(|a, b| a.name.cmp(&b.name));
    outputs
}

fn gpu() -> Option<String> {
    let cards = std::fs::read_dir("/sys/class/drm").ok()?;
    for entry in cards.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let device = entry.path().join("device");
        let driver = std::fs::read_link(device.join("driver"))
            .ok()
            .and_then(|target| target.file_name().map(|name| name.to_string_lossy().into_owned()));
        let ids = match (read(&device.join("vendor")), read(&device.join("device"))) {
            (Some(vendor), Some(device)) => format!(" (vendor {vendor}, device {device})"),
            _ => String::new(),
        };
        return Some(format!("{driver}{ids}", driver = driver.unwrap_or_else(|| "unknown".to_owned())));
    }
    None
}

/// Reads the session and the DRM sysfs.
pub fn probe() -> DisplayInfo {
    let session = if env("WAYLAND_DISPLAY").is_some() {
        "Wayland".to_owned()
    } else if env("DISPLAY").is_some() {
        "X11".to_owned()
    } else {
        "unknown".to_owned()
    };
    DisplayInfo {
        session,
        desktop: env("XDG_CURRENT_DESKTOP").or_else(|| env("DESKTOP_SESSION")),
        gpu: gpu(),
        outputs: outputs(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connector_names_drop_the_card() {
        assert_eq!(connector("card0-HDMI-A-1"), Some("HDMI-A-1"));
        assert_eq!(connector("card1-DP-1"), Some("DP-1"));
        assert_eq!(connector("card0"), None);
        assert_eq!(connector("card0-"), None);
    }

    #[test]
    fn the_first_mode_is_the_one_in_force() {
        assert_eq!(current_mode("2560x1440@165.00Hz\n2560x1440@60.00Hz"), Some("2560x1440@165.00Hz".to_owned()));
        assert_eq!(current_mode(""), None);
        assert_eq!(current_mode("\n"), None);
    }
}
