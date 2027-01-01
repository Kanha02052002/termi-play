# Home, Downloads, Lyrics and More: Implementation Plan

**Goal:** Everything the user ordered on 2027-01-01: saving YouTube songs to the PC with settings for it, more surround choices, lyrics in time, own music files, music that never stops, recently and most played, fading between songs, control from any terminal, SponsorBlock, a home page with the TermiPlay logo, the queue on the left, and drag and drop.

**Architecture:** Tasks 1 to 8 each own one file with no knowledge of the screen and run in parallel. Tasks 9 to 11 (sound path, app state, screen) are done by the controller afterwards, because they all touch the same files.

**Spec:** this document's "What the user gets", on top of `docs/superpowers/specs/2027-01-01-termi-play-design.md`.

## What the user gets

- **Left pane: the queue.** Playing now, songs you added, what follows. Drag songs up and down to reorder them.
- **Middle: Browse.** Opens on Home: the TermiPlay logo, the search line, then sections: Playlists (own, Spotify, YouTube), Explore (new songs, charts, moods from YouTube), On this PC (saved songs, downloads, your music folder), Recently played, Most played. Opening one replaces the middle; esc goes back to Home.
- **Right: the visualizer, and under it the lyrics** of the playing song, the current line lit. Full screen lyrics too.
- **Drag and drop:** a song from the middle onto the queue adds it there; onto a playlist on Home puts it in. Files or folders dropped on the window from Explorer are opened: music is played or added, playlist files are imported.
- **Downloads:** `d` saves a YouTube song, a whole playlist from its menu. A Downloads page shows progress and has the settings: folder, file name pattern, folder per artist or playlist, tags and cover, lyrics file beside it, at most so many at once, what to do when a file exists, play the saved copy instead of streaming.
- Spotify songs cannot be saved: their sound is protected. Saving one offers the YouTube version.

## Global Constraints

- Rust 2024 edition, Windows x64 GNU toolchain. New dependencies only where a task names them. Whole program, with helpers, stays under 80 MB; as low as possible.
- Each task writes ONLY the files it owns in `D:\Projects\termi-play`. No commits, no git commands that change anything, no installs, no windows opened, no processes closed that the task did not start.
- Do not run cargo in `D:\Projects\termi-play`. Build and test in your scratch crate `<scratch folder>/crates/<task name>`, whose `src/lib.rs` includes the real file with `#[path]` (and any real module it needs, such as model.rs, net.rs, store.rs). First: `export PATH="/d/Tools/w64devkit-2.12.1/w64devkit/bin:$PATH"`. Versions: copy them from `D:/Projects/termi-play/Cargo.toml`.
- Style as in the existing files: short doc comments that say why, plain-English sentences for users, no symbols drawn from ASCII. The name on screen is "TermiPlay"; command and files stay `termi-play`.
- Song addresses, searches, titles and logins never go into logs. Requests to other services carry only what the task names and a plain `TermiPlay` user agent, never anything about the user or the PC.
- Audio addresses come only from yt-dlp (`youtube::lookup`). Do not work around YouTube's or Spotify's checks.
- Tests finish within about a minute, need no network, and live ones are `#[ignore]`d and named `live_...`. Keep live YouTube calls to a handful.
- Functions that wait on disk or network are plain blocking functions; the controller calls them off the screen's thread.

---

### Task 1: Own music files (`src/local.rs`)

**Needs:** symphonia features `mp3`, `flac`, `vorbis`, `ogg`, `wav`, `pcm`, `alac` besides `aac`, `isomp4` (add to your scratch crate; the controller adds them to the real one).

**Produces:**
```rust
pub const KINDS: [&str; 7]; // "mp3","flac","m4a","aac","ogg","wav","opus" minus whatever symphonia cannot decode
pub struct Song { pub path: PathBuf, pub title: String, pub artist: String, pub album: String, pub number: u32, pub secs: u32, pub size: u64, pub changed: u64 }
pub fn is_music(p: &Path) -> bool;
pub fn read(p: &Path) -> Result<Song, String>;                       // tags; else "Artist - Title" or the title from the file name
pub fn scan(dir: &Path, known: &[Song], stop: &AtomicBool, each: &mut dyn FnMut(usize)) -> Vec<Song>; // unchanged files are taken from `known`, sorted by artist, album, number, title
pub fn cover(p: &Path) -> Option<Vec<u8>>;                           // embedded picture, else cover.jpg/folder.jpg beside it, at most 4 MB
```
`Song` has serde derives. `scan` follows no links that lead back up, skips hidden folders, goes at most 12 folders deep, stops at 50,000 songs, and never holds a whole file in memory. Unreadable files are skipped.

### Task 2: Lyrics (`src/lyrics.rs`)

**Produces:**
```rust
pub struct Line { pub at: f32, pub text: String }
pub enum Lyrics { Timed(Vec<Line>), Plain(Vec<String>), Instrumental, None }
pub fn parse(lrc: &str) -> Lyrics;                // [mm:ss.xx], several stamps on one line, [offset:+/-ms], tags ignored, sorted
pub fn current(l: &[Line], at: f64) -> Option<usize>;
pub fn find(title: &str, artist: &str, secs: u32) -> Result<Lyrics, String>; // disk copy first, then lrclib.net
pub fn lrc(l: &Lyrics) -> Option<String>;         // for a file beside a saved song
```
Ask `https://lrclib.net/api/get` with track_name, artist_name, duration; on 404 `https://lrclib.net/api/search` and take the best with the same title and artist (reuse `playlist::words`-like cleaning of "(Official Video)", " - Topic") whose length is within 4 seconds, timed ones first. Keep answers in `store::data_dir()/lyrics/` under a hash of the cleaned title, artist and length: found ones for good, "none" for 7 days, at most 2,000 files, oldest removed first. Only title, artist and length are sent.

### Task 3: Skipping what isn't music (`src/skip.rs`)

**Produces:**
```rust
#[derive(Clone, Copy, PartialEq, Debug)] pub struct Part { pub from: f32, pub to: f32 }
pub fn parts(id: &str, secs: u32) -> Result<Vec<Part>, String>;  // merged, sorted, at least 1 s long, inside the song
pub fn jump(parts: &[Part], at: f64) -> Option<f64>;             // where to go on when `at` is inside one
```
Ask `https://sponsor.ajay.app/api/skipSegments/<first 4 hex digits of the SHA-256 of the video id>?categories=["music_offtopic","intro","outro","sponsor","selfpromo","interaction"]`, so the service never learns which video it is, and pick the video's own entry from the answer. Only `actionType` "skip". Ignore entries with `votes` below 0, or whose `videoDuration` differs from `secs` by more than 3 seconds (0 means unknown: keep). If the parts cover more than half the song, return none. 404 means none. SHA-256: use the `sha2` crate at the version already in Cargo.lock.

### Task 4: Saving songs (`src/save.rs`)

**Produces:**
```rust
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)] #[serde(default)]
pub struct Saving { pub dir: Option<PathBuf>, pub name: String, pub folders: Folders, pub tags: bool, pub cover: bool, pub lyrics: bool, pub at_once: u8, pub exists: Exists, pub play_saved: bool }
pub enum Folders { None, Artist, Playlist }
pub enum Exists { Skip, Replace, Both }
pub enum State { Waiting, Running { done: u64, all: u64 }, Done(PathBuf), Failed(String), Stopped }
pub struct Item { pub n: u64, pub track: Track, pub list: String, pub state: State }
pub struct Saver;   // owns its worker threads; drop stops them
impl Saver { pub fn new(f: impl Fn(u64, State) + Send + Sync + 'static) -> Saver; pub fn add(&self, n: u64, t: Track, list: String, s: Saving, lyrics: Option<String>); pub fn stop(&self, n: u64); pub fn stop_all(&self); }
pub fn folder(s: &Saving) -> PathBuf;                                 // default: the user's Music folder \ TermiPlay
pub fn path_for(t: &Track, list: &str, s: &Saving) -> PathBuf;         // safe Windows name, whole path under 240 characters
pub fn tag(file: &Path, title: &str, artist: &str, list: &str, cover: Option<&[u8]>) -> Result<(), String>;
```
Defaults: name `{artist} - {title}`, folders None, tags, cover and play_saved on, lyrics off, at_once 2 (1 to 4), exists Skip. The address comes from `youtube::lookup(id, stop)` and the file through `youtube::piece` in 1 MB pieces, into `<name>.part` in the same folder, renamed when whole; a `.part` from a stopped try is continued when its length fits. A refused address is asked for again once. Progress at most 5 times a second. Spotify tracks are refused with "Spotify's songs can't be saved. Save the YouTube version instead." `tag` writes iTunes atoms (©nam, ©ART, ©alb, covr) into the m4a, which comes as a fragmented MP4: put `udta/meta/hdlr/ilst` into `moov`, correct `stco`/`co64` where present, write to a second file and swap. A tagged file must still play in symphonia and give the same number of samples.

### Task 5: Control from any terminal (`src/remote.rs`)

**Produces:**
```rust
pub enum Order { Toggle, Play(String), Pause, Resume, Next, Previous, Volume(i32, bool), Seek(f64, bool), Add(String), Status, Like, Stop }
pub fn order(args: &[String]) -> Option<Result<Order, String>>; // None: not such a command; Err: a sentence on how it is used
pub fn send(o: &Order) -> Result<String, String>;              // asks the running TermiPlay, 3 s limit, prints its answer
pub fn listen(f: impl Fn(Order) -> String + Send + 'static) -> Option<Listener>; // None when another copy listens
pub const HELP: &str;
```
Words: `play [words or link]`, `pause`, `resume`, `toggle`, `next`, `previous`, `volume 80|+5|-5`, `seek 1:30|+10|-10`, `add <words or link>`, `status`, `like`, `stop`. A named pipe `\\.\pipe\termi-play-<user SID>` through `windows-sys`, whose access list admits only this user, with remote clients rejected and first-instance set so no other program can take the name. One JSON line each way, at most 8 KB; a client that says nothing is dropped after 2 seconds and cannot block the next one. `Saved` data never crosses it.

### Task 6: What you have played (`src/history.rs`)

**Produces:**
```rust
#[derive(Default, Clone, Serialize, Deserialize)] pub struct History { .. }
impl History { pub fn heard(&mut self, t: &Track, now: u64); pub fn recent(&self, n: usize) -> Vec<Track>; pub fn most(&self, n: usize, since: Option<u64>) -> Vec<(Track, u32)>; pub fn forget(&mut self, t: &Track); pub fn clear(&mut self); }
pub fn counts(secs: u32, listened: f64) -> bool; // half the song or 4 minutes, and at least 30 s (or the whole of a shorter song)
```
At most 2,000 songs and 90 play days per song; the songs played longest ago fall out first. Equal counts: the one played last first. Loads older and damaged files field by field without losing the rest. No disk access here.

### Task 7: More surround choices (`src/spatial.rs`)

Existing file, tests stay green. Add to `Kind` and `KINDS`, after 16D and before My room (My room stays last; old settings files still load): **Small room** ("Close walls, warm and near"), **Club** ("Bass all around, music from the front"), **Cinema** ("Voice from the screen, the rest around you"), **Concert hall** ("The band ahead, the hall behind you"), **Cathedral** ("Long, high echo"), **Open air** ("Wide and distant, hardly any echo"), **Front row** ("Right before the stage, voice close"). Also settings that work in every kind but Off: `distance` (0 to 100, default 50), `bass` (0 to 100, how much of the low notes stays in the middle, default 100), and `tone` of the echo (0 dark to 100 bright, default 50). With the defaults the existing kinds must sound exactly as now. Each new kind must be audibly different from the others (test: their outputs for the same song-like signal differ by more than -25 dB), never louder than the original by more than 1 dB over a song, without clipping, and cost at most twice the CPU of My room.

### Task 8: Explore (`src/explore.rs`)

**Produces:**
```rust
pub struct Shelf { pub name: String, pub items: Vec<Item> }
pub enum Item { Song(Track), List { id: String, name: String, by: String, cover: Option<String> } }
pub fn front() -> Result<Vec<Shelf>, String>;            // new songs and albums, charts, trending: at most 8 shelves of 12
pub fn moods() -> Result<Vec<(String, String)>, String>; // name, key
pub fn mood(key: &str) -> Result<Vec<Shelf>, String>;
pub fn similar(t: &Track) -> Result<Vec<Track>, String>; // songs that fit after this YouTube song, without it and without repeats
```
The same web interface of YouTube Music that `youtube.rs` already uses for search (reuse its request function; if it is private, say in the report which ones must become `pub(crate)` and include them in your scratch copy), without an account. Playlist ids must open with `youtube::playlist`. A shelf that can't be read is left out; only if none can be read is it an error.

### Task 9 (controller): sound path
`Service::Local`, playing local files, fading between songs (0 to 12 s, default 0), skipping parts, in `model.rs`, `stream.rs`, `audio.rs`, `engine.rs`.

### Task 10 (controller): app state
Home and its pages, settings page, downloads page, lyrics, history, endless music, remote orders, drag and drop, in `app.rs`, `queue.rs`, `main.rs`, `store.rs`.

### Task 11 (controller): screen
Queue left, Browse middle, visualizer and lyrics right, in `draw.rs`; README, spec and installer texts.

## Review Focus

- A download stopped half way, a full disk, a folder that vanished: a plain sentence, no broken file under the final name.
- A song title such as `CON`, `a/b: c?`, or 300 characters of Hindi: a valid file name.
- Lyrics arriving after the song has changed: they are dropped.
- A second TermiPlay window: orders go to one of them and nothing hangs.
- A dragged song released outside any pane: nothing happens.
