// SPDX-License-Identifier: GPL-3.0-or-later
//! Icons that start a game, on the desktop and in the application menu: a
//! desktop entry each, by the freedesktop.org specification, which runs
//! openbnet with `--play <product>`.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::autostart::{argument, program};

/// The folders that such entries go in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Places {
    pub desktop: Option<PathBuf>,
    pub menu: Option<PathBuf>,
}

impl Places {
    /// As the user's desktop has them.
    pub fn discover() -> Places {
        let user = directories::UserDirs::new();
        // Where there is no such folder, it is the home folder.
        let desktop = user.as_ref().and_then(|dirs| {
            dirs.desktop_dir().filter(|desktop| *desktop != dirs.home_dir() && desktop.is_dir())
        });
        let menu = directories::BaseDirs::new().map(|dirs| dirs.data_dir().join("applications"));
        Places { desktop: desktop.map(Path::to_owned), menu }
    }

    fn files(&self, product: &str) -> impl Iterator<Item = PathBuf> {
        let name = format!("openbattlenet-{product}.desktop");
        [&self.desktop, &self.menu].into_iter().flatten().map(move |folder| folder.join(&name))
    }
}

fn entry(program: &Path, product: &str, name: &str, icon: Option<&Path>) -> String {
    let program = argument(&program.to_string_lossy());
    let line = |text: &str| text.replace('\\', r"\\").replace(['\n', '\r'], " ");
    let icon = icon.and_then(Path::to_str).map_or("openbattlenet".to_owned(), line);
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={}\n\
         Exec={program} --play {product}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=Game;\n",
        line(name)
    )
}

/// Makes the icons of a game in `places`.
pub fn make(places: &Places, product: &str, name: &str, icon: Option<&Path>) -> io::Result<()> {
    make_for(&program()?, places, product, name, icon)
}

fn make_for(
    program: &Path,
    places: &Places,
    product: &str,
    name: &str,
    icon: Option<&Path>,
) -> io::Result<()> {
    let entry = entry(program, product, name, icon);
    for file in places.files(product) {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&file, &entry)?;
        // Desktops start only those that are marked as programs.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Takes away those that openbnet made for a game.
pub fn remove(places: &Places, product: &str) {
    for file in places.files(product) {
        let _ = std::fs::remove_file(file);
    }
}

/// Keeps the picture of a game for its icons.
pub fn keep_picture(
    folder: &Path,
    id: &str,
    (width, height, rgba): (u32, u32, Vec<u8>),
) -> Option<PathBuf> {
    let picture = image::RgbaImage::from_raw(width, height, rgba)?;
    std::fs::create_dir_all(folder).ok()?;
    let file = folder.join(format!("{id}.png"));
    picture.save_with_format(&file, image::ImageFormat::Png).ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_made_and_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        let places = Places {
            desktop: Some(dir.path().join("Desktop")),
            menu: Some(dir.path().join("share/applications")),
        };
        let picture = keep_picture(&dir.path().join("icons"), "diablo4", (1, 1, vec![9; 4])).unwrap();
        assert!(picture.is_file());
        let program = Path::new("/opt/open bnet");
        make_for(program, &places, "fenris", "Diablo IV\nHidden=true", Some(&picture)).unwrap();
        let files: Vec<PathBuf> = places.files("fenris").collect();
        assert_eq!(files.len(), 2);
        for file in &files {
            let text = std::fs::read_to_string(file).unwrap();
            let has = |line: &str| text.lines().any(|it| it == line);
            assert!(has("Name=Diablo IV Hidden=true"), "{text}");
            assert!(has("Exec=\"/opt/open bnet\" --play fenris"), "{text}");
            assert!(has(&format!("Icon={}", picture.display())), "{text}");
            assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o111, 0o111);
        }
        std::fs::write(places.desktop.as_ref().unwrap().join("mine.desktop"), "").unwrap();
        remove(&places, "fenris");
        assert!(files.iter().all(|file| !file.exists()));
        assert!(places.desktop.unwrap().join("mine.desktop").exists());
    }
}
