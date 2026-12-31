//! How much larger than usual the bar is drawn. The large players share its
//! buttons, and are never drawn within it: for them the size stays 1.

use std::cell::Cell;

thread_local! {
    static SIZE: Cell<f32> = const { Cell::new(1.0) };
}

/// The size of what is being drawn.
pub(in crate::glass) fn size() -> f32 {
    SIZE.get()
}

/// Draws something at a size, and then goes back to the one before.
pub(in crate::glass) fn at_size<R>(size: f32, draw: impl FnOnce() -> R) -> R {
    struct Before(f32);
    impl Drop for Before {
        fn drop(&mut self) {
            SIZE.set(self.0);
        }
    }
    let _before = Before(SIZE.replace(size));
    draw()
}

#[test]
fn the_size_ends_with_what_is_drawn() {
    at_size(1.5, || {
        assert_eq!(size(), 1.5);
        at_size(1.0, || assert_eq!(size(), 1.0));
        assert_eq!(size(), 1.5);
    });
    assert_eq!(size(), 1.0);
}
