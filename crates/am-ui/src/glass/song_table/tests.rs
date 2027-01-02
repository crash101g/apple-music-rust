use super::*;

#[test]
fn a_column_sorts_and_then_turns_over() {
    let first = sorted_by(SongSort::default(), SongKey::Artist);
    assert!(first.key == SongKey::Artist && !first.descending);
    assert!(sorted_by(first, SongKey::Artist).descending);
    assert!(sorted_by(first, SongKey::Added).descending);
}

#[test]
fn the_columns_share_the_whole_row() {
    for width in [560.0, 859.0, 860.0, 1600.0] {
        let columns = Columns::of(10.0, width);
        let last = columns.date.unwrap_or(columns.time);
        assert!((last.0 + last.1 - 10.0 - width).abs() < 0.01);
        assert!(columns.title.1 > 150.0 && columns.artist.1 > 100.0);
    }
}
