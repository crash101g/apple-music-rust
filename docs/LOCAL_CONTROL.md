# Control from other programs on the same computer

A program on the same computer, such as a now playing widget, can see and change the favourite of
the current song, list the playlists and start one. Play, pause, next, previous, seek, shuffle and
repeat are not here: use the media controls of the system (`SystemMediaTransportControls` on
Windows, MPRIS on Linux, Now Playing on the Mac).

It is off by default: turn on **Settings > Integrations > Allow Other Programs**, or
`local_programs` under `[connect]` in the configuration. While off, nothing listens.

## Connecting

| System | Where |
|---|---|
| Windows | the named pipe `\\.\pipe\apple-music-rust-control-<user>`, where `<user>` is `%USERNAME%` with only its letters and digits |
| Linux | the Unix socket `$XDG_RUNTIME_DIR/apple-music-rust-control.sock` |
| macOS | the Unix socket `$TMPDIR/apple-music-rust-control.sock` |

- Only programs of the same user can connect, and only from this computer.
- Any program of your user can connect while the setting is on: there is no password.
- At most 8 programs at a time. One more is disconnected at once.
- Messages are JSON in UTF-8, one per line, each ended by `\n`. A line can have 4096 bytes.

The app never sends tokens, account details, covers or the paths of files.

## What the app sends by itself

The state, as soon as a program connects and every time it changes:

```json
{"type":"state","protocol":1,"song":{"id":"1440857781","title":"Song","artist":"Artist"},"favourite":false,"can_favourite":true}
```

`song` is `null` when nothing plays. `can_favourite` is `false` for stations and for files that are
on another device. Ignore the fields you don't know: new ones can be added.

## Commands

`id` is a number of your choice that comes back with the answer, and can be left out. State
messages can arrive before the answer.

```json
{"id":1,"command":"set_favourite","favourite":true,"song":"1440857781"}
{"id":2,"command":"playlists"}
{"id":3,"command":"play_playlist","playlist":"p.abc","shuffle":false}
```

```json
{"type":"answer","id":1,"ok":true}
{"type":"answer","id":2,"ok":true,"playlists":[{"id":"p.abc","name":"Road trip"}]}
{"type":"answer","id":3,"ok":false,"error":"no_such_playlist"}
```

- `set_favourite`: `song` is optional. With it, nothing changes if another song is playing by then.
  `ok` means that the app took the command: if Apple then refuses it, the state goes back.
- `playlists`: those of the account and those kept on this computer, without the smart ones.
- `play_playlist`: opens the page of the playlist in the window, as *Play* in the sidebar does, and
  starts it. The window doesn't come to the front. `shuffle` is `false` when missing.

| `error` | Meaning |
|---|---|
| `not_json` | the line isn't JSON |
| `unknown_command` | the command doesn't exist, or a field is missing or wrong |
| `too_long` | the line is too long; the connection is closed |
| `not_playing` | nothing plays, or not the `song` you said |
| `not_a_song` | what plays can't be a favourite |
| `no_such_playlist` | no playlist has that identifier |
| `busy` | the app didn't answer in time |

## Trying it in PowerShell

```powershell
$name = "apple-music-rust-control-" + ($env:USERNAME -replace '[^\p{L}\p{N}]', '')
$pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $name, 'InOut')
$pipe.Connect(2000)
$reader = [IO.StreamReader]::new($pipe)
$writer = [IO.StreamWriter]::new($pipe)
$writer.AutoFlush = $true
$reader.ReadLine()
$writer.WriteLine('{"id":1,"command":"playlists"}')
$reader.ReadLine()
$pipe.Dispose()
```
