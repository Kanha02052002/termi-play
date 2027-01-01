//! The page of the hearing profile, beside the equalizer: what to know first, the test, and what came of it.
use super::*;
use crate::hearing::{Desk, NAMES, Profile, Step as Heard, Test};

/// A press this long after the last tone still belongs to it, and not to the page that follows. In milliseconds.
const AFTER: f64 = 1000.0;

#[derive(Default)]
pub struct Hear {
    pub desk: Arc<Desk>,
    test: Option<Test>,
    /// Music was playing, and goes on after the test.
    resume: bool,
    /// What came of the last test.
    said: Option<String>,
    /// Delete was pressed once.
    sure: bool,
    over: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HearJob {
    Open,
    Switch,
    Start,
    Heard,
    Delete,
}

impl App {
    pub fn testing(&self) -> bool {
        self.hear.test.is_some()
    }

    /// The line on the page of the equalizer.
    pub(super) fn hear_line(&self) -> Row<'_> {
        let h = &self.set.hearing;
        Row::Do(Job::Hearing(HearJob::Open), format!("Hearing profile: {}", if h.made.is_none() { "not made yet" } else if h.on { "on" } else { "off" }), None)
    }

    pub(super) fn hear_rows(&self) -> Vec<Row<'_>> {
        let note = |t: &str| Row::Note(t.into());
        let head = |t: &str| Row::Head(t.into(), String::new());
        let job = |j: HearJob, t: &str| Row::Do(Job::Hearing(j), t.into(), None);
        if let Some(t) = &self.hear.test {
            let (ear, n) = t.place();
            return vec![Row::Head(["LEFT EAR", "RIGHT EAR"][ear].into(), format!("tone {n} of 8")), job(HearJob::Heard, "I hear it"), note("Press space each time you begin to hear a tone, however quiet."), note("Any other key stops the test.")];
        }
        let h = &self.set.hearing;
        let mut o = Vec::new();
        if let Some(s) = &self.hear.said {
            o.extend([Row::Note(s.clone()), Row::Blank]);
        }
        if let Some(p) = &h.made {
            o.push(job(HearJob::Switch, if h.on { "Profile: on" } else { "Profile: off" }));
            o.extend(made(p, h.on).into_iter().map(Row::Note));
            o.push(Row::Blank);
        } else {
            o.extend([note("Quiet tones, first in the left ear and then in the right, for about a minute. TermiPlay then lifts the pitches you hear less well than others, a little, and for each ear by itself."), Row::Blank]);
        }
        o.extend([
            head("BEFORE THE TEST"),
            note("This isn't a medical test. It can't say how good your hearing is."),
            note("Headphones are best, the right way round, in a quiet room."),
            note("Turn the volume of Windows or your headphones low first. TermiPlay's own volume doesn't change the tones."),
            note("Each tone begins silent and rises slowly. Your music pauses for the test."),
            job(HearJob::Start, if h.made.is_some() { "Do the test again" } else { "Start the test" }),
        ]);
        if h.made.is_some() {
            o.push(job(HearJob::Delete, if self.hear.sure { "Press again to delete the profile" } else { "Delete the profile" }));
        }
        o
    }

    pub(super) fn hear_job(&mut self, j: HearJob) {
        let sure = std::mem::take(&mut self.hear.sure);
        match j {
            HearJob::Open => {
                self.hear.said = None;
                self.overlay(Mode::Hearing);
            }
            HearJob::Switch => {
                let h = &mut self.set.hearing;
                h.on = !h.on;
                let m = if h.on { "The hearing profile is on." } else { "The hearing profile is off." };
                self.say(m);
                self.cmds.extend([Cmd::Hearing, Cmd::Save]);
            }
            HearJob::Start if self.muted || self.set.volume == 0 => self.say("TermiPlay is muted. Press m first."),
            HearJob::Start => {
                self.hear.said = None;
                self.hear.resume = self.means_to_play();
                self.set_playing(false);
                self.hear.desk.begin();
                self.hear.test = Some(Test::new((self.t * 1000.0) as u64 ^ self.clock));
                self.hush();
                self.cmds.push(Cmd::HearingTest);
                self.top();
            }
            HearJob::Heard => self.hear_press(),
            HearJob::Delete if sure => {
                self.set.hearing = Default::default();
                self.hear.said = None;
                self.cmds.extend([Cmd::Hearing, Cmd::Save]);
                self.top();
                self.say("The hearing profile is deleted.");
            }
            HearJob::Delete => self.hear.sure = true,
        }
    }

    /// A key during the test: space and enter answer, every other one only stops it. True when the key is used up.
    pub(super) fn hear_key(&mut self, k: Key) -> bool {
        let answer = matches!(k, Key::Char(' ') | Key::Enter);
        if !self.testing() {
            // Somebody who is still pressing when the last tone is over.
            return answer && self.mode == Mode::Hearing && self.hear.over.is_some_and(|o| self.t - o < AFTER);
        }
        if answer {
            self.hear_press();
            return true;
        }
        self.end_test(true);
        self.say("The test was stopped. Nothing was changed.");
        k != Key::Ctrl('c')
    }

    /// A click during the test. True when it was the answer.
    pub(super) fn hear_click(&mut self, act: Act) -> bool {
        if !self.testing() {
            return false;
        }
        let answer = match act {
            Act::Key(k) => return self.hear_key(k),
            Act::Pick(1, i) | Act::Start(1, i) => matches!(self.rows(1).get(i), Some(Row::Do(Job::Hearing(HearJob::Heard), ..))),
            _ => false,
        };
        if answer { self.hear_press() } else { self.end_test(true) }
        answer
    }

    fn hear_press(&mut self) {
        let Some(t) = &mut self.hear.test else { return };
        let s = t.press(&self.hear.desk);
        self.hear_step(s);
    }

    pub(super) fn hear_tick(&mut self, ms: f64) {
        if !self.testing() {
            return;
        }
        // After a sleep of the PC no tone may come out of nowhere.
        if ms > 3000.0 || self.mode != Mode::Hearing || self.focus != 1 || self.wide || self.small() {
            return self.end_test(true);
        }
        if self.means_to_play() {
            return self.end_test(false);
        }
        if matches!(self.sleep, Some(Sleep::At(a)) if self.t >= a) {
            self.hear.resume = false;
        }
        if self.hear.desk.lost() {
            return self.hear_step(Heard::Lost);
        }
        if let Some(t) = &mut self.hear.test {
            let s = t.tick(ms, &self.hear.desk);
            self.hear_step(s);
        }
    }

    fn hear_step(&mut self, s: Heard) {
        match s {
            Heard::Go => {}
            Heard::Lost => self.test_lost("The headphones or speakers changed.".into()),
            Heard::Over(r) => {
                self.end_test(true);
                self.hear.over = Some(self.t);
                match r {
                    Ok(p) => {
                        self.hear.said = Some(if p.flat() { "Done. Both ears heard the pitches about equally well, so nothing needs to change.".into() } else { "Done. Switch the profile off and on to compare.".into() });
                        self.set.hearing = crate::hearing::Hearing { on: true, made: Some(p) };
                        self.cmds.extend([Cmd::Hearing, Cmd::Save]);
                    }
                    Err(e) => self.hear.said = Some(e.into()),
                }
                self.top();
            }
        }
    }

    /// The sound can't go on. The music stays paused: it might come out of other speakers now.
    pub fn test_lost(&mut self, why: String) {
        self.end_test(false);
        self.warn(format!("{why} The test was stopped."));
    }

    /// Silence at once. The music goes on if it was playing before and is wanted.
    pub(super) fn end_test(&mut self, resume: bool) {
        if self.hear.test.take().is_none() {
            return;
        }
        self.hear.desk.end();
        if std::mem::take(&mut self.hear.resume) && resume {
            self.set_playing(true);
        }
        self.fix(1);
    }
}

/// What a profile does, in words.
fn made(p: &Profile, on: bool) -> Vec<String> {
    let mut o = Vec::new();
    if p.flat() {
        o.push("It changes nothing.".into());
    } else {
        o.extend((0..6).map(|i| format!("{:<6}  left {:>5}  right {:>5}", NAMES[i], format!("{:+} dB", p.gain[0][i] as i32).replace("+0", "0"), format!("{:+} dB", p.gain[1][i] as i32).replace("+0", "0"))));
        let all = crate::hearing::Hearing { on: true, made: Some(p.clone()) };
        if let Some(c) = all.curves(crate::audio::RATE).filter(|_| on) {
            o.push(format!("Everything is {} dB lower in exchange, so that nothing gets louder than before. Turn the volume up if you like.", c.lower().round() as i32));
        }
    }
    if let Some(e) = p.silent.iter().position(|s| *s) {
        o.push(format!("Hardly any tone was heard on the {}, so nothing is added there.", ["left", "right"][e]));
    }
    if p.differ {
        o.push("Your ears heard quite differently. Often it is only the headphones: turn them round and do the test again. If the same ear hears less, a doctor can look at it; soon, if it is new.".into());
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Output, RATE};
    use crate::dsp::Dsp;
    use crate::hearing::Tone;
    use crate::ui::draw::draw;

    fn song(i: usize) -> Track {
        Track { service: Service::YouTube, id: format!("s{i}").into(), title: format!("Song {i}").into(), artist: "A".into(), secs: 200, cover: None }
    }

    /// The page is open and a song plays. With the device that the app talks to.
    fn page() -> (App, Output, Dsp, Tone) {
        let out = Output::new();
        let mut a = App::new(Settings::default(), Library { saved: (0..9).map(song).collect(), playlists: Vec::new() }, 7);
        a.hear.desk = out.desk();
        a.open_list(0);
        a.key(Key::Enter);
        let t = a.cmds.drain(..).find_map(|c| if let Cmd::Start(t, _) = c { Some(t) } else { None }).unwrap();
        a.hear(Event::Started(t));
        assert!(a.sounding());
        a.key(Key::Char('E'));
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(_), ..))).expect("a row beside the equalizer");
        a.key(Key::Enter);
        assert_eq!(a.mode, Mode::Hearing);
        a.cmds.clear();
        let tone = Tone::new(&out.desk());
        (a, out, Dsp::new(RATE), tone)
    }

    fn start(a: &mut App) {
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(HearJob::Start), ..))).unwrap();
        a.key(Key::Enter);
        assert!(a.testing() && !a.sounding());
    }

    /// Ten milliseconds pass. How loud it was.
    fn pass(a: &mut App, out: &Output, d: &mut Dsp, t: &mut Tone) -> f32 {
        let mut b = [0.0; 882];
        out.pull(d, t, &mut b);
        a.advance(10.0, &[0.0; BANDS]);
        b.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    fn until_loud(a: &mut App, out: &Output, d: &mut Dsp, t: &mut Tone) {
        for _ in 0..1000 {
            if pass(a, out, d, t) > 3e-4 {
                return;
            }
        }
        panic!("no tone");
    }

    #[test]
    fn nothing_sounds_until_it_is_asked_for() {
        let (mut a, out, mut d, mut t) = page();
        (0..1000).for_each(|_| assert_eq!(pass(&mut a, &out, &mut d, &mut t), 0.0));
        assert!(a.sounding() && !out.desk().on());
        a.key(Key::Char('m'));
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(HearJob::Start), ..))).unwrap();
        a.key(Key::Enter);
        assert!(!a.testing(), "not while it is muted");
    }

    #[test]
    fn the_test_makes_a_profile_and_the_music_goes_on() {
        let (mut a, out, mut d, mut t) = page();
        start(&mut a);
        assert!(a.cmds.contains(&Cmd::Pause(true)) && a.cmds.contains(&Cmd::HearingTest));
        let mut n = 0;
        while a.testing() {
            until_loud(&mut a, &out, &mut d, &mut t);
            a.key(Key::Char(' '));
            n += 1;
            // A second press right after the last tone isn't meant for the music.
            a.key(Key::Char(' '));
        }
        assert_eq!(n, 16);
        assert!(a.sounding() && a.cmds.contains(&Cmd::Pause(false)) && a.cmds.contains(&Cmd::Hearing) && a.cmds.contains(&Cmd::Save));
        assert!(a.set.hearing.on && a.set.hearing.made.is_some() && !out.desk().on());
        // Compare, and delete with two presses.
        (0..200).for_each(|_| _ = pass(&mut a, &out, &mut d, &mut t));
        a.key(Key::Enter);
        assert!(!a.set.hearing.on && a.set.hearing.made.is_some());
        a.key(Key::End);
        a.key(Key::Enter);
        assert!(a.set.hearing.made.is_some());
        a.key(Key::Enter);
        assert_eq!(a.set.hearing, Default::default());
    }

    #[test]
    fn every_key_click_and_way_out_stops_the_tone_at_once() {
        type Way = (&'static str, bool, fn(&mut App));
        let mut all: Vec<Way> = vec![
            ("click elsewhere", true, |a| a.click(Act::Volume, 0.4)),
            ("another page", true, |a| a.click(Act::Page(Page::Home), 0.0)),
            ("wheel", true, |a| a.wheel(50, 5, true)),
            ("paste", true, |a| a.paste("words")),
            ("a small window", true, |a| a.resize(40, 10)),
            ("the PC slept", true, |a| a.advance(60_000.0, &[0.0; BANDS])),
            ("play from outside", true, |a| a.set_playing(true)),
            ("pause from outside", false, |a| a.set_playing(false)),
            ("next from outside", true, |a| a.media_key('n')),
            ("another device", false, |a| a.hear.desk.lose()),
            ("the page is gone", true, |a| a.show_page(Page::Home)),
        ];
        const KEYS: [fn(&mut App); 10] = [|a| a.key(Key::Esc), |a| a.key(Key::Char('q')), |a| a.key(Key::Char('z')), |a| a.key(Key::Char('=')), |a| a.key(Key::Up), |a| a.key(Key::Tab), |a| a.key(Key::Char('E')), |a| a.key(Key::Char('n')), |a| a.key(Key::Char('/')), |a| a.key(Key::Ctrl('c'))];
        all.extend(KEYS.map(|f| ("a key", true, f)));
        for (what, plays, f) in all {
            let (mut a, out, mut d, mut t) = page();
            start(&mut a);
            until_loud(&mut a, &out, &mut d, &mut t);
            f(&mut a);
            a.resize(a.w.max(40), a.h.max(10));
            pass(&mut a, &out, &mut d, &mut t);
            assert!(!a.testing() && !out.desk().on(), "{what}");
            pass(&mut a, &out, &mut d, &mut t);
            (0..500).for_each(|_| assert_eq!(pass(&mut a, &out, &mut d, &mut t), 0.0, "{what}"));
            assert_eq!(a.sounding(), plays, "{what}: the music");
            assert!(a.set.hearing.made.is_none(), "{what}");
        }
    }

    #[test]
    fn a_paused_song_stays_paused() {
        let (mut a, out, mut d, mut t) = page();
        a.key(Key::Char(' '));
        start(&mut a);
        until_loud(&mut a, &out, &mut d, &mut t);
        a.key(Key::Esc);
        assert!(!a.sounding() && !a.testing() && a.mode == Mode::Hearing);
    }

    #[test]
    fn the_answer_can_be_clicked() {
        let (mut a, out, mut d, mut t) = page();
        start(&mut a);
        until_loud(&mut a, &out, &mut d, &mut t);
        let i = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(HearJob::Heard), ..))).unwrap();
        a.click(Act::Pick(1, i), 0.1);
        assert_eq!(a.hear.test.as_ref().map(|t| t.place()), Some((0, 2)));
    }

    #[test]
    fn the_page_fits_every_window() {
        let p = Profile { gain: [[0.0, 0.0, 1.0, 3.0, 6.0, 9.0], [0.0; 6]], differ: true, silent: [false, true] };
        for (w, h) in [(64, 18), (80, 24), (84, 24), (120, 30), (209, 52)] {
            for made in [None, Some(p.clone())] {
                let (mut a, ..) = page();
                a.resize(w, h);
                a.set.hearing = crate::hearing::Hearing { on: true, made };
                a.fix(1);
                let all = |a: &App| { let s = draw(a, false); (0..h).map(|y| s.row(y) + "\n").collect::<String>() };
                println!("{}", all(&a));
                a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(HearJob::Start), ..))).unwrap();
                a.fix(1);
                a.glide[1] = a.off[1] as f32;
                let s = all(&a);
                // Whoever can start the test sees this first.
                assert!(s.contains("Turn the volume of") && s.contains("the test"), "{w}x{h}\n{s}");
                a.key(Key::Enter);
                let s = all(&a);
                assert!(s.contains("LEFT EAR") && s.contains("I hear it") && s.contains("stops the test"), "{w}x{h}\n{s}");
                println!("{s}");
            }
        }
    }
}
