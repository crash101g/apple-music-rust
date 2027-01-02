//! A month of local history. The date range uses the existing time index.
//! Count every play before limiting the display to five songs per period.

use crate::{Db, DbError};
use am_core::Track;
use chrono::{Datelike, Days, Months, NaiveDate};
use sqlx::Row;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default)]
pub struct Counts {
    pub plays: i64,
    pub songs: usize,
    pub listened_ms: u64,
    pub finished: i64,
    pub most_played: Vec<(Track, i64)>,
}

#[derive(Debug)]
pub struct Month {
    pub first: NaiveDate,
    pub today: NaiveDate,
    pub from: NaiveDate,
    pub earlier: bool,
    pub previous: Option<i64>,
    pub total: Counts,
    pub days: Vec<Counts>,
}

/// Day zero ranks songs for the whole month. Other rows use the local
/// day of month. Ranking is deterministic even for simultaneous starts.
const RANKS: &str = "WITH per_song AS (
    SELECT CAST(strftime('%d', played_at, 'localtime') AS INTEGER) AS day,
           entity_id, COUNT(*) AS plays, MAX(played_at) AS latest,
           SUM(MAX(ms_played, 0)) AS duration,
           SUM(ms_played > 0 AND completed = 1) AS finished
    FROM plays
    WHERE entity_kind = ?1
      AND played_at >= datetime(?2, 'utc')
      AND played_at < datetime(?3, 'utc')
    GROUP BY day, entity_id
), periods AS (
    SELECT * FROM per_song
    UNION ALL
    SELECT 0, entity_id, SUM(plays), MAX(latest), SUM(duration), SUM(finished)
    FROM per_song GROUP BY entity_id
), ranked AS (
    SELECT day, entity_id, plays,
           COUNT(*) OVER by_day AS songs,
           SUM(plays) OVER by_day AS total,
           SUM(duration) OVER by_day AS heard,
           SUM(finished) OVER by_day AS completions,
           ROW_NUMBER() OVER (
               PARTITION BY day ORDER BY plays DESC, latest DESC, entity_id
           ) AS rank
    FROM periods
    WINDOW by_day AS (PARTITION BY day)
)
SELECT day, entity_id, plays, songs, total, heard, completions
FROM ranked WHERE rank <= 5 ORDER BY day, rank";

pub async fn load(
    db: &Db,
    kind: &str,
    month: NaiveDate,
    today: NaiveDate,
    retained: Option<NaiveDate>,
) -> Result<Month, DbError> {
    let first = month.min(today).with_day(1).unwrap();
    let next = first
        .checked_add_months(Months::new(1))
        .unwrap_or(NaiveDate::MAX);
    let end = next.min(today.succ_opt().unwrap_or(today));
    let from = retained.unwrap_or(first).max(first);
    let mut all = Vec::with_capacity(32);
    all.resize_with(1 + (next - first).num_days() as usize, Counts::default);

    let rows = sqlx::query(RANKS)
        .bind(kind)
        .bind(from)
        .bind(end)
        .fetch_all(db.pool())
        .await?;
    let ids: HashSet<String> = rows.iter().map(|row| row.get("entity_id")).collect();
    let metadata: HashMap<_, _> = db
        .cached_tracks(ids)
        .await?
        .into_iter()
        .map(|s| (s.id.0.clone(), s))
        .collect();
    for row in rows {
        let day: i64 = row.try_get("day")?;
        let Some(period) = all.get_mut(day as usize) else {
            continue;
        };
        period.plays = row.try_get("total")?;
        period.songs = row.try_get::<i64, _>("songs")? as usize;
        period.listened_ms = row.try_get::<i64, _>("heard")?.max(0) as u64;
        period.finished = row.try_get("completions")?;
        if let Some(track) = metadata.get(row.try_get::<&str, _>("entity_id")?) {
            period
                .most_played
                .push((track.clone(), row.try_get("plays")?));
        }
    }

    // Don't offer earlier months outside the retained history, or compare
    // a complete month against one cut short by the retention preference.
    let earlier: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM plays WHERE entity_kind = ?1
         AND played_at >= COALESCE(datetime(?2,'utc'), '') AND played_at < datetime(?3,'utc'))",
    )
    .bind(kind)
    .bind(retained)
    .bind(first)
    .fetch_one(db.pool())
    .await?;
    let prior = first.checked_sub_months(Months::new(1));
    let previous =
        if let Some(start) = prior.filter(|d| earlier && retained.is_none_or(|keep| keep <= *d)) {
            // For a month in progress compare the same number of local days.
            let until = if end == next {
                first
            } else {
                (start + Days::new((end - first).num_days() as u64)).min(first)
            };
            Some(
                sqlx::query_scalar(
                    "SELECT COUNT(*) FROM plays WHERE entity_kind = ?1
                    AND played_at >= datetime(?2,'utc') AND played_at < datetime(?3,'utc')",
                )
                .bind(kind)
                .bind(start)
                .bind(until)
                .fetch_one(db.pool())
                .await?,
            )
        } else {
            None
        };
    let total = all.remove(0);
    Ok(Month {
        first,
        today,
        from,
        earlier,
        previous,
        total,
        days: all,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feb(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2024, 2, day).unwrap()
    }

    #[tokio::test]
    async fn compare_elapsed_local_days_and_count_only_measured_listening() {
        let db = Db::open_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO plays (entity_kind,entity_id,played_at,ms_played,completed) VALUES
            ('song','earlier',datetime('2024-01-02 23:59:59','utc'),0,0),
            ('song','later',datetime('2024-01-03','utc'),0,0),
            ('song','one',datetime('2024-02-01','utc'),0,1),
            ('song','one',datetime('2024-02-01 23:59:59','utc'),16000,1),
            ('song','one',datetime('2024-02-02','utc'),1000,0),
            ('song','two',datetime('2024-02-02','utc'),-5,0),
            ('album','ignore',datetime('2024-02-02','utc'),100000,1),
            ('song','future',datetime('2024-02-03','utc'),0,0),
            ('song','leap',datetime('2024-02-29','utc'),0,0),
            ('song','next',datetime('2024-03-01','utc'),0,0)",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let early = load(&db, "song", feb(1), feb(2), None).await.unwrap();
        assert_eq!(early.days.len(), 29);
        assert_eq!(early.total.plays, 4);
        assert_eq!(early.total.songs, 2);
        assert_eq!(early.total.listened_ms, 17000);
        assert_eq!(early.total.finished, 1);
        assert_eq!(early.previous, Some(1));
        assert!(early.total.most_played.is_empty());
        assert_eq!(early.days[0].songs, 1);
        assert_eq!(early.days[1].songs, 2);
        assert_eq!(early.days[2].plays, 0);
        let after = feb(29).succ_opt().unwrap();
        let full = load(&db, "song", feb(10), after, None).await.unwrap();
        assert_eq!(full.previous, Some(2));
        assert_eq!(full.days[28].plays, 1);
        assert_eq!(full.total.plays, 6);
        let partial = load(&db, "song", feb(10), after, Some(feb(2)))
            .await
            .unwrap();
        assert_eq!(partial.total.plays, 4);
        assert_eq!(partial.previous, None);
        assert!(!partial.earlier);
        assert_eq!(partial.days[0].plays, 0);
    }

    #[tokio::test]
    async fn monthly_and_daily_leaders_are_ranked_before_the_limit() {
        let db = Db::open_memory().await.unwrap();
        for id in ["a", "b", "c", "d", "e", "f", "g"] {
            let song = serde_json::json!({
                "id":id,"title":id,"artist":"Artist","album":"Album",
                "qualities":[],"has_lyrics":false,"is_favourite":false
            });
            db.set_kv(&crate::track_metadata_key(id), &song.to_string())
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO plays(entity_kind,entity_id,played_at)
                         VALUES ('song',?1,datetime('2024-02-12 16:00','utc'))",
            )
            .bind(id)
            .execute(db.pool())
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO plays (entity_kind,entity_id,played_at)
            VALUES ('song','g',datetime('2024-02-13 13:00','utc'))",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let month = load(&db, "song", feb(1), feb(18), None).await.unwrap();
        assert_eq!(month.total.songs, 7);
        assert_eq!(month.total.plays, 8);
        assert_eq!(month.total.most_played.len(), 5);
        assert_eq!(month.total.most_played[0].0.title, "g");
        assert_eq!(month.total.most_played[0].1, 2);
        assert_eq!(month.days[11].most_played[0].0.title, "a");
        assert_eq!(month.days[11].plays, 7);
        assert_eq!(month.days[12].most_played.len(), 1);
        assert_eq!(month.days[13].plays, 0);
    }
}
