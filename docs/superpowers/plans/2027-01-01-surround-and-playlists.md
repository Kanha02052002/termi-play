# Surround Sound and Cross-Platform Playlists Implementation Plan

**Goal:** Surround modes (wide, 3D, 8D, 16D, a room where sounds can be placed) and own playlists that mix Spotify and YouTube, with import and export.

**Architecture:** Each task owns one new file with no knowledge of the screen. The controller connects them to the audio path, the app state and the screen afterwards.

**Spec:** the user's requests of 2027-01-01 (surround "3D, 8D etc.", "place dynamic sound locations" as in Discord's experiment; "create playlist with cross platform, export import") and `docs/superpowers/specs/2027-01-01-termi-play-design.md`.

## Global Constraints

- Rust 2024 edition, Windows x64 GNU toolchain. No new dependencies. Whole program stays under 80 MB; as low as possible.
- Each task writes ONLY the files it owns inside `D:\Projects\termi-play`. No commits, no git commands that change anything, no installs, no opening of windows, no closing of processes.
- Do not run cargo in `D:\Projects\termi-play` (another build uses it). Build and test in the scratch crate the task names, with `export PATH="/d/Tools/w64devkit-2.12.1/w64devkit/bin:$PATH"`.
- Style: short doc comments that say why, lines may be long, plain-English messages for users, no ASCII-art symbols. User-visible name is "TermiPlay"; command and files stay `termi-play`.
- Song addresses, searches and logins never go into logs or error texts.
- Tests finish within about a minute.

## Review Focus

- A spot dragged exactly onto the listener's head: no division by zero, no click.
- Switching mode while playing: no click, no silence longer than 50 ms.
- An imported CSV with quotes, commas and line breaks inside titles, a BOM, or Windows-1252 bytes: songs survive or are skipped with a count, never a crash.
- An imported file of 50 MB, or a binary file: refused with a plain sentence.
- A playlist name with `\ / : * ? " < > |`, `CON`, or only dots: export still gets a valid file name inside the chosen folder.

---

### Task 1: Surround sound (`src/spatial.rs`)

**Files:** Create `src/spatial.rs`. Scratch crate: `<scratch folder>/crates/spatial` (dependency: serde with derive; `src/lib.rs` is `#[path = "D:/Projects/termi-play/src/spatial.rs"] pub mod spatial;`).

**Produces (exact):**
```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind { #[default] Off, Natural, Wide, ThreeD, EightD, SixteenD, Room }
pub const KINDS: [(Kind, &str, &str); 7]; // kind, name ("Off", "Natural", "Wide", "3D", "8D", "16D", "My room"), one-line description of at most 60 characters
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Motion { Still, Circle, Swing }
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot { pub x: f32, pub y: f32, pub motion: Motion } // listener at 0,0; x right, y forward, each -1..=1
pub const SPOTS: [&str; 4]; // "Voice", "Left", "Right", "Bass"
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] #[serde(default)]
pub struct Surround { pub kind: Kind, pub speakers: bool, pub amount: u8 /*0..=100, default 70*/, pub turn: f32 /*seconds per circle, 3..=30, default 10*/, pub echo: u8 /*0..=100, default 25*/, pub spots: [Spot; 4] }
pub struct Spatial; // all buffers allocated in new()
impl Spatial {
    pub fn new(rate: u32) -> Spatial;
    pub fn set(&mut self, s: &Surround);          // called from the audio callback: no allocation, no locking
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32); // Kind::Off and settled: returns its input bit for bit
    pub fn clock(&self) -> f32;                    // seconds its movement has run; advances only in process()
}
/// Where the four spots are for these settings at this clock, for drawing the map. The same function process() uses.
pub fn places(s: &Surround, clock: f32) -> [(f32, f32); 4];
```

**Behaviour:** Split into bass (below 150 Hz, complementary one-pole or Linkwitz-Riley), and mid and side of the rest. Sources: Voice = mid, Left = mid-free left, Right = mid-free right, Bass. Each source goes through a head model: interaural delay (Woodworth, head radius 0.0875 m, interpolated delay line) and head shadow (`H(s)=(αs+β)/(s+β)`, β=2c/a, α=1.05+0.95cos φ with φ to 180°), and distance gain. Settings are smoothed (about 30 ms) so nothing clicks; mode changes crossfade dry and wet.
- Natural: bs2b crossfeed 700 Hz / 4.5 dB, no movement. Wide: side gain, mono-safe. ThreeD: voice ahead, left and right at ±60° in front with early echo. EightD: the whole song circles the head once per `turn`, bass stays centred. SixteenD: left and right circle in opposite directions. ("16D" has no agreed meaning; this is ours.) Room: `spots` as the user set them, each Still, Circle (keeps its distance) or Swing (left-right about its place).
- `speakers: true`: no head model; level panning and side gain only. `amount` mixes dry and wet. `echo` is a small feedback delay network or a few comb/allpass filters, at most 150 KB of memory.
- Loudness with any kind stays within ±2.5 dB of the input for music-like noise; output may pass 1.0 slightly (a limiter follows).

**Tests:** Off is bit-exact; a source at the right is louder and earlier at the right ear; circle returns to its start after `turn`; bass stays centred in 8D; mono sum does not vanish in Wide; loudness range per kind; a spot at (0,0) and NaN settings give finite output; switching kinds on a steady sine has no step above 0.1 between neighbouring samples beyond the sine's own; a speed test printing nanoseconds per frame in release, which must be under 450.

### Task 2: Playlists (`src/playlist.rs`)

**Files:** Create `src/playlist.rs`. Scratch crate: `.../scratchpad/crates/playlist` (serde with derive and rc, serde_json; `src/lib.rs` has `#[path = "D:/Projects/termi-play/src/model.rs"] pub mod model; #[path = "D:/Projects/termi-play/src/playlist.rs"] pub mod playlist;`; the code uses `crate::model::{Service, Track}`; read model.rs, don't change it).

**Produces (exact):**
```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playlist { pub id: u64, pub name: String, pub tracks: Vec<Track> } // Track may come from either service
#[derive(Clone, Debug, Default, Serialize, Deserialize)] #[serde(default)]
pub struct Playlists { pub all: Vec<Playlist> }
impl Playlists {
    pub fn create(&mut self, name: &str) -> u64;      // trims, at most 60 characters, "New playlist" when empty, " 2" etc. when taken
    pub fn rename(&mut self, id: u64, name: &str) -> bool;
    pub fn remove(&mut self, id: u64) -> Option<(usize, Playlist)>; // for undo
    pub fn restore(&mut self, at: usize, p: Playlist);
    pub fn get(&self, id: u64) -> Option<&Playlist>;
    pub fn add(&mut self, id: u64, t: &Track) -> bool; // false when it is already in there
    pub fn drop_song(&mut self, id: u64, at: usize) -> Option<Track>;
    pub fn shift(&mut self, id: u64, at: usize, by: isize) -> Option<usize>;
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format { Json, M3u8, Csv }
pub fn export(p: &Playlist, f: Format) -> String;
pub fn file_name(p: &Playlist, f: Format) -> String;  // safe on Windows
/// A song from a file. `track` is set when the file names it exactly; otherwise it must be searched for.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted { pub title: String, pub artist: String, pub secs: u32, pub track: Option<Track> }
pub struct Import { pub name: String, pub songs: Vec<Wanted>, pub skipped: usize }
pub fn import(bytes: &[u8], file: &str) -> Result<Import, String>; // file: name only, for the format and the playlist name
pub const MAX_FILE: u64 = 20 << 20; pub const MAX_SONGS: usize = 5000;
/// The best answer to a search for this song, or None when none is close enough. Used to carry a playlist over to the other service.
pub fn best(w: &Wanted, found: &[Track]) -> Option<usize>;
pub fn words(w: &Wanted) -> String; // what to search for: title and first artist, without "(Official Video)" and the like
pub fn page(t: &Track) -> String;   // https address of the song: https://music.youtube.com/watch?v=ID or https://open.spotify.com/track/ID
```

**Behaviour:** ids of Spotify tracks are `spotify:track:` + 22 letters or digits; YouTube ids are 11 of `A-Za-z0-9_-`. JSON is TermiPlay's own format with a `"termiplay": 1` marker and round-trips everything. M3U8 has `#EXTM3U`, `#PLAYLIST:`, `#EXTINF:secs,artist - title` and the page address. CSV uses the column names of Exportify (`Track URI, Track Name, Artist Name(s), Album Name, Track Duration (ms)`) for Spotify compatibility plus the page address; import accepts Exportify, TuneMyMusic and Soundiiz headers (find columns by name, case ignored), `;` and tab as separators too. Plain text with one "artist - title" or address per line also imports. Cells that start with `= + - @` are written so that a spreadsheet does not run them, and read back unchanged.
`best`: compares normalised titles and artists and length (within 7 s is good, beyond 25 s is not accepted unless unknown); "live", "remix", "cover", "karaoke", "slowed", "sped up", "instrumental" must match on both sides. Works for non-Latin titles.

**Tests:** round trip for each format with both services, quotes, commas, line breaks, emoji, Hindi and Japanese titles; real-looking Exportify, TuneMyMusic and Soundiiz samples; the five inputs in Review Focus that concern files; `best` picks the right one and refuses a remix, a cover, and a different song of the same name.

### Task 3: Installer and documents

**Files:** Modify `install.ps1`, `README.md`. Nothing else.

- `install.ps1`: remove everything about voice search (`-Voice`, `-NoVoice`, the question, the `setup` language argument, `Test-CanAsk`) but keep deleting the old voice files, on install too. Say "TermiPlay" in every message. After `setup` (which writes `termi-play.ico` beside the program and `%LOCALAPPDATA%\Microsoft\Windows Terminal\Fragments\TermiPlay\termi-play.json`), create the Start menu shortcut `%APPDATA%\Microsoft\Windows\Start Menu\Programs\TermiPlay.lnk` with that icon: target `wt.exe` with `-w new -p TermiPlay` when `wt.exe` is found, otherwise the program itself. Uninstall removes the shortcut, the icon, the fragment file and its folder only if empty. Windows PowerShell 5.1 must run it; the script must stay pure ASCII.
- `README.md`: TermiPlay as the name; what it does, install, update, uninstall, build; paste links; surround modes; playlists with import and export; volume up to 200% on VLC's curve; YouTube needs no account; Spotify needs Premium and signs in through the browser. No claims that are not in this plan or the code. Leave memory figures as `MEMORY_FIGURE` for the controller to fill in.
- Test with throwaway `LOCALAPPDATA` and `APPDATA` folders and a throwaway registry path (copy the script to the scratchpad and change only the registry key and the program it copies there; use a stub .cmd or a tiny exe for the program). Never run the real script against the user's folders; the user's own copy is installed there.

### Task 4: What else could be added (research, no files)

Read-only. Report at most 500 words: the ten most useful additions for this player, ranked by use per effort, each with what similar programs do (spotatui, ncspot, spotify_player, ytermusic, kew, cmus, termusic), the memory cost, and whether an official or free service exists (for example synced lyrics from lrclib.net, ListenBrainz or Last.fm scrobbling, Windows media keys and the system media panel, Discord status, sleep timer, crossfade and gapless, loudness levelling, radio from a song, offline use and why it is or isn't allowed). Name sources that were read.
