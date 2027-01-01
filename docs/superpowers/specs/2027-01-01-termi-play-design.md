# TermiPlay design

**Status:** approved on 1 January 2027, with the additions below. The [plan](../plans/2027-01-01-termi-play.md) is being built.
**Screens:** [expected terminal UI](../../ui/terminal-ui.md), with a clickable mockup in `docs/ui/preview.js`

## Intent

One music player for Spotify and YouTube that runs entirely in the terminal, so listening to music doesn't need the memory of desktop apps or browser tabs.

What you decided:

- One player covers both Spotify and YouTube.
- Low memory use is the reason it exists.
- It is written in Rust.
- It addresses spotatui's problems.
- It has a single screen, with no vertical layout. I took this to mean one fixed landscape view: no pages, and no scrolling page. Small windows show fewer panes of that same view.
- It works with the mouse as well as the keyboard.
- It has themes. You asked for a colourful screen, so I chose seven, each with six colours, and made the brightest, Festival, the default.
- It has visual effects like spotatui's. There are thirteen visualizers, and I chose them and the limits on them.
- It shows the real logos of the services, and the song's cover in the player when one can be fetched.
- Volume goes to 200%, as in VLC, and there is a built-in equalizer.
- Animations run at 30 frames a second.
- This stage is planning and expected screens only. *(Since approved for building.)*

Added when you approved it:

- Everything together, including every helper program, stays **under 80 MB**, and as low as possible.
- A free YouTube account can be connected too, not only Premium.
- A new clean theme, a tighter player, more space between songs, and drawn icons instead of symbol characters.
- Advanced equalizer options.
- Digits line up in fixed columns.

Changed after you tried it:

- The name on screen is TermiPlay, with a new logo. The command is still `termi-play`.
- Voice search was built, then removed at your request.
- Search answers within a fraction of a second, and links can be pasted from anywhere.
- Spotify sign-in goes through the browser only. Continuing with the installed Spotify app was built, but the app never answered.
- Visualizers follow the drums, the voice and the real waveform.
- 200% volume follows VLC's curve.
- Surround sound, with a room where you place sounds.
- Your own playlists with songs from both services, with import, export, carrying over and saving to your accounts.
- Windows' media keys and media panel, a sleep timer, mixes from a YouTube song, and evened-out loudness between Spotify songs.

Everything else here is a proposal you can change. "Blood" was not a language I recognised, so I planned for Rust only.

## Goals

1. Search, browse, queue and play from both services in one interface.
2. Use little memory, including the helper programs it starts, and show the figure on screen.
3. Keep music playing when one service, link or track fails.
4. Work natively on Windows 11, with no browser, Electron or separate media player.

**Memory targets.** These are goals to test, not measurements of termi-play.

**Hard limit: 80 MB for everything at once.**

| State | Target |
|---|---|
| Open, nothing playing | 40 MB or less |
| Playing either service | 60 MB or less |
| Extra during a YouTube lookup | 30 MB, for about 5 seconds. Windows enforces this |
| Extra with the visualizer open | 5 MB or less |
| Growth over a 4-hour mixed queue | 10 MB or less |

Memory means the working set of termi-play plus every process it started.

## Not in the first version

- Other services. Sources sit behind one interface, so more can be added later.
- Apple Music playback. I found no official route for a terminal program: Apple's [MusicKit](https://developer.apple.com/musickit/) is for its own platforms and web pages. It appears under Accounts as not available.
- MilkDrop-style visuals, video, podcasts, custom theme files, plugins, AI features, telemetry or a graphical app.
- Saving Spotify's songs: they are protected.

Added on 2027-01-02, after the first version: lyrics, saving YouTube songs, own music files, history, similar songs, fading, skipping talk, control from other terminals, pages in the middle and the queue on the left. See [the plan](../plans/2027-01-02-home-downloads-lyrics.md).
- Controlling other Spotify devices, or appearing as one.
- macOS and Linux testing. The code should avoid needless Windows-only choices.

**It would be a failure if** it plays both services but regularly uses as much memory as a browser tab, or grows into another do-everything player.

## What the research found

### spotatui's problems, and the answer to each

[spotatui](https://github.com/LargeModGames/spotatui) 0.50.0 was checked by reading its source and issue tracker. It was not run.

| Finding | Evidence | termi-play's answer |
|---|---|---|
| Downloads a whole YouTube track before playing it | `src/infra/youtube/mod.rs` describes "download-then-play" | Stream in small pieces into a fixed-size buffer |
| A failed source switch can leave silence | [Issue 1166](https://github.com/LargeModGames/spotatui/issues/1166), open | Prepare the new track first; switch only when it is ready |
| Queue state can change before a track is ready | [Issue 1133](https://github.com/LargeModGames/spotatui/issues/1133), open | One pending request; the queue moves only when playback succeeds |
| YouTube playlists are local only | `playlists.rs`; creating one is also [reported broken](https://github.com/LargeModGames/spotatui/issues/1352) | Add YouTube playlists by link; optional Premium login |
| Very broad: desktop, mobile, plugins, AI DJ, six or more sources | About 251,000 lines of Rust | Two sources and one screen |
| Sends an anonymous song count by default | `docs/configuration.md` | No telemetry |

**No report of high memory use in spotatui was found.** Its real memory use is unknown, so the first milestone measures it. termi-play must not claim to be lighter until that comparison exists.

### YouTube lookups are the real memory risk

YouTube audio links come from [yt-dlp](https://github.com/yt-dlp/yt-dlp), a separate program. These were measured on this PC on 1 January 2027, without an account:

| Lookup method | Peak memory | Time | Result |
|---|---|---|---|
| Default, with Deno | 383 to 396 MB (2 runs) | 13.5 to 14.5 s | Worked |
| With Node instead | 382 MB | 12.1 s | Worked |
| **Light: no JavaScript runtime** | **88 MB** | **8.2 s** | **Worked** |

- The light method returned a link for all 7 tracks tried, and 6 streamed on the first attempt.
- The seventh, *Get Lucky*, was refused (403), then worked on a second light lookup. A default lookup of it was also refused once. Refusals are therefore intermittent and not specific to the light method.
- Reading 256 KB pieces from the middle of a track worked, so whole-file downloads are unnecessary.
- yt-dlp calls running without a JavaScript runtime deprecated. The light method may stop working, so the heavy one stays as a fallback.

This is a small sample from one network on one day.

**Later the same day, lighter still.** One song, same PC:

| How yt-dlp is run | Peak memory | Time |
|---|---|---|
| The normal program, light method | 87 MB | 7.2 s |
| Through Python, only its YouTube part | 75 to 77 MB | 4.3 to 4.4 s |
| **The same, limited by Windows to 30 MB** | **30 MB** | **4.6 s** |

Windows enforces the limit on physical memory. Pages over it move to its standby list and come back when needed.

Asking YouTube directly, without yt-dlp, works for search. For audio, YouTube answered with a bot check and refused the file, so termi-play doesn't do that.

### Limits set by the services

- **Spotify needs Premium.** The playback library [does not support free accounts](https://github.com/librespot-org/librespot).
- **Both playback routes are unofficial.** They can break without notice and may conflict with the services' terms. Playing YouTube through yt-dlp also skips its ads.
- **The official interfaces carry no sound.** Spotify's Web API and the YouTube Data API can search and save playlists, but not play. TermiPlay uses them only to save playlists to your account, with a free key that you make yourself.
- **Their rules don't fit a player like this.** Spotify's [developer policy](https://developer.spotify.com/policy) doesn't allow mixing its content with another service's, and YouTube's [policies](https://developers.google.com/youtube/terms/developer-policies) don't allow separating sound from video or playing in the background. This matters most if TermiPlay is ever published widely.
- **Connecting YouTube Premium shares your login cookies with yt-dlp.** There are [warnings that accounts may be restricted](https://feedback.vrchat.com/feature-requests/p/allow-passing-cookies-to-yt-dlp-for-get-around-youtube-restrictions). It stays optional and off by default.

## Approaches

| Approach | Advantage | Drawback |
|---|---|---|
| **A. New small Rust player (recommended)** | Full control of memory, streaming and track switching; small codebase | Most work; must keep up with service changes |
| B. Slim build of spotatui | Cheapest. Its features are optional, so Spotify, YouTube and terminal-only is possible | Keeps the download-first and switching problems, or needs deep changes in a very large codebase |
| C. Terminal interface controlling mpv | Mature streaming and seeking | Another program to install and count; Spotify still needs its own playback route |

**Recommendation: A, reusing proven parts.** You asked for a Rust player that fixes spotatui's problems, and those problems sit in its playback core. Your approval of this document settles this choice. If milestone 0 shows that a slim spotatui already meets the memory targets, stop and compare A with B again before writing the full player.

## Design

### Structure

One program, with four parts that communicate by messages:

```text
 keyboard ──> UI ──commands──> Controller ──prepare──> Spotify source
              ^                    │       ──prepare──> YouTube source ──> yt-dlp (brief)
              └──state updates─────┤
                                   └──play/pause/seek──> Audio output <── decoded sound
```

| Part | Responsibility |
|---|---|
| **UI** | Draws the latest state and turns keys and mouse clicks into commands. Never waits on the network |
| **Controller** | The only owner of the queue and playback state. Decides when to switch tracks |
| **Sources** | Search, list playlists, and prepare tracks. One per service, behind a shared interface |
| **Audio output** | One output device, one volume and one fixed-size sound buffer for both services |

A track is identified by its service and that service's ID. The same song on both services is treated as two tracks.

### Main building blocks

| Need | Choice | Note |
|---|---|---|
| Logos | Sixel pictures, drawn once and reused | Asks the terminal whether it can show them; letters if not. Follow the [Spotify](https://developer.spotify.com/documentation/design) and [YouTube](https://brand.youtube) brand rules |
| Terminal drawing | Own cell painter with `crossterm` for input | Song covers, icons and the progress line are pictures inside the grid, which `ratatui` doesn't handle. Redraw only changed cells. Measure text in terminal cells, for Hindi, Japanese and emoji |
| Spotify | `spotatui-librespot-*`, exact version pinned | Maintained MIT-licensed version of librespot, with fixes for silent playback and lost connections |
| YouTube search | YouTube Music's web search, falling back to yt-dlp | The direct search avoids starting a helper program |
| YouTube audio | yt-dlp for the link; `symphonia` to decode AAC | AAC (format 140) because symphonia has no Opus decoder |
| Sound | `cpal` | Both sources feed it, so only one player runs |
| Stored logins | Windows Credential Manager | Never written to settings or logs |

### Spotify

- Sign in once through the browser. No developer app is needed.
- Library, playlists and search use the same login as playback. The crates supply the connection; termi-play writes its own small request layer. spotatui's MIT-licensed code is a reference, and copied code keeps its notice.
- Long lists load a page at a time and keep only nearby pages in memory.
- If this login can't browse, fall back to Spotify's official Web API with your own developer app. That needs Premium and limits each search to 10 results.

### YouTube

**Preparing a track:**

1. Run the light lookup.
2. Request a small piece of audio to prove the link works.
3. If refused, run the light lookup once more.
4. If that fails, run the heavy lookup once, if a JavaScript runtime is installed.
5. If that fails, mark the track unavailable and say why.

Only one lookup runs at a time. Cancelling a track also ends its helper processes. Links are kept in memory until they expire, and a link that expires mid-track is replaced without losing the position.

**Getting ahead of the delay.** The next queued track is prepared when the current one starts, so only an unplanned YouTube choice has the wait of about 8 seconds. The screen shows progress during it.

**Without an account:** search, play, a local "Saved tracks" list (`f` saves or removes a track), and public or unlisted playlists added by link.

**With an account, free or Premium:** signing in opens the default browser. Chrome, Edge, Brave and Vivaldi lock their saved logins to themselves, so a separate window of the same browser opens with an empty profile; nothing controls that window, because Google refuses sign-ins in a controlled browser. After you close it, termi-play starts the same browser without a window, takes only YouTube's login and deletes the profile. The login is kept encrypted for this Windows user. With Firefox as the default, its existing login is read each time. A cookies file also works. The account adds playlists and liked music. Songs are always fetched without it, so Premium's higher quality is not used.

**yt-dlp is not bundled.** termi-play finds it on `PATH` or at a configured location. If it is missing, the YouTube side explains how to install it and Spotify still works.

### What plays next

The queue has two parts: **tracks you added**, which play first, and **the playlist you started**, which then carries on. It works like this:

| Action | Result |
|---|---|
| `enter` in a playlist | Plays that track and continues down the playlist. This replaces the previous playlist; added tracks stay |
| `enter` on a search result | Plays that one track, then the added tracks, then the current playlist from where it was |
| `enter` in Up next | Jumps to that track. Added tracks stay queued. If playlist tracks are skipped, it says how many, and undo goes back |
| `a` / `A` | Puts a track at the end / start of the added tracks |
| `n` / `p` | Next by the rules above / back through tracks already played. Going back keeps the track you left under "Return to", so next returns to it |
| `u` | Undoes the last add, remove, clear or jump, up to 50 steps |
| Shuffle | Changes the playlist's order only, never the added tracks |
| Repeat | Off, the current track, or the playlist. Added tracks play once |

The interrupted track is not queued again. A playlist is stored as its ID, position and shuffle order, not as a full track list, so a long one stays cheap and can be shuffled before every page has loaded. This two-part queue is built in milestone 1, before Spotify is added.

### Switching tracks safely

1. Choosing a track creates a pending request. The current track keeps playing.
2. The source prepares it and fills about 2 seconds of sound.
3. Only then does the output switch and the queue position move.
4. On failure the current track continues, with a message. If it has already ended, the queue moves to the next playable track.
5. If the current track ends first, the player waits for the pending one. Pausing during the wait makes the new track start paused.
6. A newer choice replaces the pending one. Late answers from older requests are ignored.

After three unplayable tracks in a row, playback stops with an explanation, so a service outage can't burn through the queue.

### Effects

The [screens document](../../ui/terminal-ui.md) lists the effects and their three levels: full, calm and off.

- **Source:** the visualizer reads the sound termi-play is already sending to the speakers. It works the same for Spotify and YouTube, and needs no system audio capture, which spotatui uses for most of its styles.
- **Limits:** at most 30 redraws a second, aimed at fixed times so motion stays even. Movement depends on elapsed time, so a dropped frame doesn't slow it down. Nothing animates while paused or when the level is off. The sound analysis runs only while the visualizer is visible. It sits beside the list on most window sizes, so its cost is part of normal playback.
- **Priority:** if drawing falls behind, frames are dropped. Playback never waits for drawing.
- **Default:** full, or calm when Windows animation effects are turned off.
- **Cost to measure:** the terminal window also does work for every frame, so milestone 1 measures processor use for both termi-play and Windows Terminal. If full effects use more than 5% of the processor together, the default becomes calm.

### Volume, equalizer and covers

- **Order:** decoded sound, then the equalizer, then volume, then a limiter, then the speakers. The visualizer reads the sound after the equalizer and before the volume.
- **Volume:** 0 to 200%. Above 100% the sound is amplified in software, and the limiter keeps peaks from clipping harshly. Very loud songs can still sound squashed.
- **Equalizer:** ten bands from -12 to +12 dB, with eight presets and one custom setting, kept in `config.toml`. Bands that are raised lower the overall level slightly first, to leave room. At "off" the sound passes through unchanged.
- **Covers:** Spotify supplies a cover address with each song and YouTube supplies a thumbnail. Only the small size is fetched, for the current and next song. At most 40 small pictures stay in memory, about 2 MB. Offline, or without picture support in the terminal, the logo or letters are shown.

### When things go wrong

| Problem | What you see |
|---|---|
| One service is offline | Its sections say so; the other keeps working |
| Connection drops mid-track | Buffered sound plays, then it pauses and retries for 30 seconds, keeping the position |
| Spotify login expired or account is not Premium | A plain message with a sign-in action |
| YouTube changes and every lookup fails | A suggestion to update yt-dlp |
| Headphones unplugged or default output changed | Playback moves to the new default output |
| Crash | The terminal is restored, and the log location is printed |

### Files

First-run setup appears in the middle pane and can be reopened at any time with `i`. YouTube Premium is hidden there until milestone 4.

Stored under `%APPDATA%\termi-play`: `config.toml` for settings, including the theme, `library.json` for saved YouTube tracks and playlist links, `session.json` for the added tracks, playlist position, playback position and volume, and a size-limited log. On restart the queue returns paused. Files are replaced in one step, so a crash can't leave one half-written.

## Build order

This is planned for personal use on this PC, so there is no installer or public release work. Each milestone ends with something you can run.

| Milestone | Result | Continue only if |
|---|---|---|
| **0. Prove it** (throwaway) | Plays one Spotify track and one streamed, seekable YouTube track. Measures both, plus spotatui | Both play under 60 MB, and spotatui doesn't already meet the targets |
| **1. YouTube player** | Search, play, seek, queue, safe switching, and the single screen with mouse, keyboard, themes and effects | The lookup steps and memory targets hold |
| **2. Spotify** | Sign-in, library, search and playback in the same queue | Mixed queues switch in both directions |
| **3. Daily use** | Saved session, playlists by link, output changes, media keys | A 4-hour mixed queue stays within targets |
| **4. YouTube Premium** | Optional login and its library | It works with your account, and you accept the measured cost |

**Questions milestone 0 must answer:**

- Can `symphonia` seek in YouTube's segmented AAC files without reading the whole file? If not, termi-play reads the segment index itself.
- Can one Spotify login both play and browse?
- Do the Spotify crates build with this PC's Rust setup, which uses the GNU toolchain? If not, install Microsoft's build tools.

## Testing

- **Automatic, no network:** queue rules, switching, late answers, cancellation, link expiry and the lookup steps, using fake sources and a fake yt-dlp.
- **Screens:** compare the drawn screen with saved copies at 64, 100, 120, 160 and 209 columns, and check the "make this window larger" message below 56 by 18. Clicks are tested against what is drawn at each position.
- **Manual, real services:** a short checklist per release, because it needs your accounts and speakers.
- **Memory:** a script samples termi-play and its helpers, then compares them with the targets. The 4-hour run is separate from quick tests.

## Left to the builder

Module layout, message formats, exact buffer sizes within the memory targets, error wording in the style of the screens, the log format, and crate versions other than the pinned Spotify ones.

## What was built, and how it measured (1 January 2027)

- **Spotify sign-in:** through the default browser. The login stays in Windows Credential Manager.
- **Search:** YouTube's suggestions answer first, in about 0.15 seconds, and the full results follow after about 0.5 seconds. The song under the cursor is looked up ahead, so it can start at once.
- **200% volume:** the gain is the volume cubed, as in VLC, so 200% is 8 times (18 dB). Loud parts are rounded off instead of cut, unless the limiter is turned off.
- **Surround:** the song is split into its middle, left, right and bass. Each is placed around you with the level, delay and dullness your ears would notice. "8D" and "16D" are names from videos, not standards; here the voice circles in both, while left and right sway on their own side: together in 8D, in turn in 16D. They never change places, because a mix of the two would vanish on the way.
- **Discord's spatial audio** is an experiment for voice calls that places people, not music. "My room" takes over its idea: sounds on a map that you drag, which can also move by themselves.
- **Song rows:** close together with a faint tint on every other row. Rows with an empty line between them remain a choice under Themes.
- **Progress line:** drawn in dots, so it moves one dot at a time.
- **Partial links:** about one in three YouTube links only works for a song's first part. Each link is checked at the end of the file, and another is fetched when it fails, up to four times. Each comes from a new yt-dlp session, because all links of one session share the fault.

| State | Physical memory |
|---|---|
| Just opened, nothing playing | 26 MB |
| Playing YouTube, half a minute after the start | 11 MB |
| Starting a song, until about 12 seconds after | 67 to 75 MB with yt-dlp |

The Windows limit covers physical memory only; a limited helper can use the page file beyond it. Spotify playback still has to be measured with a Premium account.
