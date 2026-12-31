# Security audit and hardening

Reviewed: upstream `cheditx/apple-music-rust` v0.2.4, commit `3d12d97`, on 30 December 2026.
Focus: Apple credentials, credential theft on Linux, and data privacy.

## Result

No malware, credential theft or hidden data collection was found in the source, its git
history, or the published Linux x64 `.deb`. The password is used for an SRP proof and is
not sent. Account tokens go to Apple. The only other host contacted is GitHub, for updates.

The problems found are weaknesses in how credentials are kept and what is shared, not signs
of bad intent.

## Fixed in this fork

| # | Severity | Problem | Change |
|---|---|---|---|
| 1 | High | `session.json` held password-equivalent tokens unencrypted | Linux: AES-256-GCM with a random key in the desktop keyring. No keyring: kept in memory only. An old file is encrypted when first read |
| 2 | High | `--login-password` showed the password while it was typed, though its comment said otherwise | Typing is hidden, for the password, the two-factor code and the pasted token |
| 3 | Medium | Environment variables could send library requests, tokens included, to another server (`AM_DAAP_BASE`), or write tokens to disk (`AM_DUMP_REQ`, `AM_DUMP_DIR`) | Released builds ignore them |
| 4 | Medium | Requests with account tokens followed any redirect and any address found in an answer. Custom token headers are not removed on a redirect | Tokens are only sent to `https://*.apple.com`. Redirects from Apple may only lead to Apple's hosts |
| 5 | Medium | `--cookie <value>` and `AM_COOKIE` / `AM_PASSWORD` exposed secrets to other programs of the user | Removed. Use the hidden prompt or `--cookie-file` |
| 6 | Medium | Device files, history and logs used default permissions; the session was briefly readable before `chmod` | Data and cache folders are `0700`, new files `0600` from creation |
| 7 | Medium | `zbus` and `zvariant` had known denial-of-service flaws | Updated to 5.19.2 and 5.15.2 |
| 8 | Medium | CI actions were pinned to tags that can be moved, with default permissions | Pinned to commits, read-only by default |
| 9 | Low | The log held the Apple Account email, upload addresses and a response body | Removed |
| 10 | Low | Uploads sent the computer name, user name, two folder names and the local iTunes library id | Generic values, or not sent. The file name is still sent |
| 11 | Low | GitHub was asked for updates every 5 minutes | Off by default. The button in Settings still works |
| 12 | Low | Passwords stayed in memory after a failed or cancelled sign-in; core dumps could hold tokens | Main copies are wiped; core dumps are disabled through the process limit |
| 13 | Low | Web access, where the password is typed on Apple's own page, was only offered after a failure | Always offered |

## Settings

In `config.toml`:

```toml
[privacy]
check_updates = false             # ask GitHub for updates automatically
report_plays = true               # tell Apple what you play (Recently Played)
allow_unencrypted_session = false # save the session even without a keyring
```

## Risk that is left

- **A program running as you can still get the session.** It can ask an unlocked keyring for
  the key, or read the app's memory where the system allows it. Encryption protects copied
  files and backups. Only a separate user or a sandbox helps against live malware.
- **Apple may object.** The app presents itself as Apple's own clients and handles FairPlay
  itself. That may break Apple's terms and lead to action on the account.
- **Your computer is registered with Apple's cloud library** after a full sign-in, and
  Apple's confirmation is accepted without asking. Library sync depends on it. Web access
  doesn't do this.
- **Signing out doesn't revoke anything at Apple.** Remove the device at account.apple.com.
- **SQLite (RUSTSEC-2026-0459) can't be updated yet:** `sqlx` doesn't accept the fixed version.
  It needs someone able to write in the app's data folder, which is now private.
- `rsa` (RUSTSEC-2023-0071) is in `Cargo.lock` but isn't compiled into the Linux program.
- Some dependencies are unmaintained: `chrono`, `paste`, `proc-macro-error`, `ttf-parser`,
  `zbus_names`, `zvariant`, `zvariant_derive`.
- Windows and macOS keep the session unencrypted, as upstream does.
- Copies of a password made by the text field and by libraries are not all wiped.

## Not covered

No sign-in with a real account and no capture of live traffic. No proof that upstream's
`.deb` was built from this source. Upstream's other downloads were not inspected, and the
dependencies were checked for known problems, not read line by line.
