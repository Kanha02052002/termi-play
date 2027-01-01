# termi-play Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A small Rust program that plays Spotify and YouTube in one terminal screen, with voice search, and stays under 80 MB in total.

**Architecture:** One program. A UI thread owns all state and draws; workers search, prepare and decode, and answer by message. Two short-lived helpers run under a Windows memory limit and exit when done: yt-dlp (audio links) and termi-play itself in `--voice` mode (speech to text).

**Tech Stack:** Rust 2024, crossterm, cpal, symphonia (AAC), ureq with Windows TLS, spotatui-librespot 0.9.0, TinyASR (pinned source, Apache-2.0).

**Spec:** `docs/superpowers/specs/2027-01-01-termi-play-design.md`

## Global Constraints

- Everything together, voice model included: 80 MB working set at most. Aim for 30 MB while playing.
- Helper limits: yt-dlp 30 MB, voice 40 MB. Never both at once.
- Animations at most 30 frames a second. Nothing redraws when nothing moves.
- Icons are drawn as pictures; words when the terminal can't show pictures. No symbol characters as icons.
- Numbers are right-aligned in fixed-width columns.
- Nothing fixed moves when a label, time or song changes.
- No telemetry. Logins never appear in logs. Cookies are never copied into termi-play's own files.
- YouTube's bot check is not worked around. Audio links come from yt-dlp only.
- No commits unless asked.

## Review Focus

- A song picked while another is still being prepared: the newest wins, late answers are dropped.
- Network lost mid-song: buffered sound plays, then a message and retry. No crash, no silent skip.
- yt-dlp missing, or too old: a plain message. Spotify and search still work.
- No microphone, or silence: says so. The search text is untouched.
- Hindi, Japanese, emoji and very long titles: columns stay straight.

## Files

| File | Responsibility |
|---|---|
| `src/main.rs` | Arguments, event loop, wiring |
| `src/model.rs` | `Track`, `Service`, `Playlist` |
| `src/queue.rs` | What plays next, undo |
| `src/audio.rs`, `src/dsp.rs` | Output device; equalizer, volume, limiter, levels |
| `src/stream.rs` | AAC over HTTP in pieces, decode, seek |
| `src/youtube.rs` | Search, playlists, library, yt-dlp lookup |
| `src/spotify.rs` | Sign-in, library, search, playback |
| `src/voice.rs` | Recording, and the `--voice` helper |
| `src/win.rs` | Memory limits and figures, credentials |
| `src/store.rs` | Settings, session, saved songs |
| `src/ui/` | `app.rs` state and keys, `draw.rs` layout, `paint.rs` cell diff, `pic.rs` icons, logos, covers, `vis.rs` visualizers, `theme.rs` |
| `vendor/tinyasr/` | Pinned TinyASR source and licence |

## Tasks

Each task ends with `cargo test` passing.

### Task 1: Queue rules
**Interfaces:** Produces `Queue::{play_list, play_one, add, next, prev, jump, remove, swap, clear, undo, toggle_shuffle, cycle_repeat, upcoming}`.
- [ ] Tests: added songs play before the list; `prev` then `next` returns to the song left; jump reports the number skipped and undo restores it; shuffle keeps added songs in order; repeat list wraps; undo reverses add, remove, clear, jump in order.
- [ ] Implement.

### Task 2: Sound
**Interfaces:** Produces `Dsp::process(&mut self, &mut [f32])`, `Settings { gain_db: [f32;10], preamp_db, width, balance, bandwidth, mono, limiter, on, volume }`, `Output::{new, push, clear, set_paused, played_frames}`, `Levels::bands() -> [f32;64]`.
- [ ] Tests: flat and 100% leaves samples unchanged; +12 dB at 1 kHz raises a 1 kHz tone 11 to 13 dB and a 62 Hz tone under 1 dB; 200% doubles a quiet tone; limiter keeps peaks at or under 1.0; balance and mono.
- [ ] Implement with peaking filters, then volume, then limiter.

### Task 3: YouTube
**Interfaces:** Produces `search(&str) -> Vec<Track>`, `playlist(url) -> Playlist`, `lookup(id, &Cancel) -> Result<Link>`, `library(&Cookies)`.
- [ ] Tests on saved replies: title, artist, length and id; missing fields are skipped; yt-dlp errors map to plain messages.
- [ ] Live check: search, look up, and read a piece from the middle of a song.
- [ ] `stream.rs`: 256 KB pieces, seek, retry. Live check: decode, seek to 2:00, decode.

### Task 4: Spotify
**Interfaces:** Produces `sign_in`, `library`, `playlist`, `search`, `start(track, sink)`.
- [ ] Build check of the pinned crates, then implement with the sound going into `Output`.
- [ ] Live check needs the user's Premium account.

### Task 5: Voice search
**Interfaces:** Produces `Recorder::{start, stop, level}`, `transcribe(pcm, lang) -> Result<String>`, and the `--voice` helper.
- [ ] Tests: a generated "Come as you are by Nirvana" clip gives those words; silence gives an empty result.
- [ ] Models download once from Hugging Face, checked by SHA-256. English and Hindi.

### Task 6: Screen
- [ ] Port the approved mockup. Player grouped in one block under a full-width progress line; roomier song rows with a compact choice; drawn icons; Mist theme; advanced equalizer; microphone in the search box.
- [ ] Tests: every row is exactly as wide as the window at 64, 84, 100, 120, 160 and 209 columns in every view; fixed items don't move over 3,000 random actions; painter output equals the frame.

### Task 7: Install and update
**Interfaces:** `install.ps1 [-NoVoice] [-Uninstall]`; `termi-play update`, `termi-play --version`, `termi-play uninstall`.
- [ ] `install.ps1`: copies a built or downloaded program to `%LOCALAPPDATA%\\Programs\\termi-play`, fetches yt-dlp, offers the voice model, adds the folder to the user's path. No administrator rights. Running it again repairs or updates.
- [ ] `update`: reads the newest GitHub release, checks its SHA-256, swaps the program in one step and keeps the old one if anything fails. Updates yt-dlp the same way.
- [ ] Tests: version comparison; a wrong checksum leaves the old file untouched.

### Task 8: Wire up and prove
- [ ] Session restore, settings, messages, log.
- [ ] Measure working set: idle, playing YouTube, playing Spotify, during a lookup, during voice search. All under 80 MB.
- [ ] Update the design doc and screen guide with what was measured.
