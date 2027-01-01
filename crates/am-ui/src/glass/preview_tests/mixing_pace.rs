use super::*;

/// The words "In mix" have two moving circles. Asking for every frame of the
/// screen draws them hundreds of times a second, also with the music paused.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn the_mix_mark_does_not_ask_for_every_frame() {
    let services = services().await;
    for playing in [false, true] {
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            state.screen = Screen::Queue;
            state.transport = if playing {
                am_audio::Transport::Playing
            } else {
                am_audio::Transport::Paused
            };
            state.mixing = Some(std::time::Duration::ZERO);
        }
        let mut host = Headless::new(1280, 800, 1.0).expect("GPU headless renderer");
        app.setup(&mut host.ctx);
        for _ in 0..180 {
            host.step(&mut app, 1.0 / 60.0, &[]);
        }
        assert!(!host.ctx.wants_repaint(), "playing {playing}: every frame");
        if !playing {
            let next = host.ctx.repaint_deadline().unwrap_or(f64::INFINITY);
            assert!(
                next - host.ctx.time > 0.5,
                "paused, yet it draws again soon"
            );
        }
    }
}
