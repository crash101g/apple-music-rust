use super::*;
use am_db::listening::calendar::{Counts, Month};
use chrono::{Days, NaiveDate};

fn october() -> Month {
    let first = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
    let days: Vec<_> = (0..31)
        .map(|i| {
            let plays = if i < 24 { (i * 7 + 3) % 23 } else { 0 };
            Counts {
                plays,
                songs: (plays as usize).div_ceil(2),
                listened_ms: plays as u64 * 201_000,
                finished: plays * 3 / 4,
                most_played: (0..plays.min(5) as usize)
                    .map(|n| (track(n + i as usize), plays - n as i64))
                    .collect(),
            }
        })
        .collect();
    Month {
        first,
        today: first + Days::new(23),
        from: first,
        earlier: true,
        previous: Some(198),
        total: Counts {
            plays: days.iter().map(|d| d.plays).sum(),
            songs: 96,
            listened_ms: 52_000_000,
            finished: 180,
            most_played: (0..5).map(|n| (track(n), 21 - n as i64 * 3)).collect(),
        },
        days,
    }
}

/// The calendar, its button in History, and the filter of a playlist.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn history_calendar_and_playlist_filter() {
    let service = services().await;
    for (name, tag, w, h, dark) in [
        ("wide-dark", "it", 1280, 820, true),
        ("wide-light", "de-DE", 1280, 820, false),
        ("narrow", "en-GB", 640, 820, true),
    ] {
        crate::lang::tests::only_here(tag);
        let mut app = preview_app(service.clone());
        {
            let mut state = app.app.lock();
            state.dark = dark;
            state.calendar.month = Some(Arc::new(october()));
            state.screen = Screen::ListeningCalendar;
        }
        let mut host = Headless::new(w, h, 1.).expect("GPU headless renderer");
        app.setup(&mut host.ctx);
        host.ctx.set_accessibility(true);
        let cover = host.ctx.add_image(256, 256, cover_pixels());
        app.covers
            .insert("preview://cover/800/800".into(), cover, None);
        host.settle(&mut app, 0.8);
        save_preview(&host, w, h, &format!("calendar-{name}"));
        app.app.lock().screen = Screen::History;
        host.settle(&mut app, 0.8);
        save_preview(&host, w, h, &format!("calendar-history-{name}"));
        {
            let mut state = app.app.lock();
            let mut rows: Vec<_> = (0..12).map(track).collect();
            rows[7] = rows[2].clone();
            rows[9].info.unavailable = true;
            state.detail_title = "Notte".into();
            state.detail_tracks = Arc::new(rows);
            state.detail_playlist =
                serde_json::from_str(r#"{"id":"p.1","name":"Notte","track_count":12}"#).ok();
            state.detail_owner = Some("p.1".into());
            state.detail_loading = false;
            state.screen = Screen::Playlist("p.1".into());
        }
        host.settle(&mut app, 0.8);
        save_preview(&host, w, h, &format!("filter-{name}"));
        let button = host
            .ctx
            .access_nodes()
            .iter()
            .find(|node| node.label == tr("Filter Songs"))
            .map(|node| node.rect.center())
            .expect("the filter");
        use rust_glass::input::Event;
        for event in [
            Event::PointerMoved(button),
            Event::PointerDown,
            Event::PointerUp,
        ] {
            host.step(&mut app, 1. / 60., &[event]);
        }
        host.settle(&mut app, 0.6);
        save_preview(&host, w, h, &format!("filter-menu-{name}"));
    }
    service.engine.shutdown();
}
