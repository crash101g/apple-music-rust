use super::*;
use rust_glass::input::{Event, Key};

/// How far two pictures are apart inside `area`, from 0 to 255: the mean of
/// the largest differences, so a small control in a large area still counts.
fn apart(a: &[u8], b: &[u8], width: usize, area: Rect) -> f32 {
    let mut all = Vec::new();
    for y in area.min.y as usize..area.max.y as usize {
        for x in area.min.x as usize..area.max.x as usize {
            let at = (y * width + x) * 4;
            let off = (0..3).map(|i| a[at + i].abs_diff(b[at + i])).max();
            all.push(off.unwrap_or_default());
        }
    }
    all.sort_unstable_by(|a, b| b.cmp(a));
    let most = all.len().div_ceil(5);
    all[..most].iter().map(|v| f32::from(*v)).sum::<f32>() / most as f32
}

/// The glass of a popup goes back into the control that opened it. It used to
/// stay over the control, empty, and then vanish at once.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn closing_glass_gives_the_control_back_without_a_stop() {
    let services = services().await;
    let quality = am_core::SourceQuality::new(
        am_core::Codec::Alac,
        am_core::SampleKind::S16,
        44_100,
        am_core::ChannelLayout::Stereo,
    );
    let bar = |name: &str| Id::new("player-effects").with(name);
    for (width, dark, reduced, name, menu) in [
        (1280, true, false, "sound", Id::new("player-sound-details")),
        (1280, false, false, "sound", Id::new("player-sound-details")),
        (1280, true, true, "sound", Id::new("player-sound-details")),
        (1280, true, false, "effects", bar("bar")),
        (900, true, false, "volume", Id::new("player-volume")),
        (1280, true, false, "timer", Id::new("sleep-timer")),
    ] {
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            state.screen = if name == "timer" {
                Screen::Queue
            } else {
                Screen::Home
            };
            state.dark = dark;
            state.path.source = Some(quality);
        }
        let mut host = Headless::new(width, 800, 1.0).expect("GPU headless renderer");
        app.setup(&mut host.ctx);
        host.ctx.set_accessibility(true);
        host.ctx.theme.reduce_motion = reduced;
        host.settle(&mut app, 2.0);
        let rest = host.pixels();
        let label = match name {
            "effects" => tr("Effects"),
            "volume" => tr("Volume"),
            _ => tr("Sleep timer"),
        };
        let nodes = host.ctx.access_nodes();
        let control = match name {
            "sound" => app.sound.place,
            _ => nodes.iter().find(|n| n.label == label).expect(label).rect,
        };
        host.ctx.set_popup(menu, true);
        host.settle(&mut app, 1.5);
        assert!(host.ctx.popup_open(menu));
        let name = format!("{name}-{width}-{dark}-{reduced}");
        close(&mut host, &mut app, &rest, width, control, &name);
    }
    services.engine.shutdown();
}

/// Closes what is open frame by frame, and checks how `control` comes back to
/// what it was at `rest`.
fn close(
    host: &mut Headless,
    app: &mut dyn rust_glass::App,
    rest: &[u8],
    width: u32,
    control: Rect,
    name: &str,
) {
    host.step(app, 1.0 / 60.0, &[Event::Key(Key::Escape)]);
    let mut shots = vec![host.pixels()];
    for _ in 0..50 {
        host.step(app, 1.0 / 60.0, &[]);
        shots.push(host.pixels());
    }
    strip(&shots, width, control, &format!("closing-{name}"));
    let w = width as usize;
    let left: Vec<f32> = shots.iter().map(|s| apart(s, rest, w, control)).collect();
    let moved: Vec<f32> = shots
        .windows(2)
        .map(|s| apart(&s[0], &s[1], w, control))
        .collect();
    println!("{name}\n left {left:.0?}\n moved {moved:.0?}");
    let end = left.iter().rposition(|v| *v > 2.0).expect("it closes");
    assert!(end < 30, "{name}: still there after {end} frames");
    // No pop as it lands, in the last frame or just before.
    assert!(left[end] < 14.0, "{name}: {} vanish at once", left[end]);
    let most = moved[8..].iter().copied().fold(0.0, f32::max);
    assert!(most < 38.0, "{name}: {most} in one frame");
    // And no wait before that.
    for (i, steps) in moved[..end].windows(3).enumerate() {
        let still = steps.iter().all(|v| *v < 1.0);
        assert!(!still || left[i] < 6.0, "{name}: stands still at frame {i}");
    }
}

/// A page with the two other kinds of menu: one of a glass button, and one
/// that opens where it was asked for.
#[derive(Default)]
struct Menus {
    button: Rect,
}

impl rust_glass::App for Menus {
    fn update(&mut self, ctx: &mut Context, _: &rust_glass::FrameInfo) {
        let page = ctx.screen;
        region(ctx, "menus", page, |ui| {
            ui.painter().fill(page, 0.0, colors::canvas(true));
            let whole = ui.make_id("whole");
            let back = ui.interact(whole, page, Sense::Click);
            ui.in_rect("button", rect(300.0, 300.0, 160.0, 40.0), |ui| {
                let button = MenuButton::new("Sort").show(ui, |ui| {
                    for name in ["Title", "Artist", "Album"] {
                        ui.add(MenuItem::new(name));
                    }
                });
                self.button = button.rect;
            });
            context_menu(ui.ctx, &back, 220.0, |ui| {
                for name in ["Play", "Play Next", "Share"] {
                    ui.add(MenuItem::new(name));
                }
            });
        });
    }
}

#[test]
#[ignore = "requires a GPU"]
fn other_menus_close_without_a_stop() {
    for name in ["button", "point"] {
        let mut app = Menus::default();
        let mut host = Headless::new(1000, 800, 1.0).expect("GPU headless renderer");
        host.ctx.theme.dark = true;
        host.settle(&mut app, 1.0);
        let rest = host.pixels();
        let control = if name == "button" {
            app.button
        } else {
            rect(590.0, 390.0, 40.0, 40.0)
        };
        let at = control.center();
        host.step(&mut app, 1.0 / 60.0, &[Event::PointerMoved(at)]);
        if name == "button" {
            host.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
            host.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        } else {
            host.step(&mut app, 1.0 / 60.0, &[Event::SecondaryDown]);
        }
        host.step(&mut app, 1.0 / 60.0, &[Event::PointerLeft]);
        host.settle(&mut app, 1.5);
        assert!(host.ctx.popup_shown(), "{name}");
        close(&mut host, &mut app, &rest, 1000, control, name);
    }
}

/// Saves the frames side by side, enlarged, to look at.
fn strip(shots: &[Vec<u8>], width: u32, control: Rect, name: &str) {
    let area = control.expand(14.0);
    let (x, y) = (area.min.x.max(0.0) as u32, area.min.y as u32);
    let (w, h) = (area.width() as u32, area.height() as u32);
    let shots = &shots[..shots.len().min(32)];
    let mut all = image::RgbaImage::new((w * 2 + 4) * 8, (h * 2 + 4) * 4);
    for (i, shot) in shots.iter().enumerate() {
        let whole = image::RgbaImage::from_raw(width, 800, shot.clone()).expect("picture");
        let part = image::imageops::crop_imm(&whole, x, y, w, h).to_image();
        let filter = image::imageops::FilterType::Nearest;
        let part = image::imageops::resize(&part, w * 2, h * 2, filter);
        let at = (i as u32 % 8 * (w * 2 + 4), i as u32 / 8 * (h * 2 + 4));
        image::imageops::replace(&mut all, &part, at.0.into(), at.1.into());
    }
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-previews");
    std::fs::create_dir_all(&folder).expect("preview folder");
    all.save(folder.join(format!("{name}.png"))).expect("strip");
}
