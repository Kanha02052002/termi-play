# Earphones: kind of output, battery of each part, ANC and other switches

> For agentic workers: each task is built by one agent in its own worktree, reviewed by another, joined by the controller. TDD: see each test fail first.

**Order of the user (2027-01-02):** "add a icon of which type of sound output is being used, like speaker, wired headphone, wireless; for wireless it should show the battery percentage individually, with case; also the way to enable the features that the earphones provide like ANC etc; specific to TWS too". Brands: Nothing/CMF, OnePlus/OPPO/realme, Samsung/Sony, Apple AirPods.
**Interface:** `src/buds.rs`. Change it only after telling the controller.

## Global constraints
- All constraints of `2027-01-02-six-features.md` hold (memory, one screen, nothing shifts, equal digits, no ASCII pictures, plain English, two windows, no new dependency without need).
- Only devices that are paired with Windows already and are the current sound output. Never pair, search or make visible, except listening for AirPods' battery.
- Only known, documented messages for reading the battery and for harmless switches. Never firmware, factory reset, renaming, pairing, unpairing, "find my earphones" (loud in the ear) or unknown commands. An unknown model is only asked for its battery, if that is safe for its brand; otherwise nothing is sent.
- No volume, gain or safe-listening limit is changed.
- Bytes from Bluetooth are hostile: fixed limits, no panic, no endless loop.
- Nothing is guessed: a value the earphones didn't send is absent. What was never tried with real earphones is said to be untried.
- No Bluetooth address, name or serial number in the log. Nothing goes to the internet.
- TermiPlay is MIT. From MIT/Apache/BSD projects code may be adapted if its copyright line goes into `src/buds/CREDITS.md`; from GPL, AGPL and unlicensed projects only facts (numbers, layouts) are taken, never code, comments or structure. Name every source there.

## Task A: output, connection, screen
`src/buds/output.rs` (kind of output), `src/buds/link.rs` (connection), `src/ui/app/buds.rs` (page), footer in `draw.rs`, icons in `pic.rs`.
- Kind: speakers, wired headphones, USB, screen/TV, Bluetooth headphones, earphones with a case. From Windows' properties of the default output (form factor, bus, jack), following changes of the output within 2 seconds. Where Windows can't tell headphones on the jack from the speakers, show speakers.
- Battery Windows itself knows (hands-free) is shown for every other Bluetooth device, as one number.
- A connection of its own thread, only while the earphones are the output and the program runs; slow retry (30 s, then 5 min) because a phone's app may hold the channel. A failure never touches the sound.
- Footer: icon and short text with a fixed place, such as L 80 R 75 case 60. Narrow windows leave out the text first. A click or key opens the page: batteries, controls with choices, and what isn't possible and why.
- Warn once under 15 % in an earphone, without covering anything.

## Tasks B to D: languages
- **B** `nothing.rs`, `oppo.rs` (OnePlus, OPPO, realme)
- **C** `samsung.rs`, `sony.rs`
- **D** `apple.rs`, with `src/buds/air.rs` for listening by Bluetooth LE only while AirPods are the output; decide the AirPods in use from strangers' ones, or show nothing. Say plainly whether any way to ANC exists without a driver. No driver is installed.
- Each with real recorded messages from the sources as tests, every cut and every flipped bit tried, and messages cut in pieces.

## Review focus
1. Could any message sent do harm on a model it wasn't meant for?
2. Phone connected at the same time; earphones taken away, in the case, battery empty, PC asleep.
3. Numbers mixed up: left and right, charging, 255 for unknown.
4. Sound dropping out when the connection is opened.
5. Somebody else's AirPods in the train.
