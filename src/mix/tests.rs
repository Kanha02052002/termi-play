use super::*;
use crate::audio::{Feed, Output};
use crate::dsp::Dsp;
use crate::hearing::Tone;
use crate::model::{Service, Track};
use crate::mood::Moods;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

pub fn song(id: &str, secs: u32) -> Track {
    Track { service: Service::YouTube, id: id.into(), title: id.into(), artist: "".into(), secs, cover: None }
}

// ---- made-up music ----

/// Sound on one channel, to put instruments into.
pub struct Band(pub Vec<f32>, u32);

impl Band {
    pub fn new(secs: f64) -> Band {
        Band(vec![0.0; (secs * R) as usize], 7)
    }
    fn noise(&mut self) -> f32 {
        self.1 = self.1.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.1 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
    fn put(&mut self, at: f64, secs: f32, mut f: impl FnMut(&mut Band, f32) -> f32) {
        let from = (at * R).round();
        for i in 0..(secs * RATE as f32) as usize {
            let v = f(self, i as f32 / RATE as f32);
            if let Some(o) = (from >= 0.0).then(|| self.0.get_mut(from as usize + i)).flatten() {
                *o += v;
            }
        }
    }
    fn kick(&mut self, at: f64, loud: f32) {
        self.put(at, 0.25, |_, t| (TAU * (50.0 * t + 3.0 * (1.0 - (-t * 35.0).exp()))).sin() * (-t * 16.0).exp() * loud);
    }
    fn snare(&mut self, at: f64, loud: f32) {
        self.put(at, 0.18, |b, t| (b.noise() * 0.6 + (TAU * 190.0 * t).sin() * 0.4) * (-t * 24.0).exp() * loud);
    }
    /// Noise without low notes, over sooner or later.
    fn hiss(&mut self, at: f64, loud: f32, over: f32) {
        let mut last = 0.0;
        self.put(at, 0.3, |b, t| { let n = b.noise(); let v = n - last; last = n; v * 0.5 * (-t * over).exp() * loud });
    }
    fn hat(&mut self, at: f64, loud: f32) {
        self.hiss(at, loud, 90.0);
    }
    fn note(&mut self, at: f64, hz: f32, loud: f32, secs: f32) {
        self.put(at, secs, |_, t| (1..6).map(|h| (TAU * hz * h as f32 * t).sin() / (h * h) as f32 * (-t * 2.0 * h as f32).exp()).sum::<f32>() * (t * 400.0).min(1.0) * loud);
    }
    pub fn stereo(&self) -> Vec<f32> {
        self.0.iter().flat_map(|v| [v.clamp(-1.0, 1.0); 2]).collect()
    }
    /// Only on one side, so that it can be told apart from the other song.
    fn side(&self, c: usize) -> Vec<f32> {
        self.0.iter().flat_map(|v| if c == 0 { [*v, 0.0] } else { [0.0, *v] }).collect()
    }
}

/// The same for every beat: its number, its second and the length of a beat.
fn each(bpm: f64, first: f64, secs: f64, hit: impl Fn(&mut Band, usize, f64, f64)) -> Band {
    let mut b = Band::new(secs);
    let p = 60.0 / bpm;
    (0..).map(|i| (i, first + i as f64 * p)).take_while(|t| t.1 < secs).for_each(|(i, t)| hit(&mut b, i, t, p));
    b
}

/// Kick and snare in turn with hi-hats, quiet enough that two of them don't reach the limiter.
pub fn drums(bpm: f64, first: f64, secs: f64) -> Band {
    each(bpm, first, secs, |b, i, t, p| {
        if i % 2 == 0 { b.kick(t, 0.35) } else { b.snare(t, 0.25) }
        b.hat(t, 0.12);
        b.hat(t + p / 2.0, 0.08);
    })
}

fn place(bpm: f64, first: f64, sure: f32) -> Place {
    Place { bpm, beat_at: first, sure }
}

/// The first beat of the last 30 seconds.
fn late(bpm: f64, first: f64, secs: f64, sure: f32) -> Place {
    let p = 60.0 / bpm;
    place(bpm, first + ((secs - 30.0 - first) / p).ceil() * p, sure)
}

// ---- the plan ----

#[test]
fn beats_meet_within_six_percent() {
    for (a, b, speed) in [(120.0, 124.0, Some(120.0 / 124.0)), (128.0, 122.0, Some(128.0 / 122.0)), (70.0, 140.0, Some(1.0)), (140.0, 70.0, Some(1.0)), (70.0, 137.0, Some(140.0 / 137.0)), (100.0, 130.0, None), (100.0, 106.0, Some(100.0 / 106.0)), (100.0, 107.0, None), (106.5, 100.0, None), (90.0, 90.0, Some(1.0))] {
        for (fade, first) in [(1.0, 0.0), (5.0, 0.21), (12.0, 0.4)] {
            let p = plan(150.0, late(a, 0.137, 180.0, 0.9), 180, place(b, first, 0.9), 200, fade);
            let Some(speed) = speed else { assert_eq!(p, None, "{a} {b}"); continue };
            let p = p.unwrap_or_else(|| panic!("{a} {b} {fade}"));
            assert!((p.speed - speed).abs() < 1e-9, "{a} {b}: {p:?}");
            // Every beat of the slower one meets one of the other.
            let (pa, pb) = (60.0 / a, 60.0 / b);
            let (start, len) = (p.start as f64 / R, p.len as f64 / R);
            for k in 0..(fade / pb) as usize {
                let t = start + (first + k as f64 * pb) / speed - 0.137;
                let near = |q: f64| (t / q - (t / q).round()).abs() * q;
                assert!(near(pa.min(pb / speed)) < 1e-3 && (k % 2 == 1 && pb < pa * 0.7 || near(pa) < 1e-3), "{a} {b}: beat {k} at {t}");
            }
            assert!(start + len <= 179.5 && start + len > 179.49 - pa && start > 150.0, "{p:?}");
            assert!((len - fade.min(8.0)).abs() <= (fade / 2.0).max(pa * 2.0) + pa, "{fade} s became {len}");
            assert!(len <= 8.0 && (len - first / speed) / pa < 16.001, "{a} {b}, {fade} s: {len}");
            assert!(p.hand < p.len && p.wide <= p.hand && p.back as f64 / R <= 32.0 * pa + 1e-3);
            // The fade ends on a beat too.
            let end = (start + len - 0.137) / pa;
            assert!((end - end.round()).abs() * pa < 1e-3);
        }
    }
}

#[test]
fn both_are_on_the_beat_for_no_longer_than_a_slightly_wrong_tempo_allows() {
    for bpm in [60.0, 72.0, 88.0, 100.0, 120.0, 140.0, 160.0, 180.0] {
        for (fade, first) in (1..=12).flat_map(|f| [(f as f64, 0.0), (f as f64, 0.3), (f as f64, 55.0 / bpm)]) {
            let p = plan(150.0, late(bpm, 0.137, 180.0, 0.9), 180, place(bpm, first, 0.9), 200, fade).unwrap_or_else(|| panic!("{bpm} {fade}"));
            let beats = (p.len as f64 / R - first) * bpm / 60.0;
            assert!(p.len as f64 / R <= 8.0 && (1.99..16.01).contains(&beats) && (beats - beats.round()).abs() < 0.01, "{bpm} {fade} {first}: {beats} beats, {p:?}");
            let end = (p.start + p.len as u64) as f64 / R;
            assert!((179.49 - 60.0 / bpm..=179.501).contains(&end), "{bpm} {fade} {first}: the song before is gone at {end}");
        }
    }
}

#[test]
fn every_doubt_ends_in_the_ordinary_fade() {
    let (a, b) = (late(120.0, 0.1, 180.0, 0.9), place(124.0, 0.3, 0.9));
    let go = |now: f64, a: Place, long: u32, b: Place, next: u32, fade: f64| plan(now, a, long, b, next, fade).is_some();
    assert!(go(160.0, a, 180, b, 200, 5.0));
    assert!(go(160.0, Place { sure: 0.7, ..a }, 180, Place { sure: 0.7, ..b }, 200, 5.0));
    assert!(!go(160.0, Place { sure: 0.69, ..a }, 180, b, 200, 5.0) && !go(160.0, a, 180, Place { sure: 0.69, ..b }, 200, 5.0), "not certain enough");
    assert!(!go(174.0, a, 180, b, 200, 5.0), "too late to get ready");
    assert!(!go(160.0, a, 180, b, 59, 5.0) && go(160.0, a, 180, b, 60, 5.0) && !go(10.0, late(120.0, 0.1, 59.0, 0.9), 59, b, 200, 5.0), "a short song");
    assert!(!go(160.0, a, 180, b, 200, 0.0), "without a change");
    assert!(!go(160.0, place(0.0, 0.0, 0.9), 180, b, 200, 5.0) && !go(160.0, place(f64::NAN, 0.0, 0.9), 180, b, 200, 5.0));
}

#[test]
fn the_tempo_goes_back_to_exactly_one() {
    let p = plan(150.0, late(120.0, 0.1, 180.0, 0.9), 180, place(126.0, 0.2, 0.9), 200, 6.0).unwrap();
    let (mut g, mut last, mut n) = (Glide::new(&p).unwrap(), 0.0, 0u64);
    loop {
        let v = g.next(441);
        assert!(v >= last && v <= 1.0);
        assert!(n >= p.len as u64 || v == p.speed);
        last = v;
        if v == 1.0 {
            break;
        }
        n += 441;
    }
    assert!(n as f64 / R < p.len as f64 / R + 16.02 && g.next(441) == 1.0);
}

// ---- are the hits there? ----

/// The line of hits of two seconds from here on, asked about these beats.
fn asked(b: &Band, from: f64, bpm: f64, first: f64) -> Option<f64> {
    let mut h = Hits::default();
    let at = (from * R) as usize;
    let s: Vec<f32> = b.0[at..at + 82_000].iter().flat_map(|v| [*v, *v]).collect();
    h.add(&s);
    let p = 60.0 / bpm;
    h.beside((first - at as f64 / R).rem_euclid(p), p)
}

#[test]
fn hits_beside_the_planned_beats_are_found_out() {
    for bpm in [75.0, 90.0, 104.0, 120.0, 128.0, 140.0, 160.0] {
        let b = drums(bpm, 0.137, 20.0);
        for off in [-0.1, -0.045, -0.02, 0.0, 0.01, 0.025, 0.05, 0.12, 0.2] {
            for from in [0.0, 4.3, 9.71] {
                let got = asked(&b, from, bpm, 0.137 - off);
                if f64::abs(off) < 0.03 {
                    assert!(got.is_some_and(|g| (g - off).abs() < 0.006), "{bpm} from {from}: {off} became {got:?}");
                } else {
                    assert_eq!(got, None, "{bpm} from {from}: {off}");
                }
            }
        }
    }
}

/// Rhythms whose beats were once found with great certainty in the wrong place. The places are those wrong ones.
#[test]
fn a_certain_mistake_is_noticed_in_the_sound() {
    let bass = |b: &mut Band, t: f64, l: f32| b.note(t, 65.0, l, 0.5);
    let all: Vec<(&str, Band, f64, f64)> = vec![
        ("bass and chords half a beat early", each(110.0, 0.137, 20.0, |b, i, t, p| { b.hat(t, 0.12); if i % 2 == 1 { b.snare(t, 0.15); } else { [131.0, 165.0, 196.0].iter().for_each(|h| b.note(t - p / 2.0, *h, 0.25, 0.8)); bass(b, t - p / 2.0, 0.4); } }), 110.0, 0.137 + 30.0 / 110.0),
        ("the kick a sixteenth early", each(105.0, 0.137, 20.0, |b, i, t, p| { if i % 2 == 0 { b.kick(t - p / 4.0, 0.6); bass(b, t - p / 4.0, 0.4) } else { b.snare(t, 0.3) } b.hat(t, 0.15); b.hat(t + p / 2.0, 0.15); }), 105.0, 0.137 - 15.0 / 105.0),
        ("the same, on the snare", each(105.0, 0.137, 20.0, |b, i, t, p| { if i % 2 == 0 { b.kick(t - p / 4.0, 0.6); bass(b, t - p / 4.0, 0.4) } else { b.snare(t, 0.3) } b.hat(t, 0.15); b.hat(t + p / 2.0, 0.15); }), 105.0, 0.137),
        ("a kick every beat and a half", each(120.0, 0.137, 20.0, |b, i, t, p| { if i % 3 == 0 { b.kick(t, 0.6); b.kick(t + p * 1.5, 0.6); } if i % 2 == 1 { b.snare(t, 0.25); } b.hat(t, 0.15); }), 80.0, 0.137),
        ("an arpeggio in threes", each(125.0, 0.137, 20.0, |b, i, t, p| (0..4).for_each(|k| { let n = i * 4 + k; b.note(t + k as f64 * p / 4.0, [440.0, 262.0, 330.0][n % 3], if n % 3 == 0 { 0.35 } else { 0.12 }, 0.15); })), 125.0 * 4.0 / 3.0, 0.137),
        ("a clave with offbeat bass", each(100.0, 0.137, 20.0, |b, i, t, p| { if i % 8 == 0 { [0.0, 1.5, 3.0, 5.0, 6.0].iter().for_each(|k| b.hiss(t + k * p, 0.4, 14.0)); } b.note(t + p / 2.0, 98.0, 0.3, 0.2); if i % 2 == 1 { b.note(t + p * 0.75, 98.0, 0.3, 0.2); } }), 100.0, 0.137 + 0.3),
        ("another tempo in the first ten seconds", drums(96.0, 0.1, 20.0), 120.0, 0.1),
    ];
    let mut wrong = Vec::new();
    for (name, b, bpm, first) in &all {
        for k in 0..40 {
            let from = k as f64 * 0.43;
            if let Some(g) = asked(b, from, *bpm, *first) {
                wrong.push(format!("{name} from {from:.2}: {:.0} ms", g * 1000.0));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The hits are where they should be in the middle of what is looked at, but the tempo isn't quite right.
#[test]
fn a_tempo_that_is_a_little_wrong_is_noticed_in_the_distances() {
    for bpm in [84.0, 95.0, 104.0, 120.0, 128.0, 140.0, 158.0] {
        let b = drums(bpm, 0.137, 20.0);
        for (wrong, fine) in [(0.0, true), (0.002, true), (-0.002, true), (0.005, false), (-0.005, false), (0.01, false)] {
            let n = (0..40).filter(|k| {
                let from = *k as f64 * 0.43;
                let p = 60.0 / bpm;
                let mid = 0.137 + ((from + 0.9 - 0.137) / p).round() * p;
                asked(&b, from, bpm * (1.0 + wrong), mid).is_some()
            }).count();
            assert_eq!(n, if fine { 40 } else { 0 }, "{bpm}, {:.1} % wrong", wrong * 100.0);
        }
    }
}

#[test]
fn a_hi_hat_between_the_beats_is_no_doubt_when_every_beat_has_its_kick() {
    let b = each(128.0, 0.137, 20.0, |b, i, t, p| { b.kick(t, 0.5); b.hiss(t + p / 2.0, 0.4, 20.0); b.hat(t, 0.1); if i % 2 == 1 { b.snare(t, 0.2); } });
    for k in 0..40 {
        let from = k as f64 * 0.43;
        assert!(asked(&b, from, 128.0, 0.137).is_some_and(|o| o.abs() < 0.01), "from {from}");
        assert_eq!(asked(&b, from, 128.0, 0.137 + 30.0 / 128.0), None, "half a beat off, from {from}");
    }
}

#[test]
fn beats_in_threes_and_sound_without_bass_are_left_alone() {
    let threes = each(110.0, 0.137, 20.0, |b, _, t, p| (0..3).for_each(|k| { b.kick(t + k as f64 * p / 3.0, 0.3); b.hat(t + k as f64 * p / 3.0, 0.2); }));
    let hats = each(120.0, 0.137, 20.0, |b, _, t, _| b.hat(t, 0.3));
    let steady = each(120.0, 0.137, 20.0, |b, i, t, _| if i % 8 == 0 { b.note(t, 110.0, 0.3, 4.0) });
    let silent = Band::new(20.0);
    for (name, b, bpm) in [("threes", &threes, 110.0), ("hats", &hats, 120.0), ("long notes", &steady, 120.0), ("silence", &silent, 120.0)] {
        for from in [0.0, 3.3, 7.77] {
            assert_eq!(asked(b, from, bpm, 0.137), None, "{name} from {from}");
        }
    }
}

// ---- through the speakers' own path ----

struct Deck {
    sound: Vec<f32>,
    at: usize,
    turn: u64,
}

/// The speakers, and decoders that keep their buffers full.
struct Sim {
    o: Output,
    f: Feed,
    d: Dsp,
    t: Tone,
    decks: Vec<Deck>,
    all: Vec<f32>,
    /// Look at the sound, as the thread does.
    looks: bool,
}

impl Sim {
    fn new() -> Sim {
        let o = Output::new();
        o.set_volume(100);
        let (f, t) = (o.feed(), Tone::new(&o.desk()));
        Sim { f, t, d: Dsp::new(RATE), decks: Vec::new(), all: Vec::new(), looks: true, o }
    }
    fn deck(&mut self, turn: u64, sound: Vec<f32>) {
        self.decks.push(Deck { sound, at: 0, turn });
    }
    /// The playing song from this second on.
    fn plays(&mut self, sound: &[f32], from: f64) {
        let turn = self.o.start(from);
        self.deck(turn, sound[(from * R) as usize * 2..].to_vec());
    }
    fn fill(&mut self) {
        for d in &mut self.decks {
            let Some(room) = self.o.room(d.turn) else { continue };
            let n = room.min(d.sound.len() - d.at);
            if n > 0 {
                assert!(self.f.push(d.turn, &d.sound[d.at..d.at + n]));
                d.at += n;
                if d.at == d.sound.len() {
                    self.f.end(d.turn);
                }
            }
        }
    }
    fn go(&mut self, secs: f64) {
        for _ in 0..(secs * 100.0).round() as usize {
            self.fill();
            if self.looks {
                self.decks.last().map(|d| self.o.judge(d.turn));
            }
            let mut out = [0.0; 882];
            self.o.pull(&mut self.d, &mut self.t, &mut out);
            self.all.extend(out);
        }
    }
    /// Without what the limiter holds back at the start.
    fn heard(&self) -> &[f32] {
        &self.all[self.d.delay() * 2..]
    }
}

/// When a hit begins on this side near this second, heard by its high notes.
fn hit(all: &[f32], side: usize, at: f64) -> Option<f64> {
    const STEP: usize = 22;
    let from = ((at - 0.09) * R) as usize;
    let v: Vec<f32> = (0..0.18_f64.mul_add(R, 0.0) as usize / STEP).map(|k| (0..STEP).map(|i| { let j = (from + k * STEP + i) * 2 + side; (all.get(j + 2).unwrap_or(&0.0) - all.get(j).unwrap_or(&0.0)).powi(2) }).sum()).collect();
    let top = v.iter().copied().fold(0.0, f32::max);
    (top > 1e-9).then(|| v.iter().position(|e| *e > top * 0.3).unwrap()).map(|k| (from + k * STEP) as f64 / R)
}

const LONG: f64 = 70.0;
const FROM: f64 = 50.0;

/// Both songs, the plan, and everything that was heard from second `FROM` of the first on.
fn mixed(a: f64, b: f64, fade: f64, first: f64) -> (Sim, Plan) {
    let (one, two) = (drums(a, 0.137, LONG), drums(b, first, 60.0));
    let mut s = Sim::new();
    s.plays(&one.side(0), FROM);
    let p = plan(FROM, late(a, 0.137, LONG, 0.9), LONG as u32, place(b, first, 0.9), 60, fade).unwrap();
    let turn = s.o.cue(p).unwrap();
    s.deck(turn, two.side(1));
    s.go(p.start as f64 / R - FROM - 0.02);
    assert_eq!(s.o.fits(), Some(true), "{a} {b}");
    (s, p)
}

#[test]
fn the_hits_of_both_songs_meet_all_the_way() {
    let mut worst = (0f64, String::new());
    for (a, b, first) in [(120.0, 124.0, 0.0), (128.0, 122.0, 0.31), (70.0, 140.0, 0.2), (140.0, 70.0, 0.2), (100.0, 106.0, 0.11), (126.0, 119.0, 0.4), (95.0, 95.0, 0.55), (150.0, 158.0, 0.05)] {
        for fade in [5.0, 12.0] {
            let (mut s, p) = mixed(a, b, fade, first);
            s.go(p.len as f64 / R + 1.0);
            let (pa, start) = (60.0 / a, p.start as f64 / R);
            let (mut n, mut most) = (0, 0f64);
            for k in 0..200 {
                let t = 0.137 + k as f64 * pa;
                // The very first and last beats are too quiet to be measured.
                if t < start + 0.06 || t > start + p.len as f64 / R - 0.2 {
                    continue;
                }
                let (Some(x), Some(y)) = (hit(s.heard(), 0, t - FROM), hit(s.heard(), 1, t - FROM)) else { continue };
                let off = (y - x) * 1000.0;
                // The song with half the tempo has its hi-hat on every other beat.
                (n, most) = (n + 1, if off.abs() > f64::abs(most) { off } else { most });
            }
            println!("{a} -> {b}, {fade} s: {n} beats, at most {most:.1} ms apart, speed {:.4}", p.speed);
            assert!(n >= 5);
            if most.abs() > worst.0 {
                worst = (most.abs(), format!("{a} -> {b}, {fade} s"));
            }
        }
    }
    assert!(worst.0 <= 15.0, "{worst:?}");
}

/// The tempo that is known is a little wrong, and nobody can hear it at the end either.
#[test]
fn a_tempo_that_is_a_little_wrong_keeps_the_hits_together_to_the_end() {
    let mut worst = 0f64;
    for (a, b) in [(120.0, 124.0), (128.0, 122.0), (100.0, 100.0), (95.0, 99.0), (140.0, 140.0)] {
        for (x, y) in [(0.002, 0.0), (-0.002, 0.0), (0.0, 0.002), (0.0, -0.002), (0.002, 0.002), (0.005, 0.0), (0.0, -0.005)] {
            let (one, two) = (drums(a, 0.137, LONG), drums(b, 0.2, 60.0));
            let (wa, wb) = (a * (1.0 + x), b * (1.0 + y));
            // Right near the change, as it is when the last 30 seconds were measured.
            let real = 0.137 + ((58.0 - 0.137) * a / 60.0).round() * 60.0 / a;
            let first = real - ((real - 41.0) * wa / 60.0).floor() * 60.0 / wa;
            let mut s = Sim::new();
            s.plays(&one.side(0), FROM);
            let p = plan(FROM, place(wa, first, 0.9), LONG as u32, place(wb, 0.2, 0.9), 60, 12.0).unwrap();
            let turn = s.o.cue(p).unwrap();
            s.deck(turn, two.side(1));
            s.go(p.start as f64 / R - FROM - 0.02);
            if f64::max(x.abs(), y.abs()) > 0.004 {
                assert_eq!(s.o.fits(), Some(false), "{a} {b} {x} {y}");
                continue;
            }
            assert_eq!(s.o.fits(), Some(true), "{a} {b} {x} {y}");
            s.go(p.len as f64 / R + 1.0);
            let (start, end) = (p.start as f64 / R, (p.start + p.len as u64) as f64 / R);
            let off: Vec<f64> = (0..200).map(|k| 0.137 + k as f64 * 60.0 / a).filter(|t| (start + 0.06..end - 0.2).contains(t)).filter_map(|t| Some((hit(s.heard(), 1, t - FROM)? - hit(s.heard(), 0, t - FROM)?) * 1000.0)).collect();
            let most = off.iter().fold(0f64, |m, v| m.max(v.abs()));
            println!("{a} ({:+.1} %) -> {b} ({:+.1} %), {:.1} s: {:.1} ms apart at the end, {most:.1} at most", x * 100.0, y * 100.0, end - start, off.last().unwrap());
            worst = worst.max(most);
        }
    }
    println!("worst {worst:.1} ms");
    assert!(worst <= 30.0, "{worst}");
}

/// However long a change was chosen, the song before is heard up to its end: in a change on the beat, and in the ordinary fade after a refusal.
#[test]
fn the_song_before_is_heard_to_its_end() {
    for fade in [12.0, 8.0, 2.0] {
        // Refused, because one of them has another tempo than was thought.
        for (fits, a, b) in [(true, 120.0, 124.0), (false, 120.0, 125.5), (false, 121.5, 124.0)] {
            let (one, two) = (drums(a, 0.137, LONG), drums(b, 0.2, 60.0));
            let mut s = Sim::new();
            s.plays(&one.side(0), FROM);
            let p = plan(FROM, late(120.0, 0.137, LONG, 0.9), LONG as u32, place(124.0, 0.2, 0.9), 60, fade).unwrap();
            let turn = s.o.cue(p).unwrap();
            s.deck(turn, two.side(1));
            while s.o.fits().is_none() {
                assert!(s.o.position() < LONG - 1.0);
                s.go(0.01);
            }
            assert_eq!(s.o.fits(), Some(fits), "{fade}");
            let left = LONG - s.o.position();
            if !fits {
                // What the program does then: the ordinary fade, as long as was chosen or as is left.
                // What speaks against the next song is known long before. The sound of the playing one is only there shortly before the change:
                // then it is never less than that would have had.
                assert!(s.o.uncue(turn) && left >= if b != 124.0 { fade + 1.0 } else { f64::min(fade, p.len as f64 / R + ROUND) }, "{fade}, {a} {b}: {left} s are left for it");
                println!("{fade} s, refused: the ordinary fade has {:.2} s", left.min(fade));
                s.decks.pop();
                s.go((left - fade).max(0.0));
                let t = s.o.start_over(0.0, left.min(fade) as f32);
                s.deck(t, two.side(1));
            }
            s.go(left + 1.0);
            let last = |side: usize| s.heard().iter().skip(side).step_by(2).rposition(|v| v.abs() > 0.001).unwrap() as f64 / R + FROM;
            println!("{fade} s, {}: the song before is heard up to {:.2} s before its end", if fits { "on the beat" } else { "refused" }, LONG - last(0));
            assert!(LONG - last(0) < if fits { 1.3 } else { 0.6 }, "{fade} {fits}: silent {:.2} s before its end", LONG - last(0));
        }
    }
}

#[test]
fn afterwards_the_song_is_exactly_as_it_is() {
    for (a, b) in [(120.0, 126.0), (128.0, 122.0), (100.0, 100.0)] {
        let (mut s, p) = mixed(a, b, 5.0, 0.2);
        s.go((p.len + p.back) as f64 / R + 1.0);
        assert!(s.o.speed() == 1.0 && !s.o.fading());
        let (from, at) = (s.all.len(), s.o.position());
        s.go(2.0);
        let want = drums(b, 0.2, 60.0).side(1);
        let got = &s.all[from..];
        // The place is known to the sample, but what the limiter does is rounded.
        let i = (at * R).round() as usize;
        let best = (i - 3..i + 4).map(|i| got.iter().zip(&want[i * 2..]).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)).fold(1.0, f32::min);
        assert!(best < 1e-6, "{a} {b}: {best}");
    }
}

/// Long notes show every jump.
#[test]
fn nothing_clicks_and_nothing_is_louder() {
    let tone = |hz: f32, secs: f32| -> Vec<f32> { (0..(secs * RATE as f32) as usize).flat_map(|i| [(i as f32 * hz / RATE as f32 * TAU).sin() * 0.25; 2]).collect() };
    for (x, y) in [(60.0, 75.0), (50.0, 440.0), (300.0, 90.0), (1000.0, 700.0)] {
        for (from, to, interrupt) in [(120.0, 126.0, None), (126.0, 120.0, None), (120.0, 124.0, Some(1.0)), (120.0, 124.0, Some(3.2)), (120.0, 124.0, Some(4.9))] {
            let mut s = Sim::new();
            s.looks = false;
            s.plays(&tone(x, LONG as f32), FROM);
            let p = plan(FROM, late(from, 0.1, LONG, 0.9), LONG as u32, place(to, 0.2, 0.9), 60, 6.0).unwrap();
            let turn = s.o.cue(p).unwrap();
            s.deck(turn, tone(y, 30.0));
            s.go(1.0);
            s.o.agree();
            s.go(p.start as f64 / R - FROM - 1.0 + interrupt.unwrap_or(0.0));
            if interrupt.is_some() {
                // Another song is chosen in the middle of the change.
                let t = s.o.start_over(0.0, 1.0);
                s.deck(t, tone(200.0, 9.0));
            }
            s.go(8.0);
            let steepest = |hz: f32| 0.25 * TAU * hz / RATE as f32;
            let most = s.all.chunks_exact(2).collect::<Vec<_>>().windows(2).skip(500).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
            assert!(most < (steepest(x) + steepest(y) + steepest(200.0)) * 1.1 + 0.001, "{x} Hz {y} Hz {interrupt:?}: a jump of {most}");
            let peak = s.all.iter().fold(0f32, |m, v| m.max(v.abs()));
            // Two notes in an ordinary fade come to 1.41 times one of them, three to a little more.
            assert!(peak < 0.25 * if interrupt.is_some() { 1.8 } else { 1.43 }, "{x} Hz {y} Hz {interrupt:?}: {peak}");
        }
    }
}

#[test]
fn drums_are_no_louder_than_in_an_ordinary_fade() {
    let (one, two) = (drums(120.0, 0.137, LONG), drums(124.0, 0.1, 60.0));
    let peak = |s: &Sim| s.all.iter().fold(0f32, |m, v| m.max(v.abs()));
    let p = plan(FROM, late(120.0, 0.137, LONG, 0.9), LONG as u32, place(124.0, 0.1, 0.9), 60, 6.0).unwrap();
    let mut s = Sim::new();
    s.plays(&one.stereo(), FROM);
    let turn = s.o.cue(p).unwrap();
    s.deck(turn, two.stereo());
    s.go(LONG - FROM);
    let ours = peak(&s);
    let mut s = Sim::new();
    s.looks = false;
    s.plays(&one.stereo(), FROM);
    s.go(p.start as f64 / R - FROM);
    let t = s.o.start_over(0.0, p.len as f32 / RATE as f32);
    s.deck(t, two.stereo());
    s.go(6.0);
    println!("beat on beat {ours}, ordinary {}", peak(&s));
    assert!(ours <= peak(&s) * 1.02, "{ours}, not {}", peak(&s));
}

/// The bass of only one song is heard, but for a moment.
#[test]
fn the_bass_goes_from_one_to_the_other() {
    let bass: Vec<f32> = (0..(LONG * R) as usize).map(|i| (i as f32 * 55.0 / RATE as f32 * TAU).sin() * 0.3).collect();
    let mut s = Sim::new();
    s.looks = false;
    s.plays(&bass.iter().flat_map(|v| [*v, 0.0]).collect::<Vec<_>>(), FROM);
    let p = plan(FROM, late(120.0, 0.1, LONG, 0.9), LONG as u32, place(120.0, 0.1, 0.9), 60, 8.0).unwrap();
    let turn = s.o.cue(p).unwrap();
    s.deck(turn, bass.iter().flat_map(|v| [0.0, *v]).collect());
    s.go(1.0);
    s.o.agree();
    s.go(LONG - FROM - 1.0);
    let loud = |c: usize, at: f64| { let i = ((p.start as f64 / R - FROM + at) * R) as usize; (s.heard()[i * 2..(i + 4410) * 2].iter().skip(c).step_by(2).map(|v| v * v).sum::<f32>() / 4410.0).sqrt() / 0.212 };
    let hand = p.hand as f64 / R;
    println!("before {} {}, after {} {}", loud(0, hand - 0.5), loud(1, hand - 0.5), loud(0, hand + 0.1), loud(1, hand + 0.1));
    // In an ordinary fade each of them would have 0.71 here.
    assert!(loud(0, hand - 0.5) > 0.7 && loud(1, hand - 0.5) < 0.1 && loud(0, hand + 0.1) < 0.1 && loud(1, hand + 0.1) > 0.7);
    assert!(loud(0, 0.3) > 0.97 && loud(1, 0.3) < 0.02 && loud(1, p.len as f64 / R - 0.4) > 0.97 && loud(0, p.len as f64 / R - 0.4) < 0.02);
}

/// Real songs, heard by nobody: BEAT_FILES names files, divided by ;. cargo test live_real_changes -- --ignored --nocapture
#[test]
#[ignore]
fn live_real_changes() {
    let m = Moods::default();
    let songs: Vec<(Track, Vec<f32>)> = std::env::var("BEAT_FILES").unwrap_or_default().split(';').filter(|f| !f.is_empty()).map(|f| {
        let mut s = crate::stream::Song::open_file(std::path::Path::new(f)).unwrap();
        let (t, mut all) = (song(f, s.secs), Vec::new());
        let mut r = m.want(&t, 0).unwrap();
        while s.next().unwrap() {
            r.add(&s.out);
            all.extend_from_slice(&s.out);
        }
        r.end(true);
        (t, all)
    }).collect();
    let look = |s: &[f32], from: f64, p: Place| {
        let mut h = Hits::default();
        let i = (from * R) as usize * 2;
        h.add(&s[i..(i + 164_000).min(s.len())]);
        h.beside((p.beat_at - from).rem_euclid(60.0 / p.bpm), 60.0 / p.bpm)
    };
    for (i, (t, s)) in songs.iter().enumerate() {
        let (first, last) = m.places(t).unwrap();
        let secs = s.len() as f64 / 2.0 / R;
        println!("song {i}, {secs:.1} s: first {first:.2?} last {last:.2?}");
        for (p, from) in [(first, 0.0), (last, secs - 30.0)] {
            let Some(p) = p else { continue };
            println!("    {:?}", (0..28).map(|k| look(s, from + k as f64, p).map_or("no".into(), |o| format!("{:.0}", o * 1000.0))).collect::<Vec<_>>());
        }
    }
    for (i, a) in songs.iter().enumerate() {
        for (j, b) in songs.iter().enumerate() {
            let (Some(x), Some(y)) = (m.places(&a.0).unwrap().1, m.places(&b.0).unwrap().0) else { continue };
            let from = a.0.secs as f64 - 20.0;
            let Some(p) = plan(from, x, a.0.secs, y, b.0.secs, 6.0) else { println!("{i} -> {j}: an ordinary fade is planned"); continue };
            let mut s = Sim::new();
            let side = |v: &[f32], c: usize| v.as_chunks::<2>().0.iter().flat_map(|f| { let m = (f[0] + f[1]) / 2.0; if c == 0 { [m, 0.0] } else { [0.0, m] } }).collect::<Vec<f32>>();
            s.plays(&side(&a.1, 0), from);
            let turn = s.o.cue(p).unwrap();
            s.deck(turn, side(&b.1, 1));
            s.go(p.start as f64 / R - from + 0.5);
            let yes = s.o.turn() == turn;
            s.go(if yes { p.len as f64 / R } else { 0.0 });
            // How far apart the hits of both are, every half second of the change.
            let pa = 60.0 / x.bpm;
            let apart = |t: f64| {
                let of = |c: usize| {
                    let (mut h, i) = (Hits::default(), (t * R) as usize);
                    h.add(&s.heard().get(i * 2..(i + 82_000) * 2)?.as_chunks::<2>().0.iter().flat_map(|f| [f[c]; 2]).collect::<Vec<f32>>());
                    h.beside((x.beat_at - from - t).rem_euclid(pa), pa)
                };
                Some((of(1)? - of(0)?) * 1000.0)
            };
            let all: Vec<String> = (0..).map(|k| p.start as f64 / R - from + k as f64 * 0.5).take_while(|t| yes && t + 1.9 < (p.start + p.len as u64) as f64 / R - from).map(|t| apart(t).map_or("?".into(), |v| format!("{v:.0}"))).collect();
            println!("{i} -> {j}: speed {:.3}, {} {all:?}", p.speed, if yes { "on the beat" } else { "the sound says no" });
        }
    }
}

// ---- when something comes between ----

fn cued(fade: f64) -> (Sim, Plan, u64) {
    let mut s = Sim::new();
    s.plays(&drums(120.0, 0.137, LONG).side(0), FROM);
    let p = plan(FROM, late(120.0, 0.137, LONG, 0.9), LONG as u32, place(124.0, 0.1, 0.9), 60, fade).unwrap();
    let turn = s.o.cue(p).unwrap();
    s.deck(turn, drums(124.0, 0.1, 60.0).side(1));
    (s, p, turn)
}

/// The longest silence on both sides, in seconds.
fn silence(all: &[f32]) -> f64 {
    let (mut most, mut n) = (0, 0);
    for f in all.chunks_exact(2) {
        n = if f[0].abs().max(f[1].abs()) < 1e-5 { n + 1 } else { 0 };
        most = most.max(n);
    }
    most as f64 / R
}

#[test]
fn a_song_that_ends_early_leaves_no_silence() {
    for (fade, early) in [(2.0, 3.0), (8.0, 3.0), (5.0, 6.0)] {
        let (mut s, p, turn) = cued(fade);
        let cut = ((LONG - FROM - early) * R) as usize * 2;
        s.decks[0].sound.truncate(cut);
        s.go(LONG - FROM - early + 2.0);
        if s.o.speed() == 1.0 {
            assert!(s.o.turn() == turn && !s.o.fading() && s.o.position() > 1.9, "it follows at once, as it is");
        } else {
            // Most of the change was still to be had.
            assert!(s.o.turn() == turn && LONG - early - p.start as f64 / R > fade / 2.0 - 0.5);
        }
        let gap = silence(s.heard());
        assert!(gap < 0.35, "{fade} s, {early} s early: {gap} s of silence");
    }
}

#[test]
fn a_late_song_or_wrong_hits_leave_the_ordinary_fade() {
    // No sound of the next song comes.
    let (mut s, p, turn) = cued(5.0);
    s.decks.pop();
    s.deck(turn, Vec::new());
    s.go(p.start as f64 / R - FROM + 0.5);
    assert!(s.o.misfit() && s.o.turn() != turn && !s.o.fading());
    assert!(s.o.uncue(turn) && s.o.room(turn).is_none());
    // Its beats are elsewhere.
    let mut s = Sim::new();
    s.plays(&drums(120.0, 0.137, LONG).side(0), FROM);
    let p = plan(FROM, late(120.0, 0.137, LONG, 0.9), LONG as u32, place(124.0, 0.3, 0.99), 60, 5.0).unwrap();
    let turn = s.o.cue(p).unwrap();
    s.deck(turn, drums(124.0, 0.1, 60.0).side(1));
    s.go(p.start as f64 / R - FROM + 0.5);
    assert!(s.o.misfit() && s.o.turn() != turn);
    // And so are those of the playing one.
    let (mut s, p, turn) = cued(5.0);
    s.decks[0].sound = drums(120.0, 0.25, LONG).side(0)[(FROM * R) as usize * 2..].to_vec();
    s.go(p.start as f64 / R - FROM + 0.5);
    assert!(s.o.misfit() && s.o.turn() != turn);
}

#[test]
fn a_pause_waits_and_a_jump_or_another_speed_ends_it() {
    // Paused before the change and in the middle of it.
    let (mut s, p, turn) = cued(5.0);
    for _ in 0..2 {
        s.o.set_paused(true);
        let (at, n) = (s.o.position(), s.all.len());
        s.go(3.0);
        assert!(s.o.position() == at && s.all[n + 2000..].iter().all(|v| *v == 0.0));
        s.all.truncate(n);
        s.o.set_paused(false);
        s.go(p.start as f64 / R - FROM + 1.0);
    }
    assert!(s.o.turn() == turn);
    // A jump in the new song ends the old one, and its tempo is its own.
    let (mut s, p, turn) = cued(5.0);
    s.go(p.start as f64 / R - FROM + 1.0);
    assert!(s.o.fading() && s.o.speed() != 1.0);
    let t = s.o.jump(10.0);
    assert!(t != turn && s.o.speed() == 1.0 && !s.o.fading());
    // Another speed or pitch before the change: it doesn't come.
    for (speed, pitch) in [(0.9, 0.0), (1.0, 2.0)] {
        let (mut s, p, turn) = cued(5.0);
        s.go(1.0);
        s.o.set_pace(speed, pitch);
        s.go(p.start as f64 / R - FROM + 2.0);
        assert!(s.o.turn() != turn && s.o.misfit());
        assert!(s.o.uncue(turn) && s.o.cue(p).is_none());
    }
    // In the middle of it, or while the tempo goes back: what was chosen counts.
    let (mut s, p, _) = cued(5.0);
    s.go(p.start as f64 / R - FROM + 8.0);
    assert!(s.o.speed() != 1.0);
    s.o.set_pace(0.8, 0.0);
    s.go(1.0);
    assert_eq!(s.o.speed(), 0.8);
    let (mut s, p, _) = cued(5.0);
    s.go(p.start as f64 / R - FROM + 8.0);
    s.o.steady();
    s.go(0.1);
    assert_eq!(s.o.speed(), 1.0);
    // The same for a room, which also hears it as it is.
    let (mut s, p, turn) = cued(5.0);
    s.o.set_fine(1.01);
    s.go(p.start as f64 / R - FROM + 1.0);
    assert!(s.o.turn() != turn && s.o.misfit());
}

#[test]
fn another_choice_throws_the_next_song_away() {
    let (mut s, p, turn) = cued(5.0);
    s.go(2.0);
    let t = s.o.start_over(0.0, 1.0);
    assert!(t > turn, "a number that was given to the other one isn't used again");
    assert!(s.o.room(turn).is_none() && s.o.uncue(turn));
    // In the middle of the change.
    let (mut s, _, turn2) = cued(5.0);
    s.go(p.start as f64 / R - FROM + 1.5);
    assert!(!s.o.uncue(turn2), "it has come in");
    let t = s.o.start_over(0.0, 1.0);
    s.deck(t, drums(100.0, 0.1, 9.0).side(0));
    s.go(3.0);
    assert!(s.o.speed() == 1.0 && !s.o.fading() && silence(s.heard()) < 0.3);
}

#[test]
fn a_hearing_test_waits_with_everything() {
    let (mut s, p, turn) = cued(5.0);
    s.go(1.0);
    let at = s.o.position();
    s.o.desk().begin();
    s.go(p.start as f64 / R);
    assert!(s.o.turn() != turn && s.o.position() == at);
}

/// The place in the song goes on without a jump, whatever the speed.
#[test]
fn the_place_follows_the_song() {
    let (mut s, p) = mixed(120.0, 126.0, 5.0, 0.2);
    s.go(0.02);
    let mut last = s.o.position();
    for k in 0..((p.len + p.back) as usize / 441 + 50) {
        s.go(0.01);
        let now = s.o.position();
        assert!(now >= last && now - last < 0.012, "{k}: {last} {now}");
        last = now;
    }
    // At 120 instead of 126 it plays 4.8 % slower, and then half of that on average.
    let took = (p.len + p.back) as f64 / R + 0.5;
    let want = p.len as f64 / R * p.speed + p.back as f64 / R * (1.0 + p.speed) / 2.0 + 0.5;
    assert!((last - want).abs() < 0.05, "{last}, not {want} after {took}");
}

/// What it costs: cargo test what_a_change_costs -- --nocapture
#[test]
fn what_a_change_costs() {
    let run = |cue: bool| {
        let (one, two) = (drums(128.0, 0.137, LONG).stereo(), drums(121.0, 0.1, 60.0).stereo());
        let mut s = Sim::new();
        s.plays(&one, FROM);
        let p = plan(FROM, late(128.0, 0.137, LONG, 0.9), LONG as u32, place(121.0, 0.1, 0.9), 60, 12.0).unwrap();
        if cue {
            let turn = s.o.cue(p).unwrap();
            s.deck(turn, two);
        } else {
            s.looks = false;
        }
        s.go(p.start as f64 / R - FROM + 0.1);
        let mut used = Duration::ZERO;
        let mut most = Duration::ZERO;
        for _ in 0..1000 {
            s.fill();
            let mut out = [0.0; 882];
            let t = Instant::now();
            s.o.pull(&mut s.d, &mut s.t, &mut out);
            used += t.elapsed();
            most = most.max(t.elapsed());
        }
        (used.as_secs_f64() * 10.0, most)
    };
    let (with, without) = (run(true), run(false));
    println!("10 s of a change: {:.2} % of a core, {:?} at most; one song alone {:.2} %, {:?}", with.0, with.1, without.0, without.1);
}

/// From the sound alone, as in the program: what is heard is learned, and with that a change is planned.
#[test]
fn learned_beats_lead_to_a_change() {
    let m = Moods::default();
    for (i, (a, b)) in [(120.0, 124.0), (128.0, 122.0), (100.0, 104.0)].into_iter().enumerate() {
        let (one, two) = (drums(a, 0.137, LONG), drums(b, 0.21, 62.0));
        let (x, y) = (song(&format!("x{i}"), LONG as u32), song(&format!("y{i}"), 62));
        for (t, s) in [(&x, &one), (&y, &two)] {
            let mut r = m.want(t, 0).unwrap();
            s.stereo().chunks(4096).for_each(|c| r.add(c));
            r.end(true);
        }
        let (end, start) = (m.places(&x).unwrap().1.unwrap(), m.places(&y).unwrap().0.unwrap());
        let p = plan(FROM, end, LONG as u32, start, 62, 5.0).unwrap_or_else(|| panic!("{end:?} {start:?}"));
        let mut s = Sim::new();
        s.plays(&one.side(0), FROM);
        let turn = s.o.cue(p).unwrap();
        s.deck(turn, two.side(1));
        s.go(LONG - FROM);
        assert!(s.o.turn() == turn, "{a} {b}");
        let pa = 60.0 / a;
        let off: Vec<f64> = (0..200).map(|k| 0.137 + k as f64 * pa).filter(|t| *t > p.start as f64 / R + 0.1 && *t < (p.start + p.len as u64) as f64 / R - 0.2).filter_map(|t| Some((hit(s.heard(), 1, t - FROM)? - hit(s.heard(), 0, t - FROM)?) * 1000.0)).collect();
        println!("{a} -> {b}: {off:.1?}");
        assert!(off.len() > 5 && off.iter().all(|o| o.abs() <= 15.0), "{off:?}");
    }
}
