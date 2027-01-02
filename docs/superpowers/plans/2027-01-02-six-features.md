# Six features: even loudness, offline playlists, smart playlists, followed artists, podcasts, scrobbling

> For agentic workers: each task is built by one agent in its own worktree, reviewed by another, joined by the controller. TDD: see each test fail first.

**Goal:** the six features the user ordered on 2027-01-01 and confirmed on 2027-01-02, even loudness first.
**Spec:** docs/superpowers/specs/2027-01-01-termi-play-design.md, README.md (what the program does and promises), and the order itself.

## Global constraints
- Memory of the whole program under 80 MB, also while this works. 30 pictures a second; the sound's thread never allocates, waits, or holds a lock longer.
- One landscape screen, nothing that stands still may shift, digits of equal width, no ASCII symbols as pictures, themes' colours only, mouse and keys for everything.
- Plain, short English in every text, for people who aren't programmers. One word for one thing.
- No login, token, title, search, link or address in the log. Secrets only encrypted for the Windows user (`win::lock`) or in Windows' Credential Manager.
- Everything from the net is hostile: limits for size, depth, count and time; only https (http only where said); no addresses inside the PC or the local network; no file names from outside without cleaning.
- Spotify's sound is never saved. Audio links of YouTube only through yt-dlp, no way around its checks. Spotify's Premium check stays.
- Old settings and data files load; files of a newer version aren't destroyed (`store::current`). Two windows at once lose nothing.
- No new dependency without need; say what it costs in size.
- Tests never use the user's data, the internet or audible sound.

## Review focus
1. Something that runs by itself: does it stop when switched off, on battery, without a network, on a metered one, when the program closes?
2. Two windows, and a change of the same list in both.
3. Songs of each service, files on this PC, songs that are gone, lists of 5,000.
4. What a first-time user sees before there is any data.
5. A wrong or hostile answer from the net.

## Task 1: even loudness (first)
New `src/even.rs`. Quiet and loud songs sound equally loud. Settings: `even: bool`, on by default; row "Even loudness" beside the equalizer and in Settings under sound.
- Measure as ITU-R BS.1770-4 does (K-weighting, blocks of 400 ms, gates at -70 LUFS and -10 LU), with a fixed small cost per sample. Keep one number per song (LUFS and peak, with how much of the song was heard) next to what `energy` keeps; key and file handling like there.
- Target -14 LUFS. Gain = target - loudness, between -12 and +6 dB, and never so high that peak * gain passes full scale; the limiter stays last and must not work more than before because of this.
- Known song: its gain from the first sample. Unknown: take what is known (songs of the same album or list side by side aren't guessed), start at the average gain of known songs or -3 dB, listen ahead in what is loaded, and move at most 0.5 dB a second, only downwards quickly enough not to hurt; no audible pumping within a song: after 30 s of sound it moves no more than 1 dB in all. From the second time on it is exact.
- An album played in order keeps its differences (one gain for the album, when all its songs are known).
- Each song carries its own gain through a fade, a mix on the beat and a repeated part. Spotify's own player evens out already (`normalisation: true`): gain 0 there, and switching this off switches that off too if it can be done without starting a song anew; otherwise from the next song.
- Off means the sound is bit for bit as before. Karaoke, equalizer, surround, hearing profile and volume come after it. Listening together: each PC evens out for itself.
- Tests: known test signals of EBU Tech 3341 made in code (-23 LUFS +-0.1), gain for a quiet and a loud song, no step at the start and none at a seek, fade and mix with two gains, the limiter's work counted before and after, off = identical, allocation in `fill` counted = 0, cost measured.

## Task 2: offline playlists
New `src/ui/app/offline.rs` (and logic in `src/keep.rs`). A playlist made here, or one of YouTube's, can be kept on this PC: songs that come into it are saved by themselves, through `save.rs`, with its settings.
- Switch on the playlist's page and in its menu; a mark in the list: how many of how many are here. Before the first time it says how many songs and about how much space, and starts only after a yes.
- Songs of Spotify and Apple are never saved: it says plainly how many stay online. Files on this PC count as here.
- Runs one song at a time, only on mains and an unmetered network unless chosen otherwise, never while the connection is needed by the playing song, pauses with what `save.rs` already knows, stops at less than 2 GB free, tries a failed song again at most once a day and three times in all. Removing a song from the playlist deletes nothing by itself; the page offers what is no longer needed.
- Checked at the start and when a playlist changes, YouTube's own lists at most every 6 hours.

## Task 3: smart playlists
New `src/smart.rs`, `src/ui/app/smart.rs`. A playlist that fills itself by rules: service, artist, title contains, played at least / at most n times, not played for n days, added in the last n days, saved on this PC, length, and from `moods`: mood, tempo, singing (songs not yet known are left out and counted).
- Up to 6 rules, all or any of them; order (newest, most played, longest not played, by chance that stays for the day); at most n songs or hours. A builder page with rows like the equalizer's; while building, the page shows how many songs fit now.
- Three ready ones to start from: "Most played", "Long not heard", "Added lately". Stored beside playlists in a file of its own, so older versions keep theirs. Plays, queues, exports as an ordinary list; can be frozen into an ordinary playlist.
- 5,000 songs are sorted out in under 20 ms; recomputed when something changed, not with each picture.

## Task 4: followed artists
New `src/follow.rs`, `src/ui/app/follow.rs`. Follow an artist from a song, from search or from an artist's page; new songs, singles and albums show on Home under "New from your artists", newest first, with a mark until they were seen.
- From YouTube Music's artist pages without an account; the artist is found once and kept by id; several of the same name: ask. Spotify only if signed in, and only if it is simple.
- Looked up at most once a day per artist, one after another with pauses, at most 100 artists, only what changed is kept (30 per artist). First time: nothing is "new" that came before following.
- A page for the followed: unfollow, last new song, when it was last looked up. Undo for unfollow.

## Task 5: podcasts
New `src/podcast.rs`, `src/ui/app/podcast.rs`. Find podcasts by name (Apple's public search of podcasts, no key) or by pasting a feed's address; subscribe; episodes newest first; play; go on where it stopped; finished ones are marked; the speed kept per podcast (the stretcher of `practice`), 15 s back and 30 s on.
- Feeds are XML from anybody: a small reader of our own or quick-xml, no entities beyond the five, at most 5 MB compressed and 20 MB open, 300 episodes kept, texts cleaned of markup and control characters. http feeds and sound are allowed only to public addresses, also after each redirect.
- Sound through `stream.rs` (mp3, m4a/aac); servers without ranges still play from the start. Place saved every 15 s and at the end, for the last 500 episodes.
- Episodes don't count as songs: no lyrics, no skipping by SponsorBlock, no even similar songs after, not in mood, mix or fade. New episodes looked up at most every 2 hours when the page opens, otherwise once a day.
- An episode can be saved for later through `save.rs` if that is simple; otherwise leave it out and say so.

## Task 6: scrobbling
New `src/scrobble.rs`, `src/ui/app/scrobble.rs`. What was played is sent to ListenBrainz and/or Last.fm. Off until the user turns it on and it says exactly what is sent: title, artist, album, length, time. Nothing else, ever.
- ListenBrainz: the user's token, pasted, checked once, kept encrypted. Last.fm: needs a key and secret of an application; build it with the key pair given by the user in the same place (they can make one free of charge), the sign-in through the browser as its documents say, and the session kept encrypted. No key of ours in the code.
- Counts after half the song or 4 minutes, for songs over 30 s, not for podcasts, hearing tests, repeated parts or while the "private" switch is on. Kept in a queue of at most 1,000 while offline, sent in groups, each once; refused ones are dropped, a refused login says so once.
- In a room each PC sends only for its own user. Signing out deletes token and queue.

## Order of joining
1, 3, 2, 4, 6, 5. One whole review of function and one of security at the end, then an install on the user's PC. A new release only on the user's word.
