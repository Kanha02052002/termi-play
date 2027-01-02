//! Sending what was played to ListenBrainz and Last.fm: the page, and when a song counts. The sending itself is in `crate::scrobble`.
use super::*;
use crate::scrobble::{Listen, News, Order, Play, Secret, Site, State, check};

/// Songs must be longer than this, in seconds.
const SHORT: u32 = 30;
/// A song without a record that starts later than this, in seconds, isn't sent: nobody knows whether its beginning was private.
const BEGUN: f64 = 10.0;

#[derive(Default)]
pub struct Scrobble {
    pub state: State,
    /// Signing in now, and why it didn't work.
    busy: [bool; 2],
    failed: [Option<String>; 2],
    /// Last.fm's key, until its secret is there too.
    key: String,
    /// What was heard of the song that plays. That of one that a break or a room interrupted is kept with its queue.
    pub(super) now: Option<Listen>,
    /// The same of songs that were left in the middle, by their number in the queue.
    pub(super) left: Vec<(u64, Listen)>,
    /// The session had some of that, and whether somebody is signed in isn't known yet.
    unsure: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ScrobbleJob {
    Open,
    Private,
    Page(Site),
    Enter(Site),
    Stop(Site),
    Out(Site),
}

impl App {
    // ---- when a song counts ----

    /// This song starts at `at`. One that goes on keeps what was heard of it before, and when.
    pub(super) fn scrobble_start(&mut self, t: &Track, at: f64) {
        if at <= 0.0 || !self.scrobble.now.as_ref().is_some_and(|l| l.of(t)) {
            let mut l = Listen::new(t);
            if at > BEGUN {
                l.forget();
            } else if at > 0.0 {
                l.now(self.clock, at);
            }
            self.scrobble.now = Some(l);
        }
    }

    /// The song with this number in the queue starts. One that was left in the middle goes on.
    pub(super) fn scrobble_back(&mut self, uid: Option<u64>, t: &Track) {
        // Another queue can have a song with the same number.
        if let Some(i) = self.scrobble.left.iter().position(|l| Some(l.0) == uid && l.1.of(t)) {
            self.scrobble.now = Some(self.scrobble.left.remove(i).1);
        }
    }

    /// The same song plays once more from its start, and may count once more.
    pub(super) fn scrobble_again(&mut self) {
        if let Some(t) = self.now().cloned() {
            self.scrobble_start(&t, 0.0);
        }
    }

    /// For the next start of the program: only what goes on then, and only while somebody is signed in.
    pub(super) fn scrobble_kept(&self, l: Option<&Listen>, q: &Queue, at: f64) -> Option<Listen> {
        l.filter(|l| self.scrobble_saves() && at > 0.0 && q.playing().is_some_and(|t| l.of(t))).cloned()
    }

    pub(super) fn scrobble_left(&self, q: &Queue) -> Vec<(u64, Listen)> {
        self.scrobble.left.iter().filter(|l| self.scrobble_saves() && q.added.iter().any(|e| e.uid == l.0 && l.1.of(&e.track))).cloned().collect()
    }

    fn scrobble_saves(&self) -> bool {
        self.scrobble.unsure || self.scrobble.state.names.iter().any(Option::is_some)
    }

    pub(super) fn scrobble_restore(&mut self, now: Option<Listen>, left: Vec<(u64, Listen)>) {
        self.scrobble.unsure |= now.is_some() || !left.is_empty() || self.focus_listens().next().is_some();
        self.scrobble.left.extend(left);
        if now.is_some() {
            self.scrobble.now = now;
        }
    }

    /// Nothing about what was heard until now is kept. Songs of which a part is forgotten are never sent: it may have been private.
    pub(super) fn scrobble_forget(&mut self) {
        self.scrobble.now.iter_mut().chain(self.scrobble.left.iter_mut().map(|l| &mut l.1)).for_each(Listen::forget);
        self.room_listen().into_iter().for_each(Listen::forget);
        self.focus_listens().for_each(Listen::forget);
    }

    /// This song was heard for so many seconds more. Whether any of it was private is decided where all windows write it down.
    pub(super) fn scrobble_along(&mut self, now: &Track, secs: f64) {
        let more = if self.looping() { 0.0 } else { secs * self.pace() };
        let clock = self.clock;
        let Some(l) = self.scrobble.now.as_mut().filter(|l| !l.sent && l.of(now)) else { return };
        l.now(clock, secs);
        l.heard += more;
        // A length of 0 isn't known, and then 4 minutes were heard.
        if !history::counts(now.secs, l.heard) || (1..=SHORT).contains(&now.secs) {
            return;
        }
        l.sent = true;
        let spans = std::mem::take(&mut l.spans);
        let album = if now.service == Service::Local { self.music.iter().find(|m| m.path.to_str() == Some(&*now.id)).map(|m| m.album.clone()) } else { None };
        self.cmds.push(Cmd::Scrobble(Order::Heard(Play { title: now.title.to_string(), artist: now.artist.to_string(), album: album.unwrap_or_default(), secs: now.secs, spans })));
    }

    // ---- the page ----

    fn scrobble_state(&self, s: Site) -> String {
        let (i, q) = (s as usize, &self.scrobble);
        match &q.state.names[i] {
            _ if q.busy[i] => "signing in...".into(),
            None => "off".into(),
            Some(_) if q.state.refused[i] => "sign in again".into(),
            Some(n) => match q.state.waiting[i] {
                0 => format!("on, as {}", cut(n, 30)),
                w => format!("on, as {}, {} waiting", cut(n, 30), count(w, "song")),
            },
        }
    }

    /// Its part of the accounts page.
    pub(super) fn scrobble_account(&self) -> Vec<Row<'_>> {
        let on: Vec<&str> = Site::ALL.iter().filter(|s| self.scrobble.state.names[**s as usize].is_some()).map(|s| s.name()).collect();
        let state = if on.is_empty() { "off".into() } else if self.scrobble.state.private { "private, nothing is sent".into() } else { format!("on for {}", on.join(" and ")) };
        vec![Row::Blank, Row::Head("SEND WHAT YOU PLAY".into(), String::new()), Row::Do(Job::Scrobble(ScrobbleJob::Open), format!("ListenBrainz and Last.fm: {state}"), None)]
    }

    pub(super) fn scrobble_rows(&self) -> Vec<Row<'_>> {
        let q = &self.scrobble;
        let note = |t: &str| Row::Note(t.into());
        let job = |j, t: String| Row::Do(Job::Scrobble(j), t, None);
        let mut o = vec![
            Row::Blank,
            note("ListenBrainz and Last.fm keep a list of the songs you play. This is off until you sign in to one of them here."),
            note("Sent for each song: title, artist, album if it is known, length, and when it began. Nothing else. Others may see it on your profile there. This includes YouTube videos and names taken from your files."),
            note("A song is sent once you heard half of it or 4 minutes, if it is longer than 30 seconds. Without a connection the last 1,000 songs wait on this PC."),
        ];
        if q.state.names.iter().any(Option::is_some) {
            o.extend([Row::Blank, job(ScrobbleJob::Private, format!("Private: {}", if q.state.private { "on, nothing is sent" } else { "off" })), note("Songs you play while this is on are never sent.")]);
        }
        for s in Site::ALL {
            let i = s as usize;
            o.extend([Row::Blank, Row::Head(s.name().to_uppercase(), self.scrobble_state(s))]);
            if let Some(e) = &q.failed[i] {
                o.push(Row::Warn(e.clone()));
            }
            if q.busy[i] {
                if s == Site::LastFm {
                    o.push(note("Allow TermiPlay in the browser page that opens. Then it goes on by itself."));
                }
                o.push(job(ScrobbleJob::Stop(s), "Stop signing in".into()));
                continue;
            }
            let (known, refused) = (q.state.names[i].is_some(), q.state.refused[i]);
            if refused {
                o.push(Row::Warn(format!("{} doesn't accept this login any more. Your songs wait until you sign in again.", s.name())));
            }
            if !known || refused {
                let (how, page, enter) = match s {
                    Site::ListenBrainz => (&["Free. Sign in on its page, copy the user token there, and paste it here."][..], "Open the page with your token", "Paste the token"),
                    Site::LastFm => (&[
                        "Free. Last.fm wants a key of your own. Once:",
                        "1. Open the page below and sign in to Last.fm.",
                        "2. Fill in the form. Any name and description will do. Leave \"Callback URL\" empty, then send it.",
                        "3. Copy the \"API key\" that it shows, and paste it here.",
                        "4. Copy the \"Shared secret\" and paste it here too. Then allow TermiPlay in the browser.",
                    ][..], "Open the page to make a key", "Paste the API key"),
                };
                o.extend(how.iter().map(|t| note(t)));
                o.extend([job(ScrobbleJob::Page(s), page.into()), job(ScrobbleJob::Enter(s), enter.into())]);
            }
            if known {
                o.extend([job(ScrobbleJob::Out(s), format!("Sign out of {}", s.name())), note("This deletes the login and the songs that wait for it from this PC.")]);
            }
        }
        o
    }

    pub(super) fn scrobble_job(&mut self, j: ScrobbleJob) {
        match j {
            ScrobbleJob::Open => {
                self.overlay(Mode::Scrobble);
                // Another window may have changed something.
                self.cmds.push(Cmd::Scrobble(Order::Look));
            }
            ScrobbleJob::Private => {
                let on = !self.scrobble.state.private;
                self.scrobble.state.private = on;
                self.cmds.push(Cmd::Scrobble(Order::Private(on, self.clock)));
                self.say(if on { "Private: nothing you play is sent." } else { "Private is off. It counts again from the next song." });
            }
            ScrobbleJob::Page(s) => self.cmds.push(Cmd::Scrobble(Order::Page(s))),
            ScrobbleJob::Enter(Site::ListenBrainz) => self.ask(Ask::ScrobbleToken),
            ScrobbleJob::Enter(Site::LastFm) => self.ask(Ask::ScrobbleKey),
            ScrobbleJob::Stop(s) => {
                self.scrobble.busy[s as usize] = false;
                self.cmds.push(Cmd::Scrobble(Order::Stop(s)));
                self.say("Stopped.");
            }
            ScrobbleJob::Out(s) => {
                self.cmds.push(Cmd::Scrobble(Order::Out(s)));
                self.say(format!("Signing out of {}...", s.name()));
            }
        }
    }

    /// The line at the top holds something that is only shown as dots.
    pub fn hides(&self) -> bool {
        matches!(self.typing, Typing::Line(Ask::ClientSecret | Ask::ScrobbleToken | Ask::ScrobbleKey | Ask::ScrobbleSecret))
    }

    pub(super) fn scrobble_answer(&mut self, a: Ask, text: String) {
        self.path.clear();
        let s = if a == Ask::ScrobbleToken { Site::ListenBrainz } else { Site::LastFm };
        if let Err(e) = check(s, &text) {
            return self.warn(e);
        }
        let o = match a {
            Ask::ScrobbleKey => {
                self.scrobble.key = text;
                return self.ask(Ask::ScrobbleSecret);
            }
            Ask::ScrobbleSecret => Order::Key(std::mem::take(&mut self.scrobble.key), Secret(text)),
            _ => Order::Token(Secret(text)),
        };
        self.say(if s == Site::LastFm { "Your browser is opening. Allow TermiPlay there, then come back." } else { "Asking ListenBrainz..." });
        self.held(1, |a| (a.scrobble.busy[s as usize], a.scrobble.failed[s as usize]) = (true, None));
        self.cmds.push(Cmd::Scrobble(o));
    }

    pub(super) fn scrobble_news(&mut self, n: News) {
        match n {
            News::State(s) => {
                self.scrobble.unsure = false;
                if s.names.iter().all(Option::is_none) {
                    self.scrobble_forget();
                }
                self.held(1, |a| a.scrobble.state = s);
            }
            // Stopped in the moment in which it was done.
            News::In(s) if !self.scrobble.busy[s as usize] => self.cmds.push(Cmd::Scrobble(Order::Out(s))),
            News::In(s) => {
                self.held(1, |a| (a.scrobble.busy[s as usize], a.scrobble.failed[s as usize]) = (false, None));
                self.say(match self.scrobble.state.private {
                    true => format!("Signed in to {}. Private is on, so nothing is sent until you turn it off.", s.name()),
                    false => format!("Signed in to {}. What you play is sent there from the next song on. Private is off.", s.name()),
                });
            }
            News::Failed(s, e) => {
                self.held(1, |a| (a.scrobble.busy[s as usize], a.scrobble.failed[s as usize]) = (false, Some(e.clone())));
                self.warn(format!("{}: {e}", s.name()));
            }
            News::Refused(s) => self.warn(format!("{} doesn't accept your login any more. Press i to sign in again.", s.name())),
            News::Trouble(e) => self.warn(e),
        }
    }
}

#[cfg(test)]
#[path = "scrobble_tests.rs"]
mod tests;
