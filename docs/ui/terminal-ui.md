# Expected terminal UI

termi-play has **one landscape screen that fills the window**. There are no pages, and the screen itself never scrolls. Longer lists move inside their own pane. Everything works with the mouse or the keyboard.

**This is the plan from before building.** The player has since gained surround sound (`S`), your own playlists (`o`, `O`), a new logo and a 14th visualizer, and its name on screen is TermiPlay. The layout changed too: the queue is on the left, the middle has the pages Home, Playlists, Explore, This PC, Played and Settings, and the lyrics are under the visualizer. The README describes it. Press `?` in the player for the current keys.

**Try the clickable mockup.** It needs Node, makes no sound and uses example data. It is throwaway and not part of the player:

```powershell
node docs\ui\preview.js
```

The pictures below show that screen at different moments. Songs, times, accounts and memory figures are examples, not measurements. Text pictures can't show colours or logos: where you see `SP` and `YT`, the real window shows the Spotify and YouTube logos, or the song's cover in the player.

## Playing

Search on top, your library on the left, the open list in the middle, a live visualizer and what plays next on the right, and the player along the bottom.

```text
 termi-play mockup   /  Search songs and artists, or paste a link                                   E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  2 Late drive                                                                 42 songs │  Bars        1/13        z full screen
                    │                                                                                        │
 SP  SPOTIFY        │▅▅ +  SP  Nightcall                                Kavinsky                       4:18  │
   Liked songs      │ ► +  SP  Midnight City                            M83                            4:03  │
   Late drive     ♪ │   +  SP  Resonance                                HOME                           3:32  │
   Focus            │   +  SP  The Less I Know the Better               Tame Impala                    3:36  │                ▂▂ ▂▂
   Monsoon          │   +  SP  Instant Crush                            Daft Punk                      5:37  │ ▁▁          ▁▁ ██ ██ ▁▁          ▁▁
                    │   +  SP  Genesis                                  Grimes                         4:15  │ ▄▄ ▆▆          ██ ██          ▆▆ ▄▄
 YT  YOUTUBE        │   +  SP  Redbone                                  Childish Gambino               5:26  │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Saved tracks     │   +  SP  Let It Happen                            Tame Impala                    7:47  │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Live sessions    │   +  SP  Borderline                               Tame Impala                    3:57  │
   Lofi             │   +  SP  Oblivion                                 Grimes                         4:11  │  3 Up next
                    │   +  SP  Digital Love                             Daft Punk                      4:58  │
   + Add a link     │   +  SP  Wait                                     M83                            5:43  │ ADDED BY YOU               ↑  ↓  clear
                    │   +  SP  Starboy                                  The Weeknd                     3:50  │   x  YT  Removed upload        failed
                    │   +  SP  Electric Feel                            MGMT                           3:49  │   x  YT  Come As You Are (Li…    4:13
                    │   +  SP  Kids                                     MGMT                           5:02  │   x  YT  Kesariya                4:28
                    │   +  SP  Intro                                    The xx                         2:07  │
                    │   +  SP  Teardrop                                 Massive Attack                 5:30  │ THEN FROM LATE DRIVE
                    │   +  SP  Roads                                    Portishead                     5:02  │      SP  Midnight City           4:03
                    │   +  SP  Strobe                                   deadmau5                      10:37  │      SP  Resonance               3:32
                    │   +  SP  Shelter                                  Porter Robinson                3:38  │      SP  The Less I Know the…    3:36
                    │   +  SP  Porcelain                                Moby                           4:01  │      SP  Instant Crush           5:37
                    │   +  SP  Sunset Lover                             Petit Biscuit                  3:57  │      SP  Genesis                 4:15
                    │   +  SP  Open Eye Signal                          Jon Hopkins                    7:48  │      Show 36 more
                    │   +  SP  Innerbloom                               RUFUS DU SOL                   9:38  │
                    │      18 more below                                                                     │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:54  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━─────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 enter  play   a  add   A  play next   tab  next pane                                                                                    ?  all keys
```

## Searching

Type and the first result is already selected. Up and down choose another, and enter plays it.

```text
 termi-play mockup   /  come as you are_                                                            E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  2 Results                                                                   esc close │  Bars        1/13        z full screen
                    │                                                                                        │
 SP  SPOTIFY        │ SP  SPOTIFY                                                                  3 results │
   Liked songs      │ ► +  SP  Come As You Are                          Nirvana                        3:38  │
   Late drive     ♪ │   +  SP  Come As You Are (Remastered)             Nirvana                        3:39  │    ▄▄          ▁▁ ▁▁          ▄▄
   Focus            │   +  SP  Come As You Are                          Crowder                        4:39  │    ██                         ██
   Monsoon          │                                                                                        │    ██    ▇▇             ▇▇    ██
                    │                                                                                        │ ▂▂ ██ ▁▁ ██    ▃▃ ▃▃    ██ ▁▁ ██ ▂▂
 YT  YOUTUBE        │                                                                                        │ ██ ██ ██ ██ ▇▇ ██ ██ ▇▇ ██ ██ ██ ██
   Saved tracks     │                                                                                        │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Live sessions    │                                                                                        │
   Lofi             │ YT  YOUTUBE                                                                  3 results │  3 Up next
                    │   +  YT  Come As You Are (Live)                   Nirvana                        4:13  │
   + Add a link     │   +  YT  Come As You Are (Official Video)         Nirvana                        3:45  │ ADDED BY YOU
                    │   +  YT  Come As You Are, acoustic cover          Example Channel                3:51  │   x  YT  Removed upload        failed
                    │                                                                                        │   x  YT  Come As You Are (Li…    4:13
                    │                                                                                        │   x  YT  Kesariya                4:28
                    │                                                                                        │
                    │                                                                                        │ THEN FROM LATE DRIVE
                    │                                                                                        │      SP  Midnight City           4:03
                    │                                                                                        │      SP  Resonance               3:32
                    │                                                                                        │      SP  The Less I Know the…    3:36
                    │                                                                                        │      SP  Instant Crush           5:37
                    │                                                                                        │      SP  Genesis                 4:15
                    │                                                                                        │      Show 36 more
                    │                                                                                        │
                    │                                                                                        │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:55  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━╸────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 enter  play   up/down  choose   ctrl+U  clear   esc  close
```

## Editing up next

Songs you added can be moved with the arrows, removed with x, or cleared. Every change can be undone.

```text
 termi-play mockup   /  Search songs and artists, or paste a link                                   E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  2 Late drive                                                                 42 songs │  Bars        1/13        z full screen
                    │                                                                                        │
 SP  SPOTIFY        │▅▅ +  SP  Nightcall                                Kavinsky                       4:18  │
   Liked songs      │   +  SP  Midnight City                            M83                            4:03  │
   Late drive     ♪ │   +  SP  Resonance                                HOME                           3:32  │
   Focus            │   +  SP  The Less I Know the Better               Tame Impala                    3:36  │                ▂▂ ▂▂
   Monsoon          │   +  SP  Instant Crush                            Daft Punk                      5:37  │ ▁▁          ▁▁ ██ ██ ▁▁          ▁▁
                    │   +  SP  Genesis                                  Grimes                         4:15  │ ▄▄ ▆▆          ██ ██          ▆▆ ▄▄
 YT  YOUTUBE        │   +  SP  Redbone                                  Childish Gambino               5:26  │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Saved tracks     │   +  SP  Let It Happen                            Tame Impala                    7:47  │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Live sessions    │   +  SP  Borderline                               Tame Impala                    3:57  │
   Lofi             │   +  SP  Oblivion                                 Grimes                         4:11  │  3 Up next
                    │   +  SP  Digital Love                             Daft Punk                      4:58  │
   + Add a link     │   +  SP  Wait                                     M83                            5:43  │ ADDED BY YOU               ↑  ↓  clear
                    │   +  SP  Starboy                                  The Weeknd                     3:50  │   x  YT  Removed upload        failed
                    │   +  SP  Electric Feel                            MGMT                           3:49  │ ► x  YT  Come As You Are (Li…    4:13
                    │   +  SP  Kids                                     MGMT                           5:02  │   x  YT  Kesariya                4:28
                    │   +  SP  Intro                                    The xx                         2:07  │
                    │   +  SP  Teardrop                                 Massive Attack                 5:30  │ THEN FROM LATE DRIVE
                    │   +  SP  Roads                                    Portishead                     5:02  │      SP  Midnight City           4:03
                    │   +  SP  Strobe                                   deadmau5                      10:37  │      SP  Resonance               3:32
                    │   +  SP  Shelter                                  Porter Robinson                3:38  │      SP  The Less I Know the…    3:36
                    │   +  SP  Porcelain                                Moby                           4:01  │      SP  Instant Crush           5:37
                    │   +  SP  Sunset Lover                             Petit Biscuit                  3:57  │      SP  Genesis                 4:15
                    │   +  SP  Open Eye Signal                          Jon Hopkins                    7:48  │      Show 36 more
                    │   +  SP  Innerbloom                               RUFUS DU SOL                   9:38  │
                    │      18 more below                                                                     │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:54  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━─────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 enter  play   x  remove   J/K  move   tab  next pane                                                                                    ?  all keys
```

## Starting a YouTube song

The old song keeps playing until the new one is ready.

```text
 termi-play mockup   /  kes                                                                         E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  2 Results                                                                   esc close │  Bars        1/13        z full screen
                    │                                                                                        │
 SP  SPOTIFY        │ SP  SPOTIFY                                                                            │
   Liked songs      │   Nothing on Spotify matches.                                                          │
   Late drive     ♪ │                                                                                        │    ▄▄          ▁▁ ▁▁          ▄▄
   Focus            │                                                                                        │    ██                         ██
   Monsoon          │                                                                                        │    ██    ▇▇             ▇▇    ██
                    │                                                                                        │ ▂▂ ██ ▁▁ ██    ▃▃ ▃▃    ██ ▁▁ ██ ▂▂
 YT  YOUTUBE        │                                                                                        │ ██ ██ ██ ██ ▇▇ ██ ██ ▇▇ ██ ██ ██ ██
   Saved tracks     │                                                                                        │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Live sessions    │                                                                                        │
   Lofi             │ YT  YOUTUBE                                                                   1 result │  3 Up next
                    │ ► +  YT  Kesariya                                 Arijit Singh                   4:28  │
   + Add a link     │                                                                                        │ ADDED BY YOU               ↑  ↓  clear
                    │                                                                                        │   x  YT  Removed upload        failed
                    │                                                                                        │   x  YT  Come As You Are (Li…    4:13
                    │                                                                                        │   x  YT  Kesariya                4:28
                    │                                                                                        │
                    │                                                                                        │ THEN FROM LATE DRIVE
                    │                                                                                        │      SP  Midnight City           4:03
                    │                                                                                        │      SP  Resonance               3:32
                    │                                                                                        │      SP  The Less I Know the…    3:36
                    │                                                                                        │      SP  Instant Crush           5:37
                    │                                                                                        │      SP  Genesis                 4:15
                    │                                                                                        │      Show 36 more
                    │                                                                                        │
                    │                                                                                        │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:55  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━╸────────────────────────────────────────────────────────────────────     4:18
 ⠋ Starting YT  Kesariya  Arijit Singh                                                                                    finding audio  1 s  cancel
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 enter  play   a  add   A  play next   esc  close                                                                                        ?  all keys
```

## Choosing a visualizer

Press v. The visualizer on the right changes as you move through the list.

```text
 termi-play mockup   /  Search songs and artists, or paste a link                                   E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  Visualizers                                                                 esc close │  Cassette    4/13        z full screen
                    │                                                                                        │    ⢰⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⢲
 SP  SPOTIFY        │   Bars           Low to high notes, from the floor                                     │    ⢸          Nightcall           ⢸
   Liked songs      │   Scope          The shape of the sound                                                │    ⢸                              ⢸
   Late drive     ♪ │   Meters         Two needle dials, left and right                                      │    ⢸      ⣤⠶⣒⣒⠶⣄       ⡠⠔⣒⡲⢄⡀     ⢸
   Focus            │ ► Cassette       Tape that winds as the song plays                                     │    ⢸     ⣾⢱⢪⣴⢢⡕⡜⣧     ⡎⡔⣭⢲⣮⢣⢱     ⢸
   Monsoon          │   Rain           Rainfall with a splash on each beat                                   │    ⢸     ⣿⢸⠸⣺⡱⢇⣇⡿     ⡇⢇⢗⣹⡾⣸⢸     ⢸
                    │   Mirror         Bars from the middle, up and down                                     │    ⢸     ⠈⠷⣝⣒⣒⣥⠞⠁     ⠘⠪⣑⣒⣪⠕⠃     ⢸
 YT  YOUTUBE        │   Sunburst       Rays around a turning circle                                          │    ⢸       ⢀⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⡀       ⢸
   Saved tracks     │   Ripples        A ring for every beat                                                 │    ⠸⠤⠤⠤⠤⠤⠤⠴⠥⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠬⠦⠤⠤⠤⠤⠤⠤⠼
   Live sessions    │   Waterfall      The last few seconds as a colour map                                  │
   Lofi             │   Stars          Flying through stars                                                  │  3 Up next
                    │   Fire           Flames that rise with the music                                       │
   + Add a link     │   Vinyl          A record that spins as the song plays                                 │ ADDED BY YOU               ↑  ↓  clear
                    │   Skyline        A city that lights up                                                 │   x  YT  Removed upload        failed
                    │                                                                                        │   x  YT  Come As You Are (Li…    4:13
                    │                                                                                        │   x  YT  Kesariya                4:28
                    │                                                                                        │
                    │                                                                                        │ THEN FROM LATE DRIVE
                    │                                                                                        │      SP  Midnight City           4:03
                    │                                                                                        │      SP  Resonance               3:32
                    │                                                                                        │      SP  The Less I Know the…    3:36
                    │                                                                                        │      SP  Instant Crush           5:37
                    │                                                                                        │      SP  Genesis                 4:15
                    │                                                                                        │      Show 36 more
                    │                                                                                        │
                    │                                                                                        │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:54  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━─────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 up/down  try   enter  keep   esc  go back                                                                                               ?  all keys
```

## Visualizer on the full screen

Press z. This is Cassette: the tape moves from the left reel to the right as the song plays.

```text
 termi-play mockup   /  Search songs and artists, or paste a link                                   E Equalizer   v Visualizer   t Theme   i Accounts
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
  Cassette    4/13                                                                                                                          esc close

                               ⢰⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⢲
                               ⢸                                                                                      ⢸
                               ⢸                                                                                      ⢸
                               ⢸                                      Nightcall                                       ⢸
                               ⢸                                       Kavinsky                                       ⢸
                               ⢸                                                                                      ⢸
                               ⢸                                                                                      ⢸
                               ⢸                                                                                      ⢸
                               ⢸                      ⢀⣀⣀⡠⣀⣀⣀                                                         ⢸
                               ⢸                  ⢀⣠⡶⢞⣛⠭⠭⠭⠭⠭⢍⣛⠶⣦⣀                      ⣀⢤⣒⠾⠭⠭⠭⠽⢖⣢⢄⡀                   ⢸
                               ⢸                 ⣰⠞⡣⢎⡭⣒⠭⠭⠭⠭⠭⣕⡲⢝⠪⡙⢶⡀                 ⢀⡠⡪⢎⡭⣒⠭⠭⠭⠭⠭⣕⡲⢝⠪⡢⣀                 ⢸
                               ⢸               ⢀⢼⢪⢊⠔⡵⣪⢕⡫⠭⠭⠭⠭⣒⠮⡣⡕⣌⢆⢻⢄               ⢀⢮⢊⠔⡵⣪⢕⡫⠭⠭⠭⠭⣒⠮⡣⡕⣌⢎⢆                ⢸
                               ⢸               ⣸⢃⢎⠎⡞⡜⡴⣩⠚⠉⢹⠉⠑⠦⡓⡝⡌⣎⣆⢇⢿⡀              ⣎⢎⠎⡞⡜⡴⣩⠚⠉⢹⠉⠑⠦⡓⡝⡌⣎⣆⢏⡆               ⢸
                               ⢸               ⣿⢸⢸⢸⢸⢸⢰⠉⠒⢄⣸⣀⠤⠒⢹⢹⢸⢸⢸⢸⢸⡇             ⢸⢸⢸⢸⢸⢸⢰⠉⠒⢄⣸⣀⠤⠒⢹⢹⢸⢸⢸⢸⢸               ⢸
                               ⢸               ⣿⢸⢸⢸⢸⢸⢸⢀⡠⠔⢺⠒⠤⡀⢸⢸⢸⢸⢸⢸⢸⡇             ⢸⢸⢸⢸⢸⢸⢸⢀⡠⠔⢺⠒⠤⡀⢸⢸⢸⢸⢸⢸⢸               ⢸
                               ⢸               ⢻⡜⡜⡌⢎⢎⢢⡱⢄ ⢸ ⢀⡬⡣⢇⢎⡎⡎⡜⣼⠃              ⡟⡜⡌⢎⢎⢢⡱⢄ ⢸ ⢀⡬⡣⢇⢎⡎⡎⡜⡇               ⢸
                               ⢸               ⠘⢷⡼⡜⢎⢪⡱⢜⡒⠭⠭⠭⢥⣊⠕⡣⢎⢎⡜⣱⠟               ⠈⡾⡜⢎⢪⡱⢜⡒⠭⠭⠭⢥⣊⠕⡣⢎⢎⡜⡏                ⢸
                               ⢸                ⠈⢻⣎⡣⣕⠮⣓⡪⠭⠭⠭⠥⣒⡩⢚⡱⢪⣼⠋                 ⠈⠪⣣⣕⠮⣓⡪⠭⠭⠭⠥⣒⡩⢚⣱⡪⠊                 ⢸
                               ⢸                  ⠈⠛⢶⣝⣒⠫⠭⠭⠭⠭⢖⣪⣭⠞⠋                     ⠈⠑⠿⢖⣫⠭⠭⠭⢭⣖⠮⠟⠉                   ⢸
                               ⢸                     ⠈⠉⠛⠛⠛⠛⠛⠋⠉                             ⠉⠉⠉⠁                       ⢸
                               ⢸                                                                                      ⢸
                               ⢸                       ⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀                       ⢸
                               ⢸                     ⢠⠊                                        ⠑⡄                     ⢸
                               ⢸                   ⢀⠔⠁                                          ⠈⠢⡀                   ⢸
                               ⠸⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠮⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠵⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠼
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:54  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━─────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 V  next   b  back   v  choose   esc  close                                                                                              ?  all keys
```

## Choosing a theme

Press t. Moving through the list shows each theme on the whole screen. Enter keeps it; esc brings the old one back.

```text
 termi-play mockup   /  Search songs and artists, or paste a link                                   E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  Themes                                                                      esc close │  Bars        1/13        z full screen
                    │                                                                                        │
 SP  SPOTIFY        │   Festival       Bright and colourful                                     ████████████ │
   Liked songs      │ ► Amber          Warm charcoal                                            ████████████ │
   Late drive     ♪ │   Midnight       Deep blue, dark room                                     ████████████ │
   Focus            │   Monsoon        Green-grey, soft                                         ████████████ │                ▂▂ ▂▂
   Monsoon          │   Paper          Light, bright room                                       ████████████ │ ▁▁          ▁▁ ██ ██ ▁▁          ▁▁
                    │   High contrast  Strongest text                                           ████████████ │ ▄▄ ▆▆          ██ ██          ▆▆ ▄▄
 YT  YOUTUBE        │   Terminal       Your own colours                                                      │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Saved tracks     │                                                                                        │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Live sessions    │ In use: Festival                                                                       │
   Lofi             │                                                                                        │  3 Up next
                    │                                                                                        │
   + Add a link     │                                                                                        │ ADDED BY YOU               ↑  ↓  clear
                    │                                                                                        │   x  YT  Removed upload        failed
                    │                                                                                        │   x  YT  Come As You Are (Li…    4:13
                    │                                                                                        │   x  YT  Kesariya                4:28
                    │                                                                                        │
                    │                                                                                        │ THEN FROM LATE DRIVE
                    │                                                                                        │      SP  Midnight City           4:03
                    │                                                                                        │      SP  Resonance               3:32
                    │                                                                                        │      SP  The Less I Know the…    3:36
                    │                                                                                        │      SP  Instant Crush           5:37
                    │                                                                                        │      SP  Genesis                 4:15
                    │                                                                                        │      Show 36 more
                    │                                                                                        │
                    │                                                                                        │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:54  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━─────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 up/down  try   enter  keep   esc  go back                                                                                               ?  all keys
```

## Equalizer

Press E. Left and right change a band, or click anywhere on its line. The visualizer reacts as you change it.

```text
 termi-play mockup   /  Search songs and artists, or paste a link                                   E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  Equalizer                                                                   esc close │  Bars        1/13        z full screen
                    │                                                                                        │
 SP  SPOTIFY        │   Equalizer   on                                                                       │
   Liked songs      │ ► Preset      ◄ Rock          ►                                                        │
   Late drive     ♪ │                                                                                        │                ▂▂ ▂▂
   Focus            │   31 Hz      ────────────────────────━━━━━━━━━━┃──────────────   +5 dB                 │       ▃▃    ▁▁ ██ ██ ▁▁    ▃▃
   Monsoon          │   62 Hz      ────────────────────────━━━━━━━━┃────────────────   +4 dB                 │    ▆▆ ██    ▆▆ ██ ██ ▆▆    ██ ▆▆
                    │   125 Hz     ────────────────────────━━━━┃────────────────────   +2 dB                 │    ██ ██ ▃▃ ██ ██ ██ ██ ▃▃ ██ ██
 YT  YOUTUBE        │   250 Hz     ──────────────────────┃━━────────────────────────   -1 dB                 │    ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Saved tracks     │   500 Hz     ────────────────────┃━━━━────────────────────────   -2 dB                 │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Live sessions    │   1 kHz      ──────────────────────┃━━────────────────────────   -1 dB                 │
   Lofi             │   2 kHz      ────────────────────────━━━━┃────────────────────   +2 dB                 │  3 Up next
                    │   4 kHz      ────────────────────────━━━━━━━━┃────────────────   +4 dB                 │
   + Add a link     │   8 kHz      ────────────────────────━━━━━━━━━━┃──────────────   +5 dB                 │ ADDED BY YOU               ↑  ↓  clear
                    │   16 kHz     ────────────────────────━━━━━━━━━━┃──────────────   +5 dB                 │   x  YT  Removed upload        failed
                    │                                                                                        │   x  YT  Come As You Are (Li…    4:13
                    │      Set every band to 0                                                               │   x  YT  Kesariya                4:28
                    │                                                                                        │
                    │                                                                                        │ THEN FROM LATE DRIVE
                    │                                                                                        │      SP  Midnight City           4:03
                    │                                                                                        │      SP  Resonance               3:32
                    │                                                                                        │      SP  The Less I Know the…    3:36
                    │                                                                                        │      SP  Instant Crush           5:37
                    │                                                                                        │      SP  Genesis                 4:15
                    │                                                                                        │      Show 36 more
                    │                                                                                        │
                    │                                                                                        │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer Rock
           1:55  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━╸────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 left/right  change   enter  change   up/down  next band   esc  close                                                                    ?  all keys
```

## Accounts

Shown on first run, and later with i. Each service works without the other.

```text
 termi-play mockup   /  Search songs and artists, or paste a link                                   E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  Accounts                                                                    esc close │  Bars        1/13        z full screen
                    │                                                                                        │
 SP  SPOTIFY        │   SP       Spotify   signed in                                                         │
   Liked songs      │          ► Sign out of Spotify                                                         │
   Late drive     ♪ │            Needs Spotify Premium. Signing in opens your browser once.                  │
   Focus            │                                                                                        │                ▂▂ ▂▂
   Monsoon          │   YT       YouTube   ready, no account needed                                          │ ▁▁          ▁▁ ██ ██ ▁▁          ▁▁
                    │            Connect YouTube Premium                                                     │ ▄▄ ▆▆          ██ ██          ▆▆ ▄▄
 YT  YOUTUBE        │            Premium adds higher audio quality where YouTube offers it. It uses your     │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Saved tracks     │            login from Firefox or a cookies file.                                       │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Live sessions    │            It also uses about 390 MB for some seconds per song, and YouTube could      │
   Lofi             │            restrict the account.                                                       │  3 Up next
                    │                                                                                        │
   + Add a link     │   AM       Apple Music   not available                                                 │ ADDED BY YOU               ↑  ↓  clear
                    │                                                                                        │   x  YT  Removed upload        failed
                    │            Apple's playback tools are made for its own platforms and for web pages,    │   x  YT  Come As You Are (Li…    4:13
                    │            so termi-play can't play it.                                                │   x  YT  Kesariya                4:28
                    │                                                                                        │
                    │ Memory in use: 46 MB (example)                                                         │ THEN FROM LATE DRIVE
                    │                                                                                        │      SP  Midnight City           4:03
                    │                                                                                        │      SP  Resonance               3:32
                    │                                                                                        │      SP  The Less I Know the…    3:36
                    │                                                                                        │      SP  Instant Crush           5:37
                    │                                                                                        │      SP  Genesis                 4:15
                    │                                                                                        │      Show 36 more
                    │                                                                                        │
                    │                                                                                        │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:54  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━─────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 enter  choose   esc  close                                                                                                              ?  all keys
```

## Keys and mouse

Press ? at any time.

```text
 termi-play mockup   /  Search songs and artists, or paste a link                                   E Equalizer   v Visualizer   t Theme   i Accounts
────────────────────┬────────────────────────────────────────────────────────────────────────────────────────┬────────────────────────────────────────
  1 Library         │  Keys and mouse                                                              esc close │  Bars        1/13        z full screen
                    │                                                                                        │
 SP  SPOTIFY        │  Find                                                                                  │
   Liked songs      │  /                search everything                                                    │
   Late drive     ♪ │  up, down, enter  pick a result and play it                                            │
   Focus            │  w                go to the playing song                                               │                ▂▂ ▂▂
   Monsoon          │  1  2  3          library, list, up next                                               │ ▁▁          ▁▁ ██ ██ ▁▁          ▁▁
                    │  tab, arrows      move between panes and rows                                          │ ▄▄ ▆▆          ██ ██          ▆▆ ▄▄
 YT  YOUTUBE        │  page up, down    move a page                                                          │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Saved tracks     │  g  G             first row, last row                                                  │ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██
   Live sessions    │                                                                                        │
   Lofi             │  Play                                                                                  │  3 Up next
                    │  enter            play the selected song                                               │
   + Add a link     │  space            pause or play                                                        │ ADDED BY YOU               ↑  ↓  clear
                    │  n  p             next, previous                                                       │   x  YT  Removed upload        failed
                    │  ,  .             back or forward 10 seconds                                           │   x  YT  Come As You Are (Li…    4:13
                    │  -  =  m          volume down, up (to 200%), mute                                      │   x  YT  Kesariya                4:28
                    │  E                equalizer                                                            │
                    │  s  r             shuffle, repeat                                                      │ THEN FROM LATE DRIVE
                    │                                                                                        │      SP  Midnight City           4:03
                    │  Queue                                                                                 │      SP  Resonance               3:32
                    │  a  A             add to the end, play next                                            │      SP  The Less I Know the…    3:36
                    │  x, delete        remove                                                               │      SP  Instant Crush           5:37
                    │  J  K             move down, move up                                                   │      SP  Genesis                 4:15
                    │  c                clear the songs you added                                            │      Show 36 more
                    │  u                undo, as many times as you like                                      │
                    │      20 more below                                                                     │
────────────────────┴────────────────────────────────────────────────────────────────────────────────────────┴────────────────────────────────────────
  SP     Nightcall                                                ◄◄   ▌▌ pause   ►►                               vol - ━━━━━━━───┄┄┄┄┄┄┄┄┄┄ +   70%
         Kavinsky  on SP Spotify                              shuffle off   repeat off                                        equalizer off
           1:54  ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━─────────────────────────────────────────────────────────────────────     4:18
 Next       YT  Come As You Are (Live)  Nirvana                                                                                                 ready
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 up/down  scroll   esc  close                                                                                                            ?  all keys
```

## Mouse

| Action | Result |
|---|---|
| Click the search box | Starts a search |
| Click a playlist | Opens it |
| Click a song | Selects it |
| Double-click a song, or click its `►` | Plays it |
| Click `+` or `x` on a song | Adds it to the queue, or removes it |
| Click `↑` `↓` `clear` in Up next | Moves the selected song, or clears the ones you added |
| Click the visualizer | Fills the screen with it; in full screen, shows the next one |
| Click the song title in the player | Goes to that song in its list |
| Click the progress bar or volume line | Jumps to that point, or sets the volume |
| Wheel | Scrolls the pane under the pointer, or changes the volume over the player |
| Click any button or key hint | Does what the label says |

While the player runs, the terminal sends clicks to it. To select text as usual, hold `shift` while dragging.

## Keys

| Key | Action | Key | Action |
|---|---|---|---|
| `/` | Search everything | `space` | Play or pause |
| `1` `2` `3` | Go to Library, the list, Up next | `n` / `p` | Next / previous song |
| `tab` or left, right | Change pane | `,` / `.` | Back / forward 10 seconds |
| `j` `k` or up, down | Move in the pane | `-` / `=` / `m` | Volume down / up, to 200% / mute |
| `enter` | Play or open | `s` / `r` | Shuffle / repeat |
| `a` / `A` | Add to the end / play next | `J` / `K` | Move an added song down / up |
| `x` or `delete` | Remove an added song | `c` | Clear the songs you added |
| `u` | Undo, up to 50 steps | `f` | Save or unsave a YouTube song (not in the mockup) |
| `page up` `page down` | Move a page | `g` / `G` | First / last row |
| `w` | Go to the playing song | `i` | Accounts and memory |
| `v` | Choose a visualizer | `V` / `b` | Next / previous visualizer |
| `z` | Visualizer on the full screen | `e` | Effects: full, calm, off |
| `t` | Themes | `E` | Equalizer |
| `?` | All keys | | |
| `esc` | Close; with nothing open, cancel a song that is starting | `q` | Quit; press twice while music plays |
| `o` | Mockup only: pretend to be offline | | |

In the search box, letter keys type letters. `tab` leaves the box so the normal keys work on the results, for example `a` to add one. `ctrl+U` clears the text and `ctrl+W` removes a word.

## Behaviour

| Situation | What happens |
|---|---|
| You press enter before results arrive | The first result plays when it arrives |
| A search finds nothing | The closest known title is offered |
| A search matches the open list | Those songs come first, above Spotify and YouTube |
| You paste a link into the search box | It offers to open the playlist |
| You jump ahead in Up next | It says how many songs were skipped, and `u` takes you back |
| You go back, then press next | You return to the song you left |
| A chosen YouTube song is still starting when the current one ends | The player waits for it |
| You pause while a song is starting | It starts paused |
| You play from a list with shuffle on | The message says the rest will follow in a new order |
| The queue finishes | `space` plays the last playlist again |
| You scroll or resize | The selection moves to a row you can see |
| The visualizer fills the screen | Keys for the hidden lists do nothing |
| A key can't do anything here | A message says why |
| A message appears | It has its own line above the key hints. Notes go after 6 seconds; errors stay until your next key or click |
| One service is loading or offline | Its part of the search says so |

## Look

| Item | Choice |
|---|---|
| Wide window, 120 columns or more | Library, list and Up next side by side |
| 84 to 119 columns | The list, with Library or Up next beside it |
| 56 to 83 columns | One pane at a time, with tabs |
| Below 56 by 18 | The song and its time only. `space` `n` `p` `m` and `q` still work |
| Song cover | Shown at the left of the player when one can be fetched; otherwise the service's logo |
| Volume | 0 to 200%, like VLC. The line and number change colour above 100%, where loud songs may distort |
| Equalizer | Ten bands from -12 to +12 dB, eight presets and your own settings. The player shows the preset in use |
| Logos | Real pictures for Spotify, YouTube and Apple Music, drawn with sixel, which Windows Terminal supports from version 1.22. Elsewhere, and in the Terminal theme, coloured letters |
| Themes | Seven, listed below. Festival is the default |
| Active pane | Its name is a filled tab, and the lines above and below it light up |
| Selected row | A filled bar across the whole pane, with `►` |
| Playing song | Marked `♪`, in the theme's green or brightest colour |
| Columns | The `+` sits right beside the song, and columns stop growing on wide windows |
| Key hints | At most four, for the row you are on, and `?` for the rest |
| Fixed places | Nothing in the top line, player or key hints moves when a label, time or song changes |
| Text | Measured in terminal cells, so Hindi, Japanese and emoji titles keep the columns straight |
| Limited terminals | Themes adapt to 256 colours. With 16 colours or fewer, or when `NO_COLOR` is set, only Terminal is used |

## Effects

| Effect | When |
|---|---|
| Visualizer | Always on beside your list from 84 columns wide. Thirteen styles, listed below |
| Colour fade | 0.4 seconds when the theme changes |
| List change | Rows fade in one after another, from the top |
| Rolling lists | Page, first, last and wheel moves roll to their place. One-row steps are immediate |
| Cover | The old cover fades into the new one |
| Active pane | Its line grows from the middle outwards |
| Volume and equalizer | Slide to their new values |
| Messages | Fade in, and out again |
| Playing song | Two tiny bars beside it move with the music |
| New visualizer | Fades in |
| Cursor trail | The highlight fades from the rows you just left |
| Progress bar | Moves in half-character steps, and glides when you jump |
| Highlight | A newly queued track, and the title when a song starts |
| Spinner | While YouTube audio is being found or a search is loading |

| Level | What moves | Redraws a second |
|---|---|---|
| Full | Everything above | 30 while anything moves, otherwise 1 |
| Calm | The same, with a slower visualizer | 30 during a short effect, 15 with the visualizer, otherwise 1 |
| Off | Only the time | 1 |

| Style | Shows |
|---|---|
| Bars, Mirror | Levels from low to high notes, from the floor or from the middle |
| Scope | The shape of the sound |
| Meters | Two needle dials, left and right |
| Cassette, Vinyl | Tape or a record that turns, and moves along as the song plays |
| Sunburst | Levels around a circle |
| Ripples, Waterfall | The last few seconds, spreading outwards or falling |
| Rain, Stars, Fire, Skyline | Scenes that react to the music |

Bars rise quickly and fall with gravity, peaks hang before dropping, and needles swing with weight. A terminal moves in whole rows, so scrolling still steps line by line.

When music is paused, movement settles and then stops. Visualizer motion in the mockup is made up; the real player will use the sound it is playing.

## Themes

| Theme | Made for |
|---|---|
| Festival | Bright and colourful. The default |
| Amber | Warm charcoal with an amber accent |
| Midnight | Deep blue for a dark room |
| Monsoon | Soft green-grey with low glare |
| Paper | Light, for a bright room |
| High contrast | White on black, with an inverted cursor row |
| Terminal | Your terminal's own text and background, using only bold and inverted rows |

In the six colour themes, all text has a calculated contrast of at least 4.5:1, and at least 10:1 in High contrast. This holds in full colour and 256 colours. Terminal is only as readable as your terminal's own colours.
