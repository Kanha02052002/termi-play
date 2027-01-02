//! "Describe it": a line of words becomes a queue from the user's own songs.
use super::*;
use crate::mood::{State, words::Answer};

const EXAMPLES: [&str; 4] = ["calm, no singing, 2 hours", "happy and fast, 20 songs", "slow songs, 45 minutes", "over 120 bpm for an hour, not sad"];

pub struct Described {
    /// The words as they were typed last.
    pub line: String,
    /// The answer isn't here yet.
    pub busy: bool,
    pub answer: Option<Answer>,
    /// The songs of the answer, as a list that can play.
    pub list: Arc<List>,
    /// Songs that were listened to when the page opened.
    pub known: usize,
}

impl Default for Described {
    fn default() -> Self {
        Described { line: String::new(), busy: false, answer: None, list: Arc::new(List { from: crate::queue::DESCRIBED.into(), name: String::new(), tracks: Vec::new() }), known: 0 }
    }
}

impl App {
    /// The key for it: a new description, also when one is open.
    pub(super) fn describe(&mut self) {
        if self.mode != Mode::Describe {
            self.opened();
            self.overlay(Mode::Describe);
        }
        self.go(1);
        self.ask(Ask::Describe);
    }

    /// Only who uses this page has the songs on this PC listened to, and can switch that off again.
    pub(super) fn opened(&mut self) {
        self.described.known = self.tastes.count();
        if self.set.listen.is_none() {
            self.set.listen = Some(true);
            self.cmds.extend([Cmd::Save, Cmd::Learn]);
        }
    }

    pub(super) fn described_as(&mut self, line: String) {
        if self.mode != Mode::Describe {
            self.opened();
            self.overlay(Mode::Describe);
        }
        let d = &mut self.described;
        (d.line, d.busy, d.answer) = (line.clone(), true, None);
        self.top();
        self.fix(1);
        let songs = self.my_songs();
        self.cmds.push(Cmd::Describe(line, songs));
    }

    /// Every song that is the user's: saved, in playlists made here, on this PC, and played before.
    fn my_songs(&self) -> Vec<Track> {
        self.every_song().collect()
    }

    /// The same one by one: a song that isn't wanted takes no memory.
    pub(super) fn every_song(&self) -> impl Iterator<Item = Track> + '_ {
        let all = self.kept_songs().cloned().chain(self.music.iter().map(track_of)).chain(self.history.recent(usize::MAX));
        all.filter(|t| !self.failed.contains(&t.id))
    }

    /// Those that were saved or put into a playlist, apart from the user's own files.
    pub(super) fn kept_songs(&self) -> impl Iterator<Item = &Track> {
        self.downloads.iter().map(|d| &d.0).chain(&self.library.saved).chain(self.own.all.iter().flat_map(|p| &p.tracks))
    }

    pub(super) fn answer_described(&mut self, a: Answer) {
        // An answer to words that were changed since comes too late.
        if a.line != self.described.line.trim() {
            return;
        }
        self.held(1, |s| {
            let d = &mut s.described;
            d.list = Arc::new(List { from: crate::queue::DESCRIBED.into(), name: cut(&a.line, 40), tracks: a.tracks.clone() });
            (d.busy, d.answer) = (false, Some(a));
        });
        if self.mode == Mode::Describe {
            self.top();
            self.fix(1);
        }
    }

    pub(super) fn describe_rows(&self) -> Vec<Row<'_>> {
        let (d, head) = (&self.described, |t: &str| Row::Head(t.into(), String::new()));
        let go = |w: Wanted, t: String| Row::Do(Job::Described(w), t, None);
        if d.busy {
            return vec![Row::Blank, Row::Note("Looking through your songs...".into())];
        }
        if let Some(a) = &d.answer {
            let mut o = vec![head(&format!("\"{}\"", cut(&a.line, self.width_of(1).saturating_sub(8))))];
            o.extend(a.notes.iter().map(|(n, bad)| if *bad { Row::Warn(n.clone()) } else { Row::Note(n.clone()) }));
            o.push(Row::Blank);
            if !a.tracks.is_empty() {
                let n = count(a.tracks.len(), "song");
                o.extend([go(Wanted::Play, format!("Play {}", if a.tracks.len() == 1 { "this song".into() } else { format!("these {n}") })), go(Wanted::Add, "Add them to the queue".into())]);
            }
            o.push(go(Wanted::Change, "Change the words".into()));
            if matches!(self.tastes.1.now().0, State::Busy | State::Battery | State::Other) {
                o.extend(self.listening().map(Row::Note));
            }
            if !a.tracks.is_empty() {
                o.extend([Row::Blank, head("SONGS")]);
                o.extend(d.list.tracks.iter().enumerate().map(|(i, t)| Row::Song(t, From::Described(i))));
            }
            return o;
        }
        let mut o = vec![head("SAY WHAT YOU WANT TO HEAR"), go(Wanted::New, "Type it".into())];
        o.extend(EXAMPLES.iter().enumerate().map(|(i, e)| go(Wanted::Example(i), e.to_string())));
        o.extend([
            Row::Blank,
            head("WORDS IT KNOWS"),
            Row::Note("Mood: calm, lively, happy, sad, for dancing, for working.".into()),
            Row::Note("Tempo: slow, medium tempo, fast, 120 bpm, over 140 bpm.".into()),
            Row::Note("Singing: with singing, no singing, instrumental.".into()),
            Row::Note("Length: 2 hours, 90 minutes, 20 songs.".into()),
            Row::Note("An artist of your songs, and Spotify, YouTube or this PC. \"Not\" works before each.".into()),
            Row::Blank,
            Row::Note(format!("TermiPlay has listened to {} so far. It learns from every song you play. Nothing of it leaves this PC.", count(d.known, "song"))),
        ]);
        o.extend(self.listening().map(Row::Note));
        o
    }

    /// How far listening to the songs on this PC is.
    pub(super) fn listening(&self) -> Option<String> {
        let (state, known, all, missed) = self.tastes.1.now();
        if state == State::Off {
            let next = if self.tastes.next_too() { ", and to the one that plays next a little before it does" } else { "" };
            return Some(format!("TermiPlay listens to the songs that play{next}. Settings has a switch for listening to all the music on this PC in the background."));
        }
        if all == 0 {
            return None;
        }
        let far = format!("{known} of {} on this PC listened to.", count(all, "song"));
        let more = match state {
            State::Busy => " It goes on in the background. Settings has a switch for it.".into(),
            State::Battery => " It waits until this PC is plugged in.".into(),
            State::Other => " Another TermiPlay window goes on with it.".into(),
            State::Full => format!(" That is as far as it goes: TermiPlay listens to at most {} songs in advance. The others follow when you play them.", crate::mood::AHEAD),
            _ => String::new(),
        };
        let missed = if missed > 0 { format!(" {} can't be read, or {} on a drive that isn't built in.", count(missed, "song"), if missed == 1 { "is" } else { "are" }) } else { String::new() };
        Some(format!("{far}{more}{missed}"))
    }

    pub(super) fn described_job(&mut self, w: Wanted) {
        match w {
            Wanted::New => self.describe(),
            Wanted::Change => {
                self.ask(Ask::Describe);
                self.path = self.described.line.clone();
            }
            Wanted::Example(i) => self.described_as(EXAMPLES.get(i).copied().unwrap_or_default().into()),
            Wanted::Play => {
                self.misses = 0;
                self.play_all(self.described.list.clone());
            }
            Wanted::Add => {
                let l = self.described.list.clone();
                self.held(0, |a| a.queue.add_all(&l.tracks));
                self.queue_step();
                self.say(format!("Added to the queue: {}. Press u to undo.", count(l.tracks.len(), "song")));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mood::words;
    use crate::ui::draw::draw;

    fn app() -> App {
        let saved = (0..30).map(|i| Track { service: if i % 2 == 0 { Service::Spotify } else { Service::YouTube }, id: format!("s{i}").into(), title: format!("Song {i}").into(), artist: if i < 10 { "Nirvana" } else { "Somebody" }.into(), secs: 200, cover: None }).collect();
        App::new(Settings::default(), Library { saved, playlists: Vec::new(), ..Library::default() }, 7)
    }

    fn answer(a: &mut App) {
        for c in std::mem::take(&mut a.cmds) {
            match c {
                Cmd::Describe(l, songs) => a.hear(Event::Described(Box::new(words::answer(&l, &songs, |_| None, |_| false, true, 3)))),
                Cmd::Start(t, _) => a.hear(Event::Started(t)),
                _ => {}
            }
        }
    }

    fn typed(a: &mut App, s: &str) {
        s.chars().for_each(|c| a.key(Key::Char(c)));
        a.key(Key::Enter);
    }

    fn seen(a: &App) -> String {
        let s = draw(a, false);
        (0..s.h).map(|y| s.row(y) + "\n").collect()
    }

    #[test]
    fn words_become_a_queue() {
        let mut a = app();
        a.key(Key::Char('W'));
        assert!(a.mode == Mode::Describe && a.typing == Typing::Line(Ask::Describe));
        assert!(seen(&a).contains("WORDS IT KNOWS"), "{}", seen(&a));
        typed(&mut a, "5 songs by nirvana, purple");
        assert!(seen(&a).contains("Looking through"));
        answer(&mut a);
        let s = seen(&a);
        assert!(s.contains("by Nirvana, 5 songs") && s.contains("Not understood: \"purple\"") && s.contains("Chosen from your 30 songs"), "{s}");
        // Enter plays them.
        a.key(Key::Enter);
        answer(&mut a);
        assert!(&*a.now().unwrap().artist == "Nirvana" && a.queue.upcoming().count() == 4);
        // Into the queue, and other words with the old ones to change.
        let row = |a: &App, w: Wanted| a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Described(x), ..) if *x == w)).unwrap();
        a.sel[1] = row(&a, Wanted::Add);
        a.key(Key::Enter);
        assert_eq!(a.queue.added.len(), 5);
        a.sel[1] = row(&a, Wanted::Change);
        a.key(Key::Enter);
        assert_eq!(a.path, "5 songs by nirvana, purple");
        a.key(Key::Ctrl('u'));
        typed(&mut a, "gibberish");
        answer(&mut a);
        assert!(seen(&a).contains("Nothing of this was understood") && !a.rows(1).iter().any(|r| matches!(r, Row::Song(..))));
        // One song of the answer, and the rest follows it.
        a.key(Key::Char('W'));
        typed(&mut a, "nirvana");
        answer(&mut a);
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(_, From::Described(3)))).unwrap();
        let t = a.described.list.tracks[3].clone();
        a.key(Key::Enter);
        answer(&mut a);
        assert!(a.now() == Some(&t) && a.queue.upcoming().count() == 6);
        a.key(Key::Esc);
        assert_eq!(a.mode, Mode::Page(Page::Home));
    }

    #[test]
    fn each_answer_is_one_step_back() {
        let mut a = app();
        a.play_all(Arc::new(List { from: String::new(), name: "before".into(), tracks: a.library.saved[12..20].to_vec() }));
        answer(&mut a);
        let was = a.now().cloned();
        a.key(Key::Char('W'));
        typed(&mut a, "nirvana");
        answer(&mut a);
        a.described_job(Wanted::Add);
        assert_eq!(a.queue.added.len(), 10);
        a.key(Key::Char('u'));
        assert!(a.queue.added.is_empty());
        a.described_job(Wanted::Play);
        answer(&mut a);
        assert!(&*a.now().unwrap().artist == "Nirvana");
        a.key(Key::Char('u'));
        answer(&mut a);
        assert_eq!((a.now().cloned(), a.queue.upcoming().count()), (was, 7));
    }

    #[test]
    fn music_is_listened_to_only_after_the_page_was_opened() {
        let mut a = app();
        assert_eq!(a.set.listen, None);
        a.key(Key::Char('W'));
        assert!(a.set.listen == Some(true) && a.cmds.iter().any(|c| matches!(c, Cmd::Learn)) && a.cmds.iter().any(|c| matches!(c, Cmd::Save)));
        // Switched off, it stays off.
        (a.set.listen, a.cmds) = (Some(false), Vec::new());
        a.key(Key::Esc);
        a.key(Key::Char('W'));
        assert!(a.set.listen == Some(false) && !a.cmds.iter().any(|c| matches!(c, Cmd::Learn)));
        // The page says how far it is.
        a.resize(209, 52);
        a.key(Key::Esc);
        let list = || (0..3).map(|i| (Track { id: format!("s{i}").into(), ..a_song() }, std::path::PathBuf::from("x")));
        let n = a.tastes.todo(list());
        a.described.answer = None;
        a.described.busy = false;
        for (s, text) in [(State::Busy, "It goes on in the background"), (State::Battery, "waits until this PC is plugged in"), (State::Other, "Another TermiPlay window"), (State::Full, "at most 8000 songs in advance")] {
            n.progress.set(s);
            let all = a.listening().unwrap();
            assert!(all.contains("0 of 3 songs on this PC listened to.") && all.contains(text), "{all}");
        }
        n.progress.miss();
        assert!(a.listening().unwrap().contains("1 song can't be read"));
        a.tastes.nothing();
        a.tastes.read_next(Some(false), true);
        let off = a.listening().unwrap();
        assert!(off.contains("the songs that play. Settings has a switch"), "{off}");
        // Mixing may ask for the next one as well, and then the page says so.
        a.tastes.read_next(None, true);
        let off = a.listening().unwrap();
        assert!(off.contains("the one that plays next") && off.contains("Settings has a switch"), "{off}");
    }

    fn a_song() -> Track {
        Track { service: Service::YouTube, id: "a".into(), title: "A".into(), artist: "B".into(), secs: 200, cover: None }
    }

    #[test]
    fn a_late_answer_changes_nothing_and_every_size_shows_it() {
        for (w, h) in [(64, 18), (80, 24), (120, 30), (209, 52)] {
            let mut a = app();
            a.resize(w, h);
            a.key(Key::Char('W'));
            typed(&mut a, "calm");
            let old = std::mem::take(&mut a.cmds);
            a.key(Key::Char('W'));
            typed(&mut a, "nirvana");
            let new = std::mem::replace(&mut a.cmds, old);
            answer(&mut a);
            assert!(a.described.answer.is_none() && a.described.busy);
            a.cmds = new;
            answer(&mut a);
            assert_eq!(a.described.list.tracks.len(), 10);
            assert!(seen(&a).contains("Play these 10 songs"), "{}", seen(&a));
            // Closed before the answer is here: it waits for the next time.
            a.key(Key::Char('W'));
            typed(&mut a, "nirvana");
            a.key(Key::Esc);
            answer(&mut a);
            assert!(a.mode != Mode::Describe);
        }
    }
}
