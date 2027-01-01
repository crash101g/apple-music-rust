//! Local play starts, recent songs and Clear History. A play shouldn't have
//! to reload the listener's playlists or decide which favourites are current.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

use chrono::{Datelike, Days, NaiveDate};

use am_core::Track;
use am_db::{Db, StartedPlay};
use tokio::sync::{oneshot, Mutex};

use super::{remember, resolve, KIND};
use crate::{HistoryLimit, Message, Task};

#[derive(Default)]
pub(crate) struct History {
    request: u64,
    // A clear retires this group of writers. The lock is only held during
    // a local write, never by the UI or an audio callback.
    retired: Arc<Mutex<bool>>,
    limit: Option<Arc<Retention>>,
}

struct Retention {
    choice: HistoryLimit,
    through: AtomicI32,
}

impl Retention {
    /// All history reads run this under the existing writer gate. Only the
    /// first one each day needs a query. A failed transaction can retry.
    async fn apply(&self, db: &Db, today: NaiveDate) -> Result<(), String> {
        let day = today.num_days_from_ce();
        if self.through.load(Ordering::Relaxed) >= day {
            return Ok(());
        }
        let Some(days) = self.choice.days() else {
            return Ok(());
        };
        if let Some(first) = today.checked_sub_days(Days::new(u64::from(days - 1))) {
            am_db::listening::remove_before(db, first)
                .await
                .map_err(|e| e.to_string())?;
            self.through.store(day, Ordering::Relaxed);
        }
        Ok(())
    }
}

impl History {
    pub fn with_limit(limit: HistoryLimit) -> Self {
        let mut history = Self::default();
        history.set_limit(limit);
        history
    }

    pub fn limit(&self) -> HistoryLimit {
        self.limit
            .as_ref()
            .map_or(HistoryLimit::Forever, |limit| limit.choice)
    }

    pub fn set_limit(&mut self, choice: HistoryLimit) {
        self.limit = choice.days().map(|_| {
            Arc::new(Retention {
                choice,
                through: AtomicI32::new(i32::MIN),
            })
        });
    }

    pub fn record(
        &self,
        db: Db,
        track: Track,
        receipt: Option<oneshot::Sender<StartedPlay>>,
    ) -> Task<Message> {
        let group = self.retired.clone();
        Task::perform(
            async move {
                let retired = group.lock().await;
                if !*retired {
                    remember(&db, &track).await?;
                    let row = db
                        .begin_play(KIND, &track.id.0)
                        .await
                        .map_err(|e| e.to_string())?;
                    if let Some(receipt) = receipt {
                        let _ = receipt.send(row);
                    }
                }
                Ok(())
            },
            Message::PlayRecorded,
        )
    }

    pub fn clear(&mut self, db: Db) -> Task<Message> {
        self.request = self.request.wrapping_add(1);
        let old = std::mem::take(&mut self.retired);
        // Reserve the fresh group now, before the task can be delayed. Songs
        // started after Clear must wait until the delete has committed.
        let hold = self.retired.clone().try_lock_owned().expect("fresh group");
        Task::perform(
            async move {
                // A write already in progress finishes before the delete.
                // Any older task that starts late sees a retired group.
                *old.lock().await = true;
                let result = db.clear_history().await.map_err(|e| e.to_string());
                drop(hold);
                result
            },
            Message::HistoryCleared,
        )
    }

    /// A read requested after Clear must wait for the same boundary.
    pub fn ready(
        &self,
        db: &Db,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send + 'static {
        let group = self.retired.clone();
        // A queued read cannot outlive the limit the listener selected.
        let policy = self.limit.as_ref().map(|p| (Arc::downgrade(p), db.clone()));
        async move {
            let retired = group.lock().await;
            if !*retired {
                if let Some((Some(limit), db)) = policy.map(|(p, db)| (p.upgrade(), db)) {
                    limit.apply(&db, chrono::Local::now().date_naive()).await?;
                }
            }
            Ok(())
        }
    }

    pub fn read(&mut self, db: Db) -> Task<Message> {
        self.request = self.request.wrapping_add(1);
        let request = self.request;
        let ready = self.ready(&db);
        Task::perform(
            async move {
                ready.await?;
                recent(&db).await
            },
            move |result| Message::RecentLoaded { request, result },
        )
    }

    pub fn current(&self, request: u64) -> bool {
        request == self.request
    }
}

pub(super) async fn recent(db: &Db) -> Result<Vec<Track>, String> {
    let ids = db.recent_ids(KIND, 100).await.map_err(|e| e.to_string())?;
    resolve(db, ids).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_superseded_limit_cannot_trim_a_later_read() {
        let db = Db::open_memory().await.unwrap();
        let mut history = History::with_limit(HistoryLimit::Days30);
        let old = Arc::downgrade(history.limit.as_ref().unwrap());
        let queued = history.ready(&db);
        history.set_limit(HistoryLimit::Forever);
        assert!(old.upgrade().is_none());
        queued.await.unwrap();
        assert_eq!(history.limit(), HistoryLimit::Forever);
    }

    #[tokio::test]
    async fn an_enabled_limit_checks_once_per_local_day() {
        let db = Db::open_memory().await.unwrap();
        let history = History::with_limit(HistoryLimit::Days90);
        let policy = history.limit.as_ref().unwrap();
        // Use a future check date so today's synthetic play is already old.
        let day = chrono::Local::now().date_naive() + Days::new(400);
        db.record_play(KIND, "old", 0, false).await.unwrap();
        policy.apply(&db, day).await.unwrap();
        assert_eq!(db.play_count(KIND).await.unwrap(), 0);
        db.record_play(KIND, "old", 0, false).await.unwrap();
        policy.apply(&db, day).await.unwrap();
        assert_eq!(db.play_count(KIND).await.unwrap(), 1);
        policy.apply(&db, day + Days::new(1)).await.unwrap();
        assert_eq!(db.play_count(KIND).await.unwrap(), 0);
    }
}
