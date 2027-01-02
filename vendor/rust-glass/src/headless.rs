//! Runs an app without a window: scripted input, fixed time steps, pixels
//! back. Use it for tests and to render screenshots.

use crate::app::{App, FrameInfo, FrameTimes, Peaks, run_ui};
use crate::context::Context;
use crate::geometry::{Vec2, vec2};
use crate::gpu::{Gpu, Renderer};
use crate::input::Event;

/// An app host without a window, for tests and screenshots.
///
/// It still needs a GPU. Time only moves when you call [`Headless::step`].
pub struct Headless {
    /// The window state, for reading what widgets did.
    pub ctx: Context,
    gpu: Gpu,
    renderer: Renderer,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
    ppp: f32,
    time: f64,
    /// Timings of the last frame.
    pub info: FrameInfo,
    peaks: Peaks,
}

impl Headless {
    /// Creates a host that renders `width` by `height` pixels at
    /// `pixels_per_point`.
    ///
    /// # Errors
    ///
    /// Returns an error when no graphics adapter is available.
    pub fn new(width: u32, height: u32, pixels_per_point: f32) -> Result<Self, String> {
        let ppp = pixels_per_point;
        let gpu = Gpu::new(Gpu::cards(), None, true)?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = Renderer::new(&gpu, format, true);
        let mut ctx = Context::new();
        ctx.quality = crate::Quality::Full;
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Ok(Self {
            ctx,
            gpu,
            renderer,
            view: target.create_view(&Default::default()),
            target,
            size: (width, height),
            ppp,
            time: 0.0,
            info: FrameInfo::default(),
            peaks: Peaks::default(),
        })
    }

    /// Returns the name and backend of the GPU in use.
    pub fn describe(&self) -> String {
        self.gpu.describe()
    }

    fn size_points(&self) -> Vec2 {
        vec2(self.size.0 as f32, self.size.1 as f32) / self.ppp
    }

    /// Advances time by `dt` seconds, runs one frame of `app` with `events` and
    /// renders it.
    pub fn step(&mut self, app: &mut dyn App, dt: f64, events: &[Event]) {
        self.time += dt;
        let size = self.size_points();
        let t0 = std::time::Instant::now();
        run_ui(&mut self.ctx, app, &self.info, size, self.ppp, self.time, events, false);
        self.info.ui_ms = t0.elapsed().as_secs_f32() * 1000.0;
        for u in self.ctx.uploads.drain(..) {
            self.renderer.add_image(u.id, u.w, u.h, &u.rgba);
        }
        self.renderer.upload_atlas(&mut self.ctx.text);
        for id in self.ctx.removed_images.drain(..) {
            self.renderer.remove_image(id);
        }
        let view = &self.view;
        let t1 = std::time::Instant::now();
        self.renderer.render(&self.ctx.paint.data, view, self.size.0, self.size.1);
        self.info.encode_ms = t1.elapsed().as_secs_f32() * 1000.0;
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let stats = self.renderer.poll_stats();
        self.ctx.apply_stats(stats);
        self.info.gpu = self.renderer.frame_stats;
        let last = FrameTimes {
            ui_ms: self.info.ui_ms,
            encode_ms: self.info.encode_ms,
            gpu_ms: self.info.gpu.gpu_ms_last,
            interval_ms: (dt * 1000.0) as f32,
        };
        self.info.last = last;
        self.info.peak = self.peaks.add(self.time, last);
    }

    /// Runs frames of 1/60 second until nothing animates any more, for at most
    /// `max` seconds. Frames asked for later with
    /// [`Context::request_repaint_after`](crate::Context::request_repaint_after)
    /// count too, as long as they fall before the end.
    pub fn settle(&mut self, app: &mut dyn App, max: f64) {
        let end = self.time + max;
        let mut quiet = 0;
        while self.time < end && quiet < 6 {
            self.step(app, 1.0 / 60.0, &[]);
            let waiting = self.ctx.repaint_deadline().is_some_and(|at| at <= end);
            quiet = if self.ctx.wants_repaint() || waiting { 0 } else { quiet + 1 };
        }
    }

    /// Draws every frame in full when `on`, instead of only the part that
    /// changed. Use it to time how long a whole frame takes.
    pub fn set_full_redraw(&mut self, on: bool) {
        self.renderer.set_full_redraw(on);
    }

    /// Draws the inside of large blurred glass at half resolution when `on`,
    /// the default. Turn it off to compare with a frame drawn at full
    /// resolution everywhere.
    pub fn set_half_resolution(&mut self, on: bool) {
        self.renderer.set_half_resolution(on);
    }

    /// Returns `true` if the last frame was drawn only in part, because the
    /// rest did not change.
    pub fn last_frame_partial(&self) -> bool {
        let (w, h) = (self.size.0.next_multiple_of(32) as u64, self.size.1.next_multiple_of(32) as u64);
        self.info.gpu.redrawn_px < w * h
    }

    /// Returns the pixels of the last frame, row by row, in RGBA order with 8
    /// bits per channel.
    pub fn pixels(&self) -> Vec<u8> {
        let (w, h) = self.size;
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pixels"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.gpu.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        if let Ok(view) = buf.slice(..).get_mapped_range() {
            for y in 0..h {
                let a = (y * row) as usize;
                out.extend_from_slice(&view[a..a + (w * 4) as usize]);
            }
        }
        out
    }
}

#[cfg(test)]
mod shader_tests {
    use super::*;
    use crate::prelude::*;

    /// Plain shapes, images and text, cut by clips, corners and gradients.
    struct Page(Option<ImageId>);

    impl App for Page {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            let image = *self.0.get_or_insert_with(|| {
                let pixel = |i: u32| [(i * 7) as u8, (i * 3) as u8, (i / 5) as u8, 255 - (i % 40) as u8];
                ctx.add_image(64, 64, (0..64 * 64).flat_map(pixel).collect())
            });
            let layer = ctx.layer(Id::new("page"), Order::Content);
            let area = Rect::from_min_size(vec2(0.0, 0.0), vec2(512.0, 256.0));
            let mut ui = Ui::new(ctx, layer, Id::new("page"), area);
            ui.painter().fill(area, 0.0, Color::hex(0xF2F2F7));
            for n in 0..24u32 {
                let at = vec2((n % 8) as f32 * 62.3 + 3.7, (n / 8) as f32 * 80.0 + 5.3);
                let place = Rect::from_min_size(at, vec2(54.5, 41.2));
                ui.clip = if n % 3 == 0 { place.shrink(7.4) } else { Rect::EVERYTHING };
                let whole = Rect::from_min_size(Vec2::ZERO, vec2(1.0, 1.0));
                let tint = Color::hex(0x3366CC).alpha(0.4 + (n % 5) as f32 * 0.1);
                ui.painter().shadow(place, 9.0, 6.0, Color::black(0.3));
                match n % 4 {
                    0 => ui.painter().fill(place, n as f32, tint),
                    1 => ui.painter().image(place, n as f32 * 0.8, image, whole, Color::WHITE),
                    2 => ui.painter().image(place, Corner::Capsule, image, whole, Color::white(0.7)),
                    _ => ui.painter().fill(place, Corner::Capsule, tint),
                }
                ui.clip = Rect::EVERYTHING;
                let text = ui.layout_text("Songs 123", &TextStyle::new(13.0));
                ui.painter().text(at + vec2(0.0, 50.0), &text, Color::black(0.8));
            }
        }
    }

    #[test]
    #[ignore = "requires a GPU"]
    fn the_fast_shaders_draw_what_the_whole_one_does() {
        let draw = |whole: bool| {
            crate::gpu::WHOLE.store(whole, std::sync::atomic::Ordering::Relaxed);
            let mut screen = Headless::new(1024, 512, 2.0).expect("a GPU");
            let mut page = Page(None);
            for _ in 0..3 {
                screen.step(&mut page, 1.0 / 60.0, &[]);
            }
            crate::gpu::WHOLE.store(false, std::sync::atomic::Ordering::Relaxed);
            screen.pixels()
        };
        let (fast, whole) = (draw(false), draw(true));
        let off = fast.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b));
        let (most, many) = (off.clone().max().unwrap(), off.filter(|d| *d > 1).count());
        assert!(whole.iter().any(|v| *v != whole[0]));
        assert!(most <= 2 && many < 50, "off by {most}, {many} values");
    }

    struct Panes(Option<ImageId>, bool);

    impl App for Panes {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            ctx.quality = crate::Quality::Low;
            ctx.theme.dark = self.1;
            let image = *self.0.get_or_insert_with(|| {
                let pixel = |i: u32| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 120, 255];
                ctx.add_image(64, 64, (0..64 * 64).flat_map(pixel).collect())
            });
            let area = Rect::from_min_size(vec2(0.0, 0.0), vec2(512.0, 256.0));
            let layer = ctx.layer(Id::new("panes"), Order::Content);
            let whole = Rect::from_min_size(Vec2::ZERO, vec2(1.0, 1.0));
            let (regular, clear) = (ctx.theme.regular, ctx.theme.clear);
            let mut painter = ctx.painter(layer, Rect::EVERYTHING);
            painter.image(area, 0.0, image, whole, Color::WHITE);
            for (x, material) in [(20.0, regular), (270.0, clear)] {
                let bar = Rect::from_min_size(vec2(x, 30.0), vec2(220.0, 64.0));
                painter.glass(&Glass::new(bar, 22.0, material));
                let round = Rect::from_min_size(vec2(x, 140.0), vec2(80.0, 80.0));
                painter.glass(&Glass::new(round, Corner::Capsule, material));
            }
        }
    }

    #[test]
    #[ignore = "requires a GPU"]
    fn the_low_glass_looks_like_the_whole_one_at_low_quality() {
        for dark in [false, true] {
            let draw = |whole: bool| {
                crate::gpu::WHOLE.store(whole, std::sync::atomic::Ordering::Relaxed);
                let mut screen = Headless::new(1024, 512, 2.0).expect("a GPU");
                let mut panes = Panes(None, dark);
                for _ in 0..3 {
                    screen.step(&mut panes, 1.0 / 60.0, &[]);
                }
                crate::gpu::WHOLE.store(false, std::sync::atomic::Ordering::Relaxed);
                screen.pixels()
            };
            let (low, whole) = (draw(false), draw(true));
            let off: Vec<u32> = low.iter().zip(&whole).map(|(a, b)| u32::from(a.abs_diff(*b))).collect();
            let far = off.iter().filter(|d| **d > 12).count() as f32 / off.len() as f32;
            let mean = off.iter().sum::<u32>() as f32 / off.len() as f32;
            println!("dark {dark}: mean {mean:.3}, {:.3}% far off, most {:?}", far * 100.0, off.iter().max());
            assert!(mean < 0.5 && far < 0.01);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;

    /// Large letters first, small icons between two pixels afterwards.
    struct Scene {
        letters: bool,
    }

    impl App for Scene {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            let layouts: Vec<_> = "MWHN#@%&BEFKLTIZXVA0123456789"
                .chars()
                .enumerate()
                .map(|(index, letter)| {
                    let style = TextStyle::new(60.0 + index as f32).weight(Weight::Bold);
                    ctx.text.layout(&letter.to_string(), &style)
                })
                .collect();
            let mut painter = ctx.background();
            painter.fill(rect(0.0, 0.0, 400.0, 200.0), Corner::Radius(0.0), Color::BLACK);
            if self.letters {
                for (index, layout) in layouts.iter().enumerate() {
                    painter.text(vec2(index as f32 * 5.0, 10.0), layout, Color::WHITE);
                }
                return;
            }
            for index in 0..12 {
                let center = vec2(20.0 + index as f32 * 30.3, 60.2);
                painter.icon(center, 14.0 + index as f32 * 0.7, Icon::User, Color::WHITE);
            }
        }
    }

    #[test]
    #[ignore = "requires a GPU"]
    fn a_reused_atlas_leaves_no_trace_of_old_letters() {
        let draw = |dirty: bool| {
            let mut headless = Headless::new(400, 200, 1.0).expect("GPU");
            let mut scene = Scene { letters: true };
            if dirty {
                headless.step(&mut scene, 0.016, &[]);
            }
            scene.letters = false;
            // Another density empties the atlas, as running out of room does.
            headless.ppp = 1.1;
            headless.step(&mut scene, 0.016, &[]);
            headless.pixels()
        };
        let (clean, reused) = (draw(false), draw(true));
        let wrong = clean.iter().zip(&reused).filter(|(a, b)| a.abs_diff(**b) > 2).count();
        assert_eq!(wrong, 0, "values left over from the old letters");
    }

    struct Rounded;

    impl App for Rounded {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            ctx.clear_color = Color::hex(0x3366CC);
            ctx.window_corner = 16.0;
        }
    }

    #[test]
    #[ignore = "requires a GPU"]
    fn a_rounded_window_leaves_the_corners_clear() {
        let mut headless = Headless::new(80, 60, 1.0).expect("GPU");
        headless.step(&mut Rounded, 0.016, &[]);
        let pixels = headless.pixels();
        let at = |x: u32, y: u32| {
            let i = ((y * 80 + x) * 4) as usize;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        assert_eq!(at(0, 0)[3], 0, "the corner stayed opaque");
        assert_eq!(at(40, 30)[3], 255, "the middle of the window went clear");
        assert_eq!(at(40, 0)[3], 255, "the top edge went clear");
    }
}

#[cfg(test)]
mod film_tests {
    use super::*;
    use crate::prelude::*;

    struct Film {
        image: Option<ImageId>,
        other: Option<ImageId>,
        next: Option<u8>,
        drop_other: bool,
    }

    impl App for Film {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            let mut picture = |shade: u8| ctx.add_image(8, 8, [shade, shade, shade, 255].repeat(64));
            if self.other.is_none() {
                self.other = Some(picture(90));
            }
            if let Some(shade) = self.next.take() {
                let image = picture(shade);
                if let Some(old) = self.image.replace(image) {
                    ctx.remove_image(old);
                }
            }
            if std::mem::take(&mut self.drop_other) {
                ctx.remove_image(self.other.unwrap());
            }
            let layer = ctx.layer(Id::new("film"), Order::Content);
            let mut painter = ctx.painter(layer, Rect::EVERYTHING);
            // Drawn together with the picture after it, which it must not follow.
            painter.fill(rect(0.0, 0.0, 1024.0, 512.0), 0.0, Color::hex(0x203040));
            let whole = Rect::from_min_size(Vec2::ZERO, vec2(1.0, 1.0));
            let at = |x: f32| Rect::from_min_size(vec2(x, 32.0), vec2(64.0, 64.0));
            painter.image(at(32.0), 0.0, self.image.unwrap(), whole, Color::WHITE);
            painter.image(at(800.0), 0.0, self.other.unwrap(), whole, Color::WHITE);
        }
    }

    /// Each picture of a film is a new image: only its place is drawn again, and the result is
    /// that of a whole frame.
    #[test]
    #[ignore = "requires a GPU"]
    fn a_new_picture_draws_only_its_own_place_again() {
        let size = (1024, 512);
        let mut screen = Headless::new(size.0, size.1, 1.0).expect("a GPU");
        let mut film = Film { image: None, other: None, next: Some(10), drop_other: false };
        screen.step(&mut film, 1.0 / 60.0, &[]);
        screen.step(&mut film, 1.0 / 60.0, &[]);
        for shade in [60, 120, 250] {
            film.next = Some(shade);
            screen.step(&mut film, 1.0 / 60.0, &[]);
            let drawn = screen.info.gpu.redrawn_px;
            assert!(drawn > 0 && drawn < u64::from(size.0 * size.1) / 20, "{drawn} pixels");
            let part = screen.pixels();
            screen.set_full_redraw(true);
            screen.step(&mut film, 1.0 / 60.0, &[]);
            screen.set_full_redraw(false);
            assert!(part == screen.pixels(), "a part differs from the whole");
        }
        // One that is still drawn after it is gone must not stay on the screen.
        film.drop_other = true;
        let before = screen.pixels();
        screen.step(&mut film, 1.0 / 60.0, &[]);
        screen.step(&mut film, 1.0 / 60.0, &[]);
        assert!(before != screen.pixels());
    }
}
