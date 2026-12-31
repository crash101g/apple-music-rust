//! Account syncs that Apple refuses (401/403). One refusal, or a burst of them, can
//! be a passing fault of Apple: the sign-in is asked for again only when they last.

use std::time::{Duration, Instant};

use crate::{sign_in_expired, App, LibraryLink};

/// Refusals have to go on for this long, without a sync that works in between.
const LASTING: Duration = Duration::from_secs(10 * 60);
/// The wait after the first refusal, doubled after each other one.
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub(crate) struct Refusals {
    since: Option<Instant>,
    count: u32,
}

impl Refusals {
    /// Notes a refusal. Returns whether they have lasted too long to be a fault.
    fn add(&mut self, now: Instant) -> bool {
        let since = *self.since.get_or_insert(now);
        self.count += 1;
        now.duration_since(since) >= LASTING
    }

    /// How long to wait before the next sync.
    pub(crate) fn wait(&self) -> Duration {
        match self.count {
            0 => Duration::ZERO,
            count => FIRST_WAIT
                .saturating_mul(1 << (count - 1).min(8))
                .min(LONGEST_WAIT),
        }
    }
}

impl App {
    /// With web access nothing else notices an expired sign-in. Without it the
    /// library listener usually does, but it can stay healthy while Apple goes on
    /// refusing the account requests themselves.
    pub(crate) fn account_sync_failed(&mut self, error: &str, now: Instant) {
        if !sign_in_expired(error) {
            return;
        }
        if self.sync_refusals.add(now) || self.web_only() {
            self.library_link = LibraryLink::SignInNeeded;
            self.silence_if_closed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFUSED: &str = "apple music: request rejected by Apple: 403 ";

    #[test]
    fn a_refused_sync_is_tried_less_and_less() {
        let mut refusals = Refusals::default();
        assert_eq!(refusals.wait(), Duration::ZERO);
        let now = Instant::now();
        let waits = [30, 60, 120, 240, 300, 300].map(Duration::from_secs);
        for wait in waits {
            assert!(!refusals.add(now));
            assert_eq!(refusals.wait(), wait);
        }
        for _ in 0..100 {
            refusals.add(now);
        }
        assert_eq!(refusals.wait(), LONGEST_WAIT);
    }

    #[tokio::test]
    async fn only_lasting_refusals_ask_for_the_sign_in() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        app.library_link = LibraryLink::Ready;
        let now = Instant::now();
        app.account_sync_failed(REFUSED, now);
        app.account_sync_failed("offline", now + LASTING);
        assert_eq!(app.library_link, LibraryLink::Ready);

        // A sync that works starts the count again.
        let generation = app.account_sync_generation;
        let result = Ok(crate::account_sync_tests::snapshot());
        drop(app.update(crate::Message::AccountSyncLoaded { generation, result }));
        assert_eq!(app.sync_refusals.wait(), Duration::ZERO);
        app.account_sync_failed(REFUSED, now + LASTING);
        assert_eq!(app.library_link, LibraryLink::Ready);

        app.account_sync_failed(REFUSED, now + LASTING * 2);
        assert_eq!(app.library_link, LibraryLink::SignInNeeded);
        assert!(app.start_account_sync().is_none());
        services.engine.shutdown();
    }
}
