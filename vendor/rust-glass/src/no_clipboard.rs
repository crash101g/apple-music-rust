//! TVs have no clipboard: the same names as `arboard`, which always fail.

pub(crate) struct Clipboard;

impl Clipboard {
    pub(crate) fn new() -> Result<Self, ()> {
        Err(())
    }
    pub(crate) fn get_text(&mut self) -> Result<String, ()> {
        Err(())
    }
    pub(crate) fn set_text(&mut self, _: impl Into<String>) -> Result<(), ()> {
        Err(())
    }
}
