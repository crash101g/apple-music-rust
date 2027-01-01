//! How SQLite reads the history of plays.

use am_db::Db;
use sqlx::Row;

async fn plan(db: &Db, query: &str) -> String {
    let explain = format!("EXPLAIN QUERY PLAN {query}");
    let rows = sqlx::query(&explain)
        .fetch_all(db.pool())
        .await
        .expect("plan");
    let steps: Vec<String> = rows.iter().map(|row| row.get("detail")).collect();
    steps.join("; ")
}

#[tokio::test]
async fn the_plays_of_a_song_and_of_a_month_use_their_index() {
    let db = Db::open_memory().await.expect("database");

    let song = plan(
        &db,
        "SELECT COUNT(*), MAX(played_at) FROM plays WHERE entity_id = 'x'",
    )
    .await;
    assert!(song.contains("idx_plays_entity"), "{song}");

    let month = plan(
        &db,
        "SELECT entity_id, COUNT(*) FROM plays WHERE entity_kind = 'track'
         AND played_at >= '2026-12-01' AND played_at < '2027-01-01' GROUP BY entity_id",
    )
    .await;
    assert!(month.contains("idx_plays_at"), "{month}");
}
