//! Opens and closes the immersive player from the arrow over the cover of the
//! player, and plays the film behind it.

use crate::lang::tr;
use am_config::Backdrop;
use rust_glass::prelude::*;

use super::immersive::Immersive;
use super::motion::MotionPlayer;
use super::GlassApp;
use crate::{App, Message, MotionSlot, Screen};

#[derive(Default)]
pub(super) struct BigPlayer {
    pub(super) open: bool,
    /// The immersive player hides everything else: the page is not drawn.
    pub(super) covers: bool,
    /// Some of the immersive player is on screen.
    pub(super) risen: bool,
    /// The window fills the monitor, as it does for the immersive player.
    pub(super) fullscreen: bool,
    pub(super) motion: Motion,
    pub(super) immersive: Immersive,
    /// The page behind the player in the last frame.
    page: Option<Screen>,
}

/// Which film of a song is played.
#[derive(Clone, Copy, Default, PartialEq)]
enum Film {
    /// The animated cover, large enough for the whole window.
    #[default]
    Cover,
    /// The music video, or the animated cover of a song without one.
    Clip,
}

/// The animated cover of one song.
#[derive(Default)]
pub(super) struct Motion {
    pub(super) song: String,
    film: Film,
    /// Filled once the download ends; empty when Apple has no video.
    slot: MotionSlot,
    video: Option<Vec<u8>>,
    player: Option<MotionPlayer>,
    pub(super) image: Option<ImageId>,
    /// Width and height of the picture.
    pub(super) size: Vec2,
    /// Height of the black band above and below a film, as a share of the
    /// picture: the smallest one seen, since a dark scene looks like a band.
    pub(super) bands: Option<f32>,
}

impl Motion {
    /// The frame shown is gone; the film goes on with the next one.
    pub(super) fn forget_image(&mut self) {
        self.image = None;
    }
}

impl Drop for Motion {
    fn drop(&mut self) {
        self.slot.cancel();
    }
}

impl GlassApp {
    /// The arrow that shows over the cover of the player, in the bar of the page
    /// and in the one of the immersive player.
    pub(super) fn cover_arrow(&mut self, ui: &mut Ui, app: &App, area: Rect) {
        if app.now.is_none() {
            return;
        }
        let (icon, name) = if self.big_player.open {
            (Icon::ChevronDown, tr("Close the Player"))
        } else {
            (Icon::ChevronUp, tr("Open the Immersive Player"))
        };
        let id = ui.make_id("player-expand");
        let response = ui.interact(id, area, Sense::Click);
        if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, area) {
            node.label(name);
        }
        ui.ctx.focusable(response.id);
        let shown = ui
            .ctx
            .animate_bool(id.with("arrow"), response.hovered, Tuning::PRESS);
        if shown > 0.01 {
            let alpha = shown.clamp(0.0, 1.0);
            ui.painter()
                .fill(area, Corner::Capsule, Color::BLACK.fade(0.45 * alpha));
            let at = area.center() + vec2(0.0, 10.0 * (1.0 - shown));
            let size = 22.0 * super::player::size::size();
            ui.painter().icon(at, size, icon, Color::WHITE.fade(alpha));
        }
        ui.focus_ring(response.id, area, Corner::Capsule);
        if response.clicked {
            self.big_player.open = !self.big_player.open;
        }
        if let Some(track) = app.now.clone() {
            if response.secondary_clicked || ui.ctx.popup_open(response.id.with("ctx")) {
                self.track_menu(ui, &response, &track, app);
            }
        }
    }

    pub(super) fn draw_big_player(&mut self, ctx: &mut Context, app: &App) {
        if app.now.is_none() {
            self.big_player.open = false;
        }
        // The menu of the player closes before the player does.
        let menu = self.big_player.risen
            && [
                super::immersive::options_id(),
                super::immersive::lyrics_id(),
            ]
            .into_iter()
            .chain(super::tv::player_menus())
            .any(|menu| ctx.popup_open(menu));
        if self.big_player.open && !menu && ctx.input.take_key(rust_glass::input::Key::Escape) {
            self.big_player.open = false;
        }
        // A name opened its page: get out of the way.
        if self.big_player.page.as_ref() != Some(&app.screen) {
            if self.big_player.page.is_some() {
                self.big_player.open = false;
            }
            self.big_player.page = Some(app.screen.clone());
        }
        let open = self.big_player.open;
        let risen = ctx
            .animate_bool(
                Id::new("immersive-player-open"),
                open,
                Tuning::new(0.5, 1.0),
            )
            .clamp(0.0, 1.0);
        // On a TV it is there at once: every frame of a slide draws the whole screen.
        let risen = if ctx.remote {
            f32::from(u8::from(open))
        } else {
            risen
        };
        self.big_player.covers = open && risen > 0.998;
        self.big_player.risen = risen > 0.005;
        if !open && !self.big_player.risen {
            self.stop_motion(ctx);
            return;
        }
        let look = super::immersive::look(ctx, app);
        let film = match look.backdrop {
            Backdrop::Cover => Film::Cover,
            Backdrop::Video => Film::Clip,
        };
        // On a TV no film is decoded that nobody sees.
        if look.still || ctx.remote && look.lounge {
            self.stop_motion(ctx);
        } else {
            self.follow_motion(ctx, app, film);
        }
        if self.big_player.risen {
            self.draw_immersive(ctx, app, risen);
        }
    }

    /// Fills the monitor while the immersive player is open, if that was chosen
    /// in the settings or in the player.
    /// `setting` is `None` while something else needs the window.
    pub(super) fn follow_fullscreen(&mut self, ctx: &mut Context, setting: Option<bool>) {
        let player = &mut self.big_player;
        let open = setting.is_some() && player.open && player.risen;
        let screen = &mut player.immersive.screen;
        let wanted =
            !cfg!(target_os = "android") && screen.wanted(open, setting.unwrap_or_default());
        player.fullscreen = wanted;
        self.tell_full_screen(ctx, wanted);
        // Seen from further away than a window: a large monitor shows about
        // as many points as a large window.
        let mut zoom = self.chosen_zoom;
        if wanted {
            zoom *= (self.window_points.y / 960.0).clamp(1.0, 1.8);
        }
        if (ctx.zoom - zoom).abs() > 0.01 {
            ctx.zoom = zoom;
            ctx.request_repaint();
        }
    }

    /// Downloads and plays a film of the current song.
    fn follow_motion(&mut self, ctx: &mut Context, app: &App, film: Film) {
        let song = app
            .now
            .as_ref()
            .map(|track| track.id.0.as_str())
            .filter(|id| !am_catalog::is_local(id))
            .unwrap_or_default();
        if self.big_player.motion.song != song || self.big_player.motion.film != film {
            self.stop_motion(ctx);
            let motion = &mut self.big_player.motion;
            motion.song = song.to_string();
            motion.film = film;
            motion.bands = None;
            motion.video = None;
            motion.slot = MotionSlot::default();
            if !song.is_empty() {
                let slot = motion.slot.clone();
                let song = song.to_string();
                self.send(match film {
                    Film::Cover => Message::LoadCardMotion(
                        format!("songs/{song}"),
                        crate::BACKDROP_WIDTH,
                        slot,
                    ),
                    Film::Clip => Message::LoadClip(song, slot),
                });
            }
        }
        let motion = &mut self.big_player.motion;
        if motion.video.is_none() {
            motion.video = motion.slot.lock().take();
            if motion.video.is_none() && !motion.song.is_empty() {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        if motion.player.is_none() {
            if let Some(video) = motion.video.as_ref().filter(|video| !video.is_empty()) {
                motion.player = Some(MotionPlayer::start(video.clone(), ctx.waker()));
            }
        }
        if let Some(frame) = motion.player.as_ref().and_then(MotionPlayer::take_frame) {
            if let Some(old) = motion.image.take() {
                ctx.remove_image(old);
            }
            if film == Film::Clip {
                if let Some(band) = black_band(frame.width, frame.height, &frame.rgba) {
                    motion.bands = Some(motion.bands.map_or(band, |old| old.min(band)));
                }
            }
            motion.size = vec2(frame.width as f32, frame.height as f32);
            motion.image = Some(ctx.add_image(frame.width, frame.height, frame.rgba));
        }
    }

    /// Frees the decoder while the window is hidden. The film stays, so it is
    /// playing again as soon as the window is back.
    pub(super) fn suspend_motion(&mut self) {
        self.big_player.motion.player = None;
    }

    pub(super) fn stop_motion(&mut self, ctx: &mut Context) {
        let motion = &mut self.big_player.motion;
        motion.slot.cancel();
        motion.player = None;
        motion.video = None;
        // A later opening must request a fresh slot; reusing a cancelled one
        // would leave the player permanently without an animation.
        motion.song.clear();
        if let Some(image) = motion.image.take() {
            ctx.remove_image(image);
        }
    }
}

/// The share of the picture that is black both above and below it, or `None`
/// for a frame too dark to tell.
pub(super) fn black_band(width: u32, height: u32, rgba: &[u8]) -> Option<f32> {
    const DARK: u8 = 26;
    let row = width as usize * 4;
    let rows = height as usize;
    let black = |y: usize| {
        rgba[y * row..(y + 1) * row]
            .as_chunks::<32>()
            .0
            .iter()
            .all(|pixel| pixel[..3].iter().all(|channel| *channel < DARK))
    };
    let limit = rows / 4;
    let above = (0..limit).find(|y| !black(*y))?;
    let below = (0..limit).find(|y| !black(rows - 1 - y))?;
    let band = above.min(below);
    // One more line hides the soft edge that compression leaves.
    let band = if band == 0 { 0 } else { band + 2 };
    Some(band as f32 / rows as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_black_bands_of_a_film() {
        let (width, height) = (16_u32, 100_u32);
        let picture = |band: usize| -> Vec<u8> {
            (0..100)
                .flat_map(|y| {
                    let light = if y < band || y >= 100 - band { 0 } else { 200 };
                    [light; 16 * 4]
                })
                .collect()
        };
        assert_eq!(black_band(width, height, &picture(10)), Some(0.12));
        assert_eq!(black_band(width, height, &picture(0)), Some(0.0));
        assert_eq!(black_band(width, height, &picture(50)), None);
    }
}
