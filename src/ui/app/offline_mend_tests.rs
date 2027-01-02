//! What a reviewer found: files that the user wants must never be offered or deleted, and nothing may stand still for good.
use super::*;

/// The file was saved for a list.
fn got(a: &mut App, id: &str, path: &str) {
    a.offline.book.got.insert(id.into(), file(path));
    a.downloads.insert(0, (yt(id), path.into()));
    a.offline_changed();
}

/// The songs whose files are to be deleted.
fn ordered(a: &App) -> Vec<String> {
    a.cmds.iter().find_map(|c| if let Cmd::Offline(Order::Delete(k)) = c { Some(k.files.iter().map(|f| f.0.to_string()).collect()) } else { None }).unwrap_or_default()
}

fn away(ids: &[&str]) -> Facts {
    Facts { away: ids.iter().map(|i| (*i).into()).collect(), ..good() }
}

fn press_row(a: &mut App, text: &str) {
    a.advance(600.0, &[0.0; BANDS]);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(_, t, _) if t.contains(text))).unwrap_or_else(|| panic!("{text}: {}", said(a)));
    a.focus = 1;
    a.key(Key::Enter);
}

fn flat(a: &App) -> String {
    said(a).replace('\n', " ")
}

/// A list that is kept offline with one song that was saved and then taken out.
fn taken_out() -> (App, u64) {
    let (mut a, id) = kept(&[yt("a"), yt("z")]);
    got(&mut a, "a", "D:\\Music\\a.m4a");
    got(&mut a, "z", "D:\\Music\\z.m4a");
    pass(&mut a, 15, &good());
    a.own.take_out(id, &[yt("a")]);
    a.own_changed();
    pass(&mut a, 15, &good());
    (a, id)
}

fn offered(a: &mut App) -> bool {
    page(a);
    pass(a, 2, &good());
    let t = flat(a);
    a.close_all();
    t.contains("Title a") && t.contains("NO LONGER NEEDED")
}

#[test]
fn p01_a_path_from_the_file_alone_is_not_taken_over() {
    let (mut a, _) = kept(&[yt("a")]);
    // Somebody wrote this into offline.json.
    a.offline.book.got.insert("a".into(), file("C:\\Users\\me\\thesis.docx"));
    pass(&mut a, 15, &odd("a"));
    assert!(a.downloads.is_empty(), "{:?}", a.downloads);
}

/// The PC says that this file isn't the one that was saved.
fn odd(id: &str) -> Facts {
    Facts { other: [id.into()].into(), ..good() }
}

#[test]
fn p02_saved_by_hand_is_the_users() {
    // Ordered, and not done yet: the list is another one in between.
    let (mut a, _) = taken_out();
    assert!(offered(&mut a));
    a.set.saving.exists = crate::save::Exists::Replace;
    a.save_songs(vec![yt("a")], "");
    assert!(!offered(&mut a), "{}", flat(&a));
    // Another song with the same name: the user is told that it is there, so the file is the user's now.
    for s in [State::Here("d:\\music\\A.m4a".into()), State::Done("D:\\Music\\a.m4a".into())] {
        let (mut a, _) = taken_out();
        a.save_songs(vec![yt("other")], "");
        let n = a.items[0].n;
        a.hear(Event::Download(n, s));
        pass(&mut a, 5, &good());
        assert!(!offered(&mut a), "{}", flat(&a));
        // Another window still has the old book.
        let mut old = a.offline.base.clone();
        old.got.extend(taken_out().0.offline.book.got.clone());
        a.hear(Event::Offline(Box::new(News::Facts(Facts { book: Some(old), ..good() }))));
        pass(&mut a, 5, &good());
        assert!(!offered(&mut a), "{}", flat(&a));
    }
}

#[test]
fn p03_a_list_that_cannot_be_read_is_not_empty() {
    let (mut a, _) = kept(&[yt("a")]);
    got(&mut a, "a", "D:\\Music\\a.m4a");
    pass(&mut a, 15, &good());
    let (book, downloads) = (a.offline.book.clone(), a.downloads.clone());
    // playlists.json was damaged, so the list is missing at the next start.
    let mut a = App::new(Settings::default(), Library::default(), 7);
    a.resize(160, 42);
    (a.clock, a.downloads) = (NOW, downloads);
    a.offline_start(book);
    let id = a.own.create("Another");
    a.show_own();
    a.open_own(id);
    pass(&mut a, 15, &good());
    page(&mut a);
    choose(&mut a, OfflineJob::Yes);
    a.close_all();
    pass(&mut a, 15, &good());
    assert!(!offered(&mut a), "{}", flat(&a));
    a.show_page(Page::Pc);
    assert!(flat(&a).contains("Road trip: its songs can't be read now"), "{}", flat(&a));
}

#[test]
fn p04_songs_that_are_used_elsewhere_are_not_offered() {
    let uses: [(&str, fn(&mut App)); 5] = [
        ("saved songs", |a| a.library.saved.push(yt("a"))),
        ("another playlist", |a| {
            let id = a.own.create("Other");
            a.own.add_all(id, &[yt("a")]);
        }),
        ("the queue", |a| _ = a.queue.add(&yt("a"), false)),
        ("the playing list", |a| {
            let list = Arc::new(List { from: "x".into(), name: "X".into(), tracks: vec![yt("q"), yt("a")] });
            let p = a.queue.pick_in_list(&list, 0).unwrap();
            a.play(p);
        }),
        ("playing", |a| {
            let p = a.queue.pick_single(&yt("a"));
            a.play(p);
            a.hear(Event::Started(yt("a")));
        }),
    ];
    for (what, f) in uses {
        let (mut a, _) = taken_out();
        assert!(offered(&mut a));
        f(&mut a);
        a.offline_changed();
        assert!(!offered(&mut a), "{what}: {}", flat(&a));
    }
}

#[test]
fn p04_yes_means_the_files_that_were_named() {
    let (mut a, id) = taken_out();
    page(&mut a);
    press_row(&mut a, "1 file");
    assert!(ordered(&a).is_empty() && flat(&a).contains("Recycle Bin"), "{}", flat(&a));
    // Meanwhile another song leaves the list.
    a.own.take_out(id, &[yt("z")]);
    a.own_changed();
    pass(&mut a, 15, &good());
    press_row(&mut a, "Yes");
    assert_eq!(ordered(&a), ["a"]);
}

#[test]
fn p06_one_slow_song_does_not_hold_up_the_others() {
    for why in ["YouTube took too long to answer.", "YouTube answered 500.", "The connection timed out.", "YouTube is busy right now. Try again in a moment."] {
        let (mut a, _) = kept(&[yt("a"), yt("b")]);
        let n = pass(&mut a, 5, &good())[0].0;
        a.hear(Event::Download(n, State::Failed(why.into())));
        let v = pass(&mut a, 30, &good());
        assert!(v.len() == 1 && v[0].1 == yt("b"), "{why} {v:?}");
        done(&mut a, v[0].0, "b");
        // It gets its turns, and after a few of them it counts.
        for _ in 0..2 {
            let v = pass(&mut a, 4000, &good());
            assert!(v.len() == 1 && v[0].1 == yt("a"), "{why} {v:?}");
            assert!(a.offline.book.tries.is_empty());
            a.hear(Event::Download(v[0].0, State::Failed(why.into())));
        }
        assert_eq!(a.offline.book.tries["a"].n, 1, "{why}");
    }
}

#[test]
fn p07_an_old_yt_dlp_is_not_the_songs_fault() {
    let why = crate::youtube::explain("ERROR: nsig extraction failed");
    assert!(why.contains("termi-play update"));
    let (mut a, _) = kept(&[yt("a"), yt("b")]);
    let n = pass(&mut a, 5, &good())[0].0;
    a.hear(Event::Download(n, State::Failed(why.clone())));
    assert!(a.offline.book.tries.is_empty() && pass(&mut a, 500, &good()).is_empty());
    page(&mut a);
    assert!(flat(&a).contains("termi-play update"), "{}", flat(&a));
    assert_eq!(pass(&mut a, 200, &good())[0].1, yt("b"), "and another one is next");
}

#[test]
fn p08_what_is_no_longer_needed_is_offered_when_no_list_is_left() {
    let (mut a, _) = kept(&[yt("a")]);
    got(&mut a, "a", "D:\\Music\\a.m4a");
    pass(&mut a, 15, &good());
    page(&mut a);
    choose(&mut a, OfflineJob::Off);
    a.close_all();
    let (own, book, downloads) = (a.own.clone(), a.offline.book.clone(), a.downloads.clone());
    // The song is in a playlist, so it is wanted. Then the playlist is deleted.
    for restart in [false, true] {
        let mut a = if restart { App::new(Settings::default(), Library::default(), 7) } else { std::mem::replace(&mut a, App::new(Settings::default(), Library::default(), 7)) };
        a.resize(160, 42);
        if restart {
            (a.clock, a.own, a.downloads) = (NOW, own.clone(), downloads.clone());
            a.own.all.clear();
            a.offline_start(book.clone());
        } else {
            a.own.all.clear();
        }
        a.show_own();
        pass(&mut a, 130, &good());
        a.show_page(Page::Pc);
        let t = flat(&a);
        assert!(t.contains("NO LONGER NEEDED") && t.contains("Title a"), "{restart}: {t}");
    }
}

#[test]
fn p10_no_comes_first_and_the_chosen_line_is_seen() {
    for (w, h) in [(64, 18), (84, 24), (160, 42)] {
        let (mut a, _) = with(&[yt("a"), song(Service::Spotify, "s")]);
        a.resize(w, h);
        page(&mut a);
        for late in [false, true] {
            if late {
                pass(&mut a, 12, &good());
            }
            // The page glides to the chosen line.
            a.advance(600.0, &[0.0; BANDS]);
            let Some(Row::Do(_, t, _)) = a.rows(1).into_iter().nth(a.sel[1]) else { panic!() };
            assert!(t.starts_with("No"), "{w}x{h}: {t}");
            let s = draw(&a, false);
            assert!((0..s.h).any(|y| s.row(y).contains(&t)), "{w}x{h}: {t}");
        }
    }
}

#[test]
fn p11_songs_on_a_drive_that_is_not_connected_are_not_forgotten() {
    let (mut a, _) = kept(&[yt("a"), yt("b")]);
    got(&mut a, "a", "D:\\Music\\a.m4a");
    got(&mut a, "b", "E:\\Music\\b.m4a");
    a.offline.searched = None;
    assert!(pass(&mut a, 15, &away(&["b"])).is_empty(), "it isn't saved a second time");
    page(&mut a);
    assert!(a.offline.book.got.contains_key("b") && a.downloads.len() == 2 && flat(&a).contains("1 song is on a drive that isn't connected"), "{}", flat(&a));
}

#[test]
fn p12_the_mark_counts_the_songs_that_can_be_saved() {
    let songs: Vec<Track> = (0..12).map(|i| yt(&i.to_string())).chain((0..28).map(|i| song(Service::Spotify, &i.to_string()))).collect();
    let (mut a, _) = kept(&songs);
    (0..12).for_each(|i| got(&mut a, &i.to_string(), &format!("D:\\{i}.m4a")));
    pass(&mut a, 3, &good());
    assert_eq!(a.offline_mark(&a.shelves[a.open].id).unwrap(), "12/12");
    page(&mut a);
    assert!(flat(&a).contains("28 online"), "{}", flat(&a));
}

#[test]
fn p13_while_spotify_plays_songs_are_saved_in_the_quiet_middle() {
    let (mut a, _) = kept(&[yt("a")]);
    pass(&mut a, 1, &good());
    a.accounts[0] = Account::In("me".into());
    let s = song(Service::Spotify, "s");
    let pick = a.queue.pick_single(&s);
    a.play(pick);
    a.hear(Event::Started(s));
    let mut run = None;
    for at in 0..200 {
        a.at = at as f64;
        for (n, ..) in pass(&mut a, 1, &good()) {
            assert!((20..=155).contains(&at), "{at}");
            run = Some(n);
        }
        if at == 100 {
            assert!(run.is_some() && !stopped(&a, run.unwrap()));
            // Spotify stalls.
            pass(&mut a, 5, &good());
            let n = run.take().expect("it ran");
            assert!(stopped(&a, n));
            a.hear(Event::Download(n, State::Stopped));
        }
    }
    assert!(run.is_none_or(|n| stopped(&a, n)), "not around the change of song");
}

#[test]
fn p14_every_title_and_the_folder_are_seen_before_the_yes() {
    let songs: Vec<Track> = (0..60).map(|i| yt(&format!("n{i}"))).collect();
    let (mut a, _) = with(&songs);
    a.set.saving.dir = Some("D:\\Songs here".into());
    a.resize(64, 18);
    page(&mut a);
    assert!(flat(&a).contains("D:\\Songs here"), "{}", flat(&a));
    press_row(&mut a, "titles");
    let mut seen = String::new();
    for _ in 0..80 {
        let s = draw(&a, false);
        (0..s.h).for_each(|y| seen += &s.row(y));
        a.key(Key::Down);
        a.advance(600.0, &[0.0; BANDS]);
    }
    assert!((0..60).all(|i| seen.contains(&format!("Title n{i}"))));
    a.key(Key::Esc);
    assert!(a.mode == Mode::Offline && flat(&a).contains("Yes, keep it offline") && a.offline.book.lists.is_empty());
}

#[test]
fn p09_unfinished_files_go_when_the_song_is_not_wanted() {
    let cleans = |a: &App| a.cmds.iter().filter(|c| format!("{c:?}").contains("Clean")).count();
    for off in [true, false] {
        let (mut a, id) = kept(&[yt("a"), yt("b")]);
        let n = pass(&mut a, 5, &good())[0].0;
        // The mains are gone: what is there is needed later.
        pass(&mut a, 15, &Facts { mains: false, ..good() });
        a.hear(Event::Download(n, State::Stopped));
        pass(&mut a, 15, &Facts { mains: false, ..good() });
        assert_eq!(cleans(&a), 0);
        if off {
            page(&mut a);
            choose(&mut a, OfflineJob::Off);
        } else {
            a.own.take_out(id, &[yt("a")]);
            a.own_changed();
        }
        pass(&mut a, 15, &Facts { mains: false, ..good() });
        assert_eq!(cleans(&a), 1, "off {off}");
        // One that the user started too is left alone.
        let (mut a, id) = kept(&[yt("a")]);
        let n = pass(&mut a, 5, &good())[0].0;
        a.save_songs(vec![yt("a")], "");
        a.own.take_out(id, &[yt("a")]);
        a.own_changed();
        pass(&mut a, 5, &good());
        a.hear(Event::Download(n, State::Stopped));
        pass(&mut a, 15, &good());
        assert_eq!(cleans(&a), 0);
    }
}

fn damage(name: &str, time: u64) -> Facts {
    Facts { damage: Some(keep::Damage { path: name.into(), time }), ..good() }
}

/// A list on YouTube that is kept offline, with an answer as YouTube gives it.
fn hits(from: &str, songs: &[Track]) -> Event {
    Event::Loaded(ListId::YouTube("PLx".into()), Ok(List { from: from.into(), name: "Hits".into(), tracks: songs.to_vec() }))
}

fn with_hits(a: &mut App, songs: &[Track]) {
    a.open_guest_list(Service::YouTube, ListId::YouTube("PLx".into()), "Hits".into());
    a.hear(hits("", songs));
    page(a);
    choose(a, OfflineJob::Yes);
    a.close_all();
    pass(a, 12, &good());
}

#[test]
fn q1_a_file_with_the_same_name_is_looked_at_before_it_is_offered() {
    let (mut a, _) = taken_out();
    let id = a.own.create("Other");
    a.own.add_all(id, &[song(Service::Local, "D:\\Songs\\A.m4a")]);
    a.own_changed();
    pass(&mut a, 15, &good());
    assert!(!offered(&mut a), "it may be the same file");
    let twins = a.offline.twins.clone();
    assert!(twins.len() == 1 && *twins[0].2 == ["d:\\songs\\a.m4a".into()], "{twins:?}");
    // The drive says that they are two files.
    pass(&mut a, 70, &Facts { apart: vec![(twins[0].0.clone(), twins[0].2.clone())], ..good() });
    assert!(offered(&mut a));
}

#[test]
fn q2_an_answer_that_is_too_short_counts_when_it_comes_again_later() {
    const CUT: &str = crate::youtube::CUT;
    let (mut a, _) = kept(&[]);
    with_hits(&mut a, &[yt("a"), yt("b"), yt("c")]);
    got(&mut a, "a", "D:\\Music\\a.m4a");
    pass(&mut a, 15, &good());
    let short = [yt("b"), yt("c")];
    let has = |a: &App| a.offline.book.list("PLx").unwrap().tracks.len();
    a.hear(hits(CUT, &short));
    assert!(!offered(&mut a) && has(&a) == 3);
    a.clock += 60;
    a.hear(hits(CUT, &short));
    assert!(!offered(&mut a) && has(&a) == 3, "a minute later says nothing new");
    a.clock += RENEW;
    a.hear(hits(CUT, &[yt("b")]));
    assert!(!offered(&mut a) && has(&a) == 3, "another answer");
    a.clock += RENEW;
    a.hear(hits(CUT, &[yt("b")]));
    assert!(offered(&mut a) && has(&a) == 1, "{}", flat(&a));
}

#[test]
fn q3_very_long_lists_say_so_and_do_not_hold_up_the_others() {
    let (mut a, _) = taken_out();
    a.open_guest_list(Service::YouTube, ListId::YouTube("PLx".into()), "Hits".into());
    a.hear(hits(LONG, &[yt("x"), yt("y")]));
    page(&mut a);
    choose(&mut a, OfflineJob::Yes);
    got(&mut a, "x", "D:\\Music\\x.m4a");
    pass(&mut a, 15, &good());
    assert!(flat(&a).contains("more than 5,000 songs"), "{}", flat(&a));
    // One that it once had may still be in it, behind the others.
    a.hear(hits(LONG, &[yt("y")]));
    a.close_all();
    assert!(offered(&mut a), "{}", flat(&a));
    page(&mut a);
    assert!(!flat(&a).contains("Title x"), "{}", flat(&a));
}

const LONG: &str = crate::youtube::LONG;

#[test]
fn q3_damage_is_named_and_can_be_settled() {
    let (mut a, _) = taken_out();
    let file = "C:\\data\\playlists.damaged";
    a.offline.searched = None;
    pass(&mut a, 70, &damage(file, 5));
    page(&mut a);
    assert!(!flat(&a).contains("Move 1 file") && flat(&a).contains("playlists.damaged") && flat(&a).contains("C:\\data"), "{}", flat(&a));
    press_row(&mut a, "My playlists are right, go on");
    pass(&mut a, 15, &damage(file, 5));
    assert!(flat(&a).contains("Move 1 file"), "{}", flat(&a));
    // New damage counts again.
    pass(&mut a, 15, &damage(file, u64::MAX));
    assert!(!flat(&a).contains("Move 1 file"), "{}", flat(&a));
    // Damage from before the first file never did.
    let (mut a, _) = taken_out();
    pass(&mut a, 70, &damage(file, 0));
    page(&mut a);
    assert!(flat(&a).contains("Move 1 file"), "{}", flat(&a));
}
