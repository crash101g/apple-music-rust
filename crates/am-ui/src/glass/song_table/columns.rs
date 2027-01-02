/// Width from which the date of addition has its column.
const DATE_FROM: f32 = 860.0;
/// Before the titles: the star of a favourite, or the bars of the song playing.
pub(super) const LEAD: f32 = 34.0;

/// Where each column starts and how wide it is.
pub(super) struct Columns {
    pub(super) title: (f32, f32),
    pub(super) artist: (f32, f32),
    pub(super) album: (f32, f32),
    pub(super) time: (f32, f32),
    pub(super) date: Option<(f32, f32)>,
}

impl Columns {
    pub(super) fn of(left: f32, width: f32) -> Self {
        let date = if width >= DATE_FROM { 104.0 } else { 0.0 };
        let time = 58.0;
        let names = width - LEAD - time - date;
        let (title, artist) = (names * 0.4, names * 0.25);
        let album = names - title - artist;
        let mut at = left + LEAD;
        let mut next = |width: f32| {
            let column = (at, width);
            at += width;
            column
        };
        Self {
            title: next(title),
            artist: next(artist),
            album: next(album),
            time: next(time),
            date: (date > 0.0).then(|| next(date)),
        }
    }
}
