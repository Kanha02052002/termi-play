# TermiPlay

Spotify and YouTube in one small terminal player for Windows. About 11 MB of memory while a YouTube song plays, and up to 75 MB for a few seconds while it is looked up.

- Search songs and artists, or paste a link.
- A Home page with your playlists, what you played lately, and new songs, charts and moods.
- Lyrics that follow the song.
- Your own music files, and YouTube songs saved to this PC.
- Queue, saved songs, equalizer and visualizers, with the keyboard or the mouse.
- Surround sound.
- Your own playlists, mixing songs from both services, with import and export.

## Install

You need 64-bit Windows. Open PowerShell and run this one line:

```powershell
irm https://raw.githubusercontent.com/Kanha02052002/termi-play/main/setup.ps1 | iex
```

[`setup.ps1`](setup.ps1) sets up everything: it downloads the newest [release](https://github.com/Kanha02052002/termi-play/releases), checks it against its checksum and installs it. It also gets Python through winget if you have none, so YouTube songs start sooner. GitHub builds each release from the source here; [`release.yml`](.github/workflows/release.yml) shows how.

If you have this folder and built TermiPlay yourself, run the installer in it:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

It installs for your Windows user only, without administrator rights. It uses the program built in this folder; if there is none, it downloads the newest release and checks it against its checksum. It also gets yt-dlp, adds the `termi-play` command, and puts TermiPlay in the Start menu and in Windows Terminal's list of tabs.

Open TermiPlay from the Start menu, or type `termi-play` in a new terminal window. Press `?` for every key; the mouse works too. In Windows Terminal, the TermiPlay icon appears on its tab after all Terminal windows were closed once.

## Update

```powershell
termi-play update
```

This gets the newest released TermiPlay and yt-dlp. To install a version you built yourself, build it and run `install.ps1` again.

## Uninstall

```powershell
termi-play uninstall
```

This removes the program, the Start menu shortcut and the Windows Terminal entry, and forgets your logins. Your saved songs, playlists and settings stay in `%APPDATA%\termi-play`.

## Accounts

**YouTube** needs no account. Signing in (free or Premium) adds your own playlists and liked music. It opens a window of your default browser: sign in there, then close the window. That works with Chrome, Edge, Brave and Vivaldi. With Firefox your existing login is used; with another browser, use a cookies file.

**Spotify** only lets Premium accounts play in other programs. You sign in through the browser, and the login is kept in Windows Credential Manager. Without Premium, Spotify songs play from YouTube instead: paste a song link, or import a playlist (for example a file from Exportify).

Press `i` to sign in to either.

## The screen

| Part | What is in it |
| --- | --- |
| Left (`1`) | The queue: songs you added, then the rest of the list. Below it your playlists in groups that fold: on this PC, Spotify and YouTube. |
| Middle (`2`) | The pages Home, Playlists, Explore, YouTube, Spotify, This PC, Played and Settings. `R` or the refresh button gets a page again. `[` and `]` go from page to page, `H` goes Home, `esc` goes back. |
| Right (`3`) | The visualizer, and the lyrics below it. `L` shows the lyrics in the middle; click a line to go to that moment. |

**More room:** `{` folds the left side away and `}` the right side; the arrows at both ends of the top line do the same.

**Drag and drop:** drag a song onto the queue to add it, within the queue to move it, or onto one of your own playlists. Drop music files, folders or playlist files from Explorer on the window to open them.

## Save songs to this PC

Press `d` on a YouTube song to save it, or `O` on a playlist to save all of it. This PC shows the progress. Settings has the folder, file names, subfolders, cover and song details, lyrics files, how many at once, and what happens when a file is there already. Saved songs play from the file.

Spotify's songs are protected and can't be saved; the YouTube version is saved instead. YouTube's terms don't allow downloads without permission, so only save what you have the right to keep.

## Your own music

Add a folder under This PC, or drop it on the window. MP3, FLAC, M4A, AAC, OGG and WAV files work.

## While music plays

These are under Settings:

- **Fade on a switch:** when you choose another song in the middle of one, the old song fades out over 2 seconds. Up to 12, or off.
- **Smooth change:** one song fades into the next, over up to 12 seconds. Off at first. Songs that Spotify itself plays change without it.
- **Never stop:** similar songs from YouTube follow when the queue ends.
- **Skip talking:** leaves out intros and talking in music videos, as marked by the users of SponsorBlock.
- **Lyrics:** come from lrclib.net.

For lyrics, TermiPlay sends the song's title, artist and length to lrclib.net. For skipping, it sends four characters made from the video's number, which don't tell which video it is. Both can be turned off.

## From any other terminal

While TermiPlay is open:

```powershell
termi-play play daft punk     # or a link
termi-play add nightcall
termi-play pause              # also: resume, toggle, next, previous, like, status
termi-play volume +10
```

`termi-play --help` lists all of them.

## Paste links

Press `ctrl+V`, or the right mouse button, to paste a YouTube or Spotify link to a song or a playlist. Spotify album links work too.

## Surround sound

| Mode | What it does |
| --- | --- |
| Off | The sound as it is. |
| Natural | Mixes a little of each side into the other, for easier headphone listening. |
| Wide | A wider stereo picture. |
| 3D | The voice ahead, left and right in front of you, with a little echo. |
| 8D | The voice and everything in the middle circle your head. Left and right sway between front and back; the bass stays put. |
| 16D | The voice circles, and left and right sway in turn: one comes forward while the other goes back. On speakers it is close to 8D. |
| Small room | Close walls, warm and near. |
| Club | Bass all around, music from the front. |
| Cinema | The voice from the screen, the rest around you. |
| Concert hall | The band ahead, the hall behind you. |
| Cathedral | A long, high echo. |
| Open air | Wide and distant, with hardly any echo. |
| Front row | Right before the stage, with the voice close. |
| My room | You place the voice, left, right and bass yourself. Each can stay still, circle or swing. |

You can also set the strength, distance, echo, the tone of the echo, and how much of the bass stays in the middle.

The effects that place sound around your head are meant for headphones. There is a setting for speakers too.

Press `S` to choose. In My room, drag a sound on the map with the mouse, or press `enter` on the map and use the arrow keys.

## Playlists

Make your own playlists with songs from Spotify and YouTube side by side.

Your playlists stand on the left, under the queue: those on this PC, and those of your Spotify and YouTube accounts with your liked songs. Click a group to fold it. `enter` opens a playlist, `P` plays it from the start. It plays in order and begins again after the last song (`r` changes that). Songs you add with `a` or `A` go first, and then the playlist goes on.

**New playlist** is on the left, on Home and on the Playlists page. You can also start from a playlist you already have, or from the songs in Up next.

Press `o` on a song to put it into a playlist, or drag it there. Press `O` in a list to copy it into a playlist of your own, put all its songs into another one, rename, export, carry over or delete it. Your own copy can be changed as you like; the playlist in your account stays as it is.

- **Carry over:** make a copy of a playlist with every song from the other service.
- **Save to your account:** the services only allow this through your own free key. Press `i` and choose the service for the steps. The Spotify key needs Premium.
- **Export** to `Music\TermiPlay` as JSON (TermiPlay's own format, which keeps everything), M3U8 or CSV.
- **Import** those, CSV files from Exportify, TuneMyMusic or Soundiiz, or a text file with one "artist - title" or song address per line. A song that the file doesn't name exactly has to be searched for.

## Volume

The volume goes up to 200%. 100% is the sound as recorded. Above that, a limiter keeps loud parts from breaking up. Turn the limiter off in the equalizer (`E`) for the loudest sound, as in VLC; loud parts then distort.

## More keys

| Key | What it does |
| --- | --- |
| `/` or `ctrl+E` | Search |
| `E` | Equalizer |
| `v` `z` | Visualizers, full screen |
| `T` | Stop after this song, or a sleep timer |
| `M` | A mix from a YouTube song |
| `d` | Save the song to this PC |
| `L` | Lyrics in the middle |
| `t` | Themes: 9 of our own, and 31 with the colours of [Omarchy](https://github.com/omacom/omarchy) |

The play, pause and skip keys on your keyboard work too, also when TermiPlay is in the background.

## Build

Needs a recent stable Rust (built with 1.100) and, for the GNU toolchain, a MinGW compiler on PATH.

```powershell
cargo build --release
```
