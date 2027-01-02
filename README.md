# TermiPlay

Spotify and YouTube in one small terminal player for Windows. It needs less than 80 MB of memory in normal use.

![TermiPlay's window: the queue on the left, the Home page in the middle, a visualizer and lyrics on the right, and the player along the bottom.](website/window.png)

- Search YouTube, and Spotify with Premium, or paste a link from Spotify, YouTube or Apple Music.
- YouTube Music, and all the rest of YouTube as sound.
- Your own music files, and YouTube songs saved to this PC.
- Playlists that mix songs from everywhere, also brought over from Spotify without Premium.
- Lyrics that follow the song, karaoke, and a practice mode.
- Equalizer, surround sound, and visualizers that move with the drums and the voice.
- The same song at the same time with people near you.
- The keyboard or the mouse for everything.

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

Press `i` to sign in, or to see what each service can do.

**YouTube** needs no account. Signing in (free or Premium) adds your own playlists and liked music. It opens a window of your default browser: sign in there, then close the window. That works with Chrome, Edge, Brave and Vivaldi. With Firefox your existing login is used; with another browser, use a cookies file.

**Spotify** only lets Premium accounts play in other programs. You sign in through the browser, and the login is kept in Windows Credential Manager. Without Premium, Spotify songs play from YouTube instead, and you can still [bring your playlists](#bring-your-playlists).

**Apple Music** needs no account here. Its sound only plays in Apple's own players, so TermiPlay takes the lists and plays the songs from YouTube, or from Spotify with Premium.

## The screen

| Part | What is in it |
| --- | --- |
| Left (`1`) | The queue: songs you added, then the rest of the list. Below it your playlists in groups that fold: on this PC, Spotify and YouTube. |
| Middle (`2`) | The pages Home, Playlists, Explore, YouTube, Spotify, This PC, Played and Settings. `R` or the refresh button gets a page again. `[` and `]` go from page to page, `H` goes Home, `esc` goes back. |
| Right (`3`) | The visualizer, and the lyrics below it. `L` shows the lyrics in the middle; click a line to go to that moment. |

**More room:** `{` folds the left side away and `}` the right side; the arrows at both ends of the top line do the same.

**Drag and drop:** drag a song onto the queue to add it, within the queue to move it, or onto one of your own playlists. Drop music files, folders or playlist files from Explorer on the window to open them.

## Bring your playlists

**From Spotify, without Premium:**

- **One playlist:** open it in the Spotify app, click a song, press `ctrl+A` and `ctrl+C`, then `ctrl+V` in TermiPlay. This way Spotify only tells the titles, so now and then a song by somebody else with the same title may play.
- **All of them:** save them with exportify.app and drop the zip on the window. Or ask Spotify for your "Account data" (under Account, Privacy) and drop that zip. Both are more exact.

Bring the same playlists in again later, and only the new songs are added. `u` takes them out again.

**From Apple Music:** paste a public link to a song, an album or a playlist, one at a time. For your whole library, drop in the file that iTunes or the Music app on a Mac makes (File, Library, Export Library). Private playlists can't be opened by link. To find missing lengths and artists, TermiPlay asks Apple for the songs by their number, and for a few by title and artist.

<details>
<summary>Going back to an older TermiPlay after using Apple Music</summary>

An older TermiPlay can't read playlists or saved songs with Apple Music songs in them. It puts the file aside as `playlists.damaged` or `library.damaged` and starts with empty ones. In `%APPDATA%\termi-play` there are copies from before the first Apple Music song. Close TermiPlay, and put `playlists.before-apple.json` in the place of `playlists.json`, and `library.before-apple.json` in the place of `library.json`. What you added since then isn't in them.

These copies, and a list of what Apple was asked, stay in that folder. So titles from a playlist you deleted can still be in them.

</details>

## All of YouTube

The YouTube page has a switch at the top: Music, or All of YouTube. On the second, press `/` to search videos, channels and playlists. You hear the sound; TermiPlay shows no picture.

Without an account you can follow channels, and that list stays on this PC. You also get topics from what you played. Signed in, you see your home page, subscriptions, Watch later and history.

Videos go into the queue, into playlists and onto this PC like songs. Shorts are hidden until you show them. Live streams can't be played.

## Save songs to this PC

Press `d` on a YouTube song to save it, or `O` on a playlist to save all of it. This PC shows the progress. Settings has the folder, file names, subfolders, cover and song details, lyrics files, how many at once, and what happens when a file is there already. Saved songs play from the file.

Spotify's songs are protected and can't be saved; the YouTube version is saved instead. YouTube's terms don't allow downloads without permission, so only save what you have the right to keep.

## Your own music

Add a folder under This PC, or drop it on the window. MP3, FLAC, M4A, AAC, OGG and WAV files work.

## While music plays

These are under Settings:

- **Fade on a switch:** when you choose another song in the middle of one, the old song fades out over 2 seconds. Up to 12, or off.
- **Smooth change:** one song fades into the next, over up to 12 seconds. Off at first. Two songs that Spotify itself plays, one after the other, change without it.
- **Never stop:** similar songs from YouTube follow when the queue ends.
- **Skip talking:** leaves out intros and talking in music videos, as marked by the users of SponsorBlock.
- **Lyrics:** come from lrclib.net.

For lyrics, TermiPlay sends the song's title, artist and length to lrclib.net. For skipping, it sends four characters made from the video's number, which don't tell which video it is. Both can be turned off.

**See the loud parts:** the line above the player is thicker where the song is loud, so you can find the chorus and click it. Songs on this PC show it soon after they start. Others fill it in as they play, and TermiPlay remembers it.

**On the beat:** with Smooth change on, the next song starts on a beat of the one that ends, and both run at the same speed for at most 8 seconds. This needs a clear beat in both songs, and speeds that are close. TermiPlay must also have heard both before, or find them on this PC. Otherwise you get the ordinary fade, and that is often the case. A song that you choose yourself always comes with the ordinary fade. The switch is in the settings, under Smooth change.

## Describe what you want to hear

Press `W` and type what you feel like: "calm, no singing, 2 hours" or "over 120 bpm for an hour, not sad". TermiPlay makes a queue from your own songs: saved songs, playlists made here, music on this PC, and what you played before.

It understands mood, tempo, singing, length, artists and "not". It doesn't know kinds of music such as rock or jazz. It tells you which words it didn't understand, and asks you to say it differently when a wish can mean two things. Whether somebody sings is often a guess, and sometimes wrong.

<details>
<summary>How it gets to know your songs</summary>

It learns from every song you play. Once you have opened this page, it also listens to the music on this PC in the background, without a sound. It does that only while the PC is plugged in, and only for files on built-in drives. The page shows how far it is. **Listen ahead** in Settings turns it off. A damaged file that made TermiPlay close is left out from then on, and you are told its name once. Nothing of it leaves your PC.

</details>

## Karaoke and practice

**Karaoke:** press `y`, and the singer gets quieter. If the song has lyrics, they open in the middle. Press `y` again to bring the singer back. **Singer down** in Settings sets how much of the voice goes.

**Repeat a part:** press `X` where it starts and again where it ends. It repeats until you press `X` once more. Parts up to 45 seconds repeat without a gap.

**Speed and pitch:** press `Y`. The speed goes from 50 to 150% and the pitch stays the same; the pitch goes up or down by up to 6 half steps and the speed stays the same. Both stay for the next songs, until you set them back or close TermiPlay.

## Focus timer

Press `N` for work and breaks in turns: 25 and 5 minutes, 50 and 10, or your own lengths. In a break the music fades down and waits, or one of your own playlists plays. Afterwards your music goes on with the same song at the same place.

If you choose other music in a break, it plays on, and `N` has a row that takes you back to your work queue. If the sleep timer stops the music, the focus timer ends too.

## Listen together

Press `C` to hear the same songs at the same time as people near you. One person opens a room and tells the others its code. Up to seven others press `C` and type it. Everybody follows the room's song, place and pauses, and can add songs with `a`. Your own queue waits, and comes back when you leave.

It works on the same network, or by Bluetooth between PCs that are paired in Windows. It doesn't work over the internet.

Everybody plays from their own accounts. A song that somebody can't play is looked for on YouTube. If it isn't there, that person waits for the next one.

<details>
<summary>What the others see, and who can come in</summary>

- The others see the name you chose, this song, its place and the next 20 songs. For a file without a title, they see its file name. Sound is never sent.
- Only PCs on the same network can reach the room, only the code lets them in, and what is sent is encrypted. Everybody with the code can add songs or pass the code on. A new room has a new code.
- On a public, company or VPN network TermiPlay asks first, because strangers may be on it, and with a VPN they can be anywhere. If Windows calls your home network public, set it to private.
- Windows may ask about its firewall. Allow the kind of network you are on.
- If your sound is a little early or late, as with some wireless speakers, move it on the same page.
- In a room the speed, the pitch and repeating a part are off.

</details>

## New in version 0.3.0

**Even loudness:** quiet and loud songs sound equally loud. TermiPlay measures each song while it plays, so a new one gets there slowly the first time, and is right from the start after that. Songs that Spotify itself plays are evened out by Spotify's own player. Turn it off in Settings or in the equalizer (`E`).

**Smart playlists** fill themselves. On the Playlists page choose Smart playlist, then start from Most played, Long not heard or Added lately, or choose up to six rules: how often and when played, when added, artist, title, length, mood, tempo, singing, or on this PC. Press `O` in the list to change its rules, or to freeze it. TermiPlay notes when a song was added from this version on. It knows mood, tempo and singing only for songs it has listened to.

**Offline playlists:** open a playlist of your own or one from YouTube, press `O` and choose "Keep it offline". TermiPlay tells you how many songs that is and how much space they need, and starts after your yes. Songs you add later are saved too. Under Settings you decide whether it may do that on battery and with limited data. Songs you take out of the playlist stay on your PC until you let TermiPlay move them to the Recycle Bin. Songs of Spotify and Apple Music can't be kept offline.

**Followed artists:** press `o` on a song and choose Follow, or open "Artists you follow" at the end of Home. New singles and albums then show on Home. TermiPlay looks at YouTube Music at most once a day, without an account, and not by itself on battery or with limited data. You can follow up to 100 artists, and the list stays on this PC.

**Podcasts:** open the Podcasts page and press `/` to find one by name, or paste the address of its feed. You need no account. An episode goes on where it stopped, and each podcast keeps its own speed. `,` goes back 15 seconds, `.` goes on 30. Names are looked up in Apple's list; everything else comes straight from the podcast. Episodes can't be saved to this PC, and the few in the Ogg format can't be played.

**ListenBrainz and Last.fm:** TermiPlay can add the songs you hear to your list there. It is off until you sign in: press `i`, then "ListenBrainz and Last.fm". It sends title, artist, album if known, length and time, and nothing else. This includes YouTube videos and names taken from your files. A private switch stops it for as long as you like. Last.fm needs a free key of your own.

**Headphones:** the last line shows what you listen on: speakers, wired or USB headphones, a screen, Bluetooth, or a sound output Windows doesn't describe. For earphones with a case it shows the battery of the left one, the right one and the case, for other Bluetooth headphones the one number that Windows knows. Press `U`, or click it, for the page with their own switches, such as noise cancelling. TermiPlay only connects to headphones that are paired with this PC and play its sound, and only to models it knows; to others it sends nothing. Of AirPods it shows the battery; their noise cancelling can only be switched here if you have installed PodPC, a program by somebody else. TermiPlay keeps the connection while you listen with them, because the battery in the last line needs it. With some models their app on your phone can't connect meanwhile: turn off "Connect to the headphones" on that page then. Headphones in the jack are shown as speakers when Windows can't tell them apart. The connection to the earphones has not yet been tried with real ones.

**What TermiPlay does by itself around headphones.** The first three are switches under Settings.

- **Earphone out** (on): the music pauses when you take an earphone out, and goes on when it is back. It doesn't go on if you pressed anything meanwhile, or after ten minutes. This works with earphones that tell whether they are worn.
- **Headphones gone** (on): when headphones are unplugged, switched off or out of reach, the music pauses instead of playing from the speakers. Press space to go on. It keeps playing if you choose another output in Windows yourself. Some PCs have one output for speakers and jack; there TermiPlay can't notice.
- **Own volume** (off): each output keeps its own volume, equalizer and surround. A new output starts with what is set now, but never above 100%. TermiPlay keeps a code for each output, not its name or address.
- **Time left:** the page under `U` says about how long the battery lasts, once it has fallen for a while, and not while it charges.
- **Noise control:** `F` goes to the next one your headphones have, and says which one they report.
- **Connect and disconnect:** the page under `U` lists the Bluetooth headphones and speakers that are paired with this PC. Press `enter` on one. TermiPlay asks Windows' own Bluetooth sound driver, and tells you if nothing came of it. New ones are paired in Windows' settings.

None of these six has been tried with real earphones yet.

<details>
<summary><b>Which earphones work, and how well</b></summary>

What works depends on the model. A switch only shows once your earphones have reported it. **Nothing here was tried by us with real ones.** It was built from what other people measured and published; [the credits](src/buds/CREDITS.md) name them and say which models they tried. If something is wrong with yours, please open an issue.

| Brand | Battery | Noise control |
| --- | --- | --- |
| Nothing, CMF | left, right, case | most models |
| OnePlus, OPPO, realme | left, right, case | many models; some only switch while you wear them |
| Samsung Galaxy Buds | left, right, case | most models; the first Buds and Buds+ have ambient sound only, Buds Live none here |
| Sony | left, right, case, or one | WH-1000XM2 to XM5, WF-1000XM5, WF-C700N, WH-CH720N, WH-ULT900N, WH-XB900N. WF-1000XM4: battery and equalizer only |
| Apple AirPods, Beats | left, right, case, or one; in steps of 10% | AirPods only, and only with PodPC installed |
| Bose | left, right, case, or one | QC35, 700, QuietComfort and QC Ultra. Not the QuietComfort Earbuds of 2024 |
| Sennheiser | left, right, case, or one | MOMENTUM, ACCENTUM, HDB 630 |
| Soundcore | 46 models | 21 of them |
| JBL | 48 models, if Windows has paired their Bluetooth LE side too | 32 of them |
| Huawei | 24 models | 15 of them |
| Honor | 7 models | Earbuds 3 Pro |
| boAt | 37 models | many of them |
| Boult, GOBOULT | models with a Bluetrum chip | yes |
| QCY | about 130 models | where the numbers are known |
| SoundPEATS, EarFun, Technics, Baseus, Google Pixel Buds | yes | most models |
| Xiaomi, Redmi | Redmi Buds 6 Lite | Redmi Buds 6 Lite |
| Others with Google Fast Pair | left, right, case | no |
| All other Bluetooth headphones | the one number Windows knows, if any | no |

Not possible so far: Noise, Jabra, Skullcandy, 1MORE, Edifier, Moondrop, TOZO, Motorola and the other Xiaomi and Redmi models, beyond the last two lines of the table. Too little is known openly about them, or it may not be used.

</details>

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

Press `ctrl+V`, or the right mouse button, to paste a YouTube, Spotify or Apple Music link to a song or a playlist. Album links from Spotify and Apple Music work too.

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

- **Best version:** press `B` on a song to see other copies of the same recording, the best one first. Each says why. Play one, or put it in the place of yours in a playlist or in Saved songs. With Spotify Premium, Spotify's copies are there too.
- **Repair:** songs vanish from YouTube. Open one of your own playlists, press `O` and choose **Find songs that no longer play**. TermiPlay looks for the same recording elsewhere and shows what it would replace. Nothing changes until you say yes, and `u` brings everything back. Long lists take a while; if you stop, or YouTube refuses, you can go on later.
- **Carry over:** make a copy of a playlist with every song from the other service.
- **Save to your account:** the services only allow this through your own free key. Press `i` and choose the service for the steps. The Spotify key needs Premium.
- **Export** to `Music\TermiPlay` as JSON (TermiPlay's own format, which keeps everything), M3U8 or CSV.
- **Import** those, CSV files from Exportify, TuneMyMusic or Soundiiz, or a text file with one "artist - title" or song address per line. A song that the file doesn't name exactly has to be searched for.

## Volume

The volume goes up to 200%. 100% is the sound as recorded. Above that, a limiter keeps loud parts from breaking up. Turn the limiter off in the equalizer (`E`) for the loudest sound, as in VLC; loud parts then distort.

## Hearing profile

Most people hear some pitches less well than others, and not the same with both ears. Press `E` and choose **Hearing profile**. For about a minute you hear quiet tones, first left, then right. Press `space` each time you begin to hear one; any other key stops the test. TermiPlay then lifts the pitches you hear less well, a little, and for each ear by itself. You can switch it off and on to compare, or delete it.

Use headphones, and turn the volume of Windows or your headphones low first. Your music waits after the test: set the volume back before you start it.

## Colours and light

`t` opens 40 themes: 9 of our own, and 31 with the colours of [Omarchy](https://github.com/omacom/omarchy). The theme **Cover** takes its colours from the cover of the song that plays.

**Ambient light** in Settings (off, soft or full) puts a glow in the cover's colours around the edges of the window. It moves with the music. It works with every theme except Terminal. Set **Effects** to "calm" for slower light, or to "off" for none.

`v` opens 24 visualizers. Some show the notes, others the kick drum, the snare, the hi-hats and the voice.

## More keys

| Key | What it does |
| --- | --- |
| `/` or `ctrl+E` | Search |
| `E` `S` | Equalizer and hearing profile, surround sound |
| `v` `z` | Visualizers, full screen |
| `W` | Describe what you want to hear |
| `y` | Karaoke |
| `X` `Y` | Repeat a part, speed and pitch |
| `N` | Focus timer |
| `C` | Listen together |
| `B` | The best version of a song |
| `U` `F` | Headphones, their next noise control |
| `T` | Stop after this song, or a sleep timer |
| `M` | A mix from a YouTube song |
| `d` | Save the song to this PC |
| `L` | Lyrics in the middle |
| `t` | Themes |

The play, pause and skip keys on your keyboard work too, also when TermiPlay is in the background.

## Limits

**Needs Spotify Premium:** searching Spotify, sound from Spotify itself, signing in to Spotify, and saving playlists to your Spotify account.

**Nobody has tried yet:**

- Listening together with two real PCs in a room, and the Bluetooth link.
- The signed-in pages of All of YouTube with a real account.
- Signing in to Apple Music. It is prepared, but hidden.
- Not yet tried: earphones of any brand with real ones, sending plays to ListenBrainz and Last.fm with real accounts, and saving songs for offline while Spotify itself plays.

**Good to know:**

- Karaoke leaves a part of the voice. It only works for songs recorded with the voice in the middle, and other instruments in the middle get quieter too. Mono songs stay as they are.
- The hearing test isn't a medical test. It can't say how good your hearing is.
- Words in languages other than English are mostly not understood in descriptions.
- Memory can go over 80 MB for a short time when you bring in a very large Apple library file while a YouTube song is being looked up.
- Don't run an old and a new TermiPlay at the same time. Playlists can get lost.

## Build

Needs a recent stable Rust (built with 1.100) and, for the GNU toolchain, a MinGW compiler on PATH.

```powershell
cargo build --release
```
