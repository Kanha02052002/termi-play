//! Practising: the keys, the rows and the marks of a repeated part, speed and pitch. The sound is made in `crate::practice`.
use super::*;
use crate::practice::{Mark, SPEEDS, STEPS};
use crate::ui::paint::Screen;
use crate::ui::theme::{Role, Theme};

/// Parts shorter than this are a key that was pressed twice.
const SHORT: f64 = 0.2;

/// A song, and the start and end of its repeated part in seconds.
pub(super) type Marked = (Track, (f64, Option<f64>));

pub struct Practice {
    /// Percent of the song's own speed.
    pub speed: i32,
    /// Half steps up or down.
    pub pitch: i32,
    /// Start and end of the repeated part in seconds. Without an end it has only been started.
    pub part: Option<(f64, Option<f64>)>,
    /// Speed and pitch from before a room. They come back after it.
    aside: Option<(i32, i32)>,
    /// The part from before a room, and its song.
    waits: Option<Marked>,
}

impl Default for Practice {
    fn default() -> Self {
        Practice { speed: 100, pitch: 0, part: None, aside: None, waits: None }
    }
}

impl App {
    /// Seconds of the song that pass in one second.
    pub fn pace(&self) -> f64 {
        self.practice.speed as f64 / 100.0
    }

    /// A part is repeated now, so the song doesn't come nearer to its end.
    pub(super) fn looping(&self) -> bool {
        matches!(self.practice.part, Some((_, Some(to))) if self.at <= to + 0.05)
    }

    /// Speed, pitch and parts would make the others in a room jump. Says so.
    pub(super) fn as_it_is(&mut self) -> bool {
        let room = self.in_room();
        if room {
            self.say("In a room everybody hears the song as it is.");
        }
        room
    }

    /// A room begins: the song is played as it is. Returns what there is to say about it.
    pub(super) fn practice_away(&mut self) -> &'static str {
        self.pod_pace(None);
        let p = &mut self.practice;
        let (pace, part) = ((p.speed, p.pitch), p.part.take());
        if pace != (100, 0) {
            p.aside = Some(pace);
            (p.speed, p.pitch) = (100, 0);
            self.cmds.push(Cmd::Pace(100, 0));
        }
        if let Some(part) = part {
            self.practice.waits = self.now().cloned().map(|t| (t, part));
            self.cmds.push(Cmd::Mark(Mark::Off));
        }
        if self.pod_on() {
            return " Only songs are shared, not the episode that plays.";
        }
        if pace != (100, 0) || part.is_some() { " Your speed, pitch or repeated part comes back afterwards." } else { "" }
    }

    /// The room is over.
    pub(super) fn practice_back(&mut self) {
        if let Some((speed, pitch)) = self.practice.aside.take() {
            (self.practice.speed, self.practice.pitch) = (speed, pitch);
            self.cmds.push(Cmd::Pace(speed, pitch));
        }
        let now = self.now().cloned();
        self.pod_pace(now.as_ref());
    }

    /// The part of the song that is put aside, also one that still waits from before a room.
    pub(super) fn part_aside(&mut self) -> Option<Marked> {
        let now = self.now().cloned()?;
        let waits = self.practice.waits.take();
        match self.practice.part.take() {
            Some(p) => Some((now, p)),
            None => waits.filter(|w| w.0 == now),
        }
    }

    /// It is repeated again once its song plays.
    pub(super) fn part_waits(&mut self, p: Option<Marked>) {
        self.practice.waits = p;
    }

    /// This song plays now. If its part was put aside for a room, it is repeated again; with another song that is over.
    pub(super) fn part_again(&mut self, t: &Track) {
        if self.in_room() {
            return;
        }
        if let Some((_, part)) = self.practice.waits.take().filter(|w| w.0 == *t) {
            self.practice.part = Some(part);
            self.cmds.push(Cmd::Part(part.0, part.1));
        }
    }

    /// Start of a part, its end, and off again.
    pub(super) fn loop_key(&mut self) {
        if self.as_it_is() {
            return;
        }
        // This has to work whatever else is going on.
        if matches!(self.practice.part, Some((_, Some(_)))) {
            self.practice.part = None;
            self.say("The song goes on after this part.");
            return self.cmds.push(Cmd::Mark(Mark::Off));
        }
        if self.pending.is_some() {
            return self.say("Another song is starting. Press X when it plays.");
        }
        if !self.loaded || self.ended {
            return self.say("Play a song first. X marks where a part starts.");
        }
        let at = self.at;
        let m = match self.practice.part {
            None => {
                self.practice.part = Some((at, None));
                self.say(format!("The part starts at {}. Press X again at its end.", clock(at as u32)));
                Mark::Start
            }
            Some((from, _)) if (at - from).abs() < SHORT => return self.say("That part is too short. Press X again a little later."),
            Some((from, _)) => {
                let (a, b) = (from.min(at), from.max(at));
                self.practice.part = Some((a, Some(b)));
                let long = (b - a) * crate::audio::RATE as f64 > crate::practice::KEPT as f64;
                self.say(format!("Repeating {} to {}. Press X to go on.{}", clock(a as u32), clock(b as u32), if long { " So long a part starts again with a short gap." } else { "" }));
                Mark::End
            }
        };
        self.cmds.push(Cmd::Mark(m));
    }

    pub(super) fn practice_change(&mut self, r: SetRow, d: i32) {
        if self.as_it_is() {
            return;
        }
        let p = &mut self.practice;
        match r {
            SetRow::Speed => p.speed = (p.speed + d.signum() * 5).clamp(*SPEEDS.start(), *SPEEDS.end()),
            SetRow::Pitch => p.pitch = (p.pitch + d.signum()).clamp(*STEPS.start(), *STEPS.end()),
            _ => return self.loop_key(),
        }
        self.cmds.push(Cmd::Pace(self.practice.speed, self.practice.pitch));
        self.pod_paced();
    }

    /// Enter on one of the rows.
    pub(super) fn practice_reset(&mut self, r: SetRow) {
        if self.as_it_is() {
            return;
        }
        match r {
            SetRow::Speed => self.practice.speed = 100,
            SetRow::Pitch => self.practice.pitch = 0,
            _ => return self.loop_key(),
        }
        self.cmds.push(Cmd::Pace(self.practice.speed, self.practice.pitch));
        self.pod_paced();
    }

    pub(super) fn practice_rows(&self) -> Vec<Row<'_>> {
        let note = |t: &str| Row::Note(t.into());
        vec![
            Row::Set(SetRow::Speed),
            Row::Set(SetRow::Pitch),
            Row::Set(SetRow::Loop),
            Row::Blank,
            note(if self.pod_on() { "An episode plays: the speed is kept for its podcast. Your songs have their own." } else { "Speed and pitch stay for the next songs, until TermiPlay closes." }),
            note("X works everywhere: once where a part starts, once where it ends, and once more to go on with the song."),
        ]
    }

    /// Name, value and explanation of a row.
    pub(super) fn practice_row(&self, r: SetRow) -> (&'static str, String, &'static str) {
        let p = &self.practice;
        match r {
            SetRow::Speed => ("Speed", format!("{}%", p.speed), "the pitch stays the same"),
            SetRow::Pitch => ("Pitch", if p.pitch == 0 { "as recorded".into() } else { format!("{:+} half step{}", p.pitch, if p.pitch.abs() == 1 { "" } else { "s" }) }, "the speed stays the same"),
            _ => ("Repeat a part", match p.part {
                None => "off".into(),
                Some((a, None)) => format!("{} to ...", clock(a as u32)),
                Some((a, Some(b))) => format!("{}-{}", clock(a as u32), clock(b as u32)),
            }, "X at its start, X at its end"),
        }
    }

    /// The part that is repeated, or its start, for the player.
    pub fn part_note(&self) -> Option<String> {
        self.practice.part.map(|(a, b)| match b {
            Some(b) => format!("repeats {}-{}", clock(a as u32), clock(b as u32)),
            None => format!("part from {}", clock(a as u32)),
        })
    }

    /// Speed, pitch and the part in a few letters for the player, when the song isn't played as it is. Where there is little room only the part.
    pub fn practice_note(&self, room: usize) -> String {
        let p = &self.practice;
        let speed = (p.speed != 100).then(|| format!("{}%", p.speed));
        let pitch = (p.pitch != 0).then(|| format!("pitch {:+}", p.pitch));
        let all = [speed, pitch, self.part_note()].into_iter().flatten().collect::<Vec<_>>().join(", ");
        if all.len() <= room { all } else { self.part_note().unwrap_or(all) }
    }

    /// The ends of the part on the line that fills as the song plays.
    pub fn draw_part(&self, s: &mut Screen, y: usize, th: &Theme) {
        let secs = self.now().map_or(0, |t| t.secs) as f64;
        let Some((a, b)) = self.practice.part.filter(|_| secs > 0.0 && self.w > 0) else { return };
        for at in [Some(a), b].into_iter().flatten() {
            let x = (at / secs * self.w as f64) as usize;
            s.fill(x.min(self.w - 1), y, 1, '┃', th.pen(Role::Fg).bold());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::draw::draw;

    fn song(id: &str, secs: u32) -> Track {
        Track { service: Service::YouTube, id: id.into(), title: id.into(), artist: "b".into(), secs, cover: None }
    }

    /// A song of this length plays, and another one follows.
    fn playing(secs: u32) -> App {
        let mut a = App::new(Settings::default(), Library { saved: vec![song("a", secs), song("b", 200)], playlists: vec![], ..Default::default() }, 7);
        a.resize(160, 42);
        a.open_list(0);
        a.go(1);
        a.key(Key::Enter);
        a.hear(Event::Started(song("a", secs)));
        a.cmds.clear();
        a
    }
    fn press(a: &mut App, c: char) -> Vec<Cmd> {
        a.key(Key::Char(c));
        std::mem::take(&mut a.cmds)
    }
    fn pass(a: &mut App, ms: f64) -> Vec<Cmd> {
        a.advance(ms, &[0.0; BANDS]);
        std::mem::take(&mut a.cmds)
    }

    #[test]
    fn one_key_starts_ends_and_lets_go_a_part() {
        let mut a = playing(200);
        a.at = 50.0;
        assert_eq!(press(&mut a, 'X'), [Cmd::Mark(Mark::Start)]);
        a.at = 50.1;
        assert_eq!(press(&mut a, 'X'), [], "pressed twice by mistake");
        a.at = 100.0;
        assert_eq!(press(&mut a, 'X'), [Cmd::Mark(Mark::End)]);
        assert_eq!(a.practice.part, Some((50.0, Some(100.0))));
        for pics in [true, false] {
            let s = draw(&a, pics);
            let y = s.hits.iter().find(|h| h.act == Act::Seek).unwrap().y;
            let at: Vec<usize> = (0..160).filter(|x| s.cells[y * 160 + x].glyph == crate::ui::paint::Glyph::Ch('┃')).collect();
            assert_eq!(at, [40, 80]);
        }
        assert_eq!(press(&mut a, 'X'), [Cmd::Mark(Mark::Off)]);
        assert_eq!(a.practice.part, None);
        // The end can be marked first.
        a.at = 90.0;
        press(&mut a, 'X');
        a.at = 30.0;
        press(&mut a, 'X');
        assert_eq!(a.practice.part, Some((30.0, Some(90.0))));
        // Another song has no part.
        press(&mut a, 'n');
        press(&mut a, 'X');
        assert_eq!(press(&mut a, 'X'), [], "the other song is on its way");
        a.hear(Event::Started(song("b", 200)));
        assert_eq!(a.practice.part, None);
    }

    #[test]
    fn a_repeated_part_is_never_the_end_of_the_song() {
        let mut a = playing(200);
        a.set.fade = 5;
        a.prep = Some((song("b", 200), Ready::Yes));
        a.talk = vec![Part { from: 195.0, to: 198.0 }];
        a.practice.part = Some((190.0, Some(199.0)));
        a.at = 197.0;
        assert!(!pass(&mut a, 30.0).iter().any(|c| matches!(c, Cmd::Fade(_) | Cmd::Start(..) | Cmd::Seek(_))), "neither the next song nor a jump");
        a.practice.part = None;
        assert!(pass(&mut a, 30.0).iter().any(|c| matches!(c, Cmd::Seek(_) | Cmd::Start(..))));
    }

    #[test]
    fn nothing_is_skipped_or_faded_while_only_the_start_is_marked() {
        for part in [None, Some((180.0, None))] {
            let mut a = playing(200);
            a.set.fade = 5;
            a.set.skip = true;
            a.prep = Some((song("b", 200), Ready::Yes));
            a.talk = vec![Part { from: 190.0, to: 192.0 }];
            a.practice.part = part;
            a.at = 191.0;
            assert_eq!(pass(&mut a, 30.0).iter().any(|c| matches!(c, Cmd::Seek(_))), part.is_none());
            a.at = 197.0;
            assert_eq!(pass(&mut a, 30.0).iter().any(|c| matches!(c, Cmd::Fade(_))), part.is_none());
        }
    }

    #[test]
    fn a_repeat_can_always_be_ended() {
        let mut a = playing(200);
        a.practice.part = Some((50.0, Some(100.0)));
        a.loaded = false;
        assert_eq!(press(&mut a, 'X'), [Cmd::Mark(Mark::Off)]);
        assert_eq!(a.practice.part, None);
        let mut a = playing(200);
        a.practice.part = Some((50.0, Some(100.0)));
        a.key(Key::Char('n'));
        a.cmds.clear();
        assert_eq!(press(&mut a, 'X'), [Cmd::Mark(Mark::Off)], "while another song is on its way");
        // A song that breaks off has no part any more.
        let mut a = playing(200);
        a.practice.part = Some((50.0, Some(100.0)));
        a.hear(Event::Failed(song("a", 200), "The connection was lost.".into(), false));
        assert_eq!(a.practice.part, None);
        assert_eq!(press(&mut a, 'X'), []);
    }

    #[test]
    fn the_player_says_what_is_repeated() {
        for secs in [200, 0] {
            for (w, h) in [(64, 18), (80, 24), (160, 42)] {
                let mut a = playing(secs);
                a.resize(w, h);
                let shown = |a: &App| {
                    let s = draw(a, false);
                    (0..h).map(|y| s.row(y)).collect::<Vec<_>>().join("\n")
                };
                a.practice.part = Some((50.0, None));
                assert!(shown(&a).contains("part from 0:50"), "{w}x{h}");
                a.practice.part = Some((50.0, Some(100.0)));
                for (speed, pitch) in [(100, 0), (90, 1)] {
                    (a.practice.speed, a.practice.pitch) = (speed, pitch);
                    assert!(shown(&a).contains("repeats 0:50-1:40"), "{w}x{h}, {speed}, length {secs}");
                }
            }
        }
    }

    #[test]
    fn the_hints_say_what_enter_does() {
        let mut a = playing(200);
        press(&mut a, 'Y');
        let last = |a: &App| draw(a, true).row(41);
        assert!(last(&a).contains("enter back to normal"), "{}", last(&a));
        a.key(Key::Down);
        a.key(Key::Down);
        a.at = 50.0;
        assert!(last(&a).contains("enter mark the start") && !last(&a).contains("back to normal"), "{}", last(&a));
        a.key(Key::Enter);
        a.at = 60.0;
        assert!(last(&a).contains("enter mark the end"), "{}", last(&a));
        a.key(Key::Enter);
        assert!(last(&a).contains("enter stop repeating"), "{}", last(&a));
        for (n, t) in [(1, "+1 half step"), (-1, "-1 half step"), (2, "+2 half steps")] {
            a.practice.pitch = n;
            assert_eq!(a.practice_row(SetRow::Pitch).1, t);
        }
    }

    #[test]
    fn the_end_comes_sooner_when_the_song_is_faster() {
        for (speed, left, fades) in [(50, 4.0, false), (100, 4.0, true), (150, 7.0, true), (100, 7.0, false)] {
            let mut a = playing(200);
            a.set.fade = 5;
            a.prep = Some((song("b", 200), Ready::Yes));
            a.practice.speed = speed;
            a.at = 200.0 - left;
            let c = pass(&mut a, 30.0);
            let fade = c.iter().find_map(|c| if let Cmd::Fade(s) = c { Some(*s as f64) } else { None });
            assert_eq!(fade.is_some(), fades, "{speed}%, {left} s");
            assert!(fade.is_none_or(|f| (f - left / speed as f64 * 100.0).abs() < 0.01));
        }
    }

    #[test]
    fn speed_and_pitch_have_their_rows() {
        let mut a = playing(0);
        assert_eq!(a.practice_note(99), "");
        press(&mut a, 'Y');
        assert!(a.mode == Mode::Practice);
        a.key(Key::Left);
        assert_eq!(press(&mut a, 'h'), [Cmd::Pace(95, 0), Cmd::Pace(90, 0)]);
        a.key(Key::Down);
        a.key(Key::Right);
        assert_eq!(a.cmds.pop(), Some(Cmd::Pace(90, 1)));
        assert_eq!(a.practice_note(99), "90%, pitch +1");
        for (w, h) in [(64, 18), (84, 24), (160, 42)] {
            a.resize(w, h);
            let s = draw(&a, true);
            assert!((0..h).any(|y| s.row(y).contains("90%, pitch +1")), "{w}x{h}");
        }
        for _ in 0..30 {
            a.key(Key::Left);
        }
        assert_eq!(a.practice.pitch, -6);
        a.key(Key::Enter);
        a.key(Key::Up);
        (0..30).for_each(|_| a.key(Key::Right));
        assert_eq!((a.practice.speed, a.practice.pitch), (150, 0));
        a.key(Key::Enter);
        assert_eq!(a.cmds.pop(), Some(Cmd::Pace(100, 0)));
        // A song of unknown length can have a part too.
        a.at = 5.0;
        press(&mut a, 'X');
        a.at = 9.0;
        assert_eq!(press(&mut a, 'X'), [Cmd::Mark(Mark::End)]);
        draw(&a, true);
        press(&mut a, 'Y');
        assert!(a.mode != Mode::Practice);
    }
}
