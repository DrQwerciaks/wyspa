//! PixelPerch has a copy for the Microsoft Store; this program has none.

pub const STORE: bool = false;

pub fn folder() -> Option<std::path::PathBuf> {
    None
}

pub fn start_with_windows(_on: bool) {}
