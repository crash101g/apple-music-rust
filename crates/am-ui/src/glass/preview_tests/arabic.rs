use super::*;

#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn render_arabic_interface() {
    use crate::preferences::Page;
    crate::lang::tests::only_here("ar");
    let services = services().await;
    let client = am_applemusic::AppleClient::new(am_applemusic::ClientConfig::default());
    *services.apple.write() = Some(Arc::new(client.expect("client")));
    let mut app = preview_app(services.clone());
    app.app.lock().dark = true;
    for (page, name) in [
        (Page::General, "general"),
        (Page::Playback, "playback"),
        (Page::Library, "library"),
        (Page::Integrations, "integrations"),
    ] {
        {
            let mut state = app.app.lock();
            state.screen = Screen::Settings;
            state.preferences.page = Some(page);
        }
        render(&mut app, 1280, 900, &format!("arabic-settings-{name}"));
    }
    app.app.lock().screen = Screen::Library;
    render(&mut app, 1000, 800, "arabic-songs");
    for (count, name) in [(65, "arabic-playlist"), (3, "arabic-playlist-short")] {
        {
            let mut state = app.app.lock();
            state.screen = Screen::Playlist("pl.preview".into());
            state.detail_title = "أغاني الصيف".into();
            state.detail_artwork = Some(artwork());
            state.detail_tracks = Arc::new((0..count).map(track).collect());
        }
        render(&mut app, 1280, 800, name);
    }
    render(&mut app, 390, 844, "arabic-playlist-compact");
    app.app.lock().screen = Screen::Queue;
    render(&mut app, 1280, 800, "arabic-queue");
    render(&mut app, 390, 844, "arabic-queue-compact");
    // Most computers have no Arabic letters by Apple.
    services.config.lock().ui.font = Some("Segoe UI".into());
    {
        let mut state = app.app.lock();
        state.screen = Screen::Settings;
        state.preferences.page = Some(Page::Library);
    }
    render(&mut app, 1280, 900, "arabic-settings-segoe");
    app.app.lock().screen = Screen::Playlist("pl.preview".into());
    render(&mut app, 1280, 800, "arabic-playlist-segoe");
    services.engine.shutdown();
}
