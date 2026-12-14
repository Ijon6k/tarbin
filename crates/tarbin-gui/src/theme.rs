use gpui::{px, rgb, Pixels, Rgba};

pub const BG_BASE: u32 = 0x0B0C0E;
pub const BG_SIDEBAR: u32 = 0x0D0E11;
pub const BG_SURFACE: u32 = 0x131518;
pub const BG_ELEVATED: u32 = 0x1A1D21;
pub const BG_INPUT: u32 = 0x101215;

pub const BORDER: u32 = 0x22252A;
pub const BORDER_SUBTLE: u32 = 0x1B1E23;

pub const ACCENT: u32 = 0xA3E635;
pub const ACCENT_HOVER: u32 = 0xB4EE54;
pub const ACCENT_TEXT: u32 = 0x0B0C0E;

pub const TEXT_PRIMARY: u32 = 0xEDEDEF;
pub const TEXT_MUTED: u32 = 0x7A7F88;
pub const TEXT_DIM: u32 = 0x4E535C;

pub const AMBER: u32 = 0xF59E0B;
pub const RED: u32 = 0xEF4444;

pub fn color(hex: u32) -> Rgba {
    rgb(hex)
}

pub fn radius_sm() -> Pixels {
    px(4.0)
}

pub fn radius_md() -> Pixels {
    px(6.0)
}
