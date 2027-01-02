//! Animated covers of the cards and page headers on screen. Each one is a
//! decoder of its own. Every cover on screen plays; one that is no longer drawn
//! goes on for a moment, in case it comes back, and then stops.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rust_glass::prelude::*;

use super::motion::MotionPlayer;
use super::GlassApp;
use crate::{Message, MotionSlot};

/// How long a cover out of sight keeps playing.
const LINGER: Duration = Duration::from_secs(3);
/// The same on a TV, whose processor has no room for films nobody sees.
const LINGER_TV: Duration = Duration::from_millis(300);
/// How long the remote rests on a card before its cover moves.
const REST: f64 = 0.7;

#[derive(Default)]
pub(super) struct CardMotion {
    covers: HashMap<String, Cover>,
    frame: u64,
    /// The card the remote is on, and since when.
    rests: Option<(String, f64)>,
    /// Decoders told to stop, kept until they have: waiting for them here would
    /// hold up the page while it scrolls.
    leaving: Vec<MotionPlayer>,
}

#[derive(Default)]
struct Cover {
    slot: MotionSlot,
    /// Empty when Apple has no animation for this one.
    video: Option<Vec<u8>>,
    player: Option<MotionPlayer>,
    image: Option<ImageId>,
    drawn: u64,
    seen: Option<Instant>,
}

impl Cover {
    fn lingers(&self, time: Duration) -> bool {
        self.seen.is_some_and(|at| at.elapsed() < time)
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        self.slot.cancel();
    }
}

impl GlassApp {
    /// Whether the cover of a card may move. With a remote only the card it rests on does: a
    /// film takes most of a core of the processor of a TV.
    pub(super) fn card_moves(&mut self, ctx: &mut Context, key: &str, focused: bool) -> bool {
        if !ctx.remote {
            return true;
        }
        let left = self.card_motion.rest_left(key, focused, ctx.time);
        if let Some(left) = left.filter(|left| *left > 0.0) {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
        left.is_some_and(|left| left <= 0.0)
    }

    /// The current frame of the animated cover behind `key`, for a cover of
    /// `side` points that is on screen. `None` until there is one to show.
    pub(super) fn motion_cover(
        &mut self,
        ctx: &mut Context,
        key: &str,
        _side: f32,
    ) -> Option<ImageId> {
        // Keep one rendition per animation. The width is part of the disk-cache
        // key, so varying it downloads the same video again.
        self.motion_frame(ctx, key, 480)
    }

    /// `motion_cover` for an animation shown at one size only, `width` pixels.
    pub(super) fn motion_frame(
        &mut self,
        ctx: &mut Context,
        key: &str,
        width: u32,
    ) -> Option<ImageId> {
        if ctx.theme.reduce_motion {
            return None;
        }
        let frame = self.card_motion.frame;
        if !self.card_motion.covers.contains_key(key) {
            let cover = Cover::default();
            self.send(Message::LoadCardMotion(
                key.to_string(),
                width,
                cover.slot.clone(),
            ));
            self.card_motion.covers.insert(key.to_string(), cover);
        }
        let cover = self.card_motion.covers.get_mut(key)?;
        // The same cover twice in a frame must not free the image already drawn.
        if cover.drawn == frame && cover.image.is_some() {
            return cover.image;
        }
        cover.drawn = frame;
        cover.seen = Some(Instant::now());
        if cover.video.is_none() {
            cover.video = cover.slot.lock().take();
            if cover.video.is_none() {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        if cover.player.is_none() {
            if let Some(video) = cover.video.as_ref().filter(|video| !video.is_empty()) {
                cover.player = Some(MotionPlayer::start(video.clone(), ctx.waker()));
            }
        }
        if let Some(next) = cover.player.as_ref().and_then(MotionPlayer::take_frame) {
            if let Some(old) = cover.image.take() {
                ctx.remove_image(old);
            }
            cover.image = Some(ctx.add_image(next.width, next.height, next.rgba));
        }
        cover.image
    }

    /// Stops the covers that have been out of sight for a while.
    pub(super) fn sweep_card_motion(&mut self, ctx: &mut Context) {
        let motion = &mut self.card_motion;
        motion.frame += 1;
        motion.leaving.retain(|player| !player.is_finished());
        let leaving = &mut motion.leaving;
        let linger = if ctx.remote { LINGER_TV } else { LINGER };
        motion.covers.retain(|_, cover| {
            let keep = cover.lingers(linger);
            if !keep {
                if let Some(player) = cover.player.take() {
                    player.stop();
                    leaving.push(player);
                }
                if let Some(image) = cover.image.take() {
                    ctx.remove_image(image);
                }
            }
            keep
        });
    }
}

impl CardMotion {
    /// Seconds before the cover of a card may move, `None` while the remote is elsewhere.
    fn rest_left(&mut self, key: &str, focused: bool, now: f64) -> Option<f64> {
        let here = self.rests.as_ref().is_some_and(|(card, _)| card == key);
        if !focused {
            if here {
                self.rests = None;
            }
            return None;
        }
        if !here {
            self.rests = Some((key.to_string(), now));
        }
        let since = self.rests.as_ref().map_or(now, |(_, since)| *since);
        Some(REST - (now - since))
    }

    /// The frames shown are gone; the films go on with the next one.
    pub(super) fn forget_images(&mut self) {
        for cover in self.covers.values_mut() {
            cover.image = None;
        }
    }

    /// Stands in for a film: `image` is its current frame.
    #[cfg(test)]
    pub(super) fn show_frame(&mut self, key: &str, image: ImageId) {
        let mut cover = Cover::default();
        cover.image = Some(image);
        cover.seen = Some(Instant::now());
        self.covers.insert(key.to_string(), cover);
    }

    /// Stops every decoder and releases every card texture while the window is
    /// hidden. The next visible frame asks for the covers again.
    pub(super) fn stop_all(&mut self, ctx: &mut Context) {
        for (_, mut cover) in self.covers.drain() {
            cover.slot.cancel();
            cover.player = None;
            if let Some(image) = cover.image.take() {
                ctx.remove_image(image);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_a_remote_only_the_card_it_rests_on_moves() {
        let mut motion = CardMotion::default();
        let mut moves = |key: &str, focused: bool, now: f64| {
            motion
                .rest_left(key, focused, now)
                .is_some_and(|left| left <= 0.0)
        };
        assert!(!moves("one", true, 1.0), "not while passing by");
        assert!(!moves("two", false, 1.0));
        assert!(moves("one", true, 1.0 + REST));
        assert!(!moves("two", false, 1.0 + REST));
        // On to the next card: the first stops at once.
        assert!(!moves("one", false, 2.0));
        assert!(!moves("two", true, 2.0));
        assert!(moves("two", true, 2.0 + REST));
        // Back on the first, it waits again.
        assert!(!moves("one", true, 4.0));
    }

    #[test]
    fn a_cover_is_kept_for_a_moment_out_of_sight() {
        let old = Instant::now().checked_sub(LINGER * 2);
        for (seen, kept) in [(Some(Instant::now()), true), (old, false)] {
            let mut cover = Cover::default();
            cover.seen = seen;
            assert_eq!(cover.lingers(LINGER), kept);
        }
    }

    #[test]
    fn stop_all_cancels_slots_and_releases_covers() {
        let mut ctx = Context::new();
        let slot = MotionSlot::default();
        let image = ctx.add_image(1, 1, vec![0; 4]);
        let cover = Cover {
            slot: slot.clone(),
            video: Some(Vec::new()),
            player: None,
            image: Some(image),
            drawn: 0,
            seen: None,
        };
        let mut motion = CardMotion::default();
        motion.covers.insert("cover".into(), cover);
        motion.stop_all(&mut ctx);
        assert!(motion.covers.is_empty());
        assert!(slot.is_cancelled());
    }
}
