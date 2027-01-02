//! Even loudness: what the settings say about it, and which songs are an album that keeps its quiet and its loud ones.
use super::*;

/// Longer ones are collections.
const MOST: usize = 100;

impl App {
    pub(super) fn even_row(&self) -> (&'static str, String, &'static str) {
        ("Even loudness", if self.set.even { "on" } else { "off" }.into(), "quiet and loud songs sound equally loud; on Spotify it changes with the next song")
    }

    /// The songs of the album from which this one is played in order. Empty when it isn't.
    pub fn album(&self, t: &Track) -> Vec<Track> {
        let chosen = self.pending.as_ref().filter(|p| p.track == *t).and_then(|p| p.pick.as_ref()?.list());
        let Some(list) = chosen.or(self.queue.context.as_ref().map(|c| &c.list)).filter(|_| self.set.even && !self.queue.shuffle) else { return Vec::new() };
        let (all, Some(at)) = (&list.tracks, list.tracks.iter().position(|x| x == t)) else { return Vec::new() };
        if t.service != Service::Local {
            let album = list.from.starts_with("OLAK5uy_") || list.from.starts_with("spotify:album:") || (list.from.starts_with("apple:") && list.from.contains("/album/"));
            return if album && all.len() <= MOST { all.clone() } else { Vec::new() };
        }
        // Of the user's own files, those around it that follow each other on the same album.
        let of = |t: &Track| self.music.iter().find(|s| t.service == Service::Local && s.path.as_os_str() == &*t.id).filter(|s| !s.album.is_empty() && s.number > 0);
        let Some(here) = of(t) else { return Vec::new() };
        let follows = |i: usize, number: u32| all.get(i).and_then(of).is_some_and(|s| s.album == here.album && s.number == number);
        let before = (1..=at.min(MOST)).take_while(|n| here.number > *n as u32 && follows(at - n, here.number - *n as u32)).count();
        let after = (1..MOST).take_while(|n| follows(at + n, here.number + *n as u32)).count();
        if before + after == 0 { Vec::new() } else { all[at - before..=at + after].to_vec() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(service: Service, id: &str) -> Track {
        Track { service, id: id.into(), title: id.into(), artist: "b".into(), secs: 200, cover: None }
    }

    fn app(from: &str, tracks: Vec<Track>) -> App {
        let mut a = App::new(Settings::default(), crate::store::Library::default(), 1);
        a.queue.context = Some(crate::queue::Context { order: Arc::new((0..tracks.len() as u32).collect()), list: Arc::new(List { from: from.into(), name: "x".into(), tracks }), pos: 0 });
        a
    }

    #[test]
    fn an_album_is_one_only_when_it_is_played_in_order() {
        let all: Vec<Track> = ["a", "b", "c"].map(|i| song(Service::YouTube, i)).into();
        for (from, album) in [("OLAK5uy_x", true), ("PLx", false), ("own:3", false), ("apple:us/album/1", true), ("apple:us/playlist/1", false)] {
            assert_eq!(app(from, all.clone()).album(&all[1]).len(), if album { 3 } else { 0 }, "{from}");
        }
        let mut a = app("OLAK5uy_x", all.clone());
        assert!(a.album(&song(Service::YouTube, "other")).is_empty());
        a.queue.shuffle = true;
        assert!(a.album(&all[1]).is_empty());
        (a.queue.shuffle, a.set.even) = (false, false);
        assert!(a.album(&all[1]).is_empty());
    }

    #[test]
    fn files_of_an_album_are_found_by_their_numbers() {
        let files = [("1", "One", 1), ("2", "One", 2), ("3", "One", 3), ("4", "Two", 4), ("5", "Two", 9), ("6", "", 10)];
        let mut a = app("local", files.iter().map(|f| song(Service::Local, f.0)).collect());
        a.music = Arc::new(files.iter().map(|f| crate::local::Song { path: f.0.into(), title: f.0.into(), artist: String::new(), album: f.1.into(), number: f.2, secs: 200, size: 1, changed: 1 }).collect());
        let of = |id: &str| a.album(&song(Service::Local, id)).iter().map(|t| t.id.to_string()).collect::<Vec<_>>();
        assert_eq!((of("1"), of("3")), (vec!["1".into(), "2".into(), "3".into()], vec!["1".into(), "2".into(), "3".into()]));
        assert!(of("4").is_empty() && of("5").is_empty() && of("6").is_empty());
    }

    #[test]
    fn the_switch_is_beside_the_equalizer_and_in_the_settings() {
        for page in [Mode::Equalizer, Mode::Page(Page::Settings)] {
            let mut a = app("", Vec::new());
            (a.mode, a.focus) = (page, 1);
            a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Set(SetRow::Even))).unwrap();
            assert!(a.set.even, "on by itself");
            a.cmds.clear();
            a.key(Key::Enter);
            assert!(!a.set.even && a.cmds.contains(&Cmd::Even) && a.cmds.contains(&Cmd::Save), "{:?}", a.cmds);
            assert_eq!(a.msg, "Even loudness: off.");
            a.key(Key::Right);
            assert!(a.set.even);
        }
        // Settings from before have it on.
        assert!(serde_json::from_str::<Settings>(r#"{"volume":50}"#).unwrap().even);
    }
}
