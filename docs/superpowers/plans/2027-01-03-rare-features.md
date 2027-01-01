# Rare features: plan

**Goal:** the eleven features few players have, ambient light, and a Spotify library without Premium.

**Spec:** the user's request of 2027-01-01 ("add all these", "add ambient lighting with 11 too", "write plan, spawn parallel agents"). There is no longer spec; rulings are listed at the end.

**Architecture:** each feature is a new file in `src/` holding its logic and tests, with few lines of wiring in `app.rs`, `pages.rs`, `draw.rs`, `main.rs`. Each is built in its own worktree from the same commit; the controller merges them one at a time.

## Global constraints

- Rust, Windows `x86_64-pc-windows-gnu`; Mac code paths must still compile in principle (`#[cfg(windows)]` around Windows calls). No new dependencies unless the task allows it.
- The whole program stays under 80 MB of memory (now about 24 MB). Analysis keeps small summaries, never whole decoded songs.
- 30 pictures a second; nothing slow on the drawing thread; work runs through `aside` or its own thread and can be stopped.
- One landscape screen. Nothing fixed (header, player, borders, panes) moves. Everything works with keys and mouse. No ASCII signs as icons: drawn icons in `pic.rs`, with a word as the fallback. Digits keep their columns.
- Effects "calm" and "off" are respected. No full-screen flashing.
- Short plain wording like the existing text. Every new key is in the help (`HELP_A`, `HELP_B`) and doesn't take a used one. New settings have defaults and load from old files (`#[serde(default)]`).
- Song titles, searches, links and logins are never logged. No sound or data goes to any outside service, except what the task names. Spotify songs are never saved to disk as sound, and Spotify Premium isn't worked around. YouTube's bot check isn't worked around.
- Tests first, seen failing. `nothing_breaks_or_moves_over_many_actions` gets each new key. Never play audible sound, never touch the user's running TermiPlay or `%APPDATA%\termi-play`.

## Review focus

Songs of unknown length (secs = 0); the same song asked for twice; switching songs while work runs; an account without sign-in; narrow windows (80 x 24) and the Terminal theme without pictures.

## Wave 1 (parallel)

### Task 1: Energy line — `src/energy.rs`
The progress line shows how loud the song is at each place, so its quiet and loud parts can be seen and clicked. 120 steps per song, kept in `energy.json` (at most 2000 songs, oldest out, under 1 MB). Filled as the song plays; for files on this PC and songs saved here read ahead on a low-priority thread (decode, keep only the steps). For YouTube songs, whatever is already downloaded into the buffer may be read, but nothing extra is downloaded. Drawn in the row of the progress line that exists, with the same height: brightness and thickness of `Pic::Line` by energy; without pictures, line signs of different weight. Unknown parts look as now. Seeking works as now.

### Task 2: Repair and best version — `src/repair.rs`
*Repair:* `O` on an own playlist offers "Find songs that no longer play" : checks each YouTube song (several at once, politely, can be stopped, progress shown), finds the same song elsewhere with `playlist::best`, shows what would be replaced, and changes it only after a yes; `u` brings all back. *Best version:* on a selected song a key offers other copies of the same song (YouTube search plus Spotify when signed in with Premium), ranks them by official audio, length match, sound format and bit rate, says why in a few words, and can play or replace. Ranking is a pure function with tests. No sound is downloaded for ranking.

### Task 3: Spotify library without Premium — `src/bring.rs`
Paste several Spotify song links at once (what the Spotify app copies with ctrl+A, ctrl+C in a playlist) makes a new playlist; an Exportify zip and Spotify's own "Download your data" zip or JSON (`YourLibrary.json`, `Playlist*.json`) make one playlist each, with liked songs as "Liked songs (Spotify)". Asked for through "Import a playlist from a file" and by dropping the file. Zip reading with `flate2` by a small reader with hard limits (entries, sizes, no paths used). A bring in again adds only what is new. Songs play from YouTube as now. The accounts page tells this plainly.

### Task 4: Karaoke — `src/karaoke.rs`
A key turns the singer down in any song: middle/side with the voice band taken out of the middle while bass, drums' attack and the sides stay; strength 0 to 100%, no click when turned on or off, runs in `Dsp` before the equalizer, costs under 1% of one core, no extra delay beyond 50 ms (counted in `Dsp::delay`). Turning it on opens the large lyrics, with the sung line lit; words stay off when there are none. It says honestly that it works best with songs whose voice is in the middle, and does nothing on mono songs (tell the user). Tests with made-up sound: a centred voice drops by 12 dB or more, a side instrument and centred bass by less than 3 dB.

## Wave 2 (parallel, after wave 1 is merged)

### Task 5: Theme from the cover and ambient light — `src/ui/ambient.rs`
A theme "Cover" takes its colours from the cover of the playing song and fades over in 600 ms; text keeps a contrast of at least 4.5 on every cover (tested over many made-up covers). *Ambient light* (own setting: off, soft, full; default soft only with "Cover", otherwise off): a glow in the cover's colours along the edges of the window and behind the panes that breathes with bass and loudness, drawn with background colours only, at most 3 changes of brightness a second over large areas, text contrast kept. "calm": slower; "off": none. Traffic to the terminal is measured and stays near today's.

### Task 6: Tempo, energy and mood — `src/mood.rs`
Learns for each song heard, or readable on this PC, its tempo, energy and whether there is much singing (small numbers, kept with a limit). "Describe it": a line such as "calm, no singing, 2 hours" becomes a queue from the user's own songs; understood by a word list on this PC (mood, tempo, length, artist, singing, service), no outside service. It says how many songs it knows, and which words it didn't understand. Produces `mood::of(&Track) -> Option<Mood { bpm, energy, voice, beat_at }>`, which task 8 uses.

### Task 7: Practice — `src/practice.rs`
Loop a part: one key sets the start, again the end, again clears; shown on the progress line. Speed 50 to 150% with the pitch kept (time stretching by overlapping pieces, WSOLA), and pitch -6 to +6 half steps. Position, lyrics, skipping and the visualizer stay right at every speed. At 100% the sound is untouched, bit for bit.

### Task 10: Focus — `src/focus.rs`
Work and break timer (25/5, 50/10, own), shown in the player's line where the sleep timer stands; at a break the music fades down or a calmer playlist goes on, chosen by the user. Ends the sleep timer's work only when asked.

### Task 12: Apple Music lists — `src/apple.rs`
Asked for by the user on 2027-01-02. Apple's own sound can't play here: it needs a paid developer membership and a browser's copy protection. That protection isn't worked around, and no developer token is taken from elsewhere. What works without an account, as for Spotify without Premium:
- **Links:** a public song, album or playlist link from music.apple.com, pasted or opened, becomes a list with title, artist, length and cover (the page's own data; read politely, one page per list). Private lists say so.
- **A whole library:** the XML file that Apple's Music app and iTunes export ("File, Library, Export Library"), dropped or imported: playlists and loved songs. The limits and the import mark of `src/bring.rs` apply.
- **Search:** not added as a third column. Apple's free song search (itunes.apple.com/search, about 20 questions a minute) is used only to complete missing artists or lengths.
- Songs play from YouTube, or from Spotify with Premium, found with `playlist::best`. Accounts shows Apple Music with its logo and says in one sentence what works and what doesn't.
- **Sign-in, wired now and tested later** (the user, 2027-01-02: "just wire up later we can test it out"). Apple's official MusicKit on the Web: TermiPlay serves one small page on 127.0.0.1 while the sign-in runs, as for Spotify; the page loads Apple's own script, Apple's window asks for the login, and only the user token comes back, tied to this sign-in by a random state. It is kept like the other logins (`win::lock`). Then the user's playlists and loved songs appear in an Apple Music group on the left, read only, and play like the links above.
  - It needs a developer token of TermiPlay's own maker. It is read from a setting or an environment variable at build time; there is none yet. Never use the one from Apple's website. The private key is never in the program, the repository or a log.
  - Without a token the sign-in isn't shown, and nothing on the screen hints at something that doesn't work. Until it has been tried with a real account, it is called untested in the code, the README and every report.
  - Apple's sound isn't part of it.
  - Tests with a made-up Apple on 127.0.0.1: success, refusal, a wrong state, a closed window, an expired token, long libraries in pages. Security review before merging, since it handles a login.
Tests with saved, shortened real answers; broken and hostile files; a page whose form has changed gives a clear message. Starts after task 3 is merged.

### Task 13: All of YouTube — `src/tube.rs`
Asked for by the user on 2027-01-02: the YouTube page shows only YouTube Music's home. It gets a switch at the top, **Music** (as now) and **All of YouTube**, remembered in the settings.
- **Signed in:** the home page of the user's YouTube, subscriptions (newest first), history only if YouTube itself keeps one, and Watch later. **Without an account:** YouTube shows an empty home page to guests (checked 2027-01-02) and has no trending page any more, so the page shows a search, channels followed here and the topics of what was played.
- **Search** in this view finds every video, channel and playlist, not only songs; a channel opens as a page with its videos and playlists. Rows show length, channel, age and views; live streams and Shorts are marked, Shorts can be hidden (default hidden).
- It plays the sound, and says so once: TermiPlay has no video. Everything works as with songs: queue, playlists, download, lyrics stay quiet when there are none.
- The same rules as elsewhere in `src/youtube.rs`: audio links only from yt-dlp, no way around the bot check, the login only to YouTube. An answer is up to 2 MB: read it, keep only the rows. Long videos must not raise memory.
Tests with saved, shortened real answers for home, search, channel and an empty home.

## Wave 3 (after wave 2)

### Task 8: Beat-matched mixing — in `src/mix.rs`
With "Smooth change" on "beat": the next song starts on a beat of the playing one, its tempo brought within 6% by task 7's stretching and then back to its own in 8 bars, bass handed over. Falls back to the ordinary fade when tempo isn't certain, differs more, or the sound isn't here.

### Task 9: Hearing profile — `src/hearing.rs`
One minute, each ear, 8 pitches, quiet tones that the user starts; makes a gentle equalizer for left and right (at most +9 dB, headroom kept). Says that this isn't a medical test, and to lower the volume first. Kept beside the equalizer and can be switched off.

### Task 11: Listen together — `src/together.rs`
People near each other hear the same songs at the same time, each TermiPlay from its own accounts. Approved by the user on 2027-01-02: "like local lan or people on same network", "or bluetooth".

*What it does:* one person opens a room and gets a code; up to seven others type it. Everybody follows the room's song, place, pause and next songs, and may add songs to its queue. The room shows who is in it. Leaving, closing the room or losing the connection lets everybody's music go on alone. Only messages are sent, never sound: song, place, state, and a name each person chooses (empty at first, never the Windows name or an account). A song somebody can't play (Spotify without Premium, a file of another PC) is looked for on YouTube, otherwise that person is told and waits for the next. Clocks are compared by several round trips; the aim is under 50 ms apart on a network, corrected by tiny changes of speed, not by jumps.

*Two ways to connect, the same messages over both:*
- **Network:** found by itself on the same network, or by typing the address shown in the room. Listens only while a room is open, and only on addresses of the home network (private and link-local, IPv4 and IPv6); callers from any other address are dropped. No router is asked to open a port, no server of ours, nothing over the internet. Windows' own firewall question is explained beforehand; no firewall rule is ever made or changed by us. On networks that Windows calls public it says so and asks first.
- **Bluetooth:** RFCOMM through Winsock (`AF_BTH`), between PCs that are paired in Windows, with Bluetooth's own authentication and encryption required. Nothing is paired or made visible by us. Without a Bluetooth radio the choice isn't offered. Built second, after the network works, in the same file or `src/together/bluetooth.rs`.

*Safety:* the code has at least 60 random bits and is good only for that room. It proves both sides and encrypts everything by a known, published handshake from a maintained library (one new dependency is allowed); no cryptography of our own. Until a caller has proven the code it gets no answer that tells anything, a short time limit, and wrong tries are slowed down. Every message has a size limit and is treated as hostile: it can name a song, never a file, an address or a command; text is cleaned before it is drawn. No codes, names, songs or addresses in logs. A separate security review before merging.

*Tests:* two rooms in one process over the loopback; wrong code, changed bytes, repeated messages, huge and broken messages, a caller from a public address, leaving in the middle, clocks that differ. Bluetooth can't be tested with one PC: the messages are tested over the network, and the user is told that the Bluetooth link itself needs a try with a second PC.

## Rulings

- Parallel implementers, against the skill's rule: the user asked for it. Cost: merge work for the controller.
- At most four at once with three compile jobs each: the PC has 12 threads and about 7 GB free.
- "Ambient lighting" is light on the screen, not lamps in the room. Cost if wrong: an extra task for lamps.
- Task 11: the user said yes on 2027-01-02, for the same network and Bluetooth. Read as a way to connect people, not as sending sound to Bluetooth speakers, which already work through Windows. Cost if wrong: small, the network part stays.
