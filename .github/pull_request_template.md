## What this changes

<!-- One feature or fix per pull request. Link the issue it claims, e.g. Closes #123. -->

## How it was tested

<!-- Automatic checks are below. If this touches sign-in, sync, or playback,
     say what you checked by hand, with a real account / audio device, and on
     which system. -->

## Checklist

- [ ] This branch contains the latest `main` (merged, not rebased)
- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings -A clippy::chunks_exact_to_as_chunks`
- [ ] `cargo test --workspace`
- [ ] No version bump, tag, or release change in this pull request
- [ ] Nothing private committed: no passwords, cookies, tokens, `session.json`,
      device files, account identifiers, network dumps, or personal paths
