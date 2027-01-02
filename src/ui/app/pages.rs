//! The pages of the middle pane, and what came with them: lyrics, saving songs, similar songs, history and dragging.
use super::*;
use crate::lyrics;
use crate::save::{Exists, Folders, State};

/// Lyrics scrolled by hand stay there this long before they follow the song again.
const READING: f64 = 5000.0;
/// No more seconds than this pass between two looks at a song that is heard, except when the PC sleeps.
const STEP: f64 = 5.0;
const DAY: u64 = 24 * 60 * 60;
/// Songs shown of each list on the Home page, and on the Played page.
const FEW: usize = 5;
const MANY: usize = 25;
/// Dropped songs added to the queue at once.
const DROPPED: usize = 500;

pub fn track_of(s: &local::Song) -> Track {
    Track { service: Service::Local, id: s.path.to_string_lossy().into(), title: s.title.as_str().into(), artist: s.artist.as_str().into(), secs: s.secs, cover: None }
}

/// The files in a text that the terminal pasted because they were dropped on it; None when it is any other text.
pub fn paths(s: &str) -> Option<Vec<PathBuf>> {
    // Only drives of this PC: a path to another computer would make Windows log in there.
    let drive = |p: &str| p.len() > 3 && p.as_bytes()[0].is_ascii_alphabetic() && p[1..].starts_with(":\\");
    let s = s.trim();
    let mut o = Vec::new();
    for (i, part) in s.split('"').enumerate() {
        if i % 2 == 1 { o.push(part) } else { o.extend(part.split_whitespace()) }
    }
    if !s.contains('"') && drive(s) && !o.iter().all(|p| drive(p)) {
        o = vec![s];
    }
    (!o.is_empty() && o.iter().all(|p| drive(p))).then(|| o.into_iter().map(PathBuf::from).collect())
}

/// Text with a place on this PC or another one in it. That is nobody else's business, so it never becomes a search.
pub fn has_path(s: &str) -> bool {
    let b = s.as_bytes();
    s.contains("\\\\") || b.windows(3).enumerate().any(|(i, w)| w[0].is_ascii_alphabetic() && &w[1..] == b":\\" && (i == 0 || !b[i - 1].is_ascii_alphanumeric()))
}

impl App {
    // ---- rows ----

    pub(super) fn page_rows(&self, p: Page) -> Vec<Row<'_>> {
        let mut o = match p {
            Page::Home => self.home_rows(),
            Page::Playlists => self.library_rows(),
            Page::Explore => self.explore_rows(),
            Page::YouTube => self.youtube_rows(),
            Page::Spotify => self.service_rows(Service::Spotify),
            Page::Podcasts => self.pod_rows(),
            Page::Pc => self.pc_rows(),
            Page::Played => self.played_rows(),
            Page::Settings => self.set_rows(),
        };
        // The refresh button sits on the first heading of a page that can change.
        if self.can_renew(p) && let Some(Row::Head(_, n)) = o.iter_mut().find(|r| matches!(r, Row::Head(_, n) if n.is_empty())) {
            *n = if self.renewing(p) { "refreshing" } else { "refresh" }.into();
        }
        o
    }

    fn can_renew(&self, p: Page) -> bool {
        if p == Page::YouTube && self.set.tube.all {
            return self.tube_can_renew();
        }
        if p == Page::Podcasts {
            return self.pod_can_renew();
        }
        matches!(p, Page::Home | Page::Explore | Page::YouTube | Page::Pc) || (p == Page::Spotify && self.spotify_in())
    }

    fn renewing(&self, p: Page) -> bool {
        match p {
            Page::Home => self.exploring,
            Page::Explore => if let Some((_, v)) = &self.mood { v.is_none() } else { self.exploring },
            Page::YouTube if self.set.tube.all => self.tube_waits(),
            Page::Podcasts => self.pod_renewing(),
            _ => p.service().is_some_and(|s| self.homing[slot(s)]),
        }
    }

    /// Get the page again. What is there stays until the new one has arrived.
    pub(super) fn renew(&mut self) {
        let Mode::Page(p) = self.mode else { return self.say("Only Home, Explore, YouTube, Spotify, Podcasts and This PC can be refreshed.") };
        if !self.can_renew(p) {
            return self.say(if p == Page::Spotify { "Connect Spotify first: press i." } else { "This page is always up to date." });
        }
        if self.renewing(p) {
            return;
        }
        match p {
            Page::Pc => self.page_job(Job::Rescan),
            Page::Podcasts => self.pod_renew(),
            Page::Explore if self.mood.is_some() => self.page_job(Job::Again),
            Page::Home | Page::Explore => {
                self.exploring = true;
                self.cmds.push(Cmd::Explore(None));
            }
            Page::YouTube if self.set.tube.all => self.tube_job(tube::TubeJob::Again),
            _ => _ = p.service().map(|s| self.ask_front(s)),
        }
    }

    /// A service's own home page.
    pub(super) fn service_rows(&self, s: Service) -> Vec<Row<'_>> {
        let head = |t: &str| Row::Head(t.into(), String::new());
        let on = matches!(self.accounts[slot(s)], Account::In(_));
        let mut o = Vec::new();
        if !on {
            o.push(head(if s == Service::YouTube { "YOUTUBE" } else { "SPOTIFY" }));
            o.push(Row::Do(Job::Press('i'), if s == Service::YouTube { "Sign in for your own mixes and suggestions" } else { "Connect Spotify (needs Premium)" }.into(), Some(s)));
            if s == Service::Spotify {
                o.push(Row::Note("Then your liked songs, mixes and playlists are here. Without it, paste the songs of a playlist here (ctrl+V): they play from YouTube.".into()));
            }
            o.push(Row::Blank);
        }
        match &self.homes[slot(s)] {
            None if s == Service::YouTube || on => o.extend([head(if on { s.name() } else { "FOR EVERYONE" }), Row::Note(format!("Getting this from {}...", s.name())), Row::Blank]),
            None => {}
            Some(Err(e)) => o.extend([head("NOT HERE YET"), Row::Warn(e.clone()), Row::Do(Job::Again, "Try again".into(), None), Row::Blank]),
            Some(Ok(v)) => {
                for (n, shelf) in v.iter().enumerate() {
                    o.push(Row::Head(shelf.name.to_uppercase(), String::new()));
                    o.extend(shelf.items.iter().enumerate().map(|(i, x)| self.shelf_row(n, x, i)));
                    o.push(Row::Blank);
                }
            }
        }
        let mine: Vec<usize> = (0..self.shelves.len()).filter(|i| !self.shelves[*i].guest && match self.shelves[*i].id {
            ListId::YouTube(_) => s == Service::YouTube,
            ListId::Spotify(_) => s == Service::Spotify,
            _ => false,
        }).collect();
        if !mine.is_empty() {
            o.push(head(&format!("YOUR {} PLAYLISTS", s.name().to_uppercase())));
            o.extend(mine.into_iter().map(Row::Shelf));
            o.push(Row::Blank);
        }
        let played: Vec<Row> = self.recent.iter().enumerate().filter(|(_, t)| t.service == s).take(8).map(|(i, t)| Row::Song(t, From::Recent(i))).collect();
        if !played.is_empty() {
            o.push(head(&format!("PLAYED FROM {}", s.name().to_uppercase())));
            o.extend(played);
        }
        o
    }

    fn home_rows(&self) -> Vec<Row<'_>> {
        let head = |t: &str| Row::Head(t.into(), String::new());
        let go = |p: Page, t: &str| Row::Do(Job::Go(p), t.into(), None);
        let mut o = vec![Row::Logo, Row::Find, Row::Blank];
        if !self.recent.is_empty() {
            o.push(head("RECENTLY PLAYED"));
            o.extend(self.recent.iter().take(FEW).enumerate().map(|(i, t)| Row::Song(t, From::Recent(i))));
            o.extend([go(Page::Played, "Everything you played"), Row::Blank]);
        }
        o.extend(self.follow_home());
        o.extend([head("PLAYLISTS"), Row::Do(Job::NewList, "New playlist".into(), None)]);
        let lists = self.shelves.iter().enumerate().filter(|(_, f)| !f.guest && !matches!(f.id, ListId::Downloads | ListId::Local));
        o.extend(lists.take(FEW).map(|(i, _)| Row::Shelf(i)));
        o.extend([go(Page::Playlists, "All playlists"), Row::Blank, head("EXPLORE")]);
        match &self.explore {
            Some(Ok(v)) => {
                // Songs first: they play at once.
                let songs = |s: &explore::Shelf| s.items.iter().any(|x| matches!(x, explore::Item::Song(_)));
                let n = v.iter().position(songs).unwrap_or(0);
                if let Some(s) = v.get(n) {
                    o.extend((0..s.items.len().min(FEW)).map(|i| self.shelf_row(n, &s.items[i], i)));
                }
            }
            Some(Err(_)) => o.push(Row::Note("YouTube's suggestions didn't arrive.".into())),
            None => o.push(Row::Note("Getting what is new...".into())),
        }
        o.extend([go(Page::Explore, "New songs, charts and moods"), Row::Blank]);
        if !self.most.is_empty() {
            o.push(head("MOST PLAYED IN THE LAST 30 DAYS"));
            o.extend(self.most.iter().take(FEW).enumerate().map(|(i, t)| Row::Song(t, From::Most(i))));
            o.push(Row::Blank);
        }
        o.extend([head("MORE"), Row::Do(Job::Press('W'), "Describe what you want to hear".into(), None), go(Page::Podcasts, "Podcasts"), go(Page::Pc, "This PC: downloads and your own music"), go(Page::Settings, "Settings")]);
        o.push(self.follow_link());
        o
    }

    fn shelf_row<'a>(&self, s: usize, item: &'a explore::Item, i: usize) -> Row<'a> {
        match item {
            explore::Item::Song(t) => Row::Song(t, From::Shelf(s, i)),
            explore::Item::List { .. } => Row::Open(s, i),
        }
    }

    /// The shelves that `Row::Open` and `From::Shelf` count in.
    pub fn front(&self) -> &[explore::Shelf] {
        let of = match &self.mood {
            Some((_, v)) if self.mode == Mode::Page(Page::Explore) => v,
            _ => match self.mode {
                Mode::Page(Page::YouTube) => &self.homes[slot(Service::YouTube)],
                Mode::Page(Page::Spotify) => &self.homes[slot(Service::Spotify)],
                _ => &self.explore,
            },
        };
        of.as_ref().and_then(|r| r.as_ref().ok()).map_or(&[], |v| v)
    }

    fn explore_rows(&self) -> Vec<Row<'_>> {
        let mut o = Vec::new();
        let what = match &self.mood {
            Some((i, v)) => {
                let name = self.moods.get(*i).map_or("", |m| &m.name);
                o.extend([Row::Head(name.to_uppercase(), String::new()), Row::Do(Job::AllExplore, "Back to Explore".into(), None), Row::Blank]);
                v
            }
            None => &self.explore,
        };
        match what {
            None => o.push(Row::Note("Getting this from YouTube...".into())),
            Some(Err(e)) => o.extend([Row::Warn(e.clone()), Row::Do(Job::Again, "Try again".into(), None)]),
            Some(Ok(v)) => {
                for (s, shelf) in v.iter().enumerate() {
                    o.push(Row::Head(shelf.name.to_uppercase(), String::new()));
                    o.extend(shelf.items.iter().enumerate().map(|(i, x)| self.shelf_row(s, x, i)));
                    o.push(Row::Blank);
                }
            }
        }
        if self.mood.is_none() && !self.moods.is_empty() {
            o.push(Row::Head("MOODS AND GENRES".into(), String::new()));
            o.extend(self.moods.iter().enumerate().map(|(i, m)| Row::Do(Job::Mood(i), m.name.clone(), None)));
        }
        o
    }

    fn pc_rows(&self) -> Vec<Row<'_>> {
        let mut o = Vec::new();
        if !self.items.is_empty() {
            let left = self.items.iter().filter(|i| busy(&i.state)).count();
            o.push(Row::Head("SAVING".into(), if left > 0 { format!("{left} to go") } else { "done".into() }));
            o.extend((0..self.items.len()).map(Row::Save));
            if left > 0 {
                o.push(Row::Do(Job::StopSaving, "Stop all of them".into(), None));
            }
            if left < self.items.len() {
                o.push(Row::Do(Job::ClearDone, "Clear the finished ones".into(), None));
            }
            o.push(Row::Blank);
        }
        o.append(&mut self.offline_lists());
        o.push(Row::Head("ON THIS PC".into(), String::new()));
        o.extend(self.shelves.iter().enumerate().filter(|(_, f)| matches!(f.id, ListId::Downloads | ListId::Local | ListId::Saved)).map(|(i, _)| Row::Shelf(i)));
        o.extend([Row::Note("Press d on any YouTube song to save it here.".into()), Row::Blank, Row::Head("FOLDERS WITH YOUR MUSIC".into(), String::new())]);
        if let Some(n) = self.scanning {
            o.push(Row::Note(format!("Looking through your folders: {}", count(n, "song"))));
        }
        o.extend(self.set.folders.iter().enumerate().map(|(i, f)| Row::Do(Job::DropFolder(i), format!("Stop using {}", f.display()), None)));
        o.push(Row::Do(Job::Folder, "Add a folder".into(), None));
        if !self.set.folders.is_empty() {
            o.push(Row::Do(Job::Rescan, "Look for new music now".into(), None));
        }
        o.push(Row::Note("You can also drop music files, folders and playlist files on this window.".into()));
        o
    }

    fn played_rows(&self) -> Vec<Row<'_>> {
        if self.recent.is_empty() {
            return vec![Row::Blank, Row::Note("Songs you play show up here. The list stays on this PC.".into())];
        }
        let mut o = vec![Row::Head("RECENTLY PLAYED".into(), String::new())];
        o.extend(self.recent.iter().enumerate().map(|(i, t)| Row::Song(t, From::Recent(i))));
        if !self.most.is_empty() {
            o.extend([Row::Blank, Row::Head("MOST PLAYED IN THE LAST 30 DAYS".into(), String::new())]);
            o.extend(self.most.iter().enumerate().map(|(i, t)| Row::Song(t, From::Most(i))));
        }
        o.extend([Row::Blank, Row::Do(Job::ClearPlayed, "Clear this history".into(), None)]);
        o
    }

    fn set_rows(&self) -> Vec<Row<'_>> {
        use SetRow::*;
        let head = |t: &str| Row::Head(t.into(), String::new());
        let press = |c, t: &str| Row::Do(Job::Press(c), t.into(), None);
        let mut o = vec![head("PLAYING")];
        o.extend([Fade, Beat, Switch, Endless, Skip, Lyrics].map(Row::Set));
        o.push(press('N', "Focus: work and breaks in turns"));
        o.push(Row::Set(Even));
        o.extend([press('E', "Equalizer"), press('S', "Surround sound"), press('y', if self.set.karaoke.on { "Turn karaoke off" } else { "Karaoke" }), Row::Set(Singer), press('Y', "Speed, pitch and repeating a part"), Row::Blank, head("DOWNLOADS")]);
        o.extend([Dir, Name, Folders, AtOnce, Exists, PlaySaved, Tags, Cover, Words, Battery, Metered].map(Row::Set));
        o.extend([Row::Blank, head("HEADPHONES")]);
        o.extend([EarOut, Gone, Apart].map(Row::Set));
        o.push(press('U', "Battery and switches"));
        o.extend([Row::Blank, head("LOOK")]);
        o.extend([Density, Effects, Turns, Ambient].map(Row::Set));
        o.extend([press('t', "Themes"), press('v', "Visualizers"), Row::Blank, head("OTHER"), Row::Set(Listen), press('i', "Accounts and memory"), press('C', "Listen together"), press('?', "Every key")]);
        o
    }

    /// Name, value and explanation of a setting.
    pub fn setting(&self, r: SetRow) -> (&'static str, String, &'static str) {
        let (s, d) = (&self.set, &self.set.saving);
        let on = |b: bool| if b { "on" } else { "off" }.to_string();
        match r {
            SetRow::Fade => ("Smooth change", if s.fade == 0 { "off".into() } else { format!("{} s", s.fade) }, "one song fades into the next"),
            SetRow::Beat => self.mix_row(),
            SetRow::Switch => ("Fade on a switch", if s.switch == 0 { "off".into() } else { format!("{} s", s.switch) }, "when you choose another song in the middle of one"),
            SetRow::Endless => ("Never stop", on(s.endless), "similar songs follow, unless the list repeats"),
            SetRow::Skip => ("Skip talking", on(s.skip), "leaves out intros and talking in music videos"),
            SetRow::Lyrics => ("Lyrics", on(s.lyrics), "looked up on lrclib.net by title and artist"),
            SetRow::Singer => ("Singer down", format!("{}%", s.karaoke.strength.min(100)), "how much of the voice karaoke takes away"),
            SetRow::Dir => ("Folder", d.dir.as_ref().map_or("Music\\TermiPlay".into(), |p| p.display().to_string()), ""),
            SetRow::Name => ("File name", d.name.clone(), ""),
            SetRow::Folders => ("Sort into", match d.folders { Folders::None => "one folder", Folders::Artist => "artists", Folders::Playlist => "playlists" }.into(), "a folder for each artist or playlist"),
            SetRow::AtOnce => ("At once", d.at_once.to_string(), "how many songs are saved together"),
            SetRow::Exists => ("Saved before", match d.exists { Exists::Skip => "keep it", Exists::Replace => "replace it", Exists::Both => "keep both" }.into(), "when the file is there already"),
            SetRow::PlaySaved => ("Play the file", on(d.play_saved), "saved songs play without the internet"),
            SetRow::Tags => ("Song details", on(d.tags), "title and artist inside the file"),
            SetRow::Cover => ("Cover", on(d.cover), "the picture inside the file"),
            SetRow::Words => ("Lyrics file", on(d.lyrics), "lyrics beside the song, as .lrc"),
            SetRow::Density => ("Song rows", if s.roomy { "roomy" } else { "compact" }.into(), ""),
            SetRow::Effects => ("Effects", s.effects.clone(), "full, calm or off"),
            SetRow::Focus(l) => s.focus.line(l),
            SetRow::Turns => ("New visualizer", match s.visualizer_turns.as_str() { "song" => "every song", "time" => "every 30 s", _ => "never" }.into(), "changes by itself"),
            SetRow::Ambient => ("Ambient light", self.ambient_set().into(), "the cover's colours around the edges: off, soft or full"),
            SetRow::Speed | SetRow::Pitch | SetRow::Loop => self.practice_row(r),
            SetRow::Smart(r) => self.smart_setting(r),
            SetRow::Talk => self.pod_speed_row(),
            SetRow::Listen => ("Listen ahead", on(s.listen == Some(true)), "listen to the music on this PC in the background, to find songs by a description"),
            SetRow::Even => self.even_row(),
            SetRow::EarOut | SetRow::Gone | SetRow::Apart => self.habit_row(r),
            SetRow::Battery | SetRow::Metered => self.offline_setting(r),
        }
    }

    /// Whether left and right change it; the others are typed.
    pub fn steps(r: SetRow) -> bool {
        !matches!(r, SetRow::Dir | SetRow::Name | SetRow::Smart(smart::SmartRow::Words(_)))
    }

    pub(super) fn set_change(&mut self, r: SetRow, d: i32) {
        fn turn<T: Copy + PartialEq>(all: [T; 3], now: T, d: i32) -> T {
            let n = all.iter().position(|x| *x == now).unwrap_or(0) as i32;
            all[(n + d).rem_euclid(3) as usize]
        }
        let mixed = self.set.mixes();
        let (s, v) = (&mut self.set, d.signum());
        match r {
            // Enter goes round, the arrows stop at the ends.
            SetRow::Fade => s.fade = (s.fade as i32 + d.clamp(-1, 1)).clamp(0, 12) as u8,
            SetRow::AtOnce => s.saving.at_once = (s.saving.at_once as i32 + v).clamp(1, 4) as u8,
            SetRow::Switch => s.switch = (s.switch as i32 + d.clamp(-1, 1)).clamp(0, 12) as u8,
            SetRow::Endless => s.endless = !s.endless,
            SetRow::Beat => s.beat = !s.beat,
            SetRow::Skip => s.skip = !s.skip,
            SetRow::Lyrics => {
                s.lyrics = !s.lyrics;
                let now = self.now().cloned().filter(|_| self.set.lyrics);
                self.lyrics = None;
                self.cmds.extend(now.map(Cmd::Lyrics));
            }
            SetRow::Singer => {
                s.karaoke.strength = (s.karaoke.strength.min(100) as i32 + v * 10).clamp(0, 100) as u16;
                self.cmds.push(Cmd::Karaoke);
            }
            SetRow::Folders => s.saving.folders = turn([Folders::None, Folders::Artist, Folders::Playlist], s.saving.folders, v),
            SetRow::Exists => s.saving.exists = turn([Exists::Skip, Exists::Replace, Exists::Both], s.saving.exists, v),
            SetRow::PlaySaved => s.saving.play_saved = !s.saving.play_saved,
            SetRow::Tags => s.saving.tags = !s.saving.tags,
            SetRow::Cover => s.saving.cover = !s.saving.cover,
            SetRow::Words => s.saving.lyrics = !s.saving.lyrics,
            SetRow::Density => return self.job(Job::Density),
            SetRow::Effects => return self.next_effects(),
            SetRow::Speed | SetRow::Pitch | SetRow::Loop => return self.practice_change(r, d),
            SetRow::Focus(l) => s.focus.change(l, d),
            SetRow::Talk => return self.pod_speed(d),
            SetRow::Turns => s.visualizer_turns = turn(["never", "song", "time"], match s.visualizer_turns.as_str() { "song" => "song", "time" => "time", _ => "never" }, v).into(),
            SetRow::Ambient => return self.next_ambient(d),
            SetRow::Smart(r) => return self.smart_change(r, d),
            SetRow::Listen => {
                s.listen = Some(s.listen != Some(true));
                self.cmds.push(Cmd::Learn);
            }
            SetRow::Even => {
                s.even = !s.even;
                self.cmds.push(Cmd::Even);
            }
            SetRow::EarOut | SetRow::Gone | SetRow::Apart => self.habit_change(r),
            SetRow::Battery => s.offline.battery = !s.offline.battery,
            SetRow::Metered => s.offline.metered = !s.offline.metered,
            SetRow::Dir => {
                let was = s.saving.dir.as_ref().map_or(String::new(), |p| p.display().to_string());
                self.ask(Ask::SaveDir);
                self.path = was;
                return;
            }
            SetRow::Name => {
                let was = s.saving.name.clone();
                self.ask(Ask::SaveName);
                self.path = was;
                return;
            }
        }
        self.cmds.push(Cmd::Save);
        if self.set.mixes() != mixed {
            // For a mix the next song has to be listened to before it plays.
            self.cmds.push(Cmd::Learn);
        }
        let (name, value, _) = self.setting(r);
        self.say(format!("{name}: {value}."));
    }

    // ---- karaoke ----

    /// Turn the singer down, with the words in the middle; or bring the singer back.
    pub(super) fn karaoke(&mut self) {
        let on = !self.set.karaoke.on;
        self.set.karaoke.on = on;
        self.cmds.push(Cmd::Karaoke);
        let opened = std::mem::take(&mut self.karaoke_opened);
        if !on {
            if opened && self.mode == Mode::Lyrics {
                self.close_overlay();
            }
            return self.say("Karaoke is off.");
        }
        self.karaoke_told = None;
        let none = matches!(self.lyrics, Some(Lyrics::None | Lyrics::Instrumental)) || !self.set.lyrics;
        if !none && self.mode != Mode::Lyrics {
            self.overlay(Mode::Lyrics);
            self.karaoke_opened = true;
        }
        self.say(match (self.set.karaoke.strength, none) {
            (0, _) => "Karaoke is on, but takes nothing away: \"Singer down\" in Settings is at 0%.",
            (_, true) => "Karaoke is on, without words. It works best with a voice in the middle.",
            _ => "Karaoke is on. It works best with songs whose voice is in the middle.",
        });
    }

    /// Once for each song, when karaoke can't do much for it.
    pub fn karaoke_found(&mut self, f: crate::karaoke::Found) {
        if !self.set.karaoke.on || self.pending.is_some() {
            return;
        }
        let (Some(m), Some(id)) = (f.say(), self.now().map(|t| t.id.clone())) else { return };
        if self.karaoke_told.as_ref() != Some(&id) {
            self.karaoke_told = Some(id);
            self.say(m);
        }
    }

    // ---- lyrics ----

    /// The lyrics as they fit into the pane: the number of the line, and a piece of it.
    pub fn lyric_rows(&self, p: usize) -> Vec<(usize, String)> {
        let room = self.width_of(p).saturating_sub(6).max(8);
        let each = |t: &str, i: usize| lines(t, room).into_iter().map(move |l| (i, l)).collect::<Vec<_>>();
        match &self.lyrics {
            Some(Lyrics::Timed(v)) => v.iter().enumerate().flat_map(|(i, l)| each(&l.text, i)).collect(),
            Some(Lyrics::Plain(v)) => v.iter().enumerate().flat_map(|(i, l)| each(l, i)).collect(),
            _ => Vec::new(),
        }
    }

    /// The line that is sung now.
    pub fn lit(&self) -> Option<usize> {
        match &self.lyrics {
            Some(Lyrics::Timed(v)) => lyrics::current(v, self.at),
            _ => None,
        }
    }

    pub(super) fn follow_lyrics(&mut self) {
        if self.t - self.read_at < READING || !matches!(self.lyrics, Some(Lyrics::Timed(_))) {
            return;
        }
        let lit = self.lit();
        if self.lit_was == lit {
            return;
        }
        self.lit_was = lit;
        for p in [1, 2] {
            if p == 1 && self.mode != Mode::Lyrics {
                continue;
            }
            let rows = self.lyric_rows(p);
            let at = lit.and_then(|l| rows.iter().position(|r| r.0 == l)).unwrap_or(0);
            self.off[p] = at.saturating_sub(self.lines(p) / 2).min(rows.len().saturating_sub(self.lines(p)));
        }
    }

    pub(super) fn scroll_lyrics(&mut self, p: usize, d: isize) {
        let most = self.lyric_rows(p).len().saturating_sub(self.lines(p));
        self.off[p] = self.off[p].saturating_add_signed(d).min(most);
        self.read_at = self.t;
        self.lit_was = None;
    }

    pub(super) fn go_to_line(&mut self, i: usize) {
        if let Some(Lyrics::Timed(v)) = &self.lyrics {
            if let Some(at) = v.get(i).map(|l| l.at as f64) {
                self.read_at = -9999.0;
                self.seek(at);
            }
        }
    }

    // ---- while a song plays ----

    /// A song has started: everything about the one before is over.
    pub(super) fn fresh_song(&mut self, t: &Track) {
        (self.listened, self.counted, self.faded, self.more) = (0.0, false, None, false);
        (self.asked_for, self.asking) = (None, false);
        (self.lyrics, self.read_at, self.lit_was) = (None, -9999.0, None);
        self.talk.clear();
        self.all_talk.clear();
        self.off[2] = 0;
        if self.mode == Mode::Lyrics {
            self.off[1] = 0;
        }
        // An episode has neither words nor parts that are left out.
        if t.service == Service::Podcast {
            self.lyrics = Some(Lyrics::None);
            return;
        }
        if self.set.lyrics {
            self.cmds.push(Cmd::Lyrics(t.clone()));
        }
        if self.set.skip && t.service == Service::YouTube {
            self.cmds.push(Cmd::Parts(t.clone()));
        }
    }

    /// What has to happen at certain places of a song.
    pub(super) fn along(&mut self, ms: f64) {
        self.follow_lyrics();
        self.mix_step();
        if !self.sounding() {
            return;
        }
        let Some(now) = self.now().cloned().filter(|t| t.service != Service::Podcast) else { return };
        // While the PC slept nothing was heard.
        let secs = (ms / 1000.0).min(STEP);
        self.listened += secs * self.pace();
        if !self.counted && history::counts(now.secs, self.listened) {
            self.counted = true;
            self.history.heard(&now, crate::smart::local(self.clock));
            self.cmds.push(Cmd::SaveHistory);
            self.show_history();
        }
        self.scrobble_along(&now, secs);
        // Whoever has marked where a part starts wants to hear the rest up to its end.
        if self.pending.is_some() || self.follows() || self.looping() || matches!(self.practice.part, Some((_, None))) {
            return;
        }
        if self.set.skip {
            if let Some(to) = crate::skip::jump(&self.talk, self.at) {
                // Once: whoever goes back into it wants to hear it.
                let at = self.at;
                self.talk.retain(|p| !(p.from as f64 <= to && p.to as f64 > at));
                if now.secs > 0 && to >= now.secs as f64 - 1.0 {
                    return self.hear(Event::Ended);
                }
                self.seek(to);
                return self.say("Skipped a part without music.");
            }
        }
        let left = (now.secs as f64 - self.at) / self.pace();
        if now.secs == 0 || self.queue.repeat == Repeat::Song || self.sleep == Some(Sleep::AfterSong) {
            return;
        }
        let next = self.next_up();
        if left < 45.0 && self.ask_similar() {
            return;
        }
        // Songs hardly longer than the change itself are played whole.
        let fade = self.set.fade as f64;
        if fade == 0.0 || left > fade || self.mixing() || (now.secs as f64) < fade * 3.0 || self.faded.as_ref() == Some(&now.id) {
            return;
        }
        // Spotify's own player can't play two songs at once.
        let own = |t: &Track| matches!(t.service, Service::Spotify | Service::Apple) && self.spotify_in() && !self.borrowed;
        if own(&now) && next.as_ref().is_some_and(|p| own(&p.track)) {
            return;
        }
        if let Some(p) = next.filter(|p| p.track.service != Service::Podcast && matches!(&self.prep, Some((t, Ready::Yes)) if *t == p.track)) {
            self.faded = Some(now.id);
            self.cmds.push(Cmd::Fade(left.max(0.5) as f32));
            self.launch(Some(p.clone()), p.track, 0.0, true);
        }
    }

    /// Ask for similar songs when the queue ends with this one, once for each song.
    pub(super) fn ask_similar(&mut self) -> bool {
        let Some(now) = self.now().cloned() else { return false };
        if self.follows() || self.next_up().is_some() || !self.goes_on() || self.asked_for.as_ref() == Some(&now.id) {
            return false;
        }
        (self.asked_for, self.asking) = (Some(now.id.clone()), true);
        self.cmds.push(Cmd::Similar(now));
        true
    }

    /// Similar songs were asked for and aren't here yet, so the music goes on soon.
    pub(super) fn more_is_coming(&self) -> bool {
        self.asking && self.similar_follow()
    }

    /// Similar songs come after this one, as far as is known now.
    pub(super) fn similar_follow(&self) -> bool {
        let none = !self.asking && self.now().is_some_and(|t| self.asked_for.as_ref() == Some(&t.id));
        self.goes_on() && !none
    }

    /// Similar songs may follow: wanted, and nothing repeats.
    fn goes_on(&self) -> bool {
        self.set.endless && !self.pod_on() && self.queue.repeat != Repeat::Song && !self.queue.loops()
    }

    /// Another window saved songs too.
    pub fn show_downloads(&mut self) {
        self.refresh(ListId::Downloads);
    }

    pub fn show_history(&mut self) {
        self.held(1, |a| {
            a.recent = a.history.recent(MANY);
            a.most = a.history.most(MANY, Some(crate::smart::local(a.clock).saturating_sub(30 * DAY))).into_iter().map(|m| m.0).collect();
        });
    }

    // ---- saving songs ----

    /// Save these songs; the ones from Spotify as YouTube has them.
    pub(super) fn save_songs(&mut self, mut tracks: Vec<Track>, list: &str) {
        if self.pod_out(&mut tracks) {
            return;
        }
        let one = (tracks.len() == 1).then(|| cut(&tracks[0].title, 40));
        let (mut new, mut ask, mut here) = (0, Vec::new(), 0);
        for t in tracks {
            self.offline_mine(&t);
            let under_way = self.items.iter().any(|i| i.track == t && busy(&i.state));
            if t.service == Service::Local || under_way || (self.set.saving.exists == Exists::Skip && self.downloads.iter().any(|d| d.0 == t && d.1.is_file())) {
                here += 1;
            } else if matches!(t.service, Service::Spotify | Service::Apple) {
                ask.push(t);
            } else {
                new += 1;
                self.items_n += 1;
                let n = self.items_n;
                self.held(1, |a| {
                    a.items.retain(|i| i.track != t);
                    a.items.push(save::Item { n, track: t.clone(), list: list.into(), state: State::Waiting });
                });
                self.cmds.push(Cmd::Download(n, t, list.into()));
            }
        }
        if !ask.is_empty() {
            if self.work.is_some() {
                return self.say("A playlist is still being worked on. Try again when it is done.");
            }
            self.work = Some("Finding the YouTube versions...".into());
            let whose = if ask.iter().all(|t| t.service == Service::Apple) { "Apple Music's" } else { "Spotify's" };
            self.cmds.push(Cmd::Versions(ask, list.into()));
            return self.say(format!("{whose} songs are protected. The YouTube versions are saved instead."));
        }
        self.say(match (one, new) {
            (Some(t), 1) => format!("Saving {t}."),
            (Some(t), _) => format!("{t} is on this PC already."),
            (None, 0) => "All of these songs are on this PC already.".into(),
            (None, n) if here > 0 => format!("Saving {}. {here} are here already.", count(n, "song")),
            (None, n) => format!("Saving {}.", count(n, "song")),
        });
    }

    pub(super) fn saved(&mut self, n: u64, s: State) {
        if self.offline_saved(n, &s) {
            return;
        }
        let Some(i) = self.items.iter().position(|i| i.n == n) else { return };
        // The last word of a song that was just stopped.
        if self.items[i].state == State::Stopped && busy(&s) {
            return;
        }
        let t = self.items[i].track.clone();
        let title = cut(&t.title, 40);
        self.held(1, |a| a.items[i].state = s.clone());
        if let State::Done(path) | State::Here(path) = &s {
            self.offline_mine(&t);
            self.offline_my_file(path);
        }
        match s {
            State::Done(path) => {
                self.downloads.retain(|d| d.0 != t);
                self.downloads.insert(0, (t, path));
                self.refresh(ListId::Downloads);
                self.cmds.push(Cmd::SaveDownloads);
                let left = self.items.iter().filter(|i| busy(&i.state)).count();
                self.say(if left > 0 { format!("Saved {title}. {left} to go.") } else { format!("Saved {title}.") });
            }
            State::Here(path) => self.say(format!("{} is in the folder already, so nothing was changed.", path.file_name().unwrap_or_default().to_string_lossy())),
            State::Failed(e) => self.warn(format!("{title} wasn't saved. {e}")),
            _ => {}
        }
    }

    /// Stop saving this song, or take it off the list when it is through.
    pub(super) fn drop_item(&mut self, i: usize) {
        let Some(item) = self.items.get(i) else { return };
        if busy(&item.state) {
            self.cmds.push(Cmd::StopDownload(item.n));
            self.items[i].state = State::Stopped;
            return self.say("Stopped. Press enter to go on with it.");
        }
        self.held(1, |a| a.items.remove(i));
    }

    // ---- what enter does on the pages ----

    pub(super) fn page_job(&mut self, j: Job) {
        match j {
            Job::Go(p) => self.show_page(p),
            Job::Tube(j) => self.tube_job(j),
            Job::Press(c) => self.key(Key::Char(c)),
            Job::Mood(i) => {
                if let Some(key) = self.moods.get(i).map(|m| m.key.clone()) {
                    self.mood = Some((i, None));
                    self.cmds.push(Cmd::Explore(Some(key)));
                    self.turn();
                    self.top();
                }
            }
            Job::AllExplore => {
                self.mood = None;
                self.turn();
                self.top();
            }
            Job::Again if self.page.service().is_some() => {
                if let Some(s) = self.page.service() {
                    self.homes[slot(s)] = None;
                    self.ask_front(s);
                }
            }
            Job::Again => match self.mood.as_mut() {
                Some((i, v)) => {
                    *v = None;
                    let key = self.moods.get(*i).map(|m| m.key.clone());
                    self.cmds.push(Cmd::Explore(key));
                }
                None => {
                    self.explore = None;
                    self.cmds.push(Cmd::Explore(None));
                }
            },
            Job::Folder => self.ask(Ask::Folder),
            Job::DropFolder(i) if i < self.set.folders.len() => {
                let f = self.set.folders.remove(i);
                Arc::make_mut(&mut self.music).retain(|s| !s.path.starts_with(&f));
                self.refresh(ListId::Local);
                self.cmds.extend([Cmd::Save, Cmd::Scan]);
                self.say(format!("{} is no longer used. Its files stay where they are.", f.display()));
            }
            Job::Rescan => {
                self.scanning = Some(0);
                self.cmds.push(Cmd::Scan);
            }
            Job::ClearPlayed => {
                self.history.clear();
                self.scrobble_forget();
                self.show_history();
                self.cmds.push(Cmd::SaveHistory);
                self.say("The history is empty.");
            }
            Job::SaveList => {
                let (tracks, name) = (self.list.tracks.clone(), self.list.name.clone());
                if tracks.is_empty() {
                    return self.say("This list has no songs yet.");
                }
                self.close_overlay();
                self.save_songs(tracks, &name);
            }
            Job::KeepList => {
                let f = &mut self.shelves[self.open];
                if let (true, ListId::YouTube(id)) = (f.guest, &f.id) {
                    self.library.playlists.push((id.clone(), f.name.clone()));
                    f.guest = false;
                    self.cmds.push(Cmd::Save);
                    self.say("It is in your playlists now.");
                }
            }
            Job::StopSaving => {
                for i in &mut self.items {
                    if busy(&i.state) {
                        self.cmds.push(Cmd::StopDownload(i.n));
                        i.state = State::Stopped;
                    }
                }
                self.say("Stopped saving.");
            }
            Job::ClearDone => self.items.retain(|i| busy(&i.state)),
            Job::Focus(j) => self.focus_job(j),
            Job::Described(w) => self.described_job(w),
            Job::Offline(j) => self.offline_job(j),
            Job::Scrobble(j) => self.scrobble_job(j),
            Job::Smart(j) => self.smart_job(j),
            Job::Pod(j) => self.pod_job(j),
            Job::Buds(j) => self.buds_job(j),
            _ => {}
        }
    }

    pub(super) fn page_answer(&mut self, a: Ask, text: String) {
        match a {
            Ask::Folder => self.add_folder(PathBuf::from(text)),
            Ask::SaveDir => {
                let p = PathBuf::from(text);
                if !p.is_absolute() {
                    return self.warn("Give the whole path, such as D:\\Music.");
                }
                self.say(format!("New downloads go to {}.", p.display()));
                self.set.saving.dir = Some(p);
                self.cmds.push(Cmd::Save);
            }
            _ if !text.contains("{title}") => self.warn("The file name needs {title} in it."),
            _ => {
                self.say(format!("Files are named like {text}."));
                self.set.saving.name = text;
                self.cmds.push(Cmd::Save);
            }
        }
    }

    fn add_folder(&mut self, p: PathBuf) {
        if !p.is_absolute() {
            return self.warn("Give the whole path, such as D:\\Music.");
        }
        if !self.set.folders.contains(&p) {
            self.set.folders.push(p);
        }
        self.scanning = Some(0);
        self.cmds.extend([Cmd::Save, Cmd::Scan]);
        self.say("Looking for music there. It shows up under This PC.");
    }

    /// Open a list from Explore. It isn't kept in the library unless you ask for it.
    pub(super) fn open_guest(&mut self, s: usize, i: usize) {
        let Some(explore::Item::List { id, name, .. }) = self.front().get(s).and_then(|f| f.items.get(i)) else { return };
        let of = if id.starts_with("spotify:") { Service::Spotify } else { Service::YouTube };
        let (id, name) = (if of == Service::Spotify { ListId::Spotify(id.clone()) } else { ListId::YouTube(id.clone()) }, name.clone());
        self.open_guest_list(of, id, name);
    }

    pub(super) fn open_guest_list(&mut self, of: Service, id: ListId, name: String) {
        let at = self.shelves.iter().position(|f| f.id == id).unwrap_or_else(|| {
            self.shelves.push(Shelf { id, name, service: Some(of), guest: true });
            self.shelves.len() - 1
        });
        self.open_list(at);
        self.go(1);
    }

    /// The list a song on a page belongs to, and its place there, so the rest follows it.
    pub(super) fn page_list(&self, f: From) -> Option<(Arc<List>, usize)> {
        let list = |key: &str, name: &str, tracks: Vec<Track>| self.shared(List { from: key.into(), name: name.into(), tracks });
        match f {
            From::Recent(i) => Some((list("recent", "Recently played", self.recent.clone()), i)),
            From::Most(i) => Some((list("most", "Most played", self.most.clone()), i)),
            From::Tube(i) => self.tube_list(i),
            From::Shelf(s, i) => {
                let shelf = self.front().get(s)?;
                let songs = |n: usize| shelf.items[..n].iter().filter_map(|x| if let explore::Item::Song(t) = x { Some(t.clone()) } else { None });
                let at = songs(i.min(shelf.items.len())).count();
                Some((list("explore", &shelf.name, songs(shelf.items.len()).collect()), at))
            }
            From::Described(i) => Some((self.described.list.clone(), i)),
            From::News(n) => self.follow_list(n),
            _ => None,
        }
    }

    // ---- dragging ----

    /// The mouse went down on a row: if it holds a song, it may be dragged.
    pub fn grab(&mut self, p: usize, i: usize, x: usize, y: usize) {
        self.carry = match self.rows(p).get(i) {
            Some(Row::Song(t, f)) => Some(Carry { track: (*t).clone(), from: *f, x, y, moved: false, over: None }),
            _ => None,
        };
    }

    /// The mouse moved with a song. `on` is the row under it.
    pub fn carry_to(&mut self, x: usize, y: usize, on: Option<(usize, usize)>) {
        let Some((from, was)) = self.carry.as_ref().map(|c| (c.from, (c.x, c.y))) else { return };
        if (x, y) == was {
            return;
        }
        let mut at = 0;
        let pane = self.slots().iter().find_map(|&(p, w)| {
            at += w + 1;
            (x < at).then_some(p)
        });
        let inside = y >= 2 && y < 2 + self.body();
        let over = match pane.filter(|_| inside) {
            Some(0) => {
                let rows = self.rows(0);
                // Among the playlists only an own one takes it.
                let tree = rows.iter().position(|r| matches!(r, Row::Fold(0))).map_or(rows.len(), |f| f - 1);
                if let Some(at) = on.filter(|o| o.0 == 0 && o.1 >= tree) {
                    let own = match rows.get(at.1) {
                        Some(Row::Shelf(n)) => if let ListId::Own(id) = self.shelves[*n].id { Some(Target::Own(id)) } else { None },
                        _ => None,
                    };
                    if let Some(c) = &mut self.carry {
                        (c.x, c.y, c.moved, c.over) = (x, y, true, own);
                    }
                    return;
                }
                let songs = rows.iter().position(|r| matches!(r, Row::Song(_, From::Added(_)))).unwrap_or(0);
                let end = self.queue.added.len();
                Some(Target::Queue(on.filter(|o| o.0 == 0).map_or(end, |o| o.1.saturating_sub(songs).min(end))))
            }
            Some(1) => on.filter(|o| o.0 == 1).and_then(|o| match (self.rows(1).get(o.1), from) {
                (Some(Row::Shelf(n)), _) => match self.shelves[*n].id {
                    ListId::Own(id) => Some(Target::Own(id)),
                    _ => None,
                },
                (Some(Row::Song(_, From::List(j))), From::List(_)) if self.own_open().is_some() => Some(Target::Place(*j)),
                _ => None,
            }),
            _ => None,
        };
        if let Some(c) = &mut self.carry {
            (c.x, c.y, c.moved, c.over) = (x, y, true, over);
        }
    }

    /// The mouse let go.
    pub fn let_go(&mut self) {
        let Some(c) = self.carry.take().filter(|c| c.moved) else { return };
        // The next click is a first click again.
        self.clicked = (-9999.0, None);
        match (c.over, c.from) {
            (Some(Target::Queue(at)), From::Added(u)) => {
                if self.held(0, |a| a.queue.move_to(u, at)) {
                    self.flash = Some((u, self.t));
                }
            }
            (Some(Target::Queue(at)), _) => {
                let uid = self.held(0, |a| a.queue.add_at(&c.track, at));
                self.queue_step();
                self.flash = Some((uid, self.t));
                self.say(format!("Added to the queue: {}. Press u to undo.", cut(&c.track.title, 50)));
            }
            (Some(Target::Own(id)), _) => self.put_into(id, vec![c.track]),
            (Some(Target::Place(j)), From::List(i)) => {
                let moved = self.own_open().map(|p| p.id).and_then(|id| self.own.shift(id, i, j as isize - i as isize));
                if let Some(to) = moved {
                    self.own_changed();
                    self.sel[1] = to;
                    self.fix(1);
                }
            }
            _ => self.say("Drop a song on the queue or on one of your own playlists."),
        }
    }

    /// Songs that came from outside: dropped files, or an order from another terminal.
    fn bring(&mut self, name: String, tracks: Vec<Track>, play: bool) {
        let n = tracks.len();
        let Some(first) = tracks.first().cloned() else { return self.say("There is no music in it.") };
        if play {
            let list = Arc::new(List { from: "brought".into(), name: name.clone(), tracks });
            let pick = if n == 1 { Some(self.queue.pick_single(&first)) } else { self.queue.pick_in_list(&list, 0) };
            if let Some(p) = pick {
                self.play(p);
            }
            return;
        }
        self.held(0, |a| tracks.iter().take(DROPPED).for_each(|t| {
            a.queue.add(t, false);
            a.queue_step();
        }));
        self.say(format!("Added to the queue: {}.", if n == 1 { cut(&first.title, 50) } else { count(n.min(DROPPED), "song") }));
    }

    /// Like keeping a song, but never the other way round.
    pub fn like(&mut self) -> String {
        match self.now().cloned() {
            None => self.say("Nothing is playing."),
            Some(t) if self.library.saved.contains(&t) => self.say(format!("{} is in Saved songs already.", cut(&t.title, 40))),
            Some(t) => self.keep(&t),
        }
        self.msg.clone()
    }

    pub fn louder(&mut self, v: i32, change: bool) {
        self.volume(if change { self.set.volume as i32 + v } else { v });
    }

    /// One line about what is playing.
    pub fn status(&self) -> String {
        let Some(t) = self.now() else { return "Nothing is playing.".into() };
        let state = if self.pending.is_some() { "Starting" } else if self.sounding() { "Playing" } else { "Paused" };
        let by = if t.artist.is_empty() { String::new() } else { format!(" by {}", t.artist) };
        format!("{state}: {}{by}, {} of {}, volume {}%.", t.title, clock(self.at as u32), clock(t.secs), if self.muted { 0 } else { self.set.volume })
    }

    // ---- news for the pages ----

    pub(super) fn page_news(&mut self, e: Event) {
        match e {
            Event::Front(s, r) => {
                // An answer for an account that was signed out since is nobody's business now.
                if !std::mem::take(&mut self.homing[slot(s)]) {
                    return;
                }
                match r {
                    // What was there is better than nothing.
                    Err(e) if matches!(self.homes[slot(s)], Some(Ok(_))) => self.warn(e),
                    r => self.held(1, |a| a.homes[slot(s)] = Some(r)),
                }
            }
            Event::Explore(None, Err(e)) if matches!(self.explore, Some(Ok(_))) => {
                self.exploring = false;
                self.warn(e);
            }
            Event::Explore(None, r) => self.held(1, |a| (a.explore, a.exploring) = (Some(r), false)),
            Event::Explore(Some(key), r) => {
                let now = self.mood.as_ref().and_then(|m| self.moods.get(m.0)).is_some_and(|m| m.key == key);
                if let (true, Some(m)) = (now, self.mood.as_mut()) {
                    m.1 = Some(r);
                    self.fix(1);
                }
            }
            Event::Moods(v) => self.held(1, |a| a.moods = v),
            Event::Tube(n, r) => self.tube_news(n, r),
            // Answers about a song that is no longer playing come too late.
            Event::Lyrics(t, r) => {
                if let Ok(l) = &r {
                    self.tastes.sung(&t, l);
                }
                if self.now() == Some(&t) && self.set.lyrics {
                    self.no_answer = r.is_err();
                    self.lyrics = Some(r.unwrap_or(Lyrics::None));
                    self.lit_was = None;
                    if self.karaoke_opened && self.mode == Mode::Lyrics && matches!(self.lyrics, Some(Lyrics::None | Lyrics::Instrumental)) {
                        self.close_overlay();
                        self.say("There are no words for this song. Karaoke stays on.");
                    }
                }
            }
            Event::Parts(t, v) => {
                if self.now() == Some(&t) {
                    self.talk = v.clone();
                    self.all_talk = v;
                }
            }
            Event::Similar(t, r) => {
                if self.now() == Some(&t) {
                    self.asking = false;
                }
                let more = std::mem::take(&mut self.more);
                if self.now() != Some(&t) || self.pending.is_some() {
                    return;
                }
                if self.next_up().is_some() {
                    // A song was queued in the meantime, and the music waits for one.
                    if more {
                        self.advance_song(true);
                    }
                    return;
                }
                self.asked_for = None;
                match r {
                    Ok(mut v) if self.goes_on() => {
                        v.retain(|s| *s != t && !self.failed.contains(&s.id));
                        if v.is_empty() {
                            self.asked_for = Some(t.id);
                            if more {
                                self.say("The queue has finished. Press space to play it again.");
                            }
                            return;
                        }
                        self.held(0, |a| a.queue.go_on("Similar songs", v));
                        if more {
                            self.advance_song(true);
                        }
                    }
                    _ => {
                        // Not again for this song.
                        self.asked_for = Some(t.id);
                        if more {
                            self.say("The queue has finished. Press space to play it again.");
                        }
                    }
                }
            }
            Event::Download(n, s) => self.saved(n, s),
            Event::Versions(tracks, list, missing) => {
                self.work = None;
                self.save_songs(tracks, &list);
                if missing > 0 {
                    self.warn(format!("{} could not be found on YouTube.", count(missing, "song")));
                }
            }
            Event::Scanned(n) => self.held(1, |a| a.scanning = a.scanning.map(|_| n)),
            Event::Music(v) => {
                let n = v.len();
                for s in &v {
                    self.failed.remove(&track_of(s).id);
                }
                (self.music, self.scanning) = (Arc::new(v), None);
                self.refresh(ListId::Local);
                self.cmds.push(Cmd::Learn);
                if self.mode == Mode::Page(Page::Pc) {
                    self.say(format!("{} in your folders.", count(n, "song")));
                }
            }
            Event::Bring(name, tracks, play) => self.bring(name, tracks, play),
            Event::Described(a) => self.answer_described(*a),
            Event::Offline(n) => self.offline_news(*n),
            _ => {}
        }
    }
}

pub fn busy(s: &State) -> bool {
    matches!(s, State::Waiting | State::Running { .. })
}
