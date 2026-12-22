use gpui::{App, AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct TarbinAssets;

impl TarbinAssets {
    fn get_embedded(path: &str) -> Option<&'static [u8]> {
        match path {
            "logo.svg" => Some(include_bytes!("../../../assets/logo.svg")),
            "icons/package.svg" => Some(include_bytes!("../assets/icons/package.svg")),
            "icons/stack.svg" => Some(include_bytes!("../assets/icons/stack.svg")),
            "icons/clock-counter-clockwise.svg" => {
                Some(include_bytes!("../assets/icons/clock-counter-clockwise.svg"))
            }
            "icons/gear.svg" => Some(include_bytes!("../assets/icons/gear.svg")),
            "icons/cube.svg" => Some(include_bytes!("../assets/icons/cube.svg")),
            "icons/x.svg" => Some(include_bytes!("../assets/icons/x.svg")),
            "icons/sliders-horizontal.svg" => {
                Some(include_bytes!("../assets/icons/sliders-horizontal.svg"))
            }
            "icons/caret-down.svg" => Some(include_bytes!("../assets/icons/caret-down.svg")),
            "icons/caret-up.svg" => Some(include_bytes!("../assets/icons/caret-up.svg")),
            "icons/warning.svg" => Some(include_bytes!("../assets/icons/warning.svg")),
            "icons/magnifying-glass.svg" => {
                Some(include_bytes!("../assets/icons/magnifying-glass.svg"))
            }
            "icons/play.svg" => Some(include_bytes!("../assets/icons/play.svg")),
            "icons/terminal.svg" => Some(include_bytes!("../assets/icons/terminal.svg")),
            "icons/dots-three.svg" => Some(include_bytes!("../assets/icons/dots-three.svg")),
            "icons/arrow-counter-clockwise.svg" => {
                Some(include_bytes!("../assets/icons/arrow-counter-clockwise.svg"))
            }
            "icons/trash.svg" => Some(include_bytes!("../assets/icons/trash.svg")),
            "icons/copy.svg" => Some(include_bytes!("../assets/icons/copy.svg")),
            "icons/download-simple.svg" => {
                Some(include_bytes!("../assets/icons/download-simple.svg"))
            }
            "icons/upload-simple.svg" => Some(include_bytes!("../assets/icons/upload-simple.svg")),
            "icons/check.svg" => Some(include_bytes!("../assets/icons/check.svg")),
            "icons/folder-open.svg" => Some(include_bytes!("../assets/icons/folder-open.svg")),
            "icons/minus.svg" => Some(include_bytes!("../assets/icons/minus.svg")),
            "icons/square.svg" => Some(include_bytes!("../assets/icons/square.svg")),
            "icons/github-logo.svg" => Some(include_bytes!("../assets/icons/github-logo.svg")),
            _ => None,
        }
    }
}

impl AssetSource for TarbinAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Self::get_embedded(path).map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn register_fonts(cx: &mut App) {
    let archivo: &'static [u8] = include_bytes!("../assets/fonts/Archivo.ttf");
    let _ = cx
        .text_system()
        .add_fonts(vec![Cow::Borrowed(archivo)]);
}
