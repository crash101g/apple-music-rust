use super::*;

/// A background that moves draws the whole window again with every frame,
/// which keeps the graphics card busy for as long as the page is open.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn a_paused_lyrics_page_stays_still() {
    let mut app = preview_app(services().await);
    {
        let mut state = app.app.lock();
        state.dark = true;
        state.screen = Screen::Lyrics;
        state.transport = am_audio::Transport::Paused;
        state.now.as_mut().expect("song").artwork = Some(artwork());
    }
    let mut host = Headless::new(1280, 800, 1.0).expect("GPU headless renderer");
    app.setup(&mut host.ctx);
    let image = host.ctx.add_image(256, 256, cover_pixels());
    app.covers
        .insert("preview://cover/800/800".into(), image, Some(image));
    for _ in 0..180 {
        host.step(&mut app, 1.0 / 60.0, &[]);
    }
    let before = host.pixels();
    let next = host.ctx.repaint_deadline().unwrap_or(f64::INFINITY);
    assert!(!host.ctx.wants_repaint(), "paused, yet it keeps drawing");
    assert!(
        next - host.ctx.time > 0.5,
        "paused, yet it draws again soon"
    );
    // Seconds later, with the same frame drawn again.
    host.step(&mut app, 5.0, &[]);
    assert!(host.pixels() == before, "the background moved");
}

#[tokio::test]
#[ignore = "requires a GPU"]
async fn only_the_lyrics_page_limits_the_frame_rate() {
    let mut app = preview_app(services().await);
    let shared = app.app.clone();
    let mut host = Headless::new(1280, 800, 1.0).expect("GPU headless renderer");
    app.setup(&mut host.ctx);
    for (screen, cap) in [(Screen::Lyrics, Some(60)), (Screen::Home, None)] {
        shared.lock().screen = screen;
        host.step(&mut app, 1.0 / 60.0, &[]);
        host.step(&mut app, 1.0 / 60.0, &[]);
        assert_eq!(host.ctx.frame_cap(), cap);
    }
}
