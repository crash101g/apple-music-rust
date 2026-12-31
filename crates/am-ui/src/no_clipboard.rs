//! TVs have no clipboard: the same names as `arboard`, which always fail.

use std::borrow::Cow;
use std::path::PathBuf;

const NONE: &str = "there is no clipboard on this device";

pub(crate) struct Clipboard;

pub(crate) struct ImageData {
    pub width: usize,
    pub height: usize,
    pub bytes: Cow<'static, [u8]>,
}

pub(crate) struct Get;

impl Get {
    pub(crate) fn file_list(self) -> Result<Vec<PathBuf>, &'static str> {
        Err(NONE)
    }
}

impl Clipboard {
    pub(crate) fn new() -> Result<Self, &'static str> {
        Err(NONE)
    }
    pub(crate) fn get(&mut self) -> Get {
        Get
    }
    pub(crate) fn get_text(&mut self) -> Result<String, &'static str> {
        Err(NONE)
    }
    pub(crate) fn get_image(&mut self) -> Result<ImageData, &'static str> {
        Err(NONE)
    }
}
