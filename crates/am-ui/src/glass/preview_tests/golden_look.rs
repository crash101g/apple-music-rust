use super::*;

#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn the_two_looks_of_the_sidebar_and_of_the_player_bar() {
    use am_config::InterfaceStyle::{Classic, Golden};
    let services = services().await;
    for (style, name) in [(Classic, "classic"), (Golden, "golden")] {
        for (w, h, dark, album) in [
            (1280, 800, false, false),
            (1280, 800, true, true),
            (920, 640, true, false),
        ] {
            services.config.lock().ui.interface = style;
            let mut app = preview_app(services.clone());
            {
                let mut state = app.app.lock();
                state.dark = dark;
                state.now = Some(track(0));
                if style == Golden {
                    state.playlists = filed_playlists().0;
                    let pinned = state.playlists.iter().take(2);
                    state.pinned_playlists = pinned.map(|p| (p.id.0.clone(), None)).collect();
                }
                if album {
                    state.screen = Screen::Album("album-0".into());
                    state.detail_album = Some(state.library.albums[0].clone());
                    state.detail_title = "Chromatic Studies".into();
                    state.detail_tracks = state.library.tracks.clone().into();
                }
            }
            let mut host = Headless::new(w, h, 1.0).unwrap();
            host.ctx.set_accessibility(true);
            app.setup(&mut host.ctx);
            let image = host.ctx.add_image(256, 256, cover_pixels());
            app.covers
                .insert(artwork().sized(ARTWORK_DETAIL_SIZE), image, None);
            host.settle(&mut app, 1.0);
            let find = |label: &str| {
                host.ctx
                    .access_nodes()
                    .iter()
                    .find(|node| node.label == label)
                    .unwrap_or_else(|| panic!("no {label} in {name} at {w}"))
                    .rect
            };
            // The section names tell how wide the sidebar is.
            let width = crate::theme::sidebar_width();
            assert!(find(tr("Library")).max.x <= width, "{name} at {w}");
            for button in ["Play", "Next", "Queue", "Lyrics"] {
                let area = find(tr(button));
                assert!(
                    area.min.x > width && area.max.x <= w as f32,
                    "{button} in {name} at {w}"
                );
            }
            save_preview(&host, w, h, &format!("look-{name}-{w}-{dark}-{album}"));
        }
    }
    services.engine.shutdown();
    crate::theme::set_interface(Classic);
}
