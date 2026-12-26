//! rustyfiles updates its add-ons, so this program never looks for a new version. What is here keeps PixelPerch's callers as they were.

use crate::events::EventSender;

/// Where the island comes from, and who made it.
pub const PAGE: &str = "https://github.com/Rover1218/PixelPerch";
pub const SPONSOR: &str = "https://github.com/sponsors/Rover1218";

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub version: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Unknown,
    Looking,
    Latest,
    Trouble,
    Ready(Offer),
}

pub fn sync(_by_itself: bool, _tx: &EventSender) {}

pub fn status() -> Status {
    Status::Unknown
}

pub fn check_now() {}

pub fn ask_install() {}

pub fn note(_now: Status) -> bool {
    false
}

pub fn install() -> Result<(), String> {
    Err(crate::i18n::tr("There is no update").into())
}
