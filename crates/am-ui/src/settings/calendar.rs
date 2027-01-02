//! The calendar is a snapshot. Read only the month being opened, and drop
//! both the snapshot and its pending query when leaving the page.
use super::{App, Message, Screen, Task};
use am_db::listening::calendar::Month;
use chrono::{Days, NaiveDate};
use std::sync::Arc;
use tokio::sync::oneshot;

#[derive(Default)]
pub(crate) struct Calendar {
    request: u64,
    pub(crate) month: Option<Arc<Month>>,
    pub(crate) failed: bool,
    cancel: Option<oneshot::Sender<()>>,
}

impl Calendar {
    pub(crate) fn loading(&self) -> bool {
        self.cancel.is_some()
    }

    pub(crate) fn clear(&mut self) {
        self.cancel = None;
        self.month = None;
        self.failed = false;
        self.request = self.request.wrapping_add(1);
    }

    fn receive(&mut self, id: u64, result: Option<Arc<Month>>) {
        if id != self.request || self.cancel.is_none() {
            return;
        }
        self.cancel = None;
        self.failed = result.is_none();
        if result.is_some() {
            self.month = result;
        }
    }
}

impl App {
    pub(crate) fn open_calendar(&mut self, date: NaiveDate) -> Task<Message> {
        if self.screen != Screen::ListeningCalendar || self.history_mode == crate::HistoryMode::Off
        {
            return Task::none();
        }
        let db = self.db();
        let ready = self.recent.ready(&db);
        let today = chrono::Local::now().date_naive();
        let retained = self
            .recent
            .limit()
            .days()
            .and_then(|days| today.checked_sub_days(Days::new(u64::from(days) - 1)));
        let date = retained.map_or(date, |first| date.max(first)).min(today);
        let (cancel, closed) = oneshot::channel::<()>();
        self.calendar.request = self.calendar.request.wrapping_add(1);
        self.calendar.cancel = Some(cancel);
        self.calendar.failed = false;
        let request = self.calendar.request;
        Task::perform(
            async move {
                let read = async {
                    ready.await.ok()?;
                    let month = am_db::listening::calendar::load(
                        &db,
                        crate::collections::KIND,
                        date,
                        today,
                        retained,
                    )
                    .await
                    .ok()?;
                    Some(Arc::new(month))
                };
                tokio::select! {result=read=>result, _=closed=>None}
            },
            move |result| Message::CalendarLoaded { request, result },
        )
    }

    pub(crate) fn receive_calendar(&mut self, request: u64, result: Option<Arc<Month>>) {
        if self.screen == Screen::ListeningCalendar && self.history_mode != crate::HistoryMode::Off
        {
            self.calendar.receive(request, result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closing_the_calendar_invalidates_even_a_late_error() {
        let (cancel, mut closed) = oneshot::channel();
        let mut view = Calendar {
            request: 1,
            cancel: Some(cancel),
            ..Calendar::default()
        };
        view.receive(0, None);
        assert!(view.loading() && !view.failed);
        view.clear();
        assert_eq!(closed.try_recv(), Err(oneshot::error::TryRecvError::Closed));
        view.receive(1, None);
        assert!(!view.loading() && view.month.is_none() && !view.failed);
    }
}
