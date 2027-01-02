use super::*;
use crate::glass::preview_tests::{services, track};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

#[cfg(windows)]
type Stream = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type Stream = tokio::net::UnixStream;

/// A pipe or a socket of this test alone, never the one of the app.
fn test_address() -> (String, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let address = if cfg!(windows) {
        format!(r"\\.\pipe\amr-test-{:032x}", rand::random::<u128>())
    } else {
        folder.path().join("c.sock").to_str().unwrap().to_owned()
    };
    (address, folder)
}

async fn try_connect(address: &str) -> io::Result<Stream> {
    #[cfg(windows)]
    return tokio::net::windows::named_pipe::ClientOptions::new().open(address);
    #[cfg(unix)]
    return Stream::connect(address).await;
}

struct Program(BufReader<Stream>);

impl Program {
    async fn send(&mut self, line: &str) {
        self.0
            .get_mut()
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
    }

    /// `None` when the app closed the connection.
    async fn read(&mut self) -> Option<Value> {
        let mut line = String::new();
        let read = self.0.read_line(&mut line);
        match tokio::time::timeout(Duration::from_secs(10), read).await {
            Ok(Ok(0) | Err(_)) => None,
            Ok(Ok(_)) => Some(serde_json::from_str(&line).unwrap()),
            Err(_) => panic!("no answer"),
        }
    }
}

struct Player {
    app: App,
    _dirs: [tempfile::TempDir; 2],
    address: String,
}

impl Player {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut services = services().await;
        let paths = &mut Arc::get_mut(&mut services).unwrap().paths;
        paths.data_dir = dir.path().into();
        paths.config_file = dir.path().join("config.toml");
        let mut app = App::new(services).0;
        let (address, folder) = test_address();
        app.control.address = Some(address.clone());
        let now = track(1);
        app.now = Some(now);
        Self {
            app,
            _dirs: [dir, folder],
            address,
        }
    }

    fn switch(&mut self, on: bool) {
        self.app.services.config.lock().connect.local_programs = on;
    }

    /// Goes on with the app until `work` is done. What the app would ask of Apple
    /// or of the database is not run.
    async fn during<T>(&mut self, work: impl std::future::Future<Output = T>) -> T {
        tokio::pin!(work);
        loop {
            drop(self.app.poll_control());
            tokio::select! {
                done = &mut work => return done,
                () = tokio::time::sleep(Duration::from_millis(5)) => {}
            }
        }
    }

    async fn program(&mut self) -> Program {
        let address = self.address.clone();
        let stream = self
            .during(async {
                for _ in 0..1_000 {
                    if let Ok(stream) = try_connect(&address).await {
                        return stream;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                panic!("the channel did not open");
            })
            .await;
        Program(BufReader::new(stream))
    }

    async fn read(&mut self, program: &mut Program) -> Value {
        self.during(program.read()).await.expect("still connected")
    }

    async fn ask(&mut self, program: &mut Program, command: Value) -> Value {
        program.send(&command.to_string()).await;
        loop {
            let answer = self.read(program).await;
            if answer["type"] == "answer" {
                return answer;
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_listens_unless_it_is_on() {
    let mut player = Player::new().await;
    assert!(!am_config::Config::default().connect.local_programs);
    player
        .during(tokio::time::sleep(Duration::from_millis(50)))
        .await;
    assert!(player.app.control.running.is_none());
    assert!(try_connect(&player.address).await.is_err());

    player.switch(true);
    let mut program = player.program().await;
    player.read(&mut program).await;
    player.switch(false);
    assert!(player.during(program.read()).await.is_none());
    for _ in 0..200 {
        if try_connect(&player.address).await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the channel is still open");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_favourite_is_told_and_changed() {
    let mut player = Player::new().await;
    player.switch(true);
    let id = player.app.now.as_ref().unwrap().id.0.clone();
    let mut program = player.program().await;
    let state = player.read(&mut program).await;
    assert_eq!(state["type"], "state");
    assert_eq!(state["protocol"], 1);
    assert_eq!(state["song"]["id"], json!(id));
    assert_eq!(
        (&state["favourite"], &state["can_favourite"]),
        (&json!(false), &json!(true))
    );
    // Only these: no covers, addresses, files or account.
    let keys: Vec<_> = state["song"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["artist", "id", "title"]);

    let mut add = json!({"id": 7, "command": "set_favourite", "favourite": true, "song": id});
    program.send(&add.to_string()).await;
    let answer = player.read(&mut program).await;
    assert_eq!(answer, json!({"type": "answer", "id": 7, "ok": true}));
    assert_eq!(player.read(&mut program).await["favourite"], true);
    // Twice is not a change.
    assert_eq!(player.ask(&mut program, add.clone()).await["ok"], true);
    assert!(player.app.favourite_ids.contains(&id));

    // Another song took its place: nothing of it changes.
    add["song"] = json!("other");
    add["favourite"] = json!(false);
    let answer = player.ask(&mut program, add.clone()).await;
    assert_eq!(answer["error"], "not_playing");
    assert!(player.app.favourite_ids.contains(&id));

    // A change made in the app arrives too.
    player.app.favourite_ids.clear();
    assert_eq!(player.read(&mut program).await["favourite"], false);

    player.app.now = None;
    let state = player.read(&mut program).await;
    assert_eq!(
        (&state["song"], &state["can_favourite"]),
        (&Value::Null, &json!(false))
    );
    add.as_object_mut().unwrap().remove("song");
    let answer = player.ask(&mut program, add).await;
    assert_eq!(answer["error"], "not_playing");
}

#[tokio::test(flavor = "multi_thread")]
async fn playlists_are_listed_and_started() {
    let mut player = Player::new().await;
    player.app.playlists = vec![am_core::Playlist {
        id: am_core::Id::new("p.road"),
        name: "Road".into(),
        description: Some("private note".into()),
        artwork: None,
        track_count: None,
        curator: None,
        modified: None,
        copyright: None,
        share_id: None,
        editable: true,
    }];
    player.switch(true);
    let mut program = player.program().await;
    let list = player
        .ask(&mut program, json!({"id": 1, "command": "playlists"}))
        .await;
    assert_eq!(list["playlists"], json!([{"id": "p.road", "name": "Road"}]));

    let play = |id: &str| json!({"command": "play_playlist", "playlist": id, "shuffle": true});
    let answer = player.ask(&mut program, play("p.other")).await;
    assert_eq!(answer["error"], "no_such_playlist");
    assert_eq!(player.app.play_after_load, None);
    let answer = player.ask(&mut program, play("p.road")).await;
    assert_eq!(answer, json!({"type": "answer", "id": null, "ok": true}));
    assert_eq!(player.app.play_after_load, Some(("p.road".into(), true)));
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_long_and_too_many_are_refused() {
    let mut player = Player::new().await;
    player.switch(true);
    let mut programs = Vec::new();
    for _ in 0..MOST_CLIENTS {
        let mut program = player.program().await;
        player.read(&mut program).await;
        programs.push(program);
    }
    let mut extra = player.program().await;
    assert!(player.during(extra.read()).await.is_none());

    let program = &mut programs[0];
    program.send("not json").await;
    assert_eq!(player.read(program).await["error"], "not_json");
    let answer = player.ask(program, json!({"id": 3, "command": "quit"}));
    assert_eq!(
        answer.await,
        json!({"type": "answer", "id": 3, "ok": false, "error": "unknown_command"})
    );
    program.send(&"x".repeat(LONGEST + 1)).await;
    assert_eq!(player.read(program).await["error"], "too_long");
    assert!(player.during(program.read()).await.is_none());

    // The place of the one that left is free again.
    let mut again = player.program().await;
    assert_eq!(player.read(&mut again).await["type"], "state");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_copy_says_that_the_channel_is_taken() {
    let (mut first, mut second) = (Player::new().await, Player::new().await);
    first.switch(true);
    first.program().await;
    second.app.control.address = Some(first.address.clone());
    second.switch(true);
    for _ in 0..200 {
        second
            .during(tokio::time::sleep(Duration::from_millis(10)))
            .await;
        if second.app.control.error().is_some() {
            return;
        }
    }
    panic!("no error");
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn the_pipe_is_only_of_the_user() {
    let mut player = Player::new().await;
    player.switch(true);
    let program = player.program().await;
    let access = access_of(program.0.get_ref());
    // Protected from what it would inherit, with one entry: full access to one
    // account, which is none of the groups others are in.
    let entry = access
        .strip_prefix("D:P(A;;FA;;;")
        .and_then(|rest| rest.strip_suffix(')'));
    let who = entry.unwrap_or_else(|| panic!("{access}"));
    assert!(who == "LA" || who.starts_with("S-1-"), "{access}");
    assert!(!who.contains('('), "{access}");
}

/// Who can open the pipe, in the notation of Windows.
#[cfg(windows)]
fn access_of(pipe: &Stream) -> String {
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
        SE_KERNEL_OBJECT,
    };
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

    let (mut descriptor, mut text, mut length) = (null_mut(), null_mut(), 0);
    // SAFETY: the handle is open, and what Windows allocates is freed after it is copied.
    unsafe {
        let code = GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        assert_eq!(code, 0);
        let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            &mut length,
        );
        assert_ne!(ok, 0);
        let copy = String::from_utf16_lossy(std::slice::from_raw_parts(text, length as usize));
        LocalFree(text.cast());
        LocalFree(descriptor);
        copy.trim_end_matches('\0').to_owned()
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_socket_is_of_the_user_and_replaces_a_dead_one() {
    use std::os::unix::fs::PermissionsExt;
    let mut player = Player::new().await;
    // What a crash leaves.
    drop(std::os::unix::net::UnixListener::bind(&player.address).unwrap());
    player.switch(true);
    let mut program = player.program().await;
    player.read(&mut program).await;
    let mode = std::fs::metadata(&player.address).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
}
