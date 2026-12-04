pub mod bookmarks;
pub mod browse;
pub mod font;
pub mod i18n;
pub mod kiri;
pub mod page;
pub mod positions;
pub mod prefs;
pub mod search;
pub mod session;
pub mod ui;
pub mod view;

pub(crate) mod engine;
pub(crate) mod io_atomic;
pub(crate) mod legacy;
#[cfg(test)]
mod perf_bench;
pub(crate) mod print;
pub(crate) mod recovery;
pub(crate) mod spool;
#[cfg(test)]
pub(crate) mod test_store;
pub(crate) mod update;

pub use page::{Bitmap, MediaBox, Outline, OutlineItem, PageNo, Quad, Scale, TextLayer, Viewport};
pub use session::{Message, OpenSource, Session};

pub fn boot(session: Session) -> (Session, iced::Task<Message>) {
    session.boot()
}
