//! What is left of PixelPerch's setup: rustyfiles installs this add-on, so nothing here does.

pub mod identity {
    /// How asking for the notifications went (PixelPerch had to install a package for them; here they are read without one).
    #[derive(Clone, Debug, PartialEq)]
    pub enum Outcome {
        Done,
        Declined,
        Failed(String),
    }

    pub fn register(_dir: &std::path::Path, _ask: bool) -> Outcome {
        Outcome::Done
    }
}

pub mod install {
    use std::path::PathBuf;

    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    use windows::core::GUID;

    /// One of Windows' own folders.
    pub fn known(folder: &GUID) -> Option<PathBuf> {
        unsafe {
            let p = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
            let path = p.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(p.0 as *const _));
            path
        }
    }
}
