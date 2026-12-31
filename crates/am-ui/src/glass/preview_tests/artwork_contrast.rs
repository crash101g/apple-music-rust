use super::*;

// Run the production thumbnail and upload path, including the brightness
// limits. No external artwork or sign-in required.
fn artwork_fixture(app: &mut GlassApp, rgb: [u8; 3], split: bool) {
    let image = image::RgbImage::from_fn(128, 128, |x, _| {
        let color = if split && x < 38 { [24, 84, 218] } else { rgb };
        image::Rgb(color)
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let image = decode_artwork("preview://cover/800/800".into(), png.get_ref()).unwrap();
    app.pending_artwork.lock().push(image);
}

#[tokio::test]
#[ignore = "requires a GPU; check page and player with pale, split and dark artwork"]
async fn artwork_behind_text() {
    use am_config::DesignStyle::{Frosted, LiquidGlass, Solid};
    let services = services().await;
    let (w, h) = (1280, 900);
    for (name, rgb, split, dark, style) in [
        ("white", [250, 250, 250], false, true, LiquidGlass),
        ("pink", [252, 207, 242], false, true, LiquidGlass),
        ("split", [246, 246, 246], true, true, LiquidGlass),
        ("dark", [10, 10, 12], false, false, LiquidGlass),
        ("frosted", [255, 250, 249], false, true, Frosted),
        ("solid", [255, 255, 255], false, true, Solid),
    ] {
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            state.dark = dark;
            state.screen = Screen::Settings;
            state.services.config.lock().ui.design = style;
        }
        let mut host = Headless::new(w, h, 1.).unwrap();
        app.setup(&mut host.ctx);
        artwork_fixture(&mut app, rgb, split);
        host.settle(&mut app, 1.25);
        assert!(crate::song_tone::strength() > 0.95);
        save_preview(&host, w, h, &format!("contrast-{name}"));
        let pixels = host.pixels();
        let luma = |x: usize, y: usize| {
            let start = (y * w as usize + x) * 4;
            let [r, g, b] = [0, 1, 2].map(|i| f32::from(pixels[start + i]) / 255.);
            Color::rgb(r, g, b).luma()
        };
        // Empty points between controls in the page margin and player well.
        let page = luma(1190, 98);
        let player = luma(638, 842);
        println!("{name}: page {page:.3}, player {player:.3}");
        if dark {
            assert!(page < 0.27 && player < 0.37, "{name}");
        } else {
            assert!(page > 0.80 && player > 0.70, "{name}");
        }
    }
    services.engine.shutdown();
}
