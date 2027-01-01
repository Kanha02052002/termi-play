//! Apple is a small server on 127.0.0.1 here. The pages are shortened real ones of 2027-01-01; the library's answers are made up from Apple's documentation, because there is no account to take them from.
use super::*;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;

static GO: AtomicBool = AtomicBool::new(false);
const PLAYLIST: &str = include_str!("../tests/data/apple-playlist.html");
const ALBUM: &str = include_str!("../tests/data/apple-album.html");
const LOOKUP: &str = include_str!("../tests/data/apple-lookup.json");

/// Answers every request with what `f` says: status, more headers, body. Returns its address and what it was asked.
fn server(f: impl Fn(&Request) -> (u16, String, String) + Send + 'static) -> (String, Arc<Mutex<Vec<Request>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let (at, seen) = (format!("http://{}", l.local_addr().unwrap()), Arc::new(Mutex::new(Vec::new())));
    let all = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let Some(r) = request(&mut s, &GO) else { continue };
            let (status, more, body) = f(&r);
            all.lock().unwrap().push(r);
            let _ = write!(s, "HTTP/1.1 {status} x\r\n{more}content-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    (at, seen)
}

fn web(at: &str) -> Web {
    Web { page: at.into(), search: at.into(), rest: Duration::ZERO }
}

#[test]
fn links_name_a_song_or_a_list_or_nothing() {
    let list = |k: &str| Some(Link { song: None, list: Some(k.into()) });
    let song = |c: &str, n: &str, l: Option<&str>| Some(Link { song: Some((c.into(), n.into())), list: l.map(Into::into) });
    for (a, want) in [
        ("https://music.apple.com/us/playlist/todays-hits/pl.f4d106fed2bd41149aaacabb233eb5eb?l=en", list("apple:us/playlist/pl.f4d106fed2bd41149aaacabb233eb5eb")),
        ("https://music.apple.com/de/playlist/mein-mix/pl.u-aB3dE-9", list("apple:de/playlist/pl.u-aB3dE-9")),
        (" http://music.apple.com/IN/album/nevermind/1440783617 ", list("apple:in/album/1440783617")),
        ("music.apple.com/album/1440783617", list("apple:us/album/1440783617")),
        ("https://itunes.apple.com/us/album/nevermind/id1440783617", list("apple:us/album/1440783617")),
        ("https://music.apple.com/us/album/nevermind/1440783617?i=1440783625&uo=4", song("us", "1440783625", Some("apple:us/album/1440783617"))),
        ("https://music.apple.com/us/song/come-as-you-are/1440783636", song("us", "1440783636", None)),
        ("https://music.apple.com/library/playlist/p.abc", list("apple:private")),
        ("https://music.apple.com/us/artist/nirvana/112018", None),
        ("https://music.apple.com/us/album/", None),
        ("https://music.apple.com/us/album/x/12/../../evil", None),
        ("https://music.apple.com/us/playlist/x/pl.a%2f..", None),
        ("https://music.apple.com.evil.example/us/album/x/1", None),
        ("https://music.apple.com@evil.example/us/album/x/1", None),
        ("https://evil.example/music.apple.com/us/album/x/1", None),
        ("ftp://music.apple.com/us/album/x/1", None),
        ("https://embed.music.apple.com/de/album/nevermind/1440783617", list("apple:de/album/1440783617")),
        ("https://music.apple.com/us/album/x/1 https://music.apple.com/us/album/y/2", None),
        ("nirvana", None),
        ("é/é/é", None),
        ("", None),
    ] {
        assert_eq!(address(a), want, "{a}");
    }
}

/// What is a link for one place is a link for all of them, and a text with more than a link never starts a question that nobody answers.
#[test]
fn only_one_link_is_taken_at_a_time() {
    for more in ["https://music.apple.com/us/album/x/1 https://music.apple.com/us/album/y/2", "music.apple.com/us/album/x/1 please", "listen: https://music.apple.com/us/song/x/1", "geo.music.apple.com/us/album/x/1\titunes.apple.com/us/album/y/id2", "a\nhttps://embed.music.apple.com/us/album/x/1"] {
        assert_eq!(asked(more), Some(Err(ONE_LINK)), "{more}");
    }
    for one in ["geo.music.apple.com/us/album/x/1", " itunes.apple.com/us/album/y/id1 ", "embed.music.apple.com/album/1"] {
        assert_eq!(asked(one), Some(Ok(Link { song: None, list: Some("apple:us/album/1".into()) })), "{one}");
    }
    for none in ["", "nirvana", "music apple com", "nirvana music.apple.com", "https://open.spotify.com/track/x https://youtu.be/y"] {
        assert_eq!(asked(none), None, "{none}");
    }
}

#[test]
fn a_song_keeps_the_country_of_its_link() {
    let p = read_page(ALBUM, "de").unwrap();
    let t = p.songs[0].track.clone().unwrap();
    assert!(&*t.id == "apple:de.1440783625" && valid_id(&t.id));
    assert_eq!(page(&t), "https://music.apple.com/de/song/1440783625");
    let t = read_page(ALBUM, "us").unwrap().songs[0].track.clone().unwrap();
    assert_eq!((&*t.id, page(&t).as_str()), ("apple:1440783625", "https://music.apple.com/us/song/1440783625"));
    for id in ["apple:p0000000000000001", "apple:i.a1", "apple:i.123", "apple:x1.123"] {
        assert!(page(&Track { id: id.into(), ..t.clone() }).contains("/us/search?term="), "{id}");
    }
}

#[test]
fn covers_only_come_from_apples_picture_servers() {
    let want = Some("https://is1-ssl.mzstatic.com/image/thumb/a.jpg/300x300bb.jpg".into());
    assert_eq!(cover("https://is1-ssl.mzstatic.com/image/thumb/a.jpg/{w}x{h}bb.{f}"), want);
    assert_eq!(cover("https://is1-ssl.mzstatic.com/image/thumb/a.jpg/{w}x{h}{c}.{f}"), want);
    assert_eq!(cover("https://is1-ssl.mzstatic.com/image/thumb/a.jpg/100x100bb.jpg"), want);
    for bad in ["", "http://is1-ssl.mzstatic.com/a", "https://mzstatic.com/a", "https://evilmzstatic.com/a", "https://evil.example/?.mzstatic.com", "https://evil.example#.mzstatic.com", "https://a@evil.example/.mzstatic.com", "https://x:1.mzstatic.com/a", "https://evil.example\\.mzstatic.com", "https://is1.mzstatic.com/{other}", "https://i.ytimg.com/a.jpg", "file:///c:/a.mzstatic.com"] {
        assert_eq!(cover(bad), None, "{bad}");
    }
    let of = |h: &str, i: usize| read_page(h, "us").unwrap().songs[i].track.as_ref().unwrap().cover.clone().unwrap_or_default();
    assert!(of(PLAYLIST, 0).ends_with("song.rgb.jpg/300x300bb.jpg") && of(PLAYLIST, 1).ends_with("list.png/300x300bb.jpg"), "its own, else the list's");
    assert!(of(ALBUM, 2).ends_with("album.png/300x300bb.jpg"));
    assert_eq!(&*of(&ALBUM.replace("is1-ssl.mzstatic.com", "evil.example"), 2), "");
}

#[test]
fn a_saved_playlist_and_album_are_read() {
    let p = read_page(PLAYLIST, "us").unwrap();
    assert_eq!((p.name.as_str(), p.songs.len(), p.total), ("Today’s Hits", 3, 50));
    let t = p.songs[0].track.as_ref().unwrap();
    assert_eq!((&*t.id, &*t.title, &*t.artist, t.secs, t.service), ("apple:6796864754", "BbY WOW", "KAROL G, Judeline, rusowsky", 226, Service::Apple));
    assert!(p.songs.iter().all(|w| valid_id(&w.track.as_ref().unwrap().id)));
    let a = read_page(ALBUM, "us").unwrap();
    assert_eq!((a.name.as_str(), a.songs.len(), a.total), ("Nevermind", 3, 3));
    assert_eq!((a.songs[2].title.as_str(), a.songs[2].artist.as_str(), a.songs[2].secs), ("Come As You Are", "Nirvana", 219));
    // Without an artist beside the song, the album's counts.
    assert_eq!(read_page(&ALBUM.replace("artistName", "other"), "us").unwrap().songs[0].artist, "Nirvana");
}

/// A page that was saved whole, if one is given: TP_APPLE_PAGE=page.html cargo test -- --ignored live_saved_page --nocapture
#[test]
#[ignore]
fn live_saved_page() {
    let p = read_page(&std::fs::read_to_string(std::env::var("TP_APPLE_PAGE").unwrap()).unwrap(), "us").unwrap();
    println!("{}: {} of {} songs, {} with a cover, {} without an artist, {} without a length", p.name, p.songs.len(), p.total, p.songs.iter().filter(|w| w.track.as_ref().unwrap().cover.is_some()).count(), p.songs.iter().filter(|w| w.artist.is_empty()).count(), p.songs.iter().filter(|w| w.secs == 0).count());
}

fn data(s: &str) -> String {
    format!("<script id=\"serialized-server-data\">{s}</script>")
}

#[test]
fn a_changed_page_says_so_and_a_hostile_one_does_no_harm() {
    let why = |h: &str| read_page(h, "us").err().unwrap_or_else(|| panic!("read: {}", first_chars(h, 200)));
    for h in ["", "<html></html>", &data(""), &data("[]"), &data("{\"data\":[]}"), &data("{\"data\":"), "id=\"serialized-server-data\"", "id=\"serialized-server-data\">{}"] {
        assert_eq!(why(h), FORM, "{h}");
    }
    assert_eq!(why(&PLAYLIST.replace("trackLockup", "trackRow")), FORM, "songs that are counted but not found");
    assert_eq!(why(&PLAYLIST.replace("\"storeAdamID\"", "\"number\"")), FORM);
    assert_eq!(why(&PLAYLIST.replace("trackLockup", "trackRow").replace("\"trackCount\": 50", "\"trackCount\": 0")), EMPTY);
    // Other kinds of values where a text or a list was.
    let odd = PLAYLIST.replacen("\"title\": \"Today’s Hits\"", "\"title\": {\"a\": [1, null, true]}", 1).replacen("\"duration\": 225835", "\"duration\": \"3:45\"", 1).replacen("\"duration\": 208810", "\"duration\": -1e300", 1);
    let p = read_page(&odd, "us").unwrap();
    assert_eq!((p.name.as_str(), p.songs[0].secs, p.songs[1].secs, p.songs.len()), ("Apple Music list", 0, 0, 3));
    // Steering signs and very long names.
    let p = read_page(&PLAYLIST.replace("BbY WOW", &format!("\\u001b[2J\\u0007{}", "x".repeat(5000))), "us").unwrap();
    assert!(!p.songs[0].title.contains(char::is_control) && p.songs[0].title.len() <= 200);
    // Nested deeply, and far too many objects.
    let now = Instant::now();
    assert_eq!(why(&data(&format!("{{\"data\":{}", "[".repeat(1 << 20)))), FORM);
    assert_eq!(why(&data(&format!("{{\"data\":[{}{{}}]}}", "{},".repeat(1 << 20)))), FORM);
    assert_eq!(why(&data(&format!("{{\"x\":{}1{},\"data\":[]}}", "[".repeat(1000), "]".repeat(1000)))), FORM);
    assert!(now.elapsed().as_secs() < 10, "{:?}", now.elapsed());
    // More songs than a list may have.
    let one = r#"{"title":"T","artistName":"A","duration":1000,"contentDescriptor":{"identifiers":{"storeAdamID":"1"}}},"#;
    let many = format!(r#"{{"data":[{{"data":{{"sections":[{{"itemKind":"containerDetailHeaderLockup","items":[{{"title":"L"}}]}},{{"itemKind":"trackLockup","items":[{}{{}}]}}]}}}}]}}"#, one.repeat(MAX_SONGS + 50));
    let p = read_page(&data(&many), "us").unwrap();
    assert!(p.songs.len() == MAX_SONGS && p.total > MAX_SONGS);
}

#[test]
fn a_page_is_asked_for_once_and_only_apple_is_followed() {
    let (at, seen) = server(|r| match r.path.as_str() {
        "/us/playlist/pl.a" => (301, "location: /us/playlist/name/pl.a\r\n".into(), String::new()),
        "/us/playlist/name/pl.a" => (200, String::new(), PLAYLIST.into()),
        "/us/playlist/pl.away" => (302, "location: http://evil.example/x\r\n".into(), String::new()),
        "/us/playlist/pl.slash" => (302, "location: //evil.example/x\r\n".into(), String::new()),
        "/us/playlist/pl.round" => (302, "location: /us/playlist/pl.round\r\n".into(), String::new()),
        "/us/playlist/pl.busy" => (429, String::new(), String::new()),
        "/us/playlist/pl.ill" => (500, String::new(), String::new()),
        _ => (404, String::new(), String::new()),
    });
    let w = web(&at);
    let (l, note) = w.list("apple:us/playlist/pl.a").unwrap();
    assert_eq!((l.tracks.len(), note.as_deref()), (3, Some("Apple's page only gives 3 of the 50 songs in this list.")));
    assert_eq!(seen.lock().unwrap().len(), 2, "the page, after the address with its name");
    for r in seen.lock().unwrap().iter() {
        assert!(r.method == "GET" && r.head("user-agent") == Some("Mozilla/5.0") && r.head("authorization").is_none() && r.head("music-user-token").is_none() && r.head("cookie").is_none() && r.head("referer").is_none());
    }
    let why = |k: &str| w.list(k).unwrap_err();
    assert!(why("apple:us/playlist/pl.away").contains("another site") && why("apple:us/playlist/pl.slash").contains("another site"));
    assert_eq!((why("apple:us/playlist/pl.round"), why("apple:us/playlist/pl.busy"), why("apple:us/playlist/pl.gone")), (ODD.into(), BUSY.into(), GONE.into()));
    assert!(why("apple:us/playlist/pl.ill").contains("answer 500"));
    let n = seen.lock().unwrap().len();
    assert_eq!(why("apple:private"), PRIVATE);
    assert_eq!(seen.lock().unwrap().len(), n, "a private list isn't even asked for");
}

fn wanted(id: &str, title: &str, artist: &str, secs: u32) -> Wanted {
    Wanted::new(title, artist, secs, Some((Service::Apple, format!("apple:{id}")))).unwrap()
}

#[test]
fn missing_artists_and_lengths_are_asked_for_sparingly() {
    let (at, seen) = server(|r| if r.path.starts_with("/lookup?id=1440783625&") || r.path.starts_with("/search?term=Smells%20Like%20Teen%20Spirit%20Nirvana&") { (200, String::new(), LOOKUP.into()) } else { (200, String::new(), "{\"results\":[]}".into()) });
    let w = web(&at);
    assert_eq!(w.song("us", "1440783625").unwrap().secs, 301);
    assert!(w.song("us", "5").unwrap_err().contains("doesn't have"));
    seen.lock().unwrap().clear();
    let songs = vec![wanted("1440783625", "Smells Like Teen Spirit", "", 0), wanted("p1", "Smells Like Teen Spirit", "Nirvana", 0), wanted("p2", "Smells Like Teen Spirit", "Nirvana", 0), wanted("p3", "Unknown", "", 0), wanted("p4", "Lithium", "Nirvana", 257)];
    let found = |songs| bring::Found { lists: vec![bring::List { name: "L".into(), songs }], ..Default::default() };
    let (mut all, mut old, said) = (found(songs.clone()), Asked::default(), Mutex::new(Vec::new()));
    let tell = |s: String| said.lock().unwrap().push(s);
    w.complete(&mut all, "us", 5, &mut old, &GO, &tell);
    let s = &all.lists[0].songs;
    assert_eq!((s[0].artist.as_str(), s[0].secs, s[1].secs, s[2].secs, s[3].secs), ("Nirvana", 301, 301, 301, 0));
    assert_eq!(s[0].track.as_ref().map(|t| (t.artist.to_string(), t.secs)), Some(("Nirvana".into(), 301)));
    assert_eq!(seen.lock().unwrap().len(), 2, "one question for the numbers, one for the same name twice");
    assert_eq!(*said.lock().unwrap(), ["Looking up artists and lengths: 1 of 2", "Looking up artists and lengths: 2 of 2"]);
    // The same library once more: everything is known, and nothing is asked.
    seen.lock().unwrap().clear();
    let mut old: Asked = serde_json::from_slice(&serde_json::to_vec(&old).unwrap()).unwrap();
    let mut all = found(songs);
    w.complete(&mut all, "us", 5, &mut old, &GO, &tell);
    assert!(seen.lock().unwrap().is_empty() && all.lists[0].songs[1].secs == 301);
    // No more than allowed, and none when stopped. What nobody knows isn't asked for again, the rest is.
    let mut all = found((0..9).map(|i| wanted(&format!("p{i}"), &format!("Song {i}"), "A", 0)).collect());
    w.complete(&mut all, "us", 3, &mut old, &AtomicBool::new(true), &tell);
    assert_eq!(seen.lock().unwrap().len(), 0);
    for n in [3, 6, 9, 9] {
        w.complete(&mut all, "us", 3, &mut old, &GO, &tell);
        assert_eq!(seen.lock().unwrap().len(), n);
    }
}

#[test]
fn a_question_without_an_answer_is_asked_again() {
    let (at, seen) = server(|_| (503, String::new(), String::new()));
    let mut old = Asked::default();
    let mut all = bring::Found { lists: vec![bring::List { name: "L".into(), songs: vec![wanted("1", "A", "", 0), wanted("p1", "B", "C", 0), wanted("p2", "D", "E", 0)] }], ..Default::default() };
    for n in [1, 2] {
        web(&at).complete(&mut all, "us", 5, &mut old, &GO, &|_| ());
        assert!(seen.lock().unwrap().len() == n && old.songs.is_empty(), "after a failure it stops");
    }
}

// ---- the library file ----

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple Computer//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n";

fn entry(n: u32, name: &str, more: &str) -> String {
    format!("<key>{n}</key>\n<dict>\n<key>Track ID</key><integer>{n}</integer>\n<key>Name</key><string>{name}</string>\n<key>Artist</key><string>Simon &#38; Garfunkel</string>\n<key>Total Time</key><integer>184500</integer>\n<key>Date Added</key><date>2020-01-01T00:00:00Z</date>\n<key>Persistent ID</key><string>{:016X}</string>\n{more}</dict>\n", 0xAB00 + n)
}

fn group(name: &str, more: &str, songs: &[u32]) -> String {
    let songs: String = songs.iter().map(|n| format!("<dict>\n<key>Track ID</key><integer>{n}</integer>\n</dict>\n")).collect();
    format!("<dict>\n<key>Name</key><string>{name}</string>\n{more}<key>Playlist ID</key><integer>9</integer>\n<key>All Items</key><true/>\n<key>Playlist Items</key>\n<array>\n{songs}</array>\n</dict>\n")
}

fn file(tracks: &str, lists: &str) -> String {
    format!("{HEAD}<key>Major Version</key><integer>1</integer>\n<key>Show Content Ratings</key><true/>\n<key>Tracks</key>\n<dict>\n{tracks}</dict>\n<key>Playlists</key>\n<array>\n{lists}</array>\n<key>Music Folder</key><string>file:///C:/Users/x/Music/</string>\n</dict>\n</plist>\n")
}

type Lists = Vec<(String, Vec<Wanted>, usize)>;

fn read(s: &[u8], most: u64) -> Result<Lists, String> {
    let mut all = Vec::new();
    library_of(s, most, &GO, &mut |n, v, left| all.push((n.to_string(), v, left))).map(|_| all)
}

#[test]
fn a_library_file_gives_its_playlists_and_loved_songs() {
    let tracks = [entry(1, "Cecilia &amp; &lt;me&gt; &quot;&#x1F3B5;&quot;", "<key>Loved</key><true/>\n"), entry(2, "Mrs. Robinson", "<key>Loved</key><false/>\n"), entry(3, "A film", "<key>Movie</key><true/>\n"), entry(4, "América", "<key>Favorited</key><true/>\n")].concat();
    let lists = [group("Library", "<key>Master</key><true/>\n", &[1, 2, 3, 4]), group("Music", "<key>Distinguished Kind</key><integer>4</integer>\n<key>Music</key><true/>\n", &[1]), group("Folder", "<key>Folder</key><true/>\n", &[1]), group("Road &#38; rain", "<key>Smart Info</key>\n<data>\nAQEAAw==\n</data>\n", &[2, 1, 3, 99]), group("", "", &[4])].concat();
    let all = read(file(&tracks, &lists).as_bytes(), MAX_LIBRARY).unwrap();
    let names: Vec<(&str, Vec<&str>, usize)> = all.iter().map(|(n, v, l)| (n.as_str(), v.iter().map(|w| w.title.as_str()).collect(), *l)).collect();
    assert_eq!(names, [(LOVED, vec!["Cecilia & <me> \"🎵\"", "América"], 0), ("Road & rain", vec!["Mrs. Robinson", "Cecilia & <me> \"🎵\""], 2), ("Apple Music playlist", vec!["América"], 0)]);
    let t = all[1].1[0].track.as_ref().unwrap();
    assert_eq!((&*t.id, &*t.artist, t.secs, t.service), ("apple:p000000000000ab02", "Simon & Garfunkel", 185, Service::Apple));
    // Without a lasting number the name gives one, the same each time.
    let bare = tracks.replace("Persistent ID", "Other ID");
    let again = || read(file(&bare, &lists).as_bytes(), MAX_LIBRARY).unwrap()[1].1[0].track.clone().unwrap().id;
    assert!(again() == again() && valid_id(&again()), "{}", again());
}

#[test]
fn broken_and_hostile_library_files_are_refused() {
    let good = file(&entry(1, "A", ""), &group("L", "", &[1]));
    let why = |s: &str| read(s.as_bytes(), MAX_LIBRARY).err().unwrap_or_else(|| panic!("read: {}", first_chars(s, 300)));
    for s in ["", "x", "<html><body></body></html>", "<?xml version=\"1.0\"?><svg/>", "{\"a\":1}", &format!("{HEAD}<key>a</key><true/></dict></plist>")] {
        assert_eq!(why(s), NO_LIBRARY, "{s}");
    }
    // Cut off anywhere after the start, it is never half an import.
    let body = HEAD.len() + 1;
    for n in (body..good.trim_end().len()).step_by(7) {
        assert!([DAMAGED, NO_LIBRARY].contains(&why(&good[..n]).as_str()), "{n}");
    }
    assert_eq!(why(&good.replacen("</integer>", "</string>", 2)), DAMAGED);
    assert_eq!(why(&good.replacen("</dict>", "</array>", 1)), DAMAGED);
    assert_eq!(why(&file(&entry(1, "A", ""), "")), NO_LISTS);
    assert!(why(&file(&entry(1, "&#xFFFFFFFFF;", ""), "")).contains("damaged"));
    // Entities of its own: a billion laughs, and a file of this PC.
    let evil = |d: &str, name: &str| good.replacen("PropertyList-1.0.dtd\">", &format!("PropertyList-1.0.dtd\" [{d}]>"), 1).replacen("<string>A<", &format!("<string>{name}<"), 1);
    assert_eq!(why(&evil("<!ENTITY a \"ha\"><!ENTITY b \"&a;&a;&a;\">", "&b;")), NO_LIBRARY);
    assert_eq!(why(&evil("<!ENTITY a SYSTEM \"file:///C:/Windows/win.ini\">", "&a;")), NO_LIBRARY);
    assert_eq!(why(&good.replacen("<string>A<", "<string>&a;<", 1)), NO_LIBRARY);
    assert_eq!(why(&good.replacen("<string>A<", "<string><![CDATA[x]]><", 1)), DAMAGED);
    // Deep, long and endless.
    let now = Instant::now();
    assert_eq!(why(&format!("{HEAD}<key>a</key>{}", "<array>".repeat(1 << 18))), NO_LIBRARY);
    assert_eq!(why(&format!("{HEAD}<{}", "a".repeat(1 << 20))), NO_LIBRARY);
    assert_eq!(read(good.as_bytes(), 300).unwrap_err(), TOO_BIG);
    let endless = HEAD.as_bytes().chain(&b"<key>Tracks</key><dict><key>1</key><dict><key>Name</key><string>"[..]).chain(std::io::repeat(b'a'));
    assert_eq!(library_of(endless, 8 << 20, &GO, &mut |_, _, _| ()).unwrap_err(), TOO_BIG);
    assert_eq!(library_of(HEAD.as_bytes().chain(std::io::repeat(b' ')), MAX_LIBRARY, &AtomicBool::new(true), &mut |_, _, _| ()).unwrap_err(), "Stopped.");
    assert!(now.elapsed().as_secs() < 20, "{:?}", now.elapsed());
    // Steering signs are gone, and a text that isn't UTF-8 is still a text.
    let odd = read(&[good.replacen("<string>A<", "<string>\x1b[2J&#7;B<", 1).into_bytes()].concat(), MAX_LIBRARY).unwrap();
    assert_eq!(odd.last().unwrap().1[0].title, "[2JB");
    let bytes: Vec<u8> = good.replacen("<string>A<", "<string>A~<", 1).bytes().map(|b| if b == b'~' { 0xff } else { b }).collect();
    assert_eq!(read(&bytes, MAX_LIBRARY).unwrap().last().unwrap().1[0].title, "A\u{fffd}");
}

#[test]
fn a_huge_library_keeps_within_its_limits() {
    let tracks: String = (1..=7000).map(|n| entry(n, &format!("Song {n}"), "<key>Loved</key><true/>")).collect();
    let all: Vec<u32> = (1..=7000).collect();
    let v = read(file(&tracks, &group("All", "", &all)).as_bytes(), MAX_LIBRARY).unwrap();
    assert!(v.iter().all(|(_, s, left)| (s.len(), *left) == (MAX_SONGS, 7000 - MAX_SONGS)), "{:?}", v.iter().map(|l| (l.1.len(), l.2)).collect::<Vec<_>>());
}

/// A made-up library of so many bytes, written while it is read. Every song is in the first list, and every tenth in one of 200 others.
struct Big {
    now: std::io::Cursor<Vec<u8>>,
    n: u32,
    songs: u32,
    lists: u32,
}

impl Read for Big {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        if self.now.position() as usize == self.now.get_ref().len() {
            let n = self.n;
            self.n += 1;
            let text = match n {
                0 => format!("{HEAD}<key>Tracks</key>\n<dict>\n"),
                n if n <= self.songs => entry(n, &format!("A song with an ordinary name, number {n}"), &format!("<key>Album</key><string>An album {}</string><key>Genre</key><string>Rock</string><key>Kind</key><string>Apple Music AAC audio file</string><key>Size</key><integer>9182736</integer><key>Bit Rate</key><integer>256</integer><key>Sample Rate</key><integer>44100</integer><key>Play Count</key><integer>12</integer><key>Play Date UTC</key><date>2024-05-05T10:10:10Z</date><key>Artwork Count</key><integer>1</integer><key>Track Type</key><string>Remote</string><key>Sort Name</key><string>song with an ordinary name, number {n}</string><key>Location</key><string>file://localhost/C:/Users/somebody/Music/iTunes/iTunes%20Media/Music/Band/Album/{n}.m4a</string>\n{}", n / 12, if n % 20 == 0 { "<key>Loved</key><true/>\n" } else { "" })),
                n if n == self.songs + 1 => "</dict>\n<key>Playlists</key>\n<array>\n".into(),
                n if n <= self.songs + 1 + self.lists => {
                    let i = n - self.songs - 2;
                    let all: Vec<u32> = if i == 0 { (1..=self.songs).collect() } else { (1..=self.songs).skip(i as usize).step_by(self.songs as usize / 500).collect() };
                    group(&format!("List {i}"), if i == 0 { "<key>Master</key><true/>\n" } else { "" }, &all)
                }
                n if n == self.songs + 2 + self.lists => "</array>\n</dict>\n</plist>\n".into(),
                _ => return Ok(0),
            };
            self.now = std::io::Cursor::new(text.into_bytes());
        }
        self.now.read(b)
    }
}

/// Time and memory of a large library, from the file to the finished playlists: cargo test -- --ignored live_library_size --nocapture
#[test]
#[ignore]
fn live_library_size() {
    let dir = std::env::temp_dir().join(format!("tp-apple-big-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Library.xml");
    for songs in [44_000, 132_000] {
        std::io::copy(&mut Big { now: Default::default(), n: 0, songs, lists: 200 }, &mut std::fs::File::create(&p).unwrap()).unwrap();
        let before = win::memory_mb();
        let done = Arc::new(AtomicBool::new(false));
        let (d, top) = (done.clone(), Arc::new(AtomicUsize::new(0)));
        let t2 = top.clone();
        let t = std::thread::spawn(move || {
            while !d.load(Relaxed) {
                t2.fetch_max(win::memory_mb() as usize, Relaxed);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let now = Instant::now();
        let other = |_: &Path| -> Result<playlist::Import, String> { Err("no".into()) };
        let f = bring::read_all(std::slice::from_ref(&p), &GO, &other).unwrap();
        let read = now.elapsed();
        let (lists, n) = (f.lists.len(), f.lists.iter().map(|l| l.songs.len()).sum::<usize>());
        let ask = bring::Ask { stop: &GO, tell: &|_| (), title: &|_| Err(String::new()), search: &|_| Err(String::new()), rest: Duration::ZERO };
        let b = bring::find(f, false, &ask).unwrap();
        let mut own = playlist::Playlists::default();
        bring::keep(&mut own, b);
        done.store(true, Relaxed);
        t.join().unwrap();
        println!("{} MB, {songs} songs in the library: read in {read:?}, all in {:?}; {lists} lists with {n} songs; memory {before} MB before, {} MB at most, {} MB after", std::fs::metadata(&p).unwrap().len() >> 20, now.elapsed(), top.load(Relaxed), win::memory_mb());
    }
    let _ = std::fs::remove_dir_all(dir);
}

// ---- signing in, with a made-up Apple ----

const USER: &str = "AbC0123456789+/=user.token_for-tests==";

fn developer(exp: u64) -> String {
    format!("{}.{}.{}", base64(b"{\"alg\":\"ES256\"}"), base64(format!("{{\"iss\":\"T\",\"exp\":{exp}}}").as_bytes()), base64(b"made up"))
}

/// A sign-in on any free port; `browser` is what happens when its page opens.
fn place(api: &str, browser: impl Fn(&str) + Send + Sync + 'static) -> Place {
    static N: AtomicUsize = AtomicUsize::new(0);
    let file = std::env::temp_dir().join(format!("tp-apple-{}-{}.login", std::process::id(), N.fetch_add(1, Relaxed)));
    let _ = std::fs::remove_file(&file);
    let browser = Arc::new(browser);
    Place { ours: developer(9_999_999_999), api: api.into(), file, port: 0, wait: Duration::from_secs(20), open: Arc::new(move |u: &str| {
        let (u, b) = (u.to_string(), browser.clone());
        std::thread::spawn(move || b(&u));
    }) }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// Send exactly this, and read the answer.
fn send(host: &str, text: &str) -> String {
    let mut s = TcpStream::connect(host).unwrap();
    s.write_all(text.as_bytes()).unwrap();
    let mut a = String::new();
    let _ = s.read_to_string(&mut a);
    a
}

fn post(host: &str, origin: &str, body: &str) -> String {
    send(host, &format!("POST /apple/answer HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
}

/// Opens the page as a browser does. Returns where it is, all of it, and the state in it.
fn open_page(url: &str) -> (String, String, String) {
    let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let page = send(host, &format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n"));
    let state = page.split_once("state = \"").map_or("", |r| r.1.split('"').next().unwrap()).to_string();
    (host.into(), page, state)
}

#[test]
fn a_sign_in_brings_back_only_the_users_token() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let all = seen.clone();
    let p = place("", move |u| {
        let (host, page, state) = open_page(u);
        let done = post(&host, &format!("http://{host}"), &format!("{{\"state\":\"{state}\",\"token\":\"{USER}\"}}"));
        *all.lock().unwrap() = vec![u.into(), page, state, done];
    });
    p.sign_in(&GO).unwrap();
    assert_eq!(p.kept().as_deref(), Some(USER));
    assert!(!std::fs::read(&p.file).unwrap().windows(8).any(|w| USER.as_bytes().windows(8).any(|u| u == w)), "kept in the open");
    for _ in 0..100 {
        if seen.lock().unwrap().len() == 4 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let v = seen.lock().unwrap();
    let (url, page, state, done) = (&v[0], &v[1], &v[2], &v[3]);
    assert!(state.len() >= 40 && !url.contains(state.as_str()) && !url.contains(USER) && !url.contains(&p.ours));
    assert!(done.starts_with("HTTP/1.1 200") && !done.contains(USER));
    let policy = page.lines().find(|l| l.starts_with("content-security-policy: ")).unwrap();
    let sources = policy.split("script-src ").nth(1).unwrap().split(';').next().unwrap();
    assert!(sources.split(' ').count() == 2 && sources.starts_with("'nonce-") && sources.ends_with(SCRIPT), "{sources}");
    assert!(policy.contains("default-src 'none'") && policy.contains("connect-src 'self' https://api.music.apple.com;") && !policy.contains("unsafe") && !policy.contains('*'));
    for h in ["cache-control: no-store", "x-content-type-options: nosniff", "x-frame-options: DENY", "referrer-policy: origin", "cross-origin-resource-policy: same-origin"] {
        assert!(page.contains(h), "{h}");
    }
    assert!(!["{NONCE}", "{STATE}", "{OURS}", "{SCRIPT}", "{LEFT}"].iter().any(|s| page.contains(s)));
    // The page gives up before TermiPlay does.
    let left: u64 = page.split_once("const until = Date.now() + ").unwrap().1.split(';').next().unwrap().parse().unwrap();
    assert!((15_000..=18_000).contains(&left), "{left}");
    assert!(page.contains("untested"), "the page says that it is untested");
}

#[test]
fn what_does_not_belong_to_this_sign_in_changes_nothing() {
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let all = seen.clone();
    let p = place("", move |u| {
        let (host, _, state) = open_page(u);
        let (here, key) = (format!("http://{host}"), u.rsplit('?').next().unwrap().to_string());
        let body = |s: &str| format!("{{\"state\":\"{s}\",\"token\":\"{USER}\"}}");
        let good = body(&state);
        let n = good.len();
        let tries = [
            ("wrong state", post(&host, &here, &body("x"))),
            ("the key for the state", post(&host, &here, &body(&key))),
            ("no state", post(&host, &here, &format!("{{\"token\":\"{USER}\"}}"))),
            ("other origin", post(&host, "https://evil.example", &good)),
            ("other port", post(&host, "http://127.0.0.1:1", &good)),
            ("no origin", send(&host, &format!("POST /apple/answer HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {n}\r\n\r\n{good}"))),
            ("other host", send(&host, &format!("POST /apple/answer HTTP/1.1\r\nHost: evil.example\r\nOrigin: {here}\r\nContent-Type: application/json\r\nContent-Length: {n}\r\n\r\n{good}"))),
            ("a form", send(&host, &format!("POST /apple/answer HTTP/1.1\r\nHost: {host}\r\nOrigin: {here}\r\nContent-Type: text/plain\r\nContent-Length: {n}\r\n\r\n{good}"))),
            ("other method", send(&host, &format!("PUT /apple/answer HTTP/1.1\r\nHost: {host}\r\nOrigin: {here}\r\nContent-Type: application/json\r\nContent-Length: {n}\r\n\r\n{good}"))),
            ("other path", send(&host, &format!("POST /apple HTTP/1.1\r\nHost: {host}\r\nOrigin: {here}\r\nContent-Type: application/json\r\nContent-Length: {n}\r\n\r\n{good}"))),
            ("token in the address", send(&host, &format!("GET /apple/answer?state={state}&token=AbC0123456789AbC0123456789 HTTP/1.1\r\nHost: {host}\r\n\r\n"))),
            ("page without the key", send(&host, &format!("GET /apple HTTP/1.1\r\nHost: {host}\r\n\r\n"))),
            ("page for another name", send(&host, &format!("GET /apple?{key} HTTP/1.1\r\nHost: evil.example\r\n\r\n"))),
            ("far too long", send(&host, &format!("POST /apple/answer HTTP/1.1\r\nHost: {host}\r\nOrigin: {here}\r\nContent-Type: application/json\r\nContent-Length: 99999999\r\n\r\n{good}"))),
            ("no request", send(&host, "\r\n\r\n")),
        ];
        *all.lock().unwrap() = tries.into_iter().map(|(n, a)| (n.to_string(), a)).collect();
        // A real refusal ends it, so nothing before did.
        post(&host, &here, &format!("{{\"state\":\"{state}\",\"error\":\"refused\"}}"));
    });
    assert_eq!(p.sign_in(&GO).unwrap_err(), REFUSED);
    assert!(p.kept().is_none());
    for (name, a) in seen.lock().unwrap().iter() {
        assert!(!a.contains(" 200 OK") && !a.contains("state = ") && !a.contains(USER), "{name}: {a}");
    }
    assert_eq!(seen.lock().unwrap().len(), 15);
}

#[test]
fn a_sign_in_that_fails_says_why_without_the_token() {
    let with = |error: &'static str| place("", move |u| {
        let (host, _, state) = open_page(u);
        post(&host, &format!("http://{host}"), &format!("{{\"state\":\"{state}\",{error}}}"));
    });
    for (e, why) in [("\"error\":\"refused\"", REFUSED), ("\"error\":\"script\"", NO_SCRIPT), ("\"error\":\"start\"", NO_START), ("\"error\":\"leaving\"", NO_START), ("\"token\":\"bad \\r\\nx: y token that is long\"", NO_START), ("\"token\":\"short\"", NO_START), ("\"token\":7", NO_START)] {
        let p = with(e);
        assert_eq!(p.sign_in(&GO).unwrap_err(), why, "{e}");
        assert!(p.kept().is_none());
    }
    // The page was closed. It had no time to ask who listens, so it doesn't send the state.
    let p = place("", |u| {
        let (host, _, state) = open_page(u);
        assert!(post(&host, &format!("http://{host}"), "{\"leaving\":\"x\"}").contains(" 403 "));
        post(&host, &format!("http://{host}"), &format!("{{\"leaving\":\"{}\"}}", proof(&state, "leaving")));
    });
    assert_eq!(p.sign_in(&GO).unwrap_err(), CLOSED);
    // Nobody finishes it, and TermiPlay stops it.
    let mut p = place("", |_| ());
    p.wait = Duration::from_millis(200);
    assert_eq!(p.sign_in(&GO).unwrap_err(), LATE);
    assert_eq!(p.sign_in(&AtomicBool::new(true)).unwrap_err(), STOPPED);
}

/// The page only hands something over to who knows the state, and nobody else can use that question.
#[test]
fn termiplay_proves_itself_to_the_page() {
    // From RFC 4231, and a key longer than a block.
    let hex = |s: &str| unbase64(s).unwrap().iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hex(&proof("Jefe", "what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    assert_eq!(hex(&proof(&"k".repeat(65), "x")).len(), 64);
    let seen: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
    let all = seen.clone();
    let p = place("", move |u| {
        let (host, _, state) = open_page(u);
        let here = format!("http://{host}");
        let n = "0123456789-abcdefghi_";
        let ask = |path: &str, method: &str, h: &str, origin: &str, kind: &str, body: &str| send(&host, &format!("{method} {path} HTTP/1.1\r\nHost: {h}\r\n{origin}Content-Type: {kind}\r\nContent-Length: {}\r\n\r\n{body}", body.len()));
        let (body, from, json) = (format!("{{\"n\":\"{n}\"}}"), format!("Origin: {here}\r\n"), "application/json");
        let hello = "/apple/hello";
        let v = vec![
            ("right", ask(hello, "POST", &host, &from, json, &body)),
            ("other site", ask(hello, "POST", &host, "Origin: https://evil.example\r\n", json, &body)),
            ("no origin", ask(hello, "POST", &host, "", json, &body)),
            ("other host", ask(hello, "POST", "evil.example", &from, json, &body)),
            ("a form", ask(hello, "POST", &host, &from, "text/plain", &body)),
            ("other method", ask(hello, "GET", &host, &from, json, &body)),
            ("before asking", ask(hello, "OPTIONS", &host, "Origin: https://evil.example\r\n", json, "")),
            ("short", ask(hello, "POST", &host, &from, json, "{\"n\":\"1\"}")),
            ("odd", ask(hello, "POST", &host, &from, json, "{\"n\":\"leaving leaving leaving\"}")),
            ("nothing", ask(hello, "POST", &host, &from, json, "{}")),
        ];
        let want = proof(&state, &format!("hello:{n}"));
        *all.lock().unwrap() = v.into_iter().map(|(k, a)| (k.to_string(), a, want.clone())).collect();
        post(&host, &here, &format!("{{\"state\":\"{state}\",\"error\":\"refused\"}}"));
    });
    assert_eq!(p.sign_in(&GO).unwrap_err(), REFUSED);
    let v = seen.lock().unwrap();
    assert_eq!(v.len(), 10);
    for (name, a, want) in v.iter() {
        assert_eq!(a.contains(" 200 OK") && a.ends_with(want.as_str()), name == "right", "{name}: {a}");
        assert!(!a.to_lowercase().contains("access-control"), "{name}");
    }
}

#[test]
fn a_login_that_is_in_use_is_deleted_a_moment_later_or_it_is_said() {
    use std::os::windows::fs::OpenOptionsExt;
    let p = place("", |_| ());
    assert!(delete(&p.file).is_ok(), "nothing there");
    p.keep(USER).unwrap();
    let hold = || std::fs::OpenOptions::new().read(true).share_mode(1).open(&p.file).unwrap();
    let held = hold();
    assert!(delete(&p.file).unwrap_err().contains("couldn't be deleted") && p.file.exists());
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        drop(held);
    });
    assert!(delete(&p.file).is_ok() && !p.file.exists());
    t.join().unwrap();
}

#[test]
fn a_private_key_is_no_token() {
    for t in ["", ".", "..", "a.b", "a..c", ".b.c", "a.b.", "a.b.c.d", "a.b.c ", "a.b.c\n", "a.b.c=", "a.b+.c", "ä.b.c", "MIGTAgEAMBMGByqGSM49AgEGCCqGSM49", concat!("-----BEGIN ", "PRIVATE ", "KEY-----\nMIGT\n-----END ", "PRIVATE ", "KEY-----"), &"a".repeat(1998), &format!("a.b.{}", "c".repeat(1997))] {
        assert!(!token_form(t), "{}", first_chars(t, 40));
    }
    assert!(token_form("a-_.B9.c") && token_form(&format!("a.b.{}", "c".repeat(1996))) && token_form(&developer(1)));
}

#[test]
fn only_a_real_developer_token_counts() {
    assert_eq!(good_until(&developer(1234)), Some(1234));
    for t in ["", "a.b", "a.b.c", concat!("-----BEGIN ", "PRIVATE ", "KEY-----"), "a.b.c.d", &format!("{}\"x", developer(1)), &developer(1).replace('.', " ")] {
        assert_eq!(good_until(t), None, "{t}");
    }
    assert_eq!(unbase64(&base64(b"any bytes\xff\x00")).unwrap(), b"any bytes\xff\x00");
    // Builds without one show nothing of it.
    if option_env!("TERMI_PLAY_APPLE_TOKEN").is_none() {
        assert!(!ready() && !remembered() && load("apple:me/loved").is_err());
    }
}

// ---- the user's library ----

fn library_song(n: usize) -> String {
    format!(r#"{{"id":"i.s{n}","type":"library-songs","attributes":{{"name":"Song {n}","artistName":"Band","durationInMillis":200400,"playParams":{{"id":"i.s{n}","kind":"song"{}}}}}}}"#, if n % 2 == 0 { format!(",\"catalogId\":\"{}\"", 9000 + n) } else { String::new() })
}

/// 250 songs in the library, and a playlist with all of them, a hundred to a page.
fn apple(r: &Request) -> (u16, String, String) {
    let ok = |s: String| (200, String::new(), s);
    if r.head("music-user-token") != Some(USER) || !r.head("authorization").is_some_and(|a| a.starts_with("Bearer ")) {
        return (403, String::new(), "{\"errors\":[]}".into());
    }
    let (path, query) = r.path.split_once('?').unwrap_or((&r.path, ""));
    let from: usize = query.split('&').find_map(|q| q.strip_prefix("offset=")).map_or(0, |n| n.parse().unwrap());
    let page = || {
        assert!(query.contains("limit=100"), "{query}");
        let next = if from + 100 < 250 { format!("\"next\":\"{path}?offset={}\",", from + 100) } else { String::new() };
        ok(format!("{{{next}\"data\":[{}]}}", (from..(from + 100).min(250)).map(library_song).collect::<Vec<_>>().join(",")))
    };
    match path {
        "/v1/me/library/playlists" => ok(r#"{"data":[{"id":"p.long","attributes":{"name":"Long\u0007 one"}},{"id":"../x","attributes":{"name":"Bad"}},{"id":"p.none","attributes":{"name":"Empty"}},{"id":"p.x"}]}"#.into()),
        "/v1/me/library/playlists/p.long/tracks" | "/v1/me/library/songs" => page(),
        "/v1/me/library/playlists/p.away/tracks" => ok(r#"{"data":[],"next":"https://evil.example/v1/me/x"}"#.into()),
        "/v1/me/library/playlists/p.round/tracks" => ok(format!(r#"{{"data":[],"next":"{}"}}"#, r.path)),
        "/v1/me/ratings/library-songs" => ok(format!("{{\"data\":[{}]}}", query.strip_prefix("ids=").unwrap().split(',').filter(|i| i.ends_with('7')).map(|i| format!("{{\"id\":\"{i}\",\"attributes\":{{\"value\":{}}}}}", if i.ends_with("77") { -1 } else { 1 })).collect::<Vec<_>>().join(","))),
        _ => (404, String::new(), "{\"errors\":[]}".into()),
    }
}

#[test]
fn a_long_library_comes_in_pages() {
    let (at, seen) = server(apple);
    let p = place(&at, |_| ());
    assert!(p.shelves().unwrap_err().contains("Sign in"));
    assert!(seen.lock().unwrap().is_empty(), "nothing is asked without a login");
    p.keep(USER).unwrap();
    let names: Vec<String> = p.shelves().unwrap().into_iter().map(|(id, n)| format!("{} {n}", id.key())).collect();
    assert_eq!(names, ["apple:me/loved Loved songs", "apple:me/p.long Long  one", "apple:me/p.none Empty"]);
    let (l, note) = p.list("p.long").unwrap();
    assert_eq!((l.tracks.len(), note), (250, None));
    assert_eq!((&*l.tracks[0].id, &*l.tracks[1].id, l.tracks[249].secs), ("apple:9000", "apple:i.s1", 200));
    let (l, _) = p.list("loved").unwrap();
    assert_eq!(l.tracks.len(), 23, "every song that ends in 7, without the two that are disliked");
    assert_eq!(p.list("p.none").unwrap().0.tracks.len(), 0);
    for bad in ["p.away", "p.round", "../../secrets", ""] {
        assert!(p.list(bad).is_err(), "{bad}");
    }
    assert!(seen.lock().unwrap().iter().all(|r| r.method == "GET" && !r.path.contains(USER)));
}

#[test]
fn an_ended_login_is_forgotten_and_a_refused_program_keeps_it() {
    let (at, _) = server(|r| match r.path.as_str() {
        p if p.contains("playlists?") => (401, String::new(), String::new()),
        p if p.contains("/songs") => (429, String::new(), String::new()),
        p if p.contains("p.move") => (302, "location: http://127.0.0.1:1/x\r\n".into(), String::new()),
        _ => (403, String::new(), String::new()),
    });
    let p = place(&at, |_| ());
    p.keep(USER).unwrap();
    assert!(p.shelves().unwrap_err().contains("update") && p.kept().is_some());
    assert!(p.list("loved").unwrap_err() == BUSY && p.kept().is_some());
    assert!(p.list("p.move").unwrap_err().contains("answer 302") && p.kept().is_some(), "a token follows nobody");
    assert!(p.list("p.old").unwrap_err() == ENDED && p.kept().is_none());
}
