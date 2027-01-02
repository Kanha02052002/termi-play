use super::*;
#[path = "offline_mend_tests.rs"]
mod mend;
use crate::ui::draw::draw;
use crate::ui::pic::Pic;

fn song(s: Service, id: &str) -> Track {
    Track { service: s, id: id.into(), title: format!("Title {id}").into(), artist: "Who".into(), secs: 200, cover: None }
}
fn yt(id: &str) -> Track {
    song(Service::YouTube, id)
}

const NOW: u64 = 1_800_000_000;

fn good() -> Facts {
    Facts { turn: true, mains: true, online: true, metered: Some(false), free: Some(50 << 30), ..Facts::default() }
}

/// A playlist made here with these songs, and its page is open.
fn with(songs: &[Track]) -> (App, u64) {
    let mut a = App::new(Settings::default(), Library::default(), 7);
    a.resize(160, 42);
    a.clock = NOW;
    let id = a.own.create("Road trip");
    a.own.add_all(id, songs);
    a.show_own();
    a.open_own(id);
    a.cmds.clear();
    (a, id)
}

/// Let time pass. The PC says what `f` says; files and the book are as they should be. Gives the songs that are to be saved.
fn pass(a: &mut App, secs: usize, f: &Facts) -> Vec<(u64, Track, String)> {
    let mut all = Vec::new();
    for _ in 0..secs {
        a.clock += 1;
        a.advance(1000.0, &[0.0; BANDS]);
        all.extend(answer(a, f));
    }
    all
}

/// Answers the questions to the PC and leaves the other commands.
fn answer(a: &mut App, f: &Facts) -> Vec<(u64, Track, String)> {
    let mut all = Vec::new();
    for c in std::mem::take(&mut a.cmds) {
        match c {
            Cmd::Offline(Order::Look { turn, files, .. }) => a.hear(Event::Offline(Box::new(News::Facts(Facts { turn: turn && f.turn, gone: files.map(|_| f.gone.clone().unwrap_or_default()), ..f.clone() })))),
            Cmd::Offline(Order::Write(b, _)) => a.hear(Event::Offline(Box::new(News::Written(Ok((b, None)))))),
            Cmd::Offline(Order::Save(n, t, l)) => all.push((n, t, l)),
            c => a.cmds.push(c),
        }
    }
    all
}

fn choose(a: &mut App, j: OfflineJob) {
    a.advance(600.0, &[0.0; BANDS]);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Offline(k), ..) if *k == j)).unwrap_or_else(|| panic!("{j:?}: {}", said(a)));
    a.focus = 1;
    a.key(Key::Enter);
}

/// Everything on the page as one text.
fn said(a: &App) -> String {
    a.rows(1).iter().map(|r| match r {
        Row::Note(t) | Row::Warn(t) | Row::Do(_, t, _) => t.clone(),
        Row::Head(t, n) => format!("{t} {n}"),
        _ => String::new(),
    }).collect::<Vec<_>>().join("\n")
}

fn page(a: &mut App) {
    a.offline_job(OfflineJob::Page);
}

/// Kept offline, and the page is closed again.
fn kept(songs: &[Track]) -> (App, u64) {
    let (mut a, id) = with(songs);
    page(&mut a);
    choose(&mut a, OfflineJob::Yes);
    a.close_all();
    (a, id)
}

/// As the file was when it was saved.
fn file(path: &str) -> Saved {
    Saved { path: Path::new(path).into(), len: 3 << 20, time: 1, vol: None }
}

fn done(a: &mut App, n: u64, id: &str) {
    a.hear(Event::Offline(Box::new(News::Saved(n, Some(file(&format!("D:\\Music\\{id}.m4a")))))));
    a.hear(Event::Download(n, State::Done(format!("D:\\Music\\{id}.m4a").into())));
}

fn stopped(a: &App, n: u64) -> bool {
    a.cmds.contains(&Cmd::StopDownload(n))
}

#[test]
fn it_says_how_much_and_starts_only_after_a_yes() {
    let songs = [yt("a"), yt("b"), song(Service::Spotify, "s"), song(Service::Apple, "p"), song(Service::Local, "C:\\x.mp3")];
    let (mut a, _) = with(&songs);
    assert!(pass(&mut a, 5, &good()).is_empty() && !a.cmds.iter().any(|c| matches!(c, Cmd::Offline(_))), "nothing is asked before it is used: {:?}", a.cmds);
    // By the keys, through the menu of the list.
    a.key(Key::Char('O'));
    choose(&mut a, OfflineJob::Page);
    assert!(a.mode == Mode::Offline && pass(&mut a, 3, &good()).is_empty());
    let t = said(&a).replace('\n', " ");
    assert!(t.contains("has 5 songs. 1 is here already. 2 songs from Spotify or Apple Music can't be saved and stay online.") && t.contains("2 songs to save: about 7 MB. Free on that drive: 50.0 GB."), "{t}");
    choose(&mut a, OfflineJob::No);
    assert!(a.offline.book.lists.is_empty() && a.mode == Mode::Manage);
    a.close_all();
    page(&mut a);
    choose(&mut a, OfflineJob::Yes);
    let mut v = pass(&mut a, 3, &good());
    assert_eq!(a.offline.base.lists.len(), 1, "it is written at once");
    v.extend(pass(&mut a, 17, &good()));
    assert!(matches!(&v[..], [(_, t, l)] if *t == songs[0] && l == "Road trip"), "one at a time: {v:?}");
    a.hear(Event::Download(v[0].0, State::Running { done: 1, all: 4 }));
    assert!(said(&a).contains("Saving Title a: 25%"), "{}", said(&a));
    done(&mut a, v[0].0, "a");
    assert_eq!(a.downloads[0], (songs[0].clone(), PathBuf::from("D:\\Music\\a.m4a")));
    let v = pass(&mut a, 20, &good());
    assert!(matches!(&v[..], [(_, t, _)] if *t == songs[1]));
    done(&mut a, v[0].0, "b");
    assert!(pass(&mut a, 20, &good()).is_empty());
    assert_eq!(a.offline_mark(&a.shelves[a.open].id).unwrap(), "3/3");
    assert_eq!(a.cmds.iter().filter(|c| matches!(c, Cmd::SaveDownloads)).count(), 1, "the whole list isn't written after every song");
    assert!(said(&a).contains("Nothing is left to save."));
}

#[test]
fn it_stops_when_something_speaks_against_it() {
    for (bad, rule, words) in [
        (Facts { mains: false, ..good() }, Some(SetRow::Battery), "plugged in"),
        (Facts { metered: Some(true), ..good() }, Some(SetRow::Metered), "without a data limit"),
        (Facts { online: false, ..good() }, None, "internet"),
        (Facts { free: Some(1 << 30), ..good() }, None, "2 GB"),
        (Facts { turn: false, ..good() }, None, "Another TermiPlay window"),
    ] {
        let (mut a, _) = kept(&[yt("a")]);
        let n = pass(&mut a, 5, &good())[0].0;
        assert!(pass(&mut a, 15, &bad).is_empty() && stopped(&a, n), "{words}");
        a.hear(Event::Download(n, State::Stopped));
        page(&mut a);
        assert!(pass(&mut a, 90, &bad).is_empty() && said(&a).contains(words), "{}", said(&a));
        if let Some(r) = rule {
            a.set_change(r, 1);
        }
        assert_eq!(pass(&mut a, 90, &if rule.is_some() { bad } else { good() }).len(), 1, "{words}");
    }
}

#[test]
fn the_playing_song_and_the_users_own_orders_come_first() {
    let (mut a, _) = kept(&[yt("a"), yt("b")]);
    let n = pass(&mut a, 5, &good())[0].0;
    // A song is started: at once, not with the next second.
    let pick = a.queue.pick_single(&yt("z"));
    a.play(pick);
    a.advance(1.0, &[0.0; BANDS]);
    assert!(stopped(&a, n));
    a.hear(Event::Download(n, State::Stopped));
    assert!(pass(&mut a, 10, &good()).is_empty());
    a.hear(Event::Started(yt("z")));
    let n = pass(&mut a, 10, &good())[0].0;
    // Something saved by hand.
    a.save_songs(vec![yt("q")], "");
    pass(&mut a, 2, &good());
    assert!(stopped(&a, n));
    a.hear(Event::Download(n, State::Stopped));
    assert!(pass(&mut a, 10, &good()).is_empty());
    let q = a.items[0].n;
    a.hear(Event::Download(q, State::Done("D:\\q.m4a".into())));
    assert!(!a.offline.book.got.contains_key("q"), "the user's own file");
    let n = pass(&mut a, 10, &good())[0].0;
    // Spotify plays, and nobody knows when it needs the connection.
    a.accounts[0] = Account::In("me".into());
    let pick = a.queue.pick_single(&song(Service::Spotify, "s"));
    a.play(pick);
    a.hear(Event::Started(song(Service::Spotify, "s")));
    pass(&mut a, 3, &good());
    assert!(stopped(&a, n) && a.sounding());
    a.hear(Event::Download(n, State::Stopped));
    assert!(pass(&mut a, 20, &good()).is_empty());
    a.borrow(true);
    assert_eq!(pass(&mut a, 5, &good()).len(), 1);
}

#[test]
fn songs_that_come_are_saved_and_those_that_go_are_only_offered() {
    let (mut a, id) = kept(&[yt("a")]);
    let n = pass(&mut a, 5, &good())[0].0;
    done(&mut a, n, "a");
    assert!(pass(&mut a, 5, &good()).is_empty());
    a.put_into(id, vec![yt("b")]);
    let n = pass(&mut a, 5, &good())[0].0;
    // Taken out while it is being saved.
    a.own.take_out(id, &[yt("b"), yt("a")]);
    a.own_changed();
    pass(&mut a, 2, &good());
    assert!(stopped(&a, n));
    a.hear(Event::Download(n, State::Stopped));
    pass(&mut a, 3, &good());
    assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Offline(Order::Delete(_)))) && a.downloads.len() == 1);
    page(&mut a);
    let t = said(&a);
    assert!(t.contains("NO LONGER NEEDED") && t.contains("Title a") && t.contains("Move 1 file to the Recycle Bin"), "{t}");
    choose(&mut a, OfflineJob::Delete);
    assert!(a.cmds.iter().all(|c| !matches!(c, Cmd::Offline(Order::Delete(_)))));
    // The second of two enters changes nothing.
    a.key(Key::Enter);
    assert!(a.offline.sure.is_some());
    choose(&mut a, OfflineJob::Leave);
    assert!(a.offline.sure.is_none());
    choose(&mut a, OfflineJob::Delete);
    choose(&mut a, OfflineJob::Sure);
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Offline(Order::Delete(k)) if k.files == [("a".into(), file("D:\\Music\\a.m4a"))])));
    a.hear(Event::Offline(Box::new(News::Deleted(vec!["a".into()], 0, String::new()))));
    assert!(a.downloads.is_empty() && a.offline.book.got.is_empty() && !said(&a).contains("NO LONGER") && a.msg == "Moved 1 file to the Recycle Bin.", "{}", a.msg);
}

#[test]
fn files_the_user_saved_are_never_offered() {
    let (mut a, id) = with(&[yt("a"), yt("b")]);
    a.downloads = vec![(yt("a"), "D:\\mine.m4a".into())];
    page(&mut a);
    choose(&mut a, OfflineJob::Yes);
    let n = pass(&mut a, 5, &good())[0].0;
    done(&mut a, n, "b");
    // The user orders b as well, so it is the user's from now on. Its file must be there for that.
    let here = std::env::current_exe().unwrap();
    a.downloads[0].1 = here;
    a.save_songs(vec![yt("b")], "");
    choose(&mut a, OfflineJob::Off);
    a.own.remove(id);
    a.own_changed();
    pass(&mut a, 5, &good());
    assert!(a.offline.spare.is_empty() && a.downloads.len() == 2);
}

#[test]
fn a_song_taken_off_downloads_is_not_saved_again() {
    let (mut a, _) = kept(&[yt("a")]);
    let n = pass(&mut a, 5, &good())[0].0;
    done(&mut a, n, "a");
    pass(&mut a, 3, &good());
    let i = a.shelves.iter().position(|f| f.id == ListId::Downloads).unwrap();
    a.open_list(i);
    a.focus = 1;
    a.key(Key::Char('x'));
    assert!(a.downloads.is_empty() && pass(&mut a, 200, &good()).is_empty());
    page_of(&mut a);
    assert!(said(&a).contains("You took it off Downloads."), "{}", said(&a));
    choose(&mut a, OfflineJob::Retry);
    assert_eq!(pass(&mut a, 5, &good()).len(), 1);
}

/// The page of the first kept list, from the page of this PC.
fn page_of(a: &mut App) {
    a.show_page(Page::Pc);
    choose(a, OfflineJob::Show(0));
}

#[test]
fn songs_that_do_not_work_are_left_alone_for_a_day() {
    let songs: Vec<Track> = (0..5).map(|i| yt(&i.to_string())).collect();
    let (mut a, _) = kept(&songs);
    let fail = |a: &mut App, n: u64, why: &str| a.hear(Event::Download(n, State::Failed(why.into())));
    for i in 0..3 {
        let v = pass(&mut a, 5, &good());
        assert_eq!(v[0].1, songs[i]);
        fail(&mut a, v[0].0, "This song is private.");
    }
    // Three in a row: an hour of rest, whatever the reason.
    page_of(&mut a);
    assert!(pass(&mut a, 3500, &good()).is_empty() && said(&a).contains("Three songs in a row didn't work.") && said(&a).contains("Title 1: This song is private."), "{}", said(&a));
    let v = pass(&mut a, 200, &good());
    assert_eq!(v[0].1, songs[3]);
    // Without a connection it isn't the song's fault. A little later the next one has its turn.
    fail(&mut a, v[0].0, "No connection.");
    assert!(pass(&mut a, 500, &good()).is_empty() && !a.offline.book.tries.contains_key("3"));
    assert_eq!(pass(&mut a, 200, &good())[0].1, songs[4]);
}

#[test]
fn a_list_of_youtube_opens_without_a_connection_and_is_looked_at_every_six_hours() {
    let mut a = App::new(Settings::default(), Library::default(), 7);
    a.resize(160, 42);
    a.clock = NOW;
    let id = ListId::YouTube("PLx".into());
    a.open_guest_list(Service::YouTube, id.clone(), "Hits".into());
    page(&mut a);
    assert!(a.mode == Mode::List && a.msg.contains("aren't here yet"));
    let list = |v: &[&str]| Ok(List { from: String::new(), name: "Hits".into(), tracks: v.iter().map(|i| yt(i)).collect() });
    a.hear(Event::Loaded(id.clone(), list(&["a", "b"])));
    page(&mut a);
    choose(&mut a, OfflineJob::Yes);
    a.close_all();
    assert!(a.library.playlists == [("PLx".to_string(), "Hits".to_string())], "one from Explore stays in the library");
    let book = a.offline.book.clone();
    let loads = |a: &App| a.cmds.iter().filter(|c| **c == Cmd::Load(id.clone())).count();
    answer(&mut a, &good());
    a.cmds.clear();
    pass(&mut a, 30, &good());
    assert_eq!(loads(&a), 0);
    pass(&mut a, 70, &Facts { online: false, ..good() });
    a.clock += RENEW;
    pass(&mut a, 30, &Facts { online: false, ..good() });
    assert_eq!(loads(&a), 0, "not without a connection");
    pass(&mut a, 70, &good());
    assert_eq!(loads(&a), 1);
    a.hear(Event::Loaded(id.clone(), list(&["a", "b", "c"])));
    assert!(a.list.tracks.len() == 3 && a.offline.book.lists[0].tracks.len() == 3, "the open list has it at once");
    a.hear(Event::Loaded(id.clone(), Err("No connection.".into())));
    pass(&mut a, 1700, &good());
    assert_eq!(loads(&a), 1);
    pass(&mut a, 200, &good());
    assert_eq!(loads(&a), 2, "it is tried again before six hours are over");
    a.hear(Event::Loaded(id.clone(), list(&[])));
    assert_eq!(a.offline.book.lists[0].tracks.len(), 3, "a bad answer takes nothing away");
    // The next start, signed out and without a connection.
    let mut a = App::new(Settings::default(), Library::default(), 7);
    a.offline_start(book);
    a.shelve(Service::YouTube, Vec::new());
    let i = a.shelves.iter().position(|f| f.id == id).unwrap();
    a.open_list(i);
    assert!(a.list.tracks.len() == 2 && a.loading.is_none() && loads(&a) == 1);
}

#[test]
fn it_goes_on_after_a_restart_and_with_another_window() {
    let (mut a, _) = kept(&[yt("a"), yt("b"), yt("c")]);
    let n = pass(&mut a, 5, &good())[0].0;
    done(&mut a, n, "a");
    let Some(Order::Write(book, _)) = a.offline_last() else { panic!("the last song is written when the program closes") };
    // The list of downloads wasn't written any more, and the file of one is gone.
    let (own, mut book) = (a.own.clone(), book);
    book.got.insert("b".into(), file("D:\\b.m4a"));
    let mut a = App::new(Settings::default(), Library::default(), 7);
    (a.clock, a.own) = (NOW, own);
    a.show_own();
    a.offline_start(book.clone());
    let v = pass(&mut a, 5, &Facts { gone: Some(HashSet::from(["b".into()])), ..good() });
    assert!(a.downloads == [(yt("a"), PathBuf::from("D:\\Music\\a.m4a"))] && v[0].1 == yt("b"), "{v:?}");
    assert!(a.cmds.contains(&Cmd::Offline(Order::Here("a".into(), Path::new("D:\\Music\\a.m4a").into()))));
    // Another window saved a song and keeps one more list.
    let mut theirs = a.offline.base.clone();
    theirs.got.insert("c".into(), file("D:\\c.m4a"));
    theirs.lists.push(One { key: "PLy".into(), name: "Theirs".into(), tracks: Arc::new(vec![yt("y")]), looked: NOW, ..One::default() });
    a.hear(Event::Offline(Box::new(News::Facts(Facts { book: Some(theirs), ..good() }))));
    pass(&mut a, 15, &good());
    assert!(a.downloads.iter().any(|d| d.0 == yt("c")) && a.shelves.iter().any(|f| f.name == "Theirs") && a.offline.book.lists.len() == 2);
}

#[test]
fn lists_that_cannot_be_kept_say_why() {
    let mut a = App::new(Settings::default(), Library::default(), 7);
    a.resize(160, 42);
    for (s, id, why) in [(Service::Spotify, ListId::Spotify("spotify:playlist:1".into()), "Spotify's songs can't be saved"), (Service::Apple, ListId::Apple("apple:me/p.1".into()), "Apple Music's songs can't be saved"), (Service::YouTube, ListId::YouTube("RDabc".into()), "A mix has other songs")] {
        a.open_guest_list(s, id.clone(), "X".into());
        a.hear(Event::Loaded(id, Ok(List { from: String::new(), name: "X".into(), tracks: vec![yt("a")] })));
        assert!(a.offline_title(100).is_none());
        page(&mut a);
        assert!(said(&a).contains(why) && !a.rows(1).iter().any(Row::can), "{}", said(&a));
        a.offline_job(OfflineJob::Yes);
        assert!(a.offline.book.lists.is_empty());
        a.close_all();
    }
}

#[test]
fn it_is_drawn_at_every_size() {
    let songs: Vec<Track> = (0..120).map(|i| yt(&i.to_string())).collect();
    let (mut a, _) = kept(&songs);
    for n in [9, 10] {
        a.downloads = songs[..n].iter().map(|t| (t.clone(), "D:\\x.m4a".into())).collect();
        a.offline_count();
        let s = draw(&a, false);
        let row = (0..s.h).map(|y| s.row(y)).find(|r| r.contains(&format!("{n}/120"))).unwrap();
        // The number before the line keeps its room.
        assert_eq!(row.chars().position(|c| c == '/'), {
            a.offline.counts.values_mut().for_each(|c| c.here = 100);
            let s = draw(&a, false);
            (0..s.h).map(|y| s.row(y)).find(|r| r.contains("100/120")).unwrap().chars().position(|c| c == '/')
        });
    }
    for (w, h) in [(64, 18), (84, 24), (100, 28), (120, 30), (160, 42), (209, 52)] {
        a.resize(w, h);
        a.close_all();
        for pics in [false, true] {
            let _ = (draw(&a, pics), Pic::Mark);
        }
        let s = draw(&a, false);
        if w >= 120 {
            let hit = s.hits.iter().find(|h| h.act == Act::Offline).unwrap_or_else(|| panic!("no switch at {w}: {}", s.row(2)));
            assert!(s.row(hit.y).contains("Road trip"), "{}", s.row(hit.y));
        }
        a.click(Act::Offline, 0.0);
        assert_eq!(a.mode, Mode::Offline);
        let s = draw(&a, false);
        println!("{w}x{h}\n{}", (0..s.h).map(|y| s.row(y)).collect::<Vec<_>>().join("\n"));
    }
}

#[test]
fn five_thousand_songs_cost_little() {
    let songs: Vec<Track> = (0..5000).map(|i| yt(&format!("song{i:07}"))).collect();
    let (mut a, _) = kept(&songs);
    a.downloads = songs[..4000].iter().map(|t| (t.clone(), format!("D:\\Music\\{}.m4a", t.id).into())).collect();
    pass(&mut a, 3, &good());
    let time = |n: u32, f: &mut dyn FnMut()| {
        let at = std::time::Instant::now();
        (0..n).for_each(|_| f());
        at.elapsed() / n
    };
    let count = time(10, &mut || a.offline_count());
    let step = time(1000, &mut || a.offline_step());
    page(&mut a);
    let rows = time(100, &mut || drop(a.offline_rows()));
    println!("count {count:?}, step {step:?}, rows {rows:?}");
    assert!(count.as_millis() < 100 && step.as_micros() < 50 && rows.as_millis() < 5);
}
