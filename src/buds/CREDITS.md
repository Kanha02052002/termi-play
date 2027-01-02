# Where the languages of the earphones come from

## Bose (`bose.rs`)

- [bosectl](https://github.com/aaronsb/bosectl), MIT, Copyright (c) 2026 Aaron Bockelie: functions, layouts, the words of the modes, what works on which model, recorded messages.
- [bose-rfcomm](https://github.com/kaledcorona/bose-rfcomm), MIT, documentation CC BY 4.0, Copyright (c) 2026 Kaled Corona-Romero: recorded messages of a QC35, product numbers.
- [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0: only facts (product numbers, what each bit means, when the strength can be changed). No code, comments or structure.

Left out: the earbuds of 2024 (another language, one source), the strength inside a mode of one's own (it would change the stored mode), spatial audio, and the service `00000000-deca-fade-deca-deafdecacaff` (it is for Apple devices).

## Google Fast Pair (`fastpair.rs`)

- [Fast Pair specification](https://developers.google.com/nearby/fast-pair/specifications/extensions/messagestream), Google, CC BY 4.0: service, frame, battery, why noise control can't be switched from a PC.
- [pbpctrl](https://github.com/qzed/pbpctrl) (`libgfps`), MIT or Apache-2.0: compared with, no code.
- [bose-rfcomm](https://github.com/kaledcorona/bose-rfcomm), documentation CC BY 4.0, Copyright (c) 2026 Kaled Corona-Romero: a recorded start of a connection, used in the tests.

A single battery value is taken as the battery of headphones without a case; the specification only describes three values.

## Sennheiser (`sennheiser.rs`)

- [momentum-control](https://github.com/Ariazonaa/momentum-control), MIT, Copyright (c) 2026 Ariazonaa: commands, order of the steps, presets, recorded messages of a MOMENTUM 4 and a MOMENTUM 5.
- [momentum-5-control](https://github.com/Asfax03L/momentum-5-control), MIT or Apache-2.0, Copyright (c) 2026 Asfax03L: noise control of the MOMENTUM 5.
- [m4-ctl](https://github.com/flyingmetaspace/m4-ctl), MIT, Copyright (c) 2026 flyingmetaspace: compared with, for the MOMENTUM 4.
- [sen-control](https://github.com/3ig/sen-control), Apache-2.0, Copyright Sen Control contributors: compared with.
- Only facts (numbers, layouts, values), because they have no licence: [sennheiser-control](https://github.com/xndbogdan/sennheiser-control), [hdb630-control-macos](https://github.com/hatemosphere/hdb630-control-macos), [sennheiser-desktop-client](https://github.com/Oein/sennheiser-desktop-client).
- [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0: only facts (names of models, which noise control each has). No code, comments or structure.

Left out: two devices on the MOMENTUM 5 (turning it off cut off the device that asked), low delay (nobody has seen it work), presets in eight bands (the sources differ), command `1002` (older firmware writes with it), and models that speak another language or only Bluetooth LE (MOMENTUM 3, True Wireless 1 and 2, CX, HD, PXC, ACCENTUM Clip).
