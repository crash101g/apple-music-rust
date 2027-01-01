//! Settings navigation is transient. Only the selected page starts I/O.
use crate::lang::tr;
use crate::{App, Message, Screen, Task};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    General,
    Appearance,
    Playback,
    Quality,
    Effects,
    Immersive,
    MiniPlayer,
    Library,
    Integrations,
    Shortcuts,
    Advanced,
    About,
}

impl Page {
    pub(crate) const CATEGORIES: [Self; 12] = [
        Self::General,
        Self::Appearance,
        Self::Playback,
        Self::Quality,
        Self::Effects,
        Self::Immersive,
        Self::MiniPlayer,
        Self::Library,
        Self::Integrations,
        Self::Shortcuts,
        Self::Advanced,
        Self::About,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::General => tr("General"),
            Self::Appearance => tr("Appearance"),
            Self::Playback => tr("Playback"),
            Self::Quality => tr("Audio Quality"),
            Self::Effects => tr("Audio Effects"),
            Self::Immersive => tr("Immersive Player"),
            Self::MiniPlayer => tr("Mini Player"),
            Self::Library => tr("Library & Downloads"),
            Self::Integrations => tr("Integrations"),
            Self::Shortcuts => tr("Keyboard & Mouse"),
            Self::Advanced => tr("Advanced"),
            Self::About => tr("About"),
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Destination {
    pub page: Option<Page>,
    pub target: Option<&'static str>,
    pub revision: u64,
    pub fresh: bool,
}

impl App {
    pub(crate) fn open_settings(
        &mut self,
        page: Option<Page>,
        target: Option<&'static str>,
    ) -> Task<Message> {
        let changed = self.screen != Screen::Settings || self.preferences.page != page;
        self.preferences = Destination {
            page,
            target,
            revision: self.preferences.revision.wrapping_add(1),
            fresh: self.screen != Screen::Settings,
        };
        if self.screen != Screen::Settings {
            return self.navigate(Screen::Settings);
        }
        if changed {
            self.ahead.clear();
            self.load_preferences()
        } else {
            Task::none()
        }
    }

    pub(crate) fn load_preferences(&self) -> Task<Message> {
        match self.preferences.page {
            Some(Page::Quality) => Task::done(Message::LoadDevices),
            Some(Page::Library) => Task::batch([
                Task::done(Message::LoadDownloads),
                Task::done(Message::MeasureStorage),
            ]),
            _ => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn only_the_active_page_requests_devices_and_storage() {
        let (mut app, _) = App::new(crate::glass::preview_tests::services().await);
        for page in Page::CATEGORIES {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            app.open_settings(Some(page), None).spawn(tx);
            let mut count = 0;
            while let Some(message) = rx.recv().await {
                match message {
                    Message::LoadDevices => assert_eq!(page, Page::Quality),
                    Message::LoadDownloads | Message::MeasureStorage => {
                        assert_eq!(page, Page::Library)
                    }
                    _ => panic!("Unexpected task when opening {page:?}"),
                }
                count += 1;
            }
            assert_eq!(
                count,
                match page {
                    Page::Quality => 1,
                    Page::Library => 2,
                    _ => 0,
                }
            );
        }
        drop(app.dispatch(Message::Back));
        assert!(app.preferences.page.is_none());
        app.services.engine.shutdown();
    }
}
