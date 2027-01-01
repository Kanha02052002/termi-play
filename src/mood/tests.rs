use super::*;
use crate::lyrics::Line;
use std::f32::consts::TAU;

const R: f64 = RATE as f64;

fn song(id: &str, secs: u32) -> Track {
    Track { service: Service::YouTube, id: id.into(), title: "".into(), artist: "".into(), secs, cover: None }
}

// ---- made-up music ----

/// Sound on one channel, to put instruments into.
struct Band(Vec<f32>, u32);

impl Band {
    fn new(secs: f64) -> Band {
        Band(vec![0.0; (secs * R) as usize], 7)
    }
    fn noise(&mut self) -> f32 {
        self.1 = self.1.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.1 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
    fn put(&mut self, at: f64, secs: f32, mut f: impl FnMut(&mut Band, f32) -> f32) {
        let from = (at * R).round() as usize;
        for i in 0..(secs * RATE as f32) as usize {
            let v = f(self, i as f32 / RATE as f32);
            if let Some(o) = self.0.get_mut(from + i) {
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
    fn hat(&mut self, at: f64, loud: f32) {
        let mut last = 0.0;
        self.put(at, 0.05, |b, t| { let n = b.noise(); let v = n - last; last = n; v * 0.5 * (-t * 90.0).exp() * loud });
    }
    /// A struck string: a few overtones that die away.
    fn key(&mut self, at: f64, hz: f32, loud: f32) {
        self.put(at, 1.2, |_, t| (1..6).map(|h| (TAU * hz * h as f32 * t).sin() / (h * h) as f32 * (-t * 2.0 * h as f32).exp()).sum::<f32>() * (t * 400.0).min(1.0) * loud);
    }
    /// A voice: many overtones that waver together, a note of about half a second each.
    fn sing(&mut self, from: f64, to: f64, loud: f32) {
        let mut turn = 0f32;
        self.put(from, (to - from) as f32, |_, t| {
            let note = [220.0, 247.0, 262.0, 294.0, 247.0][(t * 1.7) as usize % 5];
            turn = (turn + note * (1.0 + 0.035 * (TAU * 5.5 * t).sin()) / RATE as f32).fract();
            (1..14).map(|h| (TAU * turn * h as f32).sin() / h as f32).sum::<f32>() * loud * (0.7 + 0.3 * (TAU * 1.7 * t).sin())
        });
    }
    fn stereo(&self) -> Vec<f32> {
        self.0.iter().flat_map(|v| [v.clamp(-1.0, 1.0); 2]).collect()
    }
    fn mood(&self) -> Mood {
        let mut e = Ear::new();
        self.stereo().chunks(2048).for_each(|c| e.add(c));
        e.mood()
    }
}

/// Kick and snare in turn, hi-hats twice as often. `late` is where in the beat the second hi-hat comes: 0.5 is straight, 0.667 swings.
fn drums(beats: impl Iterator<Item = f64>, secs: f64, late: f64) -> Band {
    let mut b = Band::new(secs);
    let all: Vec<f64> = beats.take_while(|t| *t < secs).collect();
    for (i, w) in all.windows(2).enumerate() {
        if i % 2 == 0 { b.kick(w[0], 0.7) } else { b.snare(w[0], 0.5) }
        b.hat(w[0], 0.25);
        b.hat(w[0] + (w[1] - w[0]) * late, 0.2);
    }
    b
}

fn steady(bpm: f64, first: f64) -> impl Iterator<Item = f64> {
    (0..).map(move |i| first + i as f64 * 60.0 / bpm)
}

/// How far the beat nearest to this place is from it, in milliseconds.
fn off(m: &Mood, at: f64) -> f64 {
    let p = 60.0 / m.bpm;
    let n = ((at - m.beat_at) / p).round();
    (m.beat_at + n * p - at) * 1000.0
}

/// 1 when this is the tempo, 2 or 0.5 for its double or half, 0 when it is neither.
fn times(m: &Mood, bpm: f64) -> f64 {
    [1.0, 2.0, 0.5].into_iter().find(|k| (m.bpm / k - bpm).abs() <= 0.1).unwrap_or(0.0)
}

fn every<T: Send>(v: &[f64], f: impl Fn(f64) -> T + Sync) -> Vec<(f64, T)> {
    std::thread::scope(|s| v.chunks(4).flat_map(|c| c.iter().map(|x| s.spawn(|| (*x, f(*x)))).collect::<Vec<_>>().into_iter().map(|h| h.join().unwrap()).collect::<Vec<_>>()).collect())
}

#[test]
fn steady_drums_from_60_to_180() {
    let all = every(&[60.0, 67.0, 75.0, 82.0, 90.0, 93.7, 100.0, 108.0, 116.0, 120.0, 124.0, 128.0, 133.3, 140.0, 150.0, 160.0, 172.0, 180.0], |bpm| drums(steady(bpm, 0.137), 62.0, 0.5).mood());
    all.iter().for_each(|(bpm, m)| println!("{bpm}: {m:.3?} times {}, off {:.1} ms", times(m, *bpm), off(m, 0.137)));
    let mut other = Vec::new();
    for (bpm, m) in &all {
        let k = times(m, *bpm);
        assert!(k > 0.0, "{bpm}: {m:?}");
        let last = 0.137 + (60.0 * bpm / 60.0).floor() * 60.0 / bpm;
        // At half the tempo only every second beat is there.
        for at in if k == 0.5 { vec![] } else { vec![0.137, last] } {
            assert!(off(m, at).abs() < 10.0, "{bpm}: {} ms off at {at}", off(m, at));
        }
        assert!(m.sure >= 0.7, "{bpm}: {m:?}");
        if k != 1.0 {
            other.push(*bpm);
            assert!(m.clear < 0.5, "{bpm} counted {k} times, and sure of it: {m:?}");
        }
    }
    // Half or double isn't the right answer. It may only happen at the ends, and is said above to be uncertain.
    assert!(other.iter().all(|b| !(75.0..=160.0).contains(b)), "half or double at {other:?}");
}

#[test]
fn swing_keeps_its_tempo() {
    for (bpm, m) in every(&[84.0, 96.0, 112.0, 126.0, 144.0], |bpm| drums(steady(bpm, 0.3), 60.0, 2.0 / 3.0).mood()) {
        println!("{bpm}: {m:.3?}");
        assert!(times(&m, bpm) == 1.0 && m.sure >= 0.7 && off(&m, 0.3).abs() < 10.0, "{bpm}: {m:?} {}", off(&m, 0.3));
    }
}

fn piano(bpm: f64, secs: f64) -> Band {
    let mut b = Band::new(secs);
    for (i, t) in steady(bpm, 0.21).take_while(|t| *t < secs).enumerate() {
        let root = [131.0, 110.0, 147.0, 98.0][i / 4 % 4];
        if i % 2 == 0 {
            [1.0, 1.25, 1.5].iter().for_each(|k| b.key(t, root * k, 0.12));
        }
        b.key(t, root * [2.0, 2.5, 3.0, 2.25][i % 4], 0.14);
        if i % 4 == 2 {
            b.key(t + 30.0 / bpm, root * 2.667, 0.08);
        }
    }
    b
}

#[test]
fn a_song_without_drums_has_a_tempo_too() {
    for (bpm, m) in every(&[72.0, 88.0, 104.0, 118.0], |bpm| piano(bpm, 70.0).mood()) {
        let k = times(&m, bpm);
        println!("{bpm}: {m:.3?} times {k}");
        assert!(k == 1.0 || (k > 0.0 && m.clear < 0.5), "{bpm}: {m:?}");
        assert!(off(&m, 0.21).abs() < 10.0 || k == 0.5, "{bpm}: {m:?} {}", off(&m, 0.21));
    }
}

#[test]
fn a_tempo_that_changes_is_not_certain() {
    // From one tempo to another in the middle, ever faster, and by hand: each beat a little early or late.
    let (mut t, mut early) = (0.0, 1u32);
    let all = [
        drums(steady(100.0, 0.0).take_while(|t| *t < 40.0).chain(steady(131.0, 40.0)), 80.0, 0.5),
        drums((0..).map(|_| { let was = t; t += 60.0 / (96.0 + was * 0.4); was }), 80.0, 0.5),
        drums(steady(110.0, 0.0).scan(0.0, |d, t| { early = early.wrapping_mul(1664525).wrapping_add(1013904223); *d += ((early >> 16) as f64 / 65536.0 - 0.5) * 0.05; Some(t + *d + 0.1) }), 80.0, 0.5),
    ];
    for b in all {
        let m = b.mood();
        println!("{m:.3?}");
        assert!(m.sure < 0.5, "{m:?}");
    }
}

#[test]
fn silence_noise_and_odd_sound_have_no_beat() {
    assert_eq!(Band::new(40.0).mood(), Mood::default());
    assert_eq!(Band::new(0.0).mood(), Mood::default());
    let mut hiss = Band::new(60.0);
    (0..hiss.0.len()).for_each(|i| hiss.0[i] = hiss.noise() * 0.1);
    let mut tone = Band::new(60.0);
    tone.0.iter_mut().enumerate().for_each(|(i, v)| *v = (TAU * 220.0 * i as f32 / RATE as f32).sin() * 0.3);
    for b in [hiss, tone] {
        let m = b.mood();
        println!("{m:.3?}");
        assert!(m.sure < 0.3 && m.voice < 0.3, "{m:?}");
    }
    let mut e = Ear::new();
    e.add(&[f32::NAN; 4096]);
    e.add(&[f32::INFINITY; 4096]);
    e.add(&drums(steady(120.0, 0.0), 40.0, 0.5).stereo());
    let m = e.mood();
    assert!((m.bpm - 120.0).abs() < 0.1 && m.energy.is_finite(), "{m:?}");
}

#[test]
fn singing_and_liveliness_are_told_apart() {
    let (mut sung, mut keys) = (piano(90.0, 40.0), piano(90.0, 40.0));
    sung.sing(4.0, 36.0, 0.06);
    (0..keys.0.len()).for_each(|i| keys.0[i] *= 0.5);
    let (sung, keys, beat) = (sung.mood(), keys.mood(), drums(steady(128.0, 0.0), 40.0, 0.5).mood());
    println!("{sung:.3?}\n{keys:.3?}\n{beat:.3?}");
    assert!(sung.voice > 0.5 && keys.voice < 0.3 && beat.voice < 0.3);
    assert!(beat.energy > keys.energy + 0.2);
}

// ---- keeping ----

fn feed(m: &Moods, turn: u64, sound: &[f32]) {
    sound.chunks(2048).for_each(|c| m.add(turn, c));
}

#[test]
fn a_song_is_known_while_it_plays_and_after_a_jump() {
    let (m, t, beat) = (Moods::default(), song("a", 100), drums(steady(120.0, 0.1), 100.0, 0.5).stereo());
    let secs = |a: f64, b: f64| &beat[(a * R) as usize * 2..(b * R) as usize * 2];
    m.begin(1, &t, 0.0, true);
    feed(&m, 1, secs(0.0, 29.0));
    assert!(m.of(&t).is_none());
    feed(&m, 1, secs(29.0, 31.0));
    let first = m.of(&t).unwrap();
    assert!((first.bpm - 120.0).abs() < 0.1 && off(&first, 0.1).abs() < 10.0, "{first:?}");
    // From another place on: less exact, so what was heard from the start stays.
    m.begin(2, &t, 65.0, true);
    feed(&m, 2, secs(65.0, 100.0));
    m.end(2);
    assert_eq!(m.of(&t), Some(first));
    let u = song("u", 100);
    m.begin(3, &u, 65.0, true);
    feed(&m, 3, secs(65.0, 100.0));
    m.end(3);
    let late = m.of(&u).unwrap();
    assert!((late.bpm - 120.0).abs() < 0.1 && late.sure <= 0.5 && off(&late, 65.1).abs() < 10.0, "{late:?}");
    // Heard whole: more certain, and not listened to again.
    m.begin(4, &u, 0.0, true);
    feed(&m, 4, &beat);
    m.end(4);
    assert!(m.of(&u).unwrap().sure > 0.7);
    m.begin(5, &u, 0.0, true);
    assert!(m.lock().taps.iter().all(|t| t.0 != 5));
    // A Spotify song that came from YouTube: its beats may lie elsewhere in the real one.
    let w = song("w", 100);
    m.begin(8, &w, 0.0, false);
    feed(&m, 8, secs(0.0, 31.0));
    assert!(m.of(&w).unwrap().sure <= 0.5);
    // Sound of a turn nobody knows, a short piece, a live stream without a length.
    feed(&m, 99, secs(0.0, 1.0));
    let v = song("v", 0);
    m.begin(6, &v, 50.0, true);
    feed(&m, 6, secs(0.0, 5.0));
    m.end(6);
    assert!(m.of(&v).is_none());
    m.begin(7, &v, 0.0, true);
    feed(&m, 7, secs(0.0, 32.0));
    assert!(m.of(&v).is_some() && m.count() == 4);
}

#[test]
fn the_song_that_fades_out_is_still_listened_to() {
    let (m, a, b) = (Moods::default(), song("a", 40), song("b", 40));
    let beat = drums(steady(120.0, 0.1), 31.0, 0.5).stereo();
    m.begin(1, &a, 0.0, true);
    feed(&m, 1, &beat[..beat.len() / 2]);
    m.begin(2, &b, 0.0, true);
    feed(&m, 1, &beat[beat.len() / 2..]);
    assert!(m.of(&a).is_some() && m.of(&b).is_none());
    m.begin(3, &b, 0.0, true);
    assert_eq!(m.lock().taps.iter().map(|t| t.0).collect::<Vec<_>>(), [2, 3]);
}

#[test]
fn lyrics_tell_about_singing() {
    let (m, t) = (Moods::default(), song("a", 200));
    m.sung(&t, &Lyrics::Plain(vec!["la".into(); 40]));
    assert!(m.of(&t).is_none() && m.count() == 0, "nothing was heard yet");
    m.lock().put(key(&t), Known { mood: Mood { voice: 0.1, energy: 0.5, ..Mood::default() }, heard: 100, start: true, ..Known::default() });
    assert!((m.of(&t).unwrap().voice - 0.8).abs() < 0.02);
    m.sung(&t, &Lyrics::None);
    assert!(m.of(&t).unwrap().voice > 0.7);
    m.sung(&t, &Lyrics::Instrumental);
    assert_eq!(m.of(&t).unwrap().voice, 0.0);
    m.sung(&t, &Lyrics::Timed(vec![Line { at: 1.0, text: " ".into() }, Line { at: 2.0, text: "la".into() }]));
    assert!(m.of(&t).unwrap().voice > 0.1);
}

#[test]
fn the_file_is_small_and_forgets_the_oldest() {
    let mut b = Book::default();
    let one = |i: u64| Known { mood: Mood { bpm: 60.0 + i as f64 / 77.0, energy: 0.25, voice: 0.5, beat_at: 0.1234, sure: 0.9, clear: 0.33 }, heard: 200 + (i % 100) as u32, start: i % 2 == 0, words: (i % 102) as u32, turn: 0 };
    (0..SONGS as u64 + 5).for_each(|i| b.put(i, one(i)));
    assert!(b.songs.len() == SONGS && !b.songs.contains_key(&4) && b.songs.contains_key(&5));
    let j = serde_json::to_vec(&b).unwrap();
    println!("{} songs take {} KB", SONGS, j.len() / 1024);
    assert!(j.len() < 800_000);
    let back: Book = serde_json::from_slice(&j).unwrap();
    for (k, s) in &b.songs {
        let o = back.songs[k];
        assert!((s.mood.bpm - o.mood.bpm).abs() < 1e-5 && (s.mood.beat_at - o.mood.beat_at).abs() < 1e-4 && (s.heard, s.start, s.words) == (o.heard, o.start, o.words));
    }
    // The order stays: the next one still pushes out the oldest.
    let mut back = back;
    back.put(77_777, one(1));
    assert!(!back.songs.contains_key(&5) && back.songs.contains_key(&6));
    let odd: Book = serde_json::from_str(r#"{"songs":[["zz",[1,2,3,4,5,6,7,8,9]],["0a",[4294967295,4294967295,999,999,999,999,1,7,999]]]}"#).unwrap();
    assert!(odd.songs.len() == 1 && odd.songs[&10].mood.energy == 1.0);
    assert!(serde_json::from_str::<Book>("{}").unwrap().songs.is_empty());
}

#[test]
fn two_windows_keep_each_others_songs() {
    let one = |heard| Known { heard, start: true, ..Known::default() };
    let (mut mine, mut file) = (Book::default(), Book::default());
    (1..4).for_each(|k| mine.put(k, one(50)));
    file.put(8, one(9));
    file.put(2, one(200));
    file.put(3, one(20));
    let b = joined(mine.clone(), &[2, 3].into(), Some(file));
    let mut all: Vec<(u64, u32)> = b.songs.iter().map(|s| (*s.0, s.1.heard)).collect();
    all.sort();
    assert_eq!(all, [(2, 200), (3, 50), (8, 9)]);
    assert_eq!(joined(mine, &[2].into(), None).songs.len(), 3);
}

fn wav(name: &str, sound: &[f32]) -> PathBuf {
    let n = sound.len() as u32;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend(RATE.to_le_bytes());
    b.extend((RATE * 2).to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend(n.to_le_bytes());
    b.extend(sound.chunks(2).flat_map(|f| ((f[0] * 32767.0) as i16).to_le_bytes()));
    let p = std::env::temp_dir().join(format!("tp-mood-{name}-{}.wav", std::process::id()));
    std::fs::write(&p, b).unwrap();
    p
}

#[test]
fn files_are_read_ahead_one_after_the_other() {
    let p = wav("ahead", &drums(steady(125.0, 0.2), 35.0, 0.5).stereo());
    let (m, a, b, gone) = (Moods::default(), song("a", 35), song("b", 0), song("gone", 35));
    m.read_all([(a.clone(), p.clone()), (gone.clone(), p.with_extension("gone")), (b.clone(), p.clone())].into_iter());
    m.read_soon(&song("c", 35), p.clone());
    let wait = || (0..3000).any(|_| { std::thread::sleep(Duration::from_millis(20)); !m.lock().reading });
    assert!(wait());
    for t in [&a, &b, &song("c", 35)] {
        let k = m.of(t).unwrap();
        assert!((k.bpm - 125.0).abs() < 0.1 && off(&k, 0.2).abs() < 10.0 && k.sure > 0.7, "{k:?}");
    }
    // What is known or can't be read isn't tried again.
    assert!(m.of(&gone).is_none() && m.lock().bad.len() == 1);
    m.read_all([(a, p.clone()), (gone, p.clone())].into_iter());
    assert!(wait() && m.count() == 3);
    let _ = std::fs::remove_file(p);
    assert!(!near(Path::new("\\\\server\\music\\a.mp3")) && !near(Path::new("a.mp3")));
}

/// What it costs, and what it says about real songs. Nothing is heard and nothing is kept.
/// cargo test live_moods -- --ignored --nocapture. MOOD_FILES names files, divided by ;. MOOD_SONGS=1 streams some known songs from YouTube (needs the network and yt-dlp; set TERMI_PLAY_HOME to an empty folder).
#[test]
#[ignore]
fn live_moods() {
    let show = |name: &str, mut s: Song| {
        let (at, mut e, mut used) = (Instant::now(), Ear::new(), Duration::ZERO);
        while e.secs() < MOST && s.next().is_ok_and(|n| n) {
            let t = Instant::now();
            e.add(&s.out);
            used += t.elapsed();
        }
        let t = Instant::now();
        let m = e.mood();
        println!("{name}: {m:.2?}\n    {:?}, {:.0} s of sound, listening {used:?}, looking {:?}, all {:?}", e.measured(), e.secs(), t.elapsed(), at.elapsed());
    };
    for f in std::env::var("MOOD_FILES").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        show("file", Song::open_file(Path::new(f)).unwrap());
    }
    if std::env::var_os("MOOD_SONGS").is_none() {
        return;
    }
    // What people say the tempo is.
    for (words, bpm) in [("Nirvana Come As You Are", "120, sung"), ("Daft Punk Get Lucky official audio", "116, sung"), ("The Weeknd Blinding Lights official audio", "171, sung"), ("Michael Jackson Billie Jean audio", "117, sung"), ("Adele Someone Like You audio", "67, sung, calm"), ("Darude Sandstorm", "136, not sung, wild"), ("Debussy Clair de Lune piano", "free, not sung, calm"), ("Ludovico Einaudi Nuvole Bianche", "free, not sung, calm"), ("Kesariya Arijit Singh audio", "94, sung"), ("Dua Lipa Levitating audio", "103, sung"), ("Metallica Enter Sandman", "123, sung, wild"), ("Norah Jones Don't Know Why", "88, sung, calm"), ("Brian Eno 1/1 Music for Airports", "none, not sung, calm"), ("Kraftwerk Autobahn instrumental", "?"), ("Booker T Green Onions", "138, not sung"), ("Chopin Nocturne op 9 no 2", "free, not sung, calm"),
        // These weren't used to set anything.
        ("Queen Another One Bites the Dust audio", "110, sung"), ("Avicii Levels official audio", "126, a little sung, wild"), ("Yiruma River Flows in You", "free, not sung, calm"), ("Bach Cello Suite No 1 Prelude", "free, not sung, calm"), ("Billie Eilish ocean eyes audio", "145 or 73, sung, calm"), ("Tum Hi Ho audio", "94, sung, calm"), ("Hans Zimmer Time Inception", "60, not sung"), ("Miles Davis So What", "136, not sung"), ("Rammstein Du hast audio", "125, sung, wild"), ("Coldplay Clocks audio", "131, sung"), ("Martin Garrix Animals original mix", "128, not sung, wild"), ("Simon and Garfunkel The Sound of Silence audio", "106, sung, calm")] {
        let go = || -> Result<Song, String> {
            let found = crate::youtube::search(words)?;
            let t = found.iter().find(|t| t.secs > 60 && t.secs < 600).ok_or("nothing")?;
            let stop = Arc::default();
            Song::open(&t.id, crate::youtube::lookup(&t.id, &stop)?, stop)
        };
        match go() {
            Ok(s) => show(&format!("{words} ({bpm})"), s),
            Err(e) => println!("{words}: {e}"),
        }
    }
}
