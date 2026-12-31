# Contributing to apple-music-rust

Thanks for helping. This project moves quickly and several people work on it
at the same time, so a little coordination saves everyone from redoing the
same work or landing in merge conflicts.

`CLAUDE.md` is the short version of these rules for AI-assisted sessions, and
`docs/DEVELOPMENT.md` explains how the code is organised. This file is the
human-readable summary.

## Before you start

1. **Check the open issues and pull requests first**, including the files the
   open pull requests change. If someone is already working on the same
   feature, or rewriting the same code, please coordinate with them instead
   of opening a duplicate.
2. **Claim the work.** Assign the issue to yourself, or open one if there is
   none, so others can see it is taken.
3. **Start from the latest `main`** on a new branch: one branch and one pull
   request per feature or fix. Open a draft pull request as soon as you have
   a first commit, so the work is visible early.

## While you work

- Never push to `main`, and never force-push, rewrite, or commit on a branch
  that is not yours.
- Keep pull requests small. Do not reformat, rename, or move code the task
  does not need — it conflicts with everyone else.
- `crates/am-ui/src/lib.rs`, `glass.rs`, and `translations.txt` are touched by
  most features. Add code in new functions or modules where you can.
- In `translations.txt`, one blank line separates the texts. After resolving a
  conflict, keep both sides and check that line; a test fails if a text is
  missing.
- Do not resolve `Cargo.lock` by hand. Take the one from `main`
  (`git checkout origin/main -- Cargo.lock`), then build so Cargo adds what
  you need.
- Database migrations go in a new file in `migrations/` named
  `YYYYMMDDHHMMSS_name.sql`. Never edit a migration that is already in
  `main`, and back up your local database before running a build with a new
  one.
- Merge `origin/main` into your branch often, and always before asking for a
  merge. Use a merge, not a rebase, so nothing has to be force-pushed. After
  merging, re-read what `main` brought into the files you changed and run the
  checks again — a clean merge can still be wrong.
- Do not change `version` in `Cargo.toml`, tag, or publish a release inside a
  feature pull request. Releases are done separately, by one person, when the
  others agree on what goes in.

## Before asking for a merge

Run the same checks as CI, on a branch that contains the latest `main`:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings -A clippy::chunks_exact_to_as_chunks
cargo test --workspace
```

CI must be green on the pull request. Never skip or disable a test to get
there. Pull requests are merged one at a time: if yours goes second, update
your branch from `main` and wait for CI again.

The automatic tests do not replace a check with a real account and a real
audio device. If your change touches sign-in, sync, or playback, say in the
pull request what you tested by hand, and on which system.

## Never commit or attach

Passwords, cookies, tokens, `session.json`, device files, account
identifiers, network dumps, or personal paths. Logs can contain your email
address — read a log before attaching it to an issue, and remove anything
private first.

## Reporting a bug

Please use the bug report template. The version, your system, and the exact
steps to reproduce are what make a report fixable; "it doesn't load" on its
own usually cannot be acted on.
