use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Service {
    Spotify,
    YouTube,
    /// A file on this PC; the song's id is its path.
    Local,
    /// Only ever a song of a list: its sound comes from YouTube or Spotify.
    Apple,
    /// An episode of a podcast. Nothing that is meant for songs happens to it.
    Podcast,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::Spotify => "Spotify",
            Service::YouTube => "YouTube",
            Service::Local => "this PC",
            Service::Apple => "Apple Music",
            Service::Podcast => "podcasts",
        }
    }
}

/// A song. Cheap to clone, because lists, the queue and the history all hold copies.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Track {
    pub service: Service,
    pub id: Arc<str>,
    pub title: Arc<str>,
    pub artist: Arc<str>,
    /// Length in seconds; 0 when unknown.
    pub secs: u32,
    /// Address of a small cover picture.
    #[serde(default)]
    pub cover: Option<Arc<str>>,
}

impl PartialEq for Track {
    fn eq(&self, other: &Self) -> bool {
        self.service == other.service && self.id == other.id
    }
}

/// A playlist, or the songs of any list on screen.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct List {
    /// Which list it is; names are not unique. Empty when unknown.
    #[serde(default)]
    pub from: String,
    pub name: String,
    pub tracks: Vec<Track>,
}

impl List {
    /// The same list with the same songs, and nothing about them changed.
    pub fn same(&self, o: &List) -> bool {
        let text = |a: &Arc<str>, b: &Arc<str>| Arc::ptr_eq(a, b) || a == b;
        let song = |(a, b): (&Track, &Track)| a.service == b.service && a.secs == b.secs && text(&a.id, &b.id) && text(&a.title, &b.title) && text(&a.artist, &b.artist) && a.cover == b.cover;
        self.from == o.from && self.name == o.name && self.tracks.len() == o.tracks.len() && self.tracks.iter().zip(&o.tracks).all(song)
    }
}

/// h:mm:ss or m:ss, always with two digits after the first colon.
pub fn clock(secs: u32) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}
