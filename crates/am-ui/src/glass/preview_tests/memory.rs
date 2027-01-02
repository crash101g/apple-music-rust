use super::*;

/// What the process has asked the system for, the memory of the graphics driver too.
fn private_bytes() -> usize {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        sizes: [usize; 8],
        private: usize,
    }
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, size: u32) -> i32;
    }
    let size = std::mem::size_of::<Counters>() as u32;
    let mut counters = Counters {
        size,
        ..Default::default()
    };
    // SAFETY: the structure is PROCESS_MEMORY_COUNTERS_EX and its size is given.
    let done = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    assert_ne!(done, 0);
    counters.private
}

fn jpeg(seed: u32) -> Vec<u8> {
    let picture = image::RgbImage::from_fn(800, 800, |x, y| {
        image::Rgb([
            (x / 4 + seed * 31) as u8,
            (y / 4) as u8,
            (x ^ y ^ seed) as u8,
        ])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Jpeg)
        .expect("jpeg");
    bytes.into_inner()
}

/// Hours of songs in a minute, each with its cover and its lyrics, on the lyrics page
/// and then with the window hidden: nothing may stay behind for every song (#121).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires a GPU"]
async fn memory_stays_level_song_after_song() {
    const SONGS: u32 = 160;
    const MEASURED_FROM: u32 = 60;
    /// Less than the decoded cover of each song, which takes 2.5 MB.
    const MOST_PER_SONG: usize = 400_000;

    let mut services = services().await;
    // A tick saves what is playing: not where the other tests look.
    let dir = tempfile::tempdir().expect("folder");
    let paths = &mut std::sync::Arc::get_mut(&mut services)
        .expect("sole owner")
        .paths;
    paths.data_dir = dir.path().into();
    paths.config_file = dir.path().join("config.toml");
    let mut app = preview_app(services.clone());
    let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
    app.input = input;
    let mut host = Headless::new(1280, 800, 1.0).expect("GPU headless renderer");
    app.setup(&mut host.ctx);
    for hidden in [false, true] {
        app.window_visibility_changed(&mut host.ctx, !hidden);
        let mut level = 0;
        for song in 0..SONGS {
            let n = song + if hidden { SONGS } else { 0 };
            let mut now = track(n as usize);
            let art = now.artwork.as_mut().expect("artwork");
            art.url_template = format!("preview://song-{n}/{{w}}/{{h}}");
            let url = art.sized(ARTWORK_DETAIL_SIZE);
            {
                let mut state = app.app.lock();
                state.dark = true;
                state.screen = Screen::Lyrics;
                state.transport = am_audio::Transport::Playing;
                state.lyrics = am_applemusic::lyrics::parse_ttml(&preview_lyrics());
                state.now = Some(now);
            }
            dispatch_message(
                &app.app,
                &app.input,
                &app.waker,
                &app.pending_artwork,
                Message::ArtworkLoaded {
                    url,
                    bytes: jpeg(n),
                },
            );
            for frame in 0..12 {
                app.app.lock().position_ms = 10_000 + frame * 1_500;
                if !hidden {
                    host.step(&mut app, 0.1, &[]);
                }
                dispatch_message(
                    &app.app,
                    &app.input,
                    &app.waker,
                    &app.pending_artwork,
                    Message::Tick,
                );
                tokio::time::sleep(std::time::Duration::from_millis(4)).await;
            }
            while let Ok(message) = sent.try_recv() {
                if matches!(message, Message::ArtworksEvicted(_)) {
                    drop(app.app.lock().update(message));
                }
            }
            if song == MEASURED_FROM {
                level = private_bytes();
            }
            if song % 20 == 0 {
                println!(
                    "hidden {hidden} song {song}: {} MB",
                    private_bytes() / 1_000_000
                );
            }
        }
        let grown = private_bytes().saturating_sub(level) / (SONGS - MEASURED_FROM) as usize;
        println!("hidden {hidden}: {} kB a song", grown / 1000);
        assert!(grown < MOST_PER_SONG, "{grown} bytes more for every song");
    }
    services.engine.shutdown();
}
