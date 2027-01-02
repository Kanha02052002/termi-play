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
