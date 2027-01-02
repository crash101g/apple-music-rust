//! The other end of the in-memory pipe is a simulated desktop client.
use super::*;
use tokio::io::{duplex, DuplexStream};

const ID: &str = "123456789012345678";

async fn receive(peer: &mut DuplexStream) -> io::Result<(u32, Value)> {
    let (op, frame) = read_frame(peer).await?;
    Ok((op, serde_json::from_slice(&frame[8..])?))
}

async fn ready(peer: &mut DuplexStream) {
    let (op, hello) = receive(peer).await.unwrap();
    assert_eq!(op, HANDSHAKE);
    assert_eq!(hello, json!({"v":1,"client_id":ID}));
    send(peer, FRAME, &json!({"cmd":"DISPATCH","evt":"READY"}))
        .await
        .unwrap();
}

#[tokio::test]
async fn latest_song_only_acknowledgement_ping_and_clear_on_shutdown() {
    let (tx, mut rx) = watch::channel(Some(json!({"details":"skipped"})));
    let (local, mut peer) = duplex(4096);
    let mut states = Vec::new();
    let client = session(local, DiscordClient::Any, ID, &mut rx, |s| states.push(s));
    let mock = async {
        tx.send_replace(Some(json!({"details":"current"})));
        ready(&mut peer).await;
        let (op, activity) = receive(&mut peer).await.unwrap();
        assert_eq!(op, FRAME);
        assert_eq!(activity["cmd"], "SET_ACTIVITY");
        assert_eq!(activity["args"]["activity"]["details"], "current");
        let nonce = &activity["nonce"];
        send(
            &mut peer,
            FRAME,
            &json!({"cmd":"SET_ACTIVITY","nonce":nonce}),
        )
        .await
        .unwrap();
        send(&mut peer, PING, &json!({"id":"ping"})).await.unwrap();
        assert_eq!(
            receive(&mut peer).await.unwrap(),
            (PONG, json!({"id":"ping"}))
        );
        drop(tx);
        let (_, clear) = receive(&mut peer).await.unwrap();
        assert!(clear["args"]["activity"].is_null());
        assert_ne!(&clear["nonce"], nonce);
    };
    let (result, ()) = tokio::join!(client, mock);
    result.unwrap();
    assert_eq!(states, [Status::Ready, Status::Sharing]);
}

#[tokio::test]
async fn privacy_clear_preempts_a_pending_ack_and_a_partial_frame() {
    let (tx, mut rx) = watch::channel(Some(json!({"details":"song"})));
    let (local, mut peer) = duplex(4096);
    let mut states = Vec::new();
    let client = session(local, DiscordClient::Any, ID, &mut rx, |s| states.push(s));
    let mock = async {
        ready(&mut peer).await;
        let (_, activity) = receive(&mut peer).await.unwrap();
        let ack =
            serde_json::to_vec(&json!({"cmd":"SET_ACTIVITY","nonce":activity["nonce"]})).unwrap();
        peer.write_u32_le(FRAME).await.unwrap();
        peer.write_u32_le(ack.len() as u32).await.unwrap();
        peer.write_all(&ack[..2]).await.unwrap();
        tokio::task::yield_now().await;
        tx.send_replace(None);
        let (_, clear) = timeout(Duration::from_secs(1), receive(&mut peer))
            .await
            .unwrap()
            .unwrap();
        assert!(clear["args"]["activity"].is_null());
        peer.write_all(&ack[2..]).await.unwrap();
        send(
            &mut peer,
            FRAME,
            &json!({"cmd":"SET_ACTIVITY","nonce":clear["nonce"]}),
        )
        .await
        .unwrap();
        send(&mut peer, PING, &json!(1)).await.unwrap();
        assert_eq!(receive(&mut peer).await.unwrap(), (PONG, json!(1)));
        drop(tx);
    };
    let (result, ()) = tokio::join!(client, mock);
    result.unwrap();
    assert!(!states.contains(&Status::Sharing));
}

#[tokio::test]
async fn rejected_id_never_sends_metadata() {
    let (_tx, mut rx) = watch::channel(Some(json!({"details":"never sent"})));
    let (local, mut peer) = duplex(1024);
    let client = session(local, DiscordClient::Any, ID, &mut rx, |_| {
        panic!("not connected")
    });
    let mock = async {
        assert_eq!(receive(&mut peer).await.unwrap().0, HANDSHAKE);
        send(&mut peer, CLOSE, &json!({"code":4000})).await.unwrap();
        assert!(peer.read_u8().await.is_err());
    };
    let (result, ()) = tokio::join!(client, mock);
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
}

#[test]
fn an_invalid_badge_retries_once_and_a_clear_takes_priority() {
    let sent = Some(json!({
        "state":"Artist",
        "assets":{"large_image":"cover","large_text":"Paused","small_image":"badge","small_text":"Paused"}
    }));
    let invalid = json!({"data":{"code":4000}});
    let mut desired = sent.clone();
    assert!(!retry_invalid_activity(
        &mut desired,
        &sent,
        &json!({"data":{"code":4006}})
    ));
    assert_eq!(desired, sent);
    assert!(retry_invalid_activity(&mut desired, &sent, &invalid));
    assert_eq!(
        desired,
        Some(json!({"state":"Artist","assets":{"large_image":"cover","large_text":"Paused"}}))
    );
    let retried = desired.clone();
    assert!(!retry_invalid_activity(&mut desired, &retried, &invalid));
    let mut cleared = None;
    assert!(retry_invalid_activity(&mut cleared, &sent, &invalid));
    assert!(cleared.is_none());
}

#[cfg(unix)]
#[test]
fn discord_flatpak_follows_only_the_native_linux_runtime_directory() {
    use std::path::PathBuf;
    let dirs = |key, value: Option<&str>| {
        socket_directories(key, value.map(Into::into))
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .collect::<Vec<_>>()
    };
    let native = PathBuf::from("/run/user/1234");
    let mut expected = vec![native.clone()];
    if cfg!(target_os = "linux") {
        expected.push(native.join("app/com.discordapp.Discord"));
    }
    assert_eq!(dirs("XDG_RUNTIME_DIR", Some("/run/user/1234")), expected);
    for key in ["TMPDIR", "TMP", "TEMP"] {
        assert_eq!(dirs(key, Some("/tmp")), [PathBuf::from("/tmp")]);
    }
    for bad in [None, Some(""), Some("relative")] {
        assert!(dirs("XDG_RUNTIME_DIR", bad).is_empty());
    }
}

#[tokio::test]
async fn invalid_frames_are_bounded() {
    let (mut local, mut peer) = duplex(32);
    peer.write_u32_le(FRAME).await.unwrap();
    peer.write_u32_le(u32::MAX).await.unwrap();
    assert_eq!(
        receive(&mut local).await.unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[tokio::test]
async fn reconnect_takes_the_latest_value_and_echoes_empty_and_opaque_pings() {
    let (tx, mut rx) = watch::channel(Some(json!({"details":"old"})));
    for (index, title) in ["old", "current"].iter().enumerate() {
        let (local, mut peer) = duplex(4096);
        let client = session(local, DiscordClient::Any, ID, &mut rx, |_| {});
        let mock = async {
            assert_eq!(receive(&mut peer).await.unwrap().0, HANDSHAKE);
            send_frame(&mut peer, PING, vec![0; 8]).await.unwrap();
            let (op, frame) = read_frame(&mut peer).await.unwrap();
            assert_eq!((op, frame.len()), (PONG, 8));
            if index == 1 {
                tx.send_replace(Some(json!({"details":"current"})));
            }
            send(&mut peer, FRAME, &json!({"cmd":"DISPATCH","evt":"READY"}))
                .await
                .unwrap();
            let (_, value) = receive(&mut peer).await.unwrap();
            assert_eq!(value["args"]["activity"]["details"], *title);
            let mut frame = vec![0; 8];
            frame.extend_from_slice(b"opaque ping");
            send_frame(&mut peer, PING, frame).await.unwrap();
            let (op, frame) = read_frame(&mut peer).await.unwrap();
            assert_eq!(op, PONG);
            assert_eq!(&frame[8..], b"opaque ping");
            send_frame(&mut peer, CLOSE, vec![0; 8]).await.unwrap();
        };
        let (result, ()) = tokio::join!(client, mock);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        tx.send_replace(None);
    }
    // A reconnect after clearing the song must not replay either earlier title.
    let (local, mut peer) = duplex(4096);
    let client = session(local, DiscordClient::Any, ID, &mut rx, |_| {});
    let mock = async {
        ready(&mut peer).await;
        send(&mut peer, PING, &json!(1)).await.unwrap();
        assert_eq!(receive(&mut peer).await.unwrap(), (PONG, json!(1)));
        drop(tx);
        assert!(peer.read_u8().await.is_err());
    };
    let (result, ()) = tokio::join!(client, mock);
    result.unwrap();
}

#[tokio::test]
async fn disabling_during_handshake_cannot_send_the_selected_song() {
    let (tx, mut rx) = watch::channel(Some(json!({"details":"private"})));
    let (local, mut peer) = duplex(4096);
    let client = session(local, DiscordClient::Any, ID, &mut rx, |_| {
        panic!("already disabled")
    });
    let mock = async {
        assert_eq!(receive(&mut peer).await.unwrap().0, HANDSHAKE);
        drop(tx);
        send(&mut peer, FRAME, &json!({"cmd":"DISPATCH","evt":"READY"}))
            .await
            .unwrap();
        assert!(peer.read_u8().await.is_err());
    };
    let (result, ()) = tokio::join!(client, mock);
    result.unwrap();
}

#[tokio::test]
async fn another_discord_than_the_chosen_one_gets_nothing() {
    let (_tx, mut rx) = watch::channel(Some(json!({"details":"current"})));
    let (local, mut peer) = duplex(4096);
    let client = session(local, DiscordClient::Canary, ID, &mut rx, |_| {
        panic!("not the chosen one")
    });
    let mock = async {
        receive(&mut peer).await.unwrap();
        let config = json!({"api_endpoint":"//discord.com/api"});
        let hello = json!({"cmd":"DISPATCH","evt":"READY","data":{"config":config}});
        send(&mut peer, FRAME, &hello).await.unwrap();
        assert!(receive(&mut peer).await.is_err());
    };
    let (result, ()) = tokio::join!(client, mock);
    assert_eq!(result.unwrap_err().kind(), OTHER_CLIENT);
}

#[test]
fn each_discord_is_known_by_its_server() {
    let hello = |server| json!({"data":{"config":{"api_endpoint":server}}});
    for (client, server) in [
        (DiscordClient::Stable, "//discord.com/api"),
        (DiscordClient::Ptb, "//ptb.discord.com/api"),
        (DiscordClient::Canary, "//canary.discord.com/api"),
    ] {
        for asked in [
            DiscordClient::Stable,
            DiscordClient::Ptb,
            DiscordClient::Canary,
        ] {
            assert_eq!(chosen(asked, &hello(server)), asked == client);
        }
        assert!(chosen(DiscordClient::Any, &hello(server)));
    }
}
