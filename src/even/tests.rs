use super::*;
use crate::audio::Output;
use crate::dsp::{Dsp, PRESETS};
use crate::energy::Energy;
use crate::hearing::Tone;
use crate::mix;
use crate::model::Service;
use crate::mood::Place;
use crate::playlist::tests::most_taken;
use crate::practice::Mark;
use crate::spatial::{Kind, Surround};
use std::time::{Duration, Instant};

const R: usize = RATE as usize;

fn song(id: &str, secs: u32) -> Track {
    Track { service: Service::YouTube, id: id.into(), title: "".into(), artist: "".into(), secs, cover: None }
}

/// 1 kHz on both sides, for so many seconds at each level in dBFS.
fn tones(parts: &[(f32, f32)]) -> Vec<f32> {
    let mut o = Vec::new();
    for (db, secs) in parts {
        for _ in 0..(secs * R as f32).round() as usize {
            let w = (std::f64::consts::TAU * 1000.0 * (o.len() / 2) as f64 / R as f64).sin() as f32 * times(*db);
            o.extend([w, w]);
        }
    }
    o
}

/// Something like music: a chord, noise on every beat, and a level in dB for each part of so many seconds.
fn music(parts: &[(f32, f32)], seed: u32) -> Vec<f32> {
    let (mut o, mut r) = (Vec::new(), seed | 1);
    for (db, secs) in parts {
        for _ in 0..(secs * R as f32) as usize {
            let t = (o.len() / 2) as f32 / R as f32;
            r = r.wrapping_mul(1664525).wrapping_add(1013904223);
            let hit = (-(t % 0.5) * 14.0).exp() * (r as f32 / u32::MAX as f32 - 0.5);
            let w = |hz: f32| (std::f32::consts::TAU * (hz * t).fract()).sin();
            let l = (w(110.0) * 0.25 + w(277.0) * 0.12 + hit * 0.9) * times(*db);
            o.extend([l, l * 0.9 + w(440.0) * 0.06 * times(*db)]);
        }
    }
    o
}

fn measured(sound: &[f32]) -> f32 {
    let mut m = Meter::new(0);
    sound.chunks(2050).for_each(|c| m.add(c));
    m.lufs().unwrap()
}

/// As if the whole song had been heard before.
fn know(o: &Output, t: &Track, sound: &[f32]) -> Loud {
    let mut m = Meter::new(0);
    m.add(sound);
    let l = m.loud(0, true, 0).unwrap();
    o.even().lock().put(key(t), Some(l));
    l
}

/// Speakers that aren't there, and a song that is decoded into them as far as there is room.
struct Deck {
    o: Output,
    d: Dsp,
    t: Tone,
    eq: Equalizer,
    around: Surround,
}

impl Deck {
    fn new(on: bool) -> Deck {
        let o = Output::new();
        o.set_volume(100);
        o.set_even(on);
        let mut d = Dsp::new(RATE);
        d.start_at(100);
        Deck { d, t: Tone::new(&o.desk()), o, eq: Equalizer::default(), around: Surround::default() }
    }
    fn begin(&self, t: &Track, at: f64, fade: f32) -> u64 {
        let turn = self.o.start_over(at, fade);
        self.o.level(turn, t, at, 0, &self.eq, &self.around);
        turn
    }
    /// So many seconds of each of these songs. The second number is the sample that is pushed next.
    fn play(&mut self, songs: &mut [(u64, &[f32], usize)], secs: f32, mut see: impl FnMut(&Output, &Dsp, &[f32])) {
        let mut out = [0.0; 882];
        for _ in 0..(secs * 100.0).round() as usize {
            for (turn, sound, at) in songs.iter_mut() {
                while *at < sound.len() && self.o.room(*turn).is_some_and(|r| r >= 4096) {
                    let to = (*at + 4096).min(sound.len());
                    self.o.feed().push(*turn, &sound[*at..to]);
                    *at = to;
                    if to == sound.len() {
                        self.o.feed().end(*turn);
                    }
                }
            }
            self.o.pull(&mut self.d, &mut self.t, &mut out);
            see(&self.o, &self.d, &out);
        }
    }
    fn all(&mut self, songs: &mut [(u64, &[f32], usize)], secs: f32) -> Vec<f32> {
        let mut all = Vec::new();
        self.play(songs, secs, |_, _, out| all.extend(out));
        all
    }
}

// ---- measuring ----

#[test]
fn the_test_signals_of_the_ebu_give_what_they_should() {
    // EBU Tech 3341, 1 to 5.
    let cases: [(&[(f32, f32)], f32); 5] = [
        (&[(-23.0, 20.0)], -23.0),
        (&[(-33.0, 20.0)], -33.0),
        (&[(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)], -23.0),
        (&[(-72.0, 10.0), (-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0), (-72.0, 10.0)], -23.0),
        (&[(-26.0, 20.0), (-20.0, 20.1), (-26.0, 20.0)], -23.0),
    ];
    for (n, (parts, want)) in cases.iter().enumerate() {
        let got = measured(&tones(parts));
        println!("case {}: {got:.3} LUFS", n + 1);
        assert!((got - want).abs() <= 0.1, "case {}: {got}", n + 1);
    }
}

#[test]
fn the_filters_follow_the_standard_over_all_notes() {
    // The response of the filters that BS.1770 gives for 48 kHz.
    let s48 = [[1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585], [1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621]];
    let db = |c: &[[f64; 5]; 2], hz: f64, rate: f64| c.iter().map(|[b0, b1, b2, a1, a2]| {
        let w = std::f64::consts::TAU * hz / rate;
        let size = |x: f64, y: f64, z: f64| (x + y * w.cos() + z * (2.0 * w).cos()).hypot(y * w.sin() + z * (2.0 * w).sin());
        20.0 * (size(*b0, *b1, *b2) / size(1.0, *a1, *a2)).log10()
    }).sum::<f64>();
    for hz in [30.0, 60.0, 200.0, 1000.0, 2000.0, 4000.0, 8000.0, 12000.0] {
        let (a, b) = (db(&weights(), hz, RATE as f64), db(&s48, hz, 48000.0));
        assert!((a - b).abs() < 0.05, "{hz} Hz: {a} and {b}");
    }
}

#[test]
fn pieces_and_repeats_give_the_same_as_the_whole() {
    let all = music(&[(-20.0, 20.0), (-8.0, 20.0)], 5);
    let whole = measured(&all);
    let mut m = Meter::new(0);
    // The loud half first, then all of it, and a piece three times.
    m.jump(20 * R as u64);
    m.add(&all[20 * R * 2..]);
    for _ in 0..3 {
        m.jump(0);
        m.add(&all[..25 * R * 2]);
    }
    let l = m.loud(40, true, 0).unwrap();
    assert!((l.lufs - whole).abs() < 0.1 && l.whole() && l.heard <= 1.0, "{l:?}, not {whole}");
    // A third of it isn't the song.
    let mut m = Meter::new(0);
    m.add(&all[..14 * R * 2]);
    assert!(m.loud(40, false, 0).is_none());
    m.add(&all[14 * R * 2..30 * R * 2]);
    let l = m.loud(40, true, 0).unwrap();
    assert!(!l.whole() && (l.heard - 0.75).abs() < 0.02, "it broke off: {l:?}");
}

#[test]
fn odd_sound_does_no_harm() {
    let mut m = Meter::new(0);
    m.add(&[f32::NAN; 9999]);
    m.add(&[f32::INFINITY; 9998]);
    m.add(&vec![0.0; R * 44]);
    assert_eq!((m.lufs(), m.peak), (None, 0.0));
    let silent = m.loud(0, true, 0).unwrap();
    assert_eq!(silent.gain(0.0), 0.0, "silence isn't turned up");
    m.add(&tones(&[(-23.0, 20.0)]));
    assert!((m.lufs().unwrap() + 23.0).abs() < 0.1);
    m.jump(u64::MAX);
    m.add(&[0.5; 1000]);
}

// ---- gains ----

#[test]
fn gains_keep_their_limits() {
    let g = |lufs, peak, heard, boost| Loud { lufs, peak, heard, other: 0 }.gain(boost);
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a}, not {b}");
    near(g(-8.0, 1.0, 1.0, 0.0), -6.0);
    near(g(-1.0, 1.0, 1.0, 0.0), -12.0);
    near(g(-18.0, 0.2, 1.0, 0.0), 4.0);
    near(g(-40.0, 0.01, 1.0, 0.0), 6.0);
    // Its peaks leave less room, or none, and what comes after takes some.
    assert!(times(g(-20.0, 0.7, 1.0, 0.0)) * 0.7 <= 0.98);
    near(g(-20.0, 1.0, 1.0, 0.0), 0.0);
    near(g(-20.0, 0.2, 1.0, 20.0), 0.0);
    assert!(g(-15.0, 1.3, 1.0, 0.0) < -2.2);
    // Heard only in part, it isn't made louder.
    near(g(-20.0, 0.1, 0.8, 0.0), 0.0);
}

#[test]
fn a_quiet_and_a_loud_song_come_out_equally_loud_from_the_first_sample() {
    let (quiet, loud) = (music(&[(-8.0, 21.0)], 1), music(&[(3.0, 21.0)], 2));
    assert!(measured(&loud) - measured(&quiet) > 10.5);
    let mut heard = Vec::new();
    for (sound, name) in [(&quiet, "quiet"), (&loud, "loud")] {
        let (mut k, t) = (Deck::new(true), song(name, 21));
        let l = know(&k.o, &t, sound);
        let turn = k.begin(&t, 0.0, 0.0);
        let all = k.all(&mut [(turn, sound, 0)], 20.0);
        let (late, g) = (k.d.delay() * 2, times(l.gain(0.0)));
        // One gain, and nothing else, for all of it.
        assert!(all[late..].iter().zip(sound.iter()).all(|(a, b)| (a - b * g).abs() < 1e-5), "{name}");
        heard.push(measured(&all));
        println!("{name}: {:.2} LUFS, gain {:.2} dB, heard {:.2} LUFS", l.lufs, l.gain(0.0), heard.last().unwrap());
    }
    assert!((heard[0] - heard[1]).abs() < 0.3 && (heard[0] - TARGET).abs() < 0.3, "{heard:?}");
}

#[test]
fn a_jump_and_a_repeated_part_keep_the_gain() {
    let (mut k, t, sound) = (Deck::new(true), song("a", 40), music(&[(2.0, 40.0)], 3));
    let g = times(know(&k.o, &t, &sound).gain(0.0));
    let turn = k.begin(&t, 0.0, 0.0);
    let late = k.d.delay() * 2;
    k.play(&mut [(turn, &sound, 0)], 1.0, |_, _, _| {});
    let turn = k.o.jump(20.0);
    let all = k.all(&mut [(turn, &sound, 20 * R * 2)], 1.0);
    assert!(all[late..].iter().zip(&sound[20 * R * 2..]).all(|(a, b)| (a - b * g).abs() < 1e-5));
    k.o.mark(Mark::Start);
    let mut at = [(turn, &sound[..], 22 * R * 2)];
    at[0].2 = 20 * R * 2 + 2 * R * 2;
    k.play(&mut at, 0.5, |_, _, _| {});
    k.o.mark(Mark::End);
    let all = k.all(&mut at, 1.5);
    // The part is kept in 16 bits.
    let part = &sound[21 * R * 2..];
    assert!(k.o.repeats() && all[late + 1000..R].iter().zip(&part[1000..]).all(|(a, b)| (a - b * g).abs() < 2e-4));
}

/// The gain of every piece of 10 ms of a song nobody knows.
fn first_time(sound: &[f32]) -> Vec<f32> {
    let (mut k, t) = (Deck::new(true), song("new", (sound.len() / 2 / R) as u32));
    let turn = k.begin(&t, 0.0, 0.0);
    let mut all = Vec::new();
    k.play(&mut [(turn, sound, 0)], sound.len() as f32 / 2.0 / R as f32, |o, _, _| all.push(o.gain()));
    all
}

#[test]
fn a_song_heard_for_the_first_time_is_turned_so_slowly_that_nobody_hears_it() {
    let cases: [(&str, &[(f32, f32)]); 7] = [
        ("even and loud", &[(4.0, 90.0)]), ("even and quiet", &[(-14.0, 90.0)]), ("quiet start", &[(-18.0, 15.0), (3.0, 75.0)]), ("very late", &[(-16.0, 50.0), (4.0, 40.0)]),
        ("loud start", &[(4.0, 12.0), (-12.0, 78.0)]), ("up and down", &[(-12.0, 8.0), (3.0, 8.0), (-12.0, 8.0), (3.0, 8.0), (-12.0, 8.0), (3.0, 50.0)]), ("silence first", &[(-120.0, 5.0), (3.0, 85.0)]),
    ];
    for (name, parts) in cases {
        let sound = music(parts, 9);
        let g = first_time(&sound);
        let steps: Vec<f32> = g.windows(2).map(|w| w[1] - w[0]).collect();
        let (up, down) = steps.iter().fold((0f32, 0f32), |a, s| (a.0.max(*s), a.1.min(*s)));
        let late: f32 = steps[3000..].iter().map(|s| s.abs()).sum();
        let turns = steps.iter().filter(|s| s.abs() > 1e-5).map(|s| *s > 0.0).collect::<Vec<_>>().windows(2).filter(|w| w[0] != w[1]).count();
        let want = (TARGET - measured(&sound)).clamp(LOWEST, 0.0);
        println!("{name}: {:.1} dB at the start, {:.1} after 10 s, {:.1} after 30 s, {:.1} at the end; right would be {want:.1}; {late:.2} dB after 30 s, {turns} turns", g[0], g[1000], g[3000], g[g.len() - 1]);
        assert!(up <= SLOW / 100.0 + 1e-4 && down >= -FAST / 100.0 - 1e-4, "{name}: {up} {down}");
        assert!(late <= REST + 0.01, "{name}: {late} dB after 30 s");
        assert!(g.iter().all(|g| *g <= 0.0) && turns <= 2, "{name}: {turns}");
        if parts.len() == 1 {
            assert!((g[3000] - want).abs() < 1.0, "{name}: {} and not {want}", g[3000]);
        }
    }
}

#[test]
fn the_second_time_it_is_exact() {
    let (mut k, t, sound) = (Deck::new(true), song("b", 45), music(&[(-12.0, 20.0), (-6.0, 25.0)], 4));
    let turn = k.begin(&t, 0.0, 0.0);
    k.play(&mut [(turn, &sound, 0)], 45.1, |_, _, _| {});
    assert!(k.o.finished() && k.o.gain() <= 0.0);
    let turn = k.begin(&t, 0.0, 0.0);
    let (want, mut all) = ((TARGET - measured(&sound)).min(HIGHEST), Vec::new());
    k.play(&mut [(turn, &sound, 0)], 45.0, |o, _, _| all.push(o.gain()));
    assert!(all.iter().all(|g| *g == all[0]) && (all[0] - want).abs() < 0.05 && want > 0.5, "{} and not {want}", all[0]);
    // Another sound of the same song, such as another file, is another song.
    let i = k.o.even();
    assert!(i.begin(99, &t, 0.0, 7, 0.0) <= 0.0);
}

/// Samples at full scale: there the sound is cut.
fn cut(out: &[f32]) -> usize {
    out.iter().filter(|x| x.abs() >= 1.0).count()
}

fn peak(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |m, x| m.max(x.abs()))
}

fn kept(k: &Deck, t: &Track) -> Loud {
    *k.o.even().lock().book.get(key(t)).unwrap()
}

#[test]
fn a_loud_ending_counts_however_late_it_comes() {
    let (mut k, t, sound) = (Deck::new(true), song("3:05", 185), music(&[(-14.0, 182.0), (1.0, 3.0)], 4));
    let turn = k.begin(&t, 0.0, 0.0);
    k.play(&mut [(turn, &sound, 0)], 179.5, |_, _, _| {});
    assert!(!kept(&k, &t).whole(), "its end wasn't heard: {:?}", kept(&k, &t));
    // From the start again, now to the end.
    let turn = k.begin(&t, 0.0, 0.0);
    k.play(&mut [(turn, &sound, 0)], 185.1, |_, _, _| {});
    let l = kept(&k, &t);
    let ends = [false, true].map(|on| {
        k.o.set_even(on);
        let turn = k.begin(&t, 170.0, 0.0);
        k.all(&mut [(turn, &sound, 170 * R * 2)], 15.1)
    });
    println!("kept {l:?}; cut before {}, now {}", cut(&ends[0]), cut(&ends[1]));
    assert!(l.whole() && l.peak >= peak(&sound), "{l:?}");
    assert!(cut(&ends[1]) <= cut(&ends[0]), "{} and {}", cut(&ends[0]), cut(&ends[1]));
}

#[test]
fn a_song_whose_talking_is_skipped_is_known_as_well_and_its_talking_does_no_harm() {
    // Somebody talks in the middle and at the end, and shouts after three seconds: the first two are decoded before the jump, and count.
    let sound = music(&[(-14.0, 30.0), (1.0, 10.0), (-14.0, 50.0), (1.0, 10.0)], 4);
    let parts = [Part { from: 27.0, to: 40.0 }, Part { from: 87.0, to: 100.0 }];
    for told in [false, true] {
        let (mut k, t) = (Deck::new(true), song("talk", 100));
        let turn = k.begin(&t, 0.0, 0.0);
        if told {
            k.o.even().parts(&t, &parts);
        }
        k.play(&mut [(turn, &sound[..29 * R * 2], 0)], 27.0, |_, _, _| {});
        let turn = k.o.jump(40.0);
        k.play(&mut [(turn, &sound[..89 * R * 2], 40 * R * 2)], 47.0, |_, _, _| {});
        k.begin(&song("next", 30), 0.0, 0.0);
        if !told {
            assert!(!kept(&k, &t).whole(), "somebody jumped over it by hand");
            continue;
        }
        let turn = k.begin(&t, 0.0, 0.0);
        let first = k.o.gain();
        // This time nothing is skipped.
        let all = k.all(&mut [(turn, &sound, 0)], 45.0);
        println!("{:?}, {first} dB, {} dB after the shouting, {} cut", kept(&k, &t), k.o.gain(), cut(&all));
        assert!(first > 1.0, "{first}");
        assert!(cut(&all) == 0 && k.o.gain() < first);
    }
}

#[test]
fn a_jump_into_a_loud_part_never_heard_cuts_nothing() {
    let (mut k, t, sound) = (Deck::new(true), song("a", 100), music(&[(-14.0, 60.0), (1.0, 5.0)], 4));
    let l = know(&k.o, &t, &sound[..60 * R * 2]);
    k.o.even().lock().book = Book(vec![(key(&t), Loud { heard: 0.97, ..l })]);
    let turn = k.begin(&t, 0.0, 0.0);
    k.play(&mut [(turn, &sound, 0)], 1.0, |_, _, _| {});
    let first = k.o.gain();
    let turn = k.o.jump(60.0);
    let (mut all, mut gains) = (Vec::new(), Vec::new());
    k.play(&mut [(turn, &sound, 60 * R * 2)], 2.0, |o, _, out| {
        all.extend(out);
        gains.push(o.gain());
    });
    println!("{first} dB, then {} to {}, {} cut", gains[0], gains[gains.len() - 1], cut(&all));
    assert!(first > 5.0 && cut(&all) == 0, "{first}, {} cut", cut(&all));
}

#[test]
fn a_part_without_an_end_is_cut_to_a_day() {
    let mut m = Meter::new(0);
    m.leave(&Part { from: 5.0, to: f32::MAX });
    assert_eq!(m.left, [(50, 864_000)]);
    assert_eq!(m.gone(), 86_395.0);
}

#[test]
fn a_raised_song_makes_room_when_something_after_it_gets_louder() {
    let full = Equalizer { on: true, gain: [12.0; 10], headroom: false, width: 200, ..Equalizer::default() };
    let round = Surround { kind: Kind::EightD, ..Surround::default() };
    for (name, what) in [("volume 130", 0), ("equalizer", 1), ("8D", 2)] {
        for level in [-14.0, -10.0, -7.0] {
            let sound = music(&[(level, 21.0)], 2);
            let set = |k: &Deck, up: bool| match what {
                0 => k.o.set_volume(if up { 130 } else { 100 }),
                1 => k.o.set_equalizer(if up { &full } else { &k.eq }),
                _ => k.o.set_surround(if up { &round } else { &k.around }),
            };
            let work = [false, true].map(|on| {
                let (mut k, t) = (Deck::new(on), song("a", 21));
                know(&k.o, &t, &sound);
                let turn = k.begin(&t, 0.0, 0.0);
                let (mut at, mut work, mut gains) = ([(turn, &sound[..], 0)], 0.0, Vec::new());
                k.play(&mut at, 2.0, |o, _, _| gains.push(o.gain()));
                let first = gains[0];
                assert!(!on || first > 1.0, "{first}");
                set(&k, true);
                // The gain is there after 0.15 s at most, and then the limiter lets go.
                k.play(&mut at, 0.2, |o, _, _| gains.push(o.gain()));
                let soon = *gains.last().unwrap();
                k.play(&mut at, 0.8, |o, _, _| gains.push(o.gain()));
                assert_eq!(soon, *gains.last().unwrap());
                k.play(&mut at, 6.0, |o, d, _| {
                    gains.push(o.gain());
                    work += d.held() as f64;
                });
                let low = *gains.last().unwrap();
                // And back, as when the user switches: the sound got quieter in this moment anyway.
                set(&k, false);
                k.play(&mut at, 0.6, |o, _, _| gains.push(o.gain()));
                let (up, down) = gains.windows(2).fold((0f32, 0f32), |a, w| (a.0.max(w[1] - w[0]), a.1.min(w[1] - w[0])));
                println!("{name}, {level}: {first:.2} dB, then {low:.2}, then {:.2}", gains.last().unwrap());
                assert!(up <= SWITCH / 100.0 + 1e-3 && down > -0.45, "{up} {down}");
                assert!((gains.last().unwrap() - first).abs() < 0.01);
                work
            });
            println!("{name}, {level}: {:.3} before, {:.3} now", work[0], work[1]);
            // The limiter lets go ever more slowly, so a trace of the first moment stays: less than 0.0002 dB on average.
            assert!(work[1] <= work[0] + 0.01, "{name}, {level}: {work:?}");
        }
    }
}

#[test]
fn a_file_that_is_read_ahead_tells_the_song_that_plays() {
    let (k, t, sound) = (Deck::new(true), song("file", 40), music(&[(-12.0, 40.0)], 6));
    let turn = k.begin(&t, 0.0, 0.0);
    let n = sound.len() as u32 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    [RATE, RATE * 4, 0x10_0004].iter().for_each(|x| b.extend(x.to_le_bytes()));
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    sound.iter().for_each(|v| b.extend(((v * 32767.0) as i16).to_le_bytes()));
    let p = std::env::temp_dir().join(format!("termi-play-even-{}.wav", std::process::id()));
    std::fs::write(&p, b).unwrap();
    let e = Energy::default();
    e.level(&k.o.even());
    e.read(&t, p.clone(), None, k.o.even().want(&t, 0));
    let end = Instant::now() + Duration::from_secs(180);
    while k.o.even().want(&t, 0).is_some() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_file(p);
    // It may go up now, as its peaks are known.
    assert!(k.o.feed().push(turn, &sound[..R * 2 * 19 / 10]));
    let want = (TARGET - measured(&sound)).min(HIGHEST);
    let got = k.o.gain();
    assert!(want > 1.0 && (got - want).abs() < 0.05, "{got} and not {want}");
}

#[test]
fn an_album_keeps_its_quiet_and_its_loud_songs() {
    let (k, a, b) = (Deck::new(true), song("one", 30), song("two", 60));
    let e = k.o.even();
    e.album(vec![a.clone(), b.clone()]);
    let l = |lufs, peak| Some(Loud { lufs, peak, heard: 1.0, other: 0 });
    e.lock().put(key(&a), l(-24.0, 0.3));
    assert!((e.begin(1, &a, 0.0, 0, 0.0) - 6.0).abs() < 0.01, "not all of it is known");
    e.lock().put(key(&b), l(-9.0, 0.9));
    let (x, y) = (e.begin(2, &a, 0.0, 0, 0.0), e.begin(3, &b, 0.0, 0, 0.0));
    assert!(x == y && (-4.0..-2.5).contains(&x), "{x} {y}");
    e.album(Vec::new());
    assert!((e.begin(4, &b, 0.0, 0, 0.0) + 5.0).abs() < 0.01);
}

#[test]
fn an_unknown_song_begins_as_the_known_ones_usually_do() {
    let mut b = Book::default();
    assert_eq!(b.likely(), LIKELY);
    (0..50).for_each(|k| _ = b.put(k, Some(Loud { lufs: -8.0, peak: 1.0, heard: 1.0, other: 0 })));
    assert!((b.likely() + 6.0).abs() < 0.3);
    (0..50).for_each(|k| _ = b.put(100 + k, Some(Loud { lufs: -40.0, peak: 0.01, heard: 1.0, other: 0 })));
    assert!(b.likely() <= 0.0);
}

// ---- two songs at once ----

#[test]
fn in_a_fade_and_a_mix_each_song_has_its_own_gain() {
    let (a, b) = (song("a", 60), song("b", 60));
    let (x, y) = (music(&[(4.0, 30.0)], 1), music(&[(-10.0, 30.0)], 2));
    for mixed in [false, true] {
        // What it has to be: the same with songs that were made that loud before.
        let gains = [&x, &y].map(|s| times(Deck::new(true).o.even().level_of(s)));
        let made = [(&x, gains[0]), (&y, gains[1])].map(|(s, g)| s.iter().map(|v| v * g).collect::<Vec<f32>>());
        let all = [(true, [&x, &y]), (false, [&made[0], &made[1]])].map(|(on, s)| {
            let mut k = Deck::new(on);
            if on {
                know(&k.o, &a, s[0]);
                know(&k.o, &b, s[1]);
            }
            let one = k.begin(&a, 0.0, 0.0);
            let mut songs = vec![(one, &s[0][..], 0)];
            let mut all = if mixed { Vec::new() } else { k.all(&mut songs, 2.0) };
            if mixed {
                let place = |at: f64| Place { bpm: 120.0, beat_at: at, sure: 1.0 };
                let mut plan = mix::plan(40.0, place(50.0), 60, place(0.0), 60, 3.0).unwrap();
                plan.start = R as u64 * 2;
                let two = k.o.cue(plan).unwrap();
                k.o.level(two, &b, 0.0, 0, &k.eq, &k.around);
                k.o.agree();
                songs.push((two, &s[1][..], 0));
            } else {
                songs.push((k.begin(&b, 0.0, 3.0), &s[1][..], 0));
            }
            all.extend(k.all(&mut songs, 7.0));
            assert!(k.o.turn() == songs[1].0 && !k.o.fading());
            all
        });
        let most = all[0].iter().zip(&all[1]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(gains[0] < 0.7 && gains[1] > 1.2 && most < 1e-5, "{mixed}: {gains:?} {most}");
    }
}

impl Even {
    /// As if this song had been heard to its end.
    pub fn learn(&self, t: &Track, lufs: f32, other: u64) {
        self.lock().put(key(t), Some(Loud { lufs, peak: 0.2, heard: 1.0, other }));
    }

    fn level_of(&self, sound: &[f32]) -> f32 {
        let mut m = Meter::new(0);
        m.add(sound);
        m.loud(0, true, 0).unwrap().gain(0.0)
    }
}

// ---- off, and the switch ----

#[test]
fn off_is_bit_for_bit_the_sound_as_it_came() {
    let (a, b, x, y) = (song("a", 30), song("b", 30), music(&[(4.0, 10.0)], 1), music(&[(-10.0, 10.0)], 2));
    // Everything known and nothing switched on, and a player that was never told of any song.
    let all = [true, false].map(|told| {
        let mut k = Deck::new(false);
        know(&k.o, &a, &x);
        let begin = |k: &Deck, t: &Track, fade: f32| if told { k.begin(t, 0.0, fade) } else { k.o.start_over(0.0, fade) };
        let one = begin(&k, &a, 0.0);
        let mut all = k.all(&mut [(one, &x, 0)], 3.0);
        let two = begin(&k, &b, 2.0);
        all.extend(k.all(&mut [(one, &x, 5 * R * 2), (two, &y, 0)], 3.0));
        let three = k.o.jump(5.0);
        all.extend(k.all(&mut [(three, &y, 5 * R * 2)], 2.0));
        all
    });
    assert!(all[0].iter().zip(&all[1]).all(|(a, b)| a.to_bits() == b.to_bits()));
    let late = Deck::new(false).d.delay() * 2;
    assert!(all[0][late..2 * R * 2].iter().zip(&x).all(|(a, b)| a.to_bits() == b.clamp(-1.0, 1.0).to_bits()));
}

#[test]
fn switching_makes_no_step_and_off_is_the_old_sound_again() {
    let (mut k, t, sound) = (Deck::new(true), song("a", 30), music(&[(3.0, 30.0)], 3));
    let g = know(&k.o, &t, &sound).gain(0.0);
    let turn = k.begin(&t, 0.0, 0.0);
    let (late, mut at, mut gains) = (k.d.delay() * 2, [(turn, &sound[..], 0)], Vec::new());
    k.play(&mut at, 1.0, |o, _, _| gains.push(o.gain()));
    k.o.set_even(false);
    k.play(&mut at, 2.0, |o, _, _| gains.push(o.gain()));
    let all = k.all(&mut at, 1.0);
    assert!(all.iter().zip(&sound[3 * R * 2 - late..]).all(|(a, b)| a.to_bits() == b.clamp(-1.0, 1.0).to_bits()));
    k.o.set_even(true);
    k.play(&mut at, 2.0, |o, _, _| gains.push(o.gain()));
    assert!(gains[0] == g && *gains.last().unwrap() == g && gains.contains(&0.0));
    assert!(gains.windows(2).all(|w| (w[1] - w[0]).abs() <= SWITCH / 100.0 + 1e-3));
}

#[test]
fn a_song_that_was_begun_while_it_was_off_is_measured_from_the_switch_on() {
    let (mut k, t, sound) = (Deck::new(false), song("a", 90), music(&[(4.0, 90.0)], 3));
    let turn = k.begin(&t, 0.0, 0.0);
    let mut at = [(turn, &sound[..], 0)];
    k.play(&mut at, 40.0, |o, _, _| assert_eq!(o.gain(), 0.0));
    k.o.set_even(true);
    k.play(&mut at, 30.0, |_, _, _| {});
    let want = TARGET - measured(&sound);
    assert!((k.o.gain() - want).abs() < 1.0, "{} and not {want}", k.o.gain());
}

// ---- the limiter, memory and time on the sound's thread ----

#[test]
fn the_limiter_never_has_more_to_do() {
    let songs = [("quiet", music(&[(-12.0, 21.0)], 1)), ("usual", music(&[(-3.0, 21.0)], 2)), ("loud", music(&[(5.0, 21.0)], 3)), ("peaks", { let mut s = music(&[(-14.0, 21.0)], 4); (0..20).for_each(|i| s[i * R * 2 + 999] = 0.95); s })];
    let plain = Equalizer::default();
    let bass = Equalizer { on: true, gain: PRESETS[1].1, ..plain.clone() };
    let full = Equalizer { on: true, gain: [12.0; 10], headroom: false, width: 200, ..plain.clone() };
    let round = Surround { kind: Kind::EightD, ..Surround::default() };
    let hall = Surround { kind: Kind::Cathedral, ..Surround::default() };
    let none = Surround::default();
    for (name, eq, around, volume) in [("as it is", &plain, &none, 100), ("bass", &bass, &none, 100), ("everything up", &full, &none, 100), ("8D", &plain, &round, 100), ("a cathedral", &plain, &hall, 100), ("bass and 8D", &bass, &round, 100), ("volume 130", &plain, &none, 130), ("volume 200", &bass, &none, 200)] {
        for (what, sound) in &songs {
            let work = [false, true].map(|on| {
                let (mut k, t) = (Deck::new(on), song(what, 21));
                know(&k.o, &t, sound);
                (k.eq, k.around) = (eq.clone(), around.clone());
                k.d.set_equalizer(eq);
                k.d.set_surround(around);
                k.o.set_volume(volume);
                k.d.start_at(volume);
                let turn = k.begin(&t, 0.0, 0.0);
                let (mut work, mut full) = (0.0, 0);
                k.play(&mut [(turn, sound, 0)], 12.0, |_, d, out| {
                    work += d.held() as f64;
                    full += cut(out);
                });
                (work, full)
            });
            println!("{name}, {what}: {:.3} before, {:.3} now; at full scale {} and {}", work[0].0, work[1].0, work[0].1, work[1].1);
            assert!(work[1].0 <= work[0].0 + 1e-6 && work[1].1 <= work[0].1, "{name}, {what}: {work:?}");
        }
    }
}

#[test]
fn the_sound_thread_takes_no_memory() {
    let (mut k, a, b) = (Deck::new(true), song("a", 60), song("b", 60));
    let (x, y) = (music(&[(4.0, 1.9)], 1), music(&[(-10.0, 1.9)], 2));
    k.play(&mut [], 0.1, |_, _, _| {});
    let one = k.begin(&a, 0.0, 0.0);
    assert!(k.o.feed().push(one, &x));
    let two = k.begin(&b, 0.0, 0.5);
    assert!(k.o.feed().push(two, &y));
    k.o.set_even(false);
    k.o.set_even(true);
    let mut out = [0.0; 882];
    let took = most_taken(|| (0..150).for_each(|_| k.o.pull(&mut k.d, &mut k.t, &mut out)));
    assert_eq!(took, 0);
    assert!(most_taken(|| drop(std::hint::black_box(vec![1u8; 10]))) >= 10, "the counter works");
}

/// cargo test even_cost -- --ignored --nocapture
#[test]
#[ignore]
fn live_even_cost() {
    let sound = music(&[(0.0, 240.0)], 1);
    let mut m = Meter::new(0);
    let at = Instant::now();
    sound.chunks(4096).for_each(|c| m.add(c));
    println!("measuring 4 minutes: {:?}", at.elapsed());
    let at = Instant::now();
    (0..1000).for_each(|_| _ = std::hint::black_box(m.lufs()));
    println!("asking for the loudness: {:?}", at.elapsed() / 1000);
    for goal in [-4.0, -12.0] {
        let (mut l, mut buf) = (Lift::new(), sound[..882].to_vec());
        l.set(-4.0);
        l.played = 1;
        let at = Instant::now();
        for _ in 0..10_000 {
            l.now = -4.0;
            l.goal = goal;
            l.run(buf.as_chunks_mut::<2>().0);
        }
        println!("10 ms of sound, {}: {:?}", if goal == -4.0 { "one gain" } else { "moving" }, at.elapsed() / 10_000);
    }
    println!("{} bytes for a song that plays, {} in all for the songs kept", most_taken(|| drop(std::hint::black_box(Meter::new(0)))), SONGS * std::mem::size_of::<(u64, Loud)>());
    let e = Even::default();
    (0..SONGS as u64).for_each(|k| e.lock().put(k.wrapping_mul(0x9e37_79b9_7f4a_7c15), Some(Loud { lufs: -9.0, peak: 1.0, heard: 1.0, other: k })));
    let p = std::env::temp_dir().join(format!("tp-even-cost-{}.json", std::process::id()));
    let at = Instant::now();
    e.save_to(p.to_str().unwrap());
    println!("writing {SONGS} songs: {:?}, {} KB", at.elapsed(), std::fs::metadata(&p).unwrap().len() / 1024);
    let _ = (std::fs::remove_file(&p), std::fs::remove_file(p.with_extension("lock")));
}

// ---- what is kept ----

#[test]
fn what_was_learned_is_there_after_a_restart_and_two_windows_lose_nothing() {
    let d = std::env::temp_dir().join(format!("tp-even-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let name = d.join("loudness.json").display().to_string();
    Even::default().save_to(&name);
    assert!(!d.exists(), "nothing new, nothing written");
    let l = |n: u64| Loud { lufs: -9.87, peak: 0.99996, heard: 1.0, other: u64::MAX - n };
    std::thread::scope(|all| {
        for window in 0..2u64 {
            let name = &name;
            all.spawn(move || {
                let e = Even::default();
                for i in 0..20 {
                    e.lock().put(window * 100 + i, Some(l(i)));
                    e.save_to(name);
                }
                assert!(e.lock().fresh.is_empty());
            });
        }
    });
    let e = Even::default();
    e.load_from(&name);
    for k in (0..20).chain(100..120) {
        let got = *e.lock().book.get(k).unwrap();
        assert!((got.lufs + 9.87).abs() < 1e-4 && got.peak >= 0.99996 && got.whole() && got.other == l(k % 100).other, "{got:?}");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn files_of_other_versions_and_nonsense_are_read_as_far_as_they_go() {
    let read = |s: &str| serde_json::from_str::<Book>(s).map(|b| b.0);
    let b = read(r#"{"songs":[["000000000000000a",[-900,10000,100,0,7,8]],["zz",[1,2,3,4]],["0b",[1]],["0c",[-99999999,-5,999,-1]]],"more":1}"#).unwrap();
    assert_eq!((b.len(), b[0].0, b[0].1.lufs, b[1].0), (2, 10, -9.0, 12));
    assert!(b.iter().all(|s| (LOWEST..=HIGHEST).contains(&s.1.gain(0.0))), "{b:?}");
    assert!(read("{}").unwrap().is_empty());
    let many = Written { songs: (0..SONGS + 5).map(|k| (format!("{k:x}"), vec![-900, 10000, 100, 0])).collect() };
    let b = Book::from(many);
    assert!(b.0.len() == SONGS && b.get(4).is_none() && b.get(5).is_some());
}

#[test]
fn a_song_known_whole_never_changes_and_a_replaced_file_does() {
    let (mut b, l) = (Book::default(), |lufs, heard, other| Some(Loud { lufs, peak: 0.5, heard, other }));
    b.put(1, l(-9.0, 0.5, 0));
    b.put(1, l(-10.0, 0.4, 0));
    assert_eq!(b.get(1).unwrap().lufs, -9.0);
    b.put(1, l(-11.0, 1.0, 0));
    b.put(1, l(-12.0, 1.0, 0));
    b.put(2, l(-5.0, 1.0, 0));
    assert!(b.put(1, None) && !b.put(3, None));
    assert!(b.get(1).unwrap().lufs == -11.0 && b.0.len() == 2 && b.0[1].0 == 1);
    // A part of another sound says less than all of the one before; all of it says more.
    b.put(1, l(-13.0, 0.3, 8));
    assert_eq!(b.get(1).unwrap().lufs, -11.0);
    b.put(1, l(-13.0, 1.0, 8));
    assert_eq!(b.get(1).unwrap().lufs, -13.0);
}

#[test]
fn more_heard_replaces_less_and_a_peak_never_gets_smaller() {
    let (mut b, l) = (Book::default(), |lufs, peak, heard| Some(Loud { lufs, peak, heard, other: 0 }));
    b.put(1, l(-20.0, 0.15, 0.96));
    b.put(1, l(-19.0, 0.9, 1.0));
    assert_eq!(b.get(1).copied(), l(-19.0, 0.9, 1.0));
    b.put(1, l(-18.0, 0.95, 0.5));
    b.put(1, l(-18.0, 0.1, 1.0));
    assert_eq!(b.get(1).copied(), l(-19.0, 0.95, 1.0));
}
