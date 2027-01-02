//! Spotify, through librespot. Signing in happens once in the browser; afterwards a login for this PC only
//! is kept in Windows Credential Manager. Needs Premium: Spotify doesn't stream to other programs without it.
use crate::explore::{Item, Shelf};
use crate::audio::Feed;
use crate::model::{List, Service, Track};
use crate::ui::app::ListId;
use crate::{Msg, net, win};
use librespot_core::authentication::Credentials;
use librespot_core::{Session, SessionConfig, SpotifyUri};
use librespot_playback::audio_backend::{Sink, SinkResult};
use librespot_playback::config::{Bitrate, PlayerConfig};
use librespot_playback::convert::Converter;
use librespot_playback::decoder::AudioPacket;
use librespot_playback::mixer::NoOpVolume;
use librespot_playback::player::{LoadFailure, Player, PlayerEvent};
use librespot_protocol::extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery};
use librespot_protocol::extension_kind::ExtensionKind;
use librespot_protocol::{metadata, playlist4_external::SelectedListContent};
use protobuf::{EnumOrUnknown, Message};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;

const SECRET: &str = if cfg!(test) { "test-spotify" } else { "spotify" };
const PORT: u16 = 8898;
const LIKED: &str = "liked";
/// Songs asked about at once.
const BATCH: usize = 200;
const MAX_LIST: usize = 5000;

fn runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_stack_size(1 << 20).enable_all().build().expect("could not start the network thread"))
}

// ---- signing in ----

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut o = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..=c.len()).for_each(|i| o.push(A[(n >> (18 - 6 * i) & 63) as usize] as char));
    }
    o
}

fn random() -> Result<String, String> {
    let mut b = [0u8; 48];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(base64(&b))
}

/// The code in the browser's answer, if the answer belongs to this sign-in.
fn code_in(line: &str, state: &str) -> Option<Result<String, String>> {
    let query = line.strip_prefix("GET /login?")?.split(' ').next()?;
    let value = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)?.strip_prefix('='));
    if value("state") != Some(state) {
        return None;
    }
    match value("code") {
        Some(c) if c.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~%".contains(&b)) => Some(Ok(c.into())),
        _ => Some(Err("Spotify sign-in was cancelled.".into())),
    }
}

/// Open the browser, wait for Spotify's answer, and trade it for an access token.
fn browser(stop: &AtomicBool) -> Result<String, String> {
    let l = TcpListener::bind(("127.0.0.1", PORT)).map_err(|_| "Another sign-in is still open. Finish it in the browser, or wait a minute.")?;
    l.set_nonblocking(true).map_err(|e| e.to_string())?;
    let (secret, state) = (random()?, random()?);
    let id = SessionConfig::default().client_id;
    let back = format!("http%3A%2F%2F127.0.0.1%3A{PORT}%2Flogin");
    win::open_page(&format!("https://accounts.spotify.com/authorize?client_id={id}&response_type=code&redirect_uri={back}&code_challenge_method=S256&code_challenge={}&state={state}&scope=streaming%20user-read-private%20user-library-read%20playlist-read-private%20playlist-read-collaborative", base64(&Sha256::digest(&secret))));
    let end = Instant::now() + Duration::from_secs(180);
    let code = loop {
        if stop.load(SeqCst) || Instant::now() > end {
            return Err("Spotify sign-in wasn't finished.".into());
        }
        let Ok((mut s, _)) = l.accept() else {
            std::thread::sleep(Duration::from_millis(80));
            continue;
        };
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
        let mut line = String::new();
        let _ = BufReader::new((&mut s).take(8192)).read_line(&mut line);
        let got = code_in(&line, &state);
        let (head, say) = match &got {
            Some(Ok(_)) => ("200 OK", "You're signed in. Go back to TermiPlay; this page can be closed."),
            Some(Err(_)) => ("200 OK", "Sign-in was cancelled. This page can be closed."),
            None => ("404 Not Found", ""),
        };
        let _ = write!(s, "HTTP/1.1 {head}\r\ncontent-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{say}", say.len());
        if let Some(g) = got {
            break g?;
        }
    };
    let form = format!("grant_type=authorization_code&client_id={id}&code={code}&redirect_uri={back}&code_verifier={secret}");
    let mut r = net::agent().post("https://accounts.spotify.com/api/token").header("content-type", "application/x-www-form-urlencoded").send(&form).map_err(|e| net::plain(&e))?;
    let v: serde_json::Value = r.body_mut().read_json().map_err(|_| "Spotify sent something unexpected.")?;
    v["access_token"].as_str().map(String::from).ok_or_else(|| "Spotify didn't accept the sign-in.".into())
}

/// The same for this PC every time, so Spotify sees one device.
fn device_id() -> String {
    let pc = std::env::var("COMPUTERNAME").unwrap_or_default();
    sha1::Sha1::digest(format!("termi-play {pc}")).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn remembered() -> bool {
    win::read_secret(SECRET).is_some()
}

pub fn forget() {
    crate::store::drop_login(|| win::forget_secret(SECRET));
}

fn keep_it(login: &[u8], stop: &AtomicBool) -> Result<(), String> {
    crate::store::keep_login(stop, || win::save_secret(SECRET, login))
}

/// Connect with the kept login, or through the browser when there is none.
/// Returns the session and the user's name.
pub fn connect(stop: &AtomicBool) -> Result<(Session, String), String> {
    let kept: Option<Credentials> = win::read_secret(SECRET).and_then(|b| serde_json::from_slice(&b).ok());
    let known = kept.is_some();
    let login = match kept {
        Some(c) => c,
        None => Credentials::with_access_token(browser(stop)?),
    };
    let session = runtime().block_on(async {
        let s = Session::new(SessionConfig { device_id: device_id(), ..SessionConfig::default() }, None);
        let r = tokio::time::timeout(Duration::from_secs(25), s.connect(login, false)).await;
        match r {
            Ok(Ok(())) => Ok(s),
            Ok(Err(e)) if known && format!("{e}").to_lowercase().contains("credential") => {
                forget();
                Err("Spotify no longer accepts the saved login. Sign in again.".to_string())
            }
            Ok(Err(e)) => {
                crate::store::log(&format!("spotify connection: {:?}", e.kind));
                Err("Spotify couldn't be reached.".to_string())
            }
            Err(_) => Err("Spotify took too long to answer.".to_string()),
        }
    })?;
    // What kind of account it is arrives a moment after connecting.
    let end = Instant::now() + Duration::from_secs(6);
    let kind = loop {
        match session.get_user_attribute("type") {
            Some(k) => break Some(k),
            None if Instant::now() > end => break None,
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    if kind.as_deref().is_some_and(|k| k != "premium") {
        session.shutdown();
        forget();
        return Err("This is a free account. Spotify only lets Premium accounts play in other programs.".into());
    }
    let user = session.username();
    let keep = Credentials { username: Some(user.clone()), auth_type: librespot_protocol::authentication::AuthenticationType::AUTHENTICATION_STORED_SPOTIFY_CREDENTIALS, auth_data: session.auth_data() };
    keep_it(&serde_json::to_vec(&keep).map_err(|e| e.to_string())?, stop).inspect_err(|_| session.shutdown())?;
    let name = session.get_user_attribute("name").filter(|n| !n.is_empty()).unwrap_or(user);
    Ok((session, name))
}

// ---- lists and search ----

fn picture(a: &metadata::Album) -> Option<Arc<str>> {
    let all = || a.cover_group.image.iter().chain(&a.cover);
    let i = all().find(|i| (100..=400).contains(&i.width())).or_else(|| all().next())?;
    let id: String = i.file_id().iter().map(|b| format!("{b:02x}")).collect();
    (!id.is_empty()).then(|| format!("https://i.scdn.co/image/{id}").into())
}

fn track(uri: &str, t: &metadata::Track) -> Track {
    let artists: Vec<&str> = t.artist.iter().map(|a| a.name()).collect();
    Track { service: Service::Spotify, id: uri.into(), title: t.name().into(), artist: artists.join(", ").into(), secs: (t.duration().max(0) as u32 + 500) / 1000, cover: picture(&t.album) }
}

/// Titles, artists and lengths for a list of song addresses, in the same order.
async fn describe(s: &Session, uris: &[String]) -> Result<Vec<Track>, String> {
    let mut o = Vec::with_capacity(uris.len());
    for part in uris.chunks(BATCH) {
        let ask = BatchedEntityRequest {
            entity_request: part.iter().map(|u| EntityRequest { entity_uri: u.clone(), query: vec![ExtensionQuery { extension_kind: EnumOrUnknown::new(ExtensionKind::TRACK_V4), ..Default::default() }], ..Default::default() }).collect(),
            ..Default::default()
        };
        let r = s.spclient().get_extended_metadata(ask).await.map_err(plain)?;
        let mut found = std::collections::HashMap::new();
        for d in r.extended_metadata.iter().flat_map(|m| &m.extension_data) {
            if let Some(t) = d.extension_data.as_ref().and_then(|a| metadata::Track::parse_from_bytes(&a.value).ok()) {
                found.insert(d.entity_uri.as_str(), t);
            }
        }
        o.extend(part.iter().filter_map(|u| found.get(u.as_str()).map(|t| track(u, t))));
    }
    Ok(o)
}

fn plain(e: librespot_core::Error) -> String {
    use librespot_core::error::ErrorKind::*;
    crate::store::log(&format!("spotify request: {:?}", e.kind));
    match e.kind {
        ResourceExhausted => "Spotify is busy with too many requests. Try again in a minute.",
        NotFound => "Spotify doesn't have this.",
        PermissionDenied | Unauthenticated => "Spotify didn't allow this.",
        _ => "Spotify couldn't be reached.",
    }
    .into()
}

pub fn shelves(s: &Session) -> Result<Vec<(ListId, String)>, String> {
    let b = runtime().block_on(s.spclient().get_rootlist(0, Some(500))).map_err(plain)?;
    let l = SelectedListContent::parse_from_bytes(&b).map_err(|_| "Spotify sent something unexpected.")?;
    let mut o = vec![(ListId::Spotify(LIKED.into()), "Liked songs".to_string())];
    for (i, m) in l.contents.items.iter().zip(&l.contents.meta_items) {
        let name = m.attributes.name();
        if i.uri().contains(":playlist:") && !name.is_empty() {
            o.push((ListId::Spotify(i.uri().into()), name.into()));
        }
    }
    Ok(o)
}

pub fn list(s: &Session, id: &str) -> Result<List, String> {
    runtime().block_on(async {
        let (mut uris, mut name) = (Vec::new(), "Liked songs".to_string());
        if id == LIKED {
            let (mut page, mut songs) = (String::new(), Vec::new());
            loop {
                let r = s.spclient().get_collection_page("collection", &page, 300).await.map_err(plain)?;
                songs.extend(r.items.iter().filter(|i| !i.is_removed && i.uri.starts_with("spotify:track:")).map(|i| (i.added_at, i.uri.clone())));
                page = r.next_page_token;
                if page.is_empty() || songs.len() >= MAX_LIST {
                    break;
                }
            }
            songs.sort_by_key(|s| std::cmp::Reverse(s.0));
            uris.extend(songs.into_iter().map(|s| s.1));
        } else if id.starts_with("spotify:album:") {
            name = "Spotify album".into();
            let c = s.spclient().get_context(id).await.map_err(plain)?;
            uris.extend(c.pages.iter().flat_map(|p| &p.tracks).map(|t| t.uri().to_string()).filter(|u| u.starts_with("spotify:track:")));
        } else {
            let Ok(SpotifyUri::Playlist { id, .. }) = SpotifyUri::from_uri(id) else { return Err("This isn't a Spotify playlist.".into()) };
            let b = s.spclient().get_playlist(&id).await.map_err(plain)?;
            let l = SelectedListContent::parse_from_bytes(&b).map_err(|_| "Spotify sent something unexpected.")?;
            name = l.attributes.name().into();
            uris.extend(l.contents.items.iter().map(|i| i.uri().to_string()).filter(|u| u.starts_with("spotify:track:")));
        }
        uris.truncate(MAX_LIST);
        Ok(List { from: String::new(), name, tracks: describe(s, &uris).await? })
    })
}

/// A page like Spotify's own home: what was liked last, and a mix for each of these songs.
/// What doesn't arrive is left out, unless nothing does.
pub fn home(s: &Session, songs: &[Track]) -> Result<Vec<Shelf>, String> {
    const ROWS: usize = 12;
    let mut o = Vec::new();
    let liked = runtime().block_on(async {
        let r = s.spclient().get_collection_page("collection", "", 300).await.map_err(plain)?;
        let mut all: Vec<_> = r.items.iter().filter(|i| !i.is_removed && i.uri.starts_with("spotify:track:")).map(|i| (i.added_at, i.uri.clone())).collect();
        all.sort_by_key(|s| std::cmp::Reverse(s.0));
        describe(s, &all.into_iter().take(ROWS).map(|s| s.1).collect::<Vec<_>>()).await
    });
    let mut failed = None;
    match liked {
        Ok(v) if !v.is_empty() => o.push(Shelf { name: "Liked lately".into(), items: v.into_iter().map(Item::Song).collect() }),
        Ok(_) => {}
        Err(e) => failed = Some(e),
    }
    for t in songs {
        let found = runtime().block_on(async {
            let uri = SpotifyUri::from_uri(&t.id).map_err(|_| String::new())?;
            s.spclient().get_radio_for_track(&uri).await.map_err(plain)
        });
        let Some(mix) = found.ok().and_then(|b| mix(&b)) else { continue };
        if let Ok(mut l) = list(s, &mix) {
            l.tracks.truncate(ROWS);
            if !l.tracks.is_empty() {
                let mut items = vec![Item::List { id: mix, name: "The whole mix".into(), by: String::new(), cover: None }];
                items.extend(l.tracks.into_iter().map(Item::Song));
                o.push(Shelf { name: format!("Because you played {}", t.title), items });
            }
        }
    }
    match failed {
        Some(e) if o.is_empty() => Err(e),
        _ => Ok(o),
    }
}

/// The playlist Spotify made from a song.
fn mix(answer: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(answer).ok()?;
    v["mediaItems"].as_array()?.iter().filter_map(|m| m["uri"].as_str()).find(|u| u.starts_with("spotify:playlist:")).map(String::from)
}

/// What a Spotify address points to, as spotify:track:ID, spotify:album:ID or spotify:playlist:ID.
pub fn address(t: &str) -> Option<String> {
    let t = t.trim();
    let (kind, id) = if let Some(r) = t.strip_prefix("spotify:") {
        r.split_once(':')?
    } else {
        let r = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(t).strip_prefix("open.spotify.com/")?;
        // Shared links may name a language first: /intl-de/track/...
        let r = if r.starts_with("intl-") { r.split_once('/')?.1 } else { r };
        r.split(['?', '#']).next()?.split_once('/')?
    };
    (["track", "album", "playlist"].contains(&kind) && id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| format!("spotify:{kind}:{id}"))
}

/// A song's title from Spotify's public link preview, which needs no account.
pub fn title(uri: &str) -> Result<String, String> {
    let id = uri.strip_prefix("spotify:track:").ok_or("This isn't a Spotify song.")?;
    let b = net::bytes(&format!("https://open.spotify.com/oembed?url=https://open.spotify.com/track/{id}"), 64 << 10)?;
    let v: serde_json::Value = serde_json::from_slice(&b).map_err(|_| "Spotify doesn't have this song.")?;
    v["title"].as_str().filter(|t| !t.is_empty()).map(String::from).ok_or_else(|| "Spotify doesn't have this song.".into())
}

pub fn one(s: &Session, uri: &str) -> Result<Vec<Track>, String> {
    let v = runtime().block_on(describe(s, &[uri.to_string()]))?;
    if v.is_empty() { Err("Spotify doesn't have this song.".into()) } else { Ok(v) }
}

/// Words as they go into an address.
fn escape(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect()
}

pub fn search(s: &Session, words: &str) -> Result<Vec<Track>, String> {
    runtime().block_on(async {
        let c = s.spclient().get_context(&format!("spotify:search:{}", escape(words))).await.map_err(plain)?;
        let mut uris: Vec<String> = Vec::new();
        for t in c.pages.iter().flat_map(|p| &p.tracks) {
            if t.uri().starts_with("spotify:track:") && !uris.iter().any(|u| u == t.uri()) {
                uris.push(t.uri().into());
            }
        }
        uris.truncate(20);
        describe(s, &uris).await
    })
}

// ---- playing ----

#[derive(Default)]
struct Turns {
    /// The turn the sound should carry from the next start or jump on.
    want: AtomicU64,
    /// The turn it carries now.
    now: AtomicU64,
    request: AtomicU64,
    ended: AtomicBool,
    playing: AtomicBool,
}

/// Takes librespot's sound into our own speakers.
struct Pipe {
    feed: Feed,
    turns: Arc<Turns>,
    buf: Vec<f32>,
}

impl Sink for Pipe {
    fn start(&mut self) -> SinkResult<()> {
        self.discard_pending();
        Ok(())
    }
    fn discard_pending(&mut self) {
        self.turns.now.store(self.turns.want.load(SeqCst), SeqCst);
    }
    fn write(&mut self, packet: AudioPacket, _: &mut Converter) -> SinkResult<()> {
        if let Ok(s) = packet.samples() {
            self.buf.clear();
            self.buf.extend(s.iter().map(|v| *v as f32));
            self.feed.push(self.turns.now.load(SeqCst), &self.buf);
        }
        Ok(())
    }
}

pub struct Spotify {
    pub session: Session,
    player: Arc<Player>,
    turns: Arc<Turns>,
    /// Its songs are evened out, and what a new player needs to say otherwise.
    even: bool,
    way: (Feed, Sender<Msg>),
}

impl Spotify {
    pub fn new(session: Session, feed: Feed, tx: Sender<Msg>, even: bool) -> Spotify {
        let (player, turns) = Spotify::player(&session, feed.clone(), tx.clone(), even);
        Spotify { session, player, turns, even, way: (feed, tx) }
    }

    /// Whether it evens out its songs is settled when a player is made.
    fn player(session: &Session, feed: Feed, tx: Sender<Msg>, even: bool) -> (Arc<Player>, Arc<Turns>) {
        let _in = runtime().enter();
        let turns = Arc::new(Turns::default());
        let pipe = Pipe { feed: feed.clone(), turns: turns.clone(), buf: Vec::new() };
        let config = PlayerConfig { bitrate: Bitrate::Bitrate320, normalisation: even, ..PlayerConfig::default() };
        let player = Player::new(config, session.clone(), Box::new(NoOpVolume), move || Box::new(pipe));
        let (mut events, t) = (player.get_player_event_channel(), turns.clone());
        std::thread::spawn(move || {
            while let Some(e) = events.blocking_recv() {
                // News about a song that was left already doesn't matter.
                if e.get_play_request_id().is_none_or(|r| r != t.request.load(SeqCst)) {
                    continue;
                }
                let turn = t.now.load(SeqCst);
                match e {
                    PlayerEvent::Playing { .. } => t.playing.store(true, SeqCst),
                    PlayerEvent::EndOfTrack { .. } => {
                        t.playing.store(false, SeqCst);
                        t.ended.store(true, SeqCst);
                        feed.end(turn);
                    }
                    PlayerEvent::Unavailable { reason, .. } => {
                        t.playing.store(false, SeqCst);
                        let gone = matches!(reason, LoadFailure::Unavailable);
                        let why = if gone { "Spotify doesn't offer this song in your country." } else { "Spotify couldn't send this song." };
                        let _ = tx.send(Msg::Broke(t.want.load(SeqCst), why.into(), gone));
                    }
                    _ => {}
                }
            }
        });
        (player, turns)
    }

    /// From the next song on. To be asked right before one is loaded: what the player was doing ends.
    pub fn even(&mut self, on: bool) {
        if self.even == on {
            return;
        }
        let (player, turns) = Spotify::player(&self.session, self.way.0.clone(), self.way.1.clone(), on);
        self.stop();
        self.even = on;
        self.turns = turns;
        let old = std::mem::replace(&mut self.player, player);
        // It waits for its own thread.
        std::thread::spawn(move || drop(old));
    }

    pub fn load(&self, id: &str, at: f64, turn: u64) {
        let Ok(uri) = SpotifyUri::from_uri(id) else { return };
        self.turns.want.store(turn, SeqCst);
        self.turns.playing.store(false, SeqCst);
        if self.turns.ended.swap(false, SeqCst) {
            // The last song is complete, so what comes next can only be this one.
            self.turns.now.store(turn, SeqCst);
        } else {
            self.player.stop();
        }
        // Held so that news about the new song can't arrive before its number is known.
        let n = self.player.load(uri, true, (at * 1000.0) as u32);
        self.turns.request.store(n, SeqCst);
    }

    pub fn seek(&self, id: &str, at: f64, turn: u64) {
        if self.turns.playing.load(SeqCst) {
            self.turns.want.store(turn, SeqCst);
            self.player.seek((at * 1000.0) as u32);
        } else {
            self.load(id, at, turn);
        }
    }

    pub fn preload(&self, id: &str) {
        if let Ok(uri) = SpotifyUri::from_uri(id) {
            self.player.preload(uri);
        }
    }

    pub fn stop(&self) {
        self.turns.playing.store(false, SeqCst);
        self.turns.ended.store(false, SeqCst);
        self.player.stop();
    }

    pub fn dead(&self) -> bool {
        self.session.is_invalid() || self.player.is_invalid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_is_not_kept_after_signing_out() {
        let _one = crate::store::KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let stop = AtomicBool::new(false);
        keep_it(b"a", &stop).unwrap();
        assert!(remembered());
        stop.store(true, SeqCst);
        forget();
        assert!(keep_it(b"a", &stop).is_err() && !remembered());
    }

    #[test]
    fn a_mix_is_found_in_the_answer() {
        assert_eq!(mix(br#"{"total":1,"mediaItems":[{"uri":"spotify:playlist:37i9dQZF1E8abc"}]}"#).as_deref(), Some("spotify:playlist:37i9dQZF1E8abc"));
        assert_eq!(mix(br#"{"mediaItems":[{"uri":"spotify:station:x"}]}"#), None);
        assert_eq!(mix(b"busy"), None);
    }

    #[test]
    fn base64_and_escape() {
        assert_eq!((base64(b"a"), base64(b"ab"), base64(b"abc"), base64(&[255, 239])), ("YQ".into(), "YWI".into(), "YWJj".into(), "_-8".into()));
        assert_eq!(escape("come as: é/"), "come+as%3A+%C3%A9%2F");
    }

    #[test]
    fn only_this_sign_in_is_accepted() {
        assert_eq!(code_in("GET /login?code=AQ-1_x&state=good HTTP/1.1", "good"), Some(Ok("AQ-1_x".into())));
        assert!(code_in("GET /login?code=AQ&state=bad HTTP/1.1", "good").is_none());
        assert!(code_in("GET /favicon.ico HTTP/1.1", "good").is_none());
        assert!(code_in("GET /login?error=access_denied&state=good HTTP/1.1", "good").unwrap().is_err());
        assert!(code_in("GET /login?code=a\"b&state=good HTTP/1.1", "good").unwrap().is_err());
    }

    #[test]
    fn sound_changes_hands_only_when_the_new_song_starts() {
        let out = crate::audio::Output::new();
        let turns = Arc::new(Turns::default());
        let mut p = Pipe { feed: out.feed(), turns: turns.clone(), buf: Vec::new() };
        let mut c = Converter::new(None);
        let a = out.start(0.0);
        turns.want.store(a, SeqCst);
        p.start().unwrap();
        let b = out.start(5.0);
        turns.want.store(b, SeqCst);
        p.write(AudioPacket::Samples(vec![0.5; 200]), &mut c).unwrap(); // still the old song
        assert!(out.starved());
        p.discard_pending();
        p.write(AudioPacket::Samples(vec![0.5; 200]), &mut c).unwrap();
        assert!(!out.starved());
    }
}
