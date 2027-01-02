# Where the earphones' languages come from

None of these makers publishes its language. What TermiPlay knows was found out by the people named here. The code was written for TermiPlay; facts (numbers, layouts, recorded messages) were taken from projects of every licence, program text only from sony-control, as said under Sony. The MIT licence text is at the end.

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

## Nothing and CMF

- kde-headphones, MIT, Copyright (c) 2026 Rodion Adamenok: recorded messages and requests used in the tests, models.
- RePods (efficient-owl/repods), MIT, Copyright (c) 2026 RePods contributors: messages recorded from the maker's own app.
- omarchy-nothing-ear (r-witz), MIT, Copyright (c) 2026 Raphaël Witz.
- cmf-buds-pro-2 (iwtga), CC0: measured on CMF Buds Pro 2.
- Amplura-Windows (Saurabh1616), MIT, Copyright (c) 2026 amarsakore.
- Facts only: Gadgetbridge (AGPL-3.0, with recorded messages), ear-web (radiance-project, AGPL-3.0), nikiomori/nothing-x-macos (GPL-3.0), swift-nothing-ear (GPL-3.0), MR-1124/Nothing-Ear-PC (AGPL-3.0), romangobb/nothing-buds-windows (no licence file).

## OnePlus, OPPO and realme

- MacMelody (Omraj09), MIT, Copyright (c) 2026 Omraj Sawant: measured on OnePlus Buds 3 and Nord Buds 4 Pro.
- oneplus-buds-omarchy (GazzasaurusRex), MIT, Copyright (c) 2026 Gaz: measured on OnePlus Buds Pro, Buds Pro 2, Buds 4 and Nord Buds 3 Pro.
- OPPO-Earbuds-Mac-Controller (Zeno-cc), MIT, Copyright (c) 2026 Aniket Budhwani: measured on OPPO Enco Air5 Pro, Enco Free4 and realme Buds T500 Pro.
- Amplura-Windows (Saurabh1616), MIT, Copyright (c) 2026 amarsakore: the second list of models.
- BudsPop (reedtang666), MIT, Copyright (c) 2026 BudsPop Contributors; realme-buds-t200 (cobaltcub), realme-buds-control (madesh-ops), realme-buds-mac (kalki-kgp) and NordBudsWidget (akashlr92), all MIT.
- Facts only: QuickBuds (spizganed, GPL-3.0): the first list of models, what owners of each model tried, and recorded messages; Gadgetbridge (AGPL-3.0): recorded messages.

## Samsung (`samsung.rs`)

- [Budsy](https://github.com/vedatkilic/budsy), MIT, Copyright (c) 2026 Vedat Kılıç: services, frame, status, switches.
- [Pinna](https://github.com/ZASAonSK/Pinna), MIT, Copyright (c) 2026 ZASAonSK: models and colour numbers, switches, recorded messages of the Buds3 Pro. It took the language from GalaxyBudsClient and Gadgetbridge and verified only the Buds3 Pro itself, so for other models it is no independent witness.
- [GalaxyBudsClient](https://github.com/timschneeb/GalaxyBudsClient), GPL-3.0: only facts (where each value stands in each generation, what each switch may be set to) and recorded messages, used in the tests. No code, comments or structure.

A switch is used when two of them agree on its number and values for a model. Left out because they disagree or only one offers it: the equalizer of the first Buds, noise cancelling of the Buds Live, its strength on Buds2, Buds2 Pro, Buds FE, Buds Core, Buds3 and Buds4, the ambient level of Buds2 Pro, Buds FE, Buds Core and Buds3 FE, low delay on Buds Pro, Buds FE and Buds Core, the custom equalizer, and everything but the battery of the Buds On.

## Sennheiser (`sennheiser.rs`)

- [momentum-control](https://github.com/Ariazonaa/momentum-control), MIT, Copyright (c) 2026 Ariazonaa: commands, order of the steps, presets, recorded messages of a MOMENTUM 4 and a MOMENTUM 5.
- [momentum-5-control](https://github.com/Asfax03L/momentum-5-control), MIT or Apache-2.0, Copyright (c) 2026 Asfax03L: noise control of the MOMENTUM 5.
- [m4-ctl](https://github.com/flyingmetaspace/m4-ctl), MIT, Copyright (c) 2026 flyingmetaspace: compared with, for the MOMENTUM 4.
- [sen-control](https://github.com/3ig/sen-control), Apache-2.0, Copyright Sen Control contributors: compared with.
- Only facts (numbers, layouts, values), because they have no licence: [sennheiser-control](https://github.com/xndbogdan/sennheiser-control), [hdb630-control-macos](https://github.com/hatemosphere/hdb630-control-macos), [sennheiser-desktop-client](https://github.com/Oein/sennheiser-desktop-client).
- [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0: only facts (names of models, which noise control each has). No code, comments or structure.

Left out: two devices on the MOMENTUM 5 (turning it off cut off the device that asked), low delay (nobody has seen it work), presets in eight bands (the sources differ), command `1002` (older firmware writes with it), and models that speak another language or only Bluetooth LE (MOMENTUM 3, True Wireless 1 and 2, CX, HD, PXC, ACCENTUM Clip).

## Sony (`sony.rs`)

- [sony-control](https://github.com/aResiy/sony-control), MIT, Copyright (c) 2026 Sony Control contributors: the second version. **Code adapted from it:** `pack` and `unpack`, which write and read the frame. Its language is from [SonyHeadphonesClient](https://github.com/mos9527/SonyHeadphonesClient), MIT, Copyright (c) 2026 mos9527, Amr Satrio and other contributors, which was also compared with: batteries in both versions, lengths of the messages.
- [SonyBridge](https://github.com/AmitRajput-Dev/SonyBridge), MIT, Copyright (c) 2020 Nir Harel, Mor Gal, Sem Visscher, jimzrt, guilhermealbm, and other contributors: both versions, example messages, recorded batteries of a WF-1000XM5. Much of its second version is from Gadgetbridge.
- [xm4-control](https://github.com/ilyaszk/xm4-control), MIT, Copyright (c) 2026 ilyaszk: the first version, recorded messages of a WH-1000XM4.
- Only facts: [Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge), AGPL-3.0 (batteries of earphones, the answers to the greeting, the other layout of the WF-1000XM4), and [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0 (batteries, lengths). No code, comments or structure.

Left out because they disagree or only one knows it: noise cancelling of the WF-1000XM4 (its answer has 8 bytes, which only Gadgetbridge read), everything but the battery of the WH-1000XM6, pausing when taken off, two devices at once, noise cancelling against wind, and the custom equalizer of the first version. Nobody tried the WH-XB910N; SonyBridge expects it to work, and its switches only appear if it answers in the known layout.

## The MIT licence

For the projects above that are under it, each with its own copyright line:

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
