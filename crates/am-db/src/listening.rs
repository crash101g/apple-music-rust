//! Listening on this computer, using the same local dates as Most Played.
pub mod calendar;

use crate::{Db, DbError};
use am_core::Track;
use chrono::{Days, NaiveDate};
use sqlx::Row;

/// Remove plays before local midnight, with their sparse skip markers. Keep
/// the timestamps in UTC and the indexed side of the comparison unchanged.
pub async fn remove_before(db: &Db, first: NaiveDate) -> Result<u64, DbError> {
    let mut tx = db.pool().begin().await?;
    sqlx::query(
        "DELETE FROM key_value WHERE key IN (
            SELECT 'play_skip:' || id FROM plays
            WHERE played_at < datetime(?1, 'utc')
        )",
    )
    .bind(first)
    .execute(&mut *tx)
    .await?;
    let removed = sqlx::query("DELETE FROM plays WHERE played_at < datetime(?1, 'utc')")
        .bind(first)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    Ok(removed)
}

impl crate::StartedPlay {
    /// The listener went forward with Next after some of this play was heard.
    /// Store just the occurrence number. Older clients still see an ordinary
    /// partial play, and a repeat of the same track has a different number.
    pub async fn skipped(self, heard: std::time::Duration) -> Result<(), DbError> {
        let ms = i64::try_from(heard.as_millis()).unwrap_or(i64::MAX);
        if ms == 0 {
            return Ok(());
        }
        let mut tx = self.db.pool().begin().await?;
        let changed = sqlx::query("UPDATE plays SET ms_played = ?1 WHERE id = ?2")
            .bind(ms)
            .bind(self.row)
            .execute(&mut *tx)
            .await?;
        // An earlier Clear History may already have removed the entire play.
        if changed.rows_affected() == 1 {
            sqlx::query("INSERT INTO key_value (key, value) VALUES ('play_skip:' || ?1, '')")
                .bind(self.row)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Count Next actions for all time, this year and this month together.
/// Scan the sparse range of markers, then look up only those plays by row id.
/// A start without a completion flag is never itself evidence of a skip.
pub async fn skips(db: &Db, kind: &str, today: NaiveDate) -> Result<[i64; 3], DbError> {
    let row = sqlx::query(
        "SELECT COUNT(*) AS total,
                COUNT(*) FILTER (WHERE played_at >= datetime(?2, 'start of year', 'utc')
                    AND played_at < datetime(?2, 'start of year', '+1 year', 'utc')) AS year,
                COUNT(*) FILTER (WHERE played_at >= datetime(?2, 'start of month', 'utc')
                    AND played_at < datetime(?2, 'start of month', '+1 month', 'utc')) AS month
         FROM key_value AS marker CROSS JOIN plays
         WHERE marker.key GLOB 'play_skip:*'
           AND plays.id = CAST(substr(marker.key, length('play_skip:') + 1) AS INTEGER)
           AND entity_kind = ?1",
    )
    .bind(kind)
    .bind(today)
    .fetch_one(db.pool())
    .await?;
    Ok([
        row.try_get("total")?,
        row.try_get("year")?,
        row.try_get("month")?,
    ])
}

#[derive(Debug, Clone)]
pub struct Day {
    pub date: NaiveDate,
    pub plays: i64,
    pub songs: usize,
    /// Missing cached metadata never removes a play from the totals.
    pub top: Option<Box<(Track, i64)>>,
}

#[derive(Debug, Clone)]
pub struct Week {
    /// Oldest first, with today on the right.
    pub days: [Day; 7],
    pub previous: i64,
}

impl Week {
    pub fn plays(&self) -> i64 {
        self.days.iter().map(|day| day.plays).sum()
    }
}

/// Include today and compare against the seven days before this window.
/// Restrict the UTC range before grouping. Local dates can span 23 or 25 hours.
pub async fn week(db: &Db, kind: &str, today: NaiveDate) -> Result<Week, DbError> {
    let first = today - Days::new(6);
    let mut week = Week {
        days: std::array::from_fn(|i| Day {
            date: first + Days::new(i as u64),
            plays: 0,
            songs: 0,
            top: None,
        }),
        previous: 0,
    };
    let rows = sqlx::query(
        "WITH daily AS (
            SELECT date(played_at, 'localtime') AS day, entity_id, COUNT(*) AS n,
                   MAX(played_at) AS last_play
            FROM plays INDEXED BY idx_plays_at
            WHERE entity_kind = ?1
              AND played_at >= datetime(?2, 'utc')
              AND played_at < datetime(?3, 'utc')
            GROUP BY day, entity_id
         ), ranked AS (
            SELECT day, entity_id, n,
                   SUM(n) OVER (PARTITION BY day) AS plays,
                   COUNT(*) OVER (PARTITION BY day) AS songs,
                   ROW_NUMBER() OVER (
                       PARTITION BY day ORDER BY n DESC, last_play DESC, entity_id
                   ) AS place
            FROM daily
         )
         SELECT day, entity_id, n, plays, songs FROM ranked WHERE place = 1",
    )
    .bind(kind)
    .bind(first - Days::new(7))
    .bind(today + Days::new(1))
    .fetch_all(db.pool())
    .await?;

    let mut leaders = Vec::with_capacity(7);
    for row in rows {
        let date: NaiveDate = row.try_get("day")?;
        let plays: i64 = row.try_get("plays")?;
        if date < first {
            week.previous += plays;
        } else if let Some(slot) = week.days.iter_mut().find(|d| d.date == date) {
            slot.plays = plays;
            slot.songs = row.try_get::<i64, _>("songs")? as usize;
            leaders.push((
                date,
                row.try_get::<String, _>("entity_id")?,
                row.try_get::<i64, _>("n")?,
            ));
        }
    }

    let mut ids = Vec::with_capacity(leaders.len());
    for (_, id, _) in &leaders {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    let tracks = db.cached_tracks(ids).await?;
    // A missing row in the cache shortens the result. Match by ID, never position.
    for (date, id, count) in leaders {
        if let Some(track) = tracks.iter().find(|t| t.id.as_str() == id) {
            week.days[(date - first).num_days() as usize].top =
                Some(Box::new((track.clone(), count)));
        }
    }
    Ok(week)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2025, 1, 3).unwrap()
    }

    #[tokio::test]
    async fn retention_keeps_midnight_and_the_later_copy_of_a_song() {
        let db = Db::open_memory().await.unwrap();
        for (id, offset) in [(101, "-1 second"), (102, "+0 seconds"), (103, "+1 second")] {
            sqlx::query(
                "INSERT INTO plays(id, entity_kind, entity_id, played_at)
                 VALUES (?1, 'track', 'same', datetime(?2, 'utc', ?3))",
            )
            .bind(id)
            .bind(day())
            .bind(offset)
            .execute(db.pool())
            .await
            .unwrap();
            db.set_kv(&format!("play_skip:{id}"), "").await.unwrap();
        }
        db.set_kv("track_meta:same", "keep").await.unwrap();
        assert_eq!(remove_before(&db, day()).await.unwrap(), 1);
        assert_eq!(remove_before(&db, day()).await.unwrap(), 0);
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM plays ORDER BY id")
            .fetch_all(db.pool())
            .await
            .unwrap();
        assert_eq!(ids, [102, 103]);
        assert_eq!(db.get_kv("play_skip:101").await.unwrap(), None);
        assert_eq!(
            db.get_kv("play_skip:102").await.unwrap().as_deref(),
            Some("")
        );
        assert_eq!(
            db.get_kv("track_meta:same").await.unwrap().as_deref(),
            Some("keep")
        );
    }

    #[tokio::test]
    async fn only_recorded_skips_in_the_local_period_count() {
        use std::time::Duration;
        let db = Db::open_memory().await.unwrap();
        db.record_play("track", "same", 0, false).await.unwrap();
        db.record_play("track", "same", 123, false).await.unwrap();
        db.set_kv("track_meta:same", "keep").await.unwrap();
        let heard = Duration::from_secs(5);
        for date in [
            "2024-12-31",
            "2025-01-01",
            "2025-01-31",
            "2025-02-01",
            "2026-01-01",
        ] {
            let row = db.begin_play("track", "same").await.unwrap();
            sqlx::query("UPDATE plays SET played_at = datetime(?1, 'utc') WHERE id = ?2")
                .bind(date)
                .bind(row.row)
                .execute(db.pool())
                .await
                .unwrap();
            row.skipped(heard).await.unwrap();
        }
        db.begin_play("other", "same")
            .await
            .unwrap()
            .skipped(heard)
            .await
            .unwrap();
        db.begin_play("track", "same")
            .await
            .unwrap()
            .skipped(Duration::ZERO)
            .await
            .unwrap();
        assert_eq!(skips(&db, "track", day()).await.unwrap(), [5, 3, 2]);
        let summary = db.play_summary("track", None, 0).await.unwrap();
        assert_eq!((summary.listened_ms, summary.finished), (25_123, 0));

        let late = db.begin_play("track", "same").await.unwrap();
        db.clear_history().await.unwrap();
        db.begin_play("track", "same")
            .await
            .unwrap()
            .finish(heard, true)
            .await
            .unwrap();
        late.skipped(heard).await.unwrap();
        assert_eq!(skips(&db, "track", day()).await.unwrap(), [0; 3]);
        let marks: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM key_value WHERE key GLOB 'play_skip:*'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(marks, 0);
        assert_eq!(
            db.get_kv("track_meta:same").await.unwrap().as_deref(),
            Some("keep")
        );
    }

    async fn cache(db: &Db, id: &str) {
        let track = serde_json::json!({
            "id":id, "title":"Test", "artist":"Test Artist", "album":"Album",
            "qualities":[], "has_lyrics":false, "is_favourite":false
        });
        db.set_kv(&crate::track_metadata_key(id), &track.to_string())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn limits_both_weeks_by_local_midnight_and_kind() {
        let db = Db::open_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO plays (entity_kind, entity_id, played_at) VALUES
             ('track','old',datetime('2024-12-20 23:59:59','utc')),
             ('track','previous',datetime('2024-12-21 00:00:00','utc')),
             ('track','previous',datetime('2024-12-27 23:59:59','utc')),
             ('track','first',datetime('2024-12-28 00:00:00','utc')),
             ('album','album',datetime('2025-01-03 10:00:00','utc')),
             ('track','last',datetime('2025-01-03 23:59:59','utc')),
             ('track','future',datetime('2025-01-04 00:00:00','utc'))",
        )
        .execute(db.pool())
        .await
        .unwrap();
        cache(&db, "last").await;
        let report = week(&db, "track", day()).await.unwrap();
        assert_eq!(report.previous, 2);
        assert_eq!(report.plays(), 2);
        assert_eq!(
            report.days.each_ref().map(|d| d.plays),
            [1, 0, 0, 0, 0, 0, 1]
        );
        assert!(report.days[0].top.is_none());
        assert_eq!(report.days[6].top.as_ref().unwrap().0.id.as_str(), "last");
        db.clear_history().await.unwrap();
        let empty = week(&db, "track", day()).await.unwrap();
        assert_eq!((empty.plays(), empty.previous), (0, 0));
        assert!(empty.days.iter().all(|d| d.top.is_none()));
    }

    #[tokio::test]
    async fn counts_repeats_and_breaks_ties_by_last_play_then_id() {
        let db = Db::open_memory().await.unwrap();
        for id in ["a", "b", "c"] {
            cache(&db, id).await;
        }
        sqlx::query(
            "INSERT INTO plays (entity_kind, entity_id, played_at) VALUES
             ('track','a',datetime('2025-01-01 08:00','utc')),
             ('track','a',datetime('2025-01-01 09:00','utc')),
             ('track','b',datetime('2025-01-01 10:00','utc')),
             ('track','a',datetime('2025-01-02 08:00','utc')),
             ('track','b',datetime('2025-01-02 09:00','utc')),
             ('track','c',datetime('2025-01-03 11:00','utc')),
             ('track','a',datetime('2025-01-03 11:00','utc'))",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let report = week(&db, "track", day()).await.unwrap();
        assert_eq!((report.plays(), report.days[4].songs), (7, 2));
        let winners: Vec<_> = report
            .days
            .iter()
            .filter_map(|d| d.top.as_deref())
            .map(|(song, n)| (song.id.as_str(), *n))
            .collect();
        assert_eq!(winners, [("a", 2), ("b", 1), ("a", 1)]);
    }
}
