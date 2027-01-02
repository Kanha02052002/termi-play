# Where the earphones' languages come from

Except for Google's Fast Pair, no maker publishes how its earphones talk. What TermiPlay knows was found out by the people named here. Facts (numbers, layouts, recorded messages) come from projects of every licence. Program text was adapted only from projects with an open licence (MIT, Apache, BSD), and the section says so; from projects under the GPL or without a licence, only facts were taken. Most of it was never tried by us with real earphones.

## Apple AirPods and Beats (`apple.rs`, `air.rs`, `podpc.rs`)

Adapted:
- BatteryTray, https://github.com/qu1ncky/BatteryTray, MIT License, Copyright (c) 2026 qu1ncky: reading the message, the product number in Windows' name of a device, and how to listen with Windows' watcher.

Facts only (numbers, layouts, what a message meant), no code:
- PodBridge, https://github.com/bhemsen/PodBridge, Apache License 2.0, Copyright 2026 PodBridge contributors: the layout of the message, model numbers.
- PodPC, https://github.com/jallkay/PodPC, MIT License, Copyright (c) 2026 jallkay and PodPC contributors: model numbers, and its own command line, uninstall entry and pipe name.
- AirPodsDesktop, https://github.com/SpriteOvO/AirPodsDesktop, GPL-3.0: model numbers, the limits of 10 dB and one step of battery, two recorded crowds.
- CAPoD, https://github.com/d4rken-org/capod, GPL-3.0: model numbers, which models feel the ear, what the status bits mean, recorded messages.
- OpenPods, https://github.com/adolfintel/OpenPods, GPL-3.0: model numbers, recorded messages in its issues.
- LibrePods, https://github.com/librepods-org/librepods, GPL-3.0: model numbers.
- AppleDB, https://github.com/littlebyteorg/appledb, MIT License, Copyright (c) 2022 emiyl: model numbers ("Device1,8212" is 0x2014).

### The MIT License of BatteryTray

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

## Baseus

baseus-desktop (MIT, Copyright (c) 2026 baseus_rebuild contributors; github.com/elaxptr/baseus-desktop): numbers, recorded messages, and the four curves
of the BP1 Ultra, which are taken over as they are; the text of the MIT License under "Apple AirPods and Beats" holds for them too, with this copyright
line. bp1pro-linux (MIT, Copyright (c) 2026 ryann-g; github.com/ryann-g/bp1pro-linux): noise cancelling
and in-ear detection of the BP1 Pro.

## boAt

Models with an Airoha chip (Nirvana, some Rockerz): BoatBar (MIT, Copyright (c) 2026 Vaibhav Sharma; github.com/vaaibhavsharma/BoatBar), numbers and
recorded messages of a Nirvana Lucid. Models with a Bluetrum chip (Airdopes and others): facts from Bluetrum's own example app ABMate (no licence;
github.com/GitHubyangjunyi/ABMate_iOS_Source_230620_6c9d80a). Facts from PairFree (GPL-3.0), which has read boAt's app: which models have which chip, and
their switches.

## Bose (`bose.rs`)

- [bosectl](https://github.com/aaronsb/bosectl), MIT, Copyright (c) 2026 Aaron Bockelie: functions, layouts, the words of the modes, what works on which model, recorded messages.
- [bose-rfcomm](https://github.com/kaledcorona/bose-rfcomm), MIT, documentation CC BY 4.0, Copyright (c) 2026 Kaled Corona-Romero: recorded messages of a QC35, product numbers.
- [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0: only facts (product numbers, what each bit means, when the strength can be changed). No code, comments or structure.

Left out: the earbuds of 2024 (another language, one source), the strength inside a mode of one's own (nobody has looked whether that changes the stored mode), spatial audio, and the service `00000000-deca-fade-deca-deafdecacaff` (it is for Apple devices).

## EarFun

Facts from PairFree (GPL-3.0, Omega-Destroyer/PairFree) and, through it, Gadgetbridge (AGPL-3.0) for the Air S, Air Pro 4 and Free Pro 3.

## GOBOULT

The same language as boAt's models with a Bluetrum chip: facts from ABMate (see boAt) and from PairFree (GPL-3.0), which has read GOBOULT's app.

## Google Fast Pair (`fastpair.rs`)

- [Fast Pair specification](https://developers.google.com/nearby/fast-pair/specifications/extensions/messagestream), Google, CC BY 4.0: service, frame, battery, why noise control can't be switched from a PC.
- [pbpctrl](https://github.com/qzed/pbpctrl) (`libgfps`), MIT or Apache-2.0: compared with, no code.
- [bose-rfcomm](https://github.com/kaledcorona/bose-rfcomm), documentation CC BY 4.0, Copyright (c) 2026 Kaled Corona-Romero: a recorded start of a connection, used in the tests.

A single battery value is taken as the battery of headphones without a case; the specification only describes three values.

## Google Pixel Buds

pbpctrl (MIT or Apache-2.0, Copyright (c) Maximilian Luz; github.com/qzed/pbpctrl): frames, calls, the numbers of their fields, and two examples of frames
that its tests have. Its description of a call is itself from Pigweed (Apache-2.0, Copyright 2020 The Pigweed Authors). The code here was written anew
after them. Facts from PairFree (GPL-3.0): numbers of the settings, Google's presets, and the values of an owner's Pixel Buds Pro.

## Huawei and Honor

- [freebuds-client](https://github.com/hrbtnog/freebuds-client), MIT, Copyright (c) 2026 FreeBuds Client contributors: layouts, measured on FreeBuds Pro 5, and recorded messages used in the tests. It names OpenFreebuds, LibreBuds, mmk.pw and Gadgetbridge as its own sources.
- [FreeBuddy_Next](https://github.com/Razziell/FreeBuddy_Next), Apache-2.0 (its licence file names no holder): what FreeBuds 4i, 5i, 6i and SE 4 ANC can do, tried on them, and requests used in the tests. It checks its models against OpenFreebuds.
- Facts only: [OpenFreebuds](https://github.com/melianmiko/OpenFreebuds), GPL-3.0: what each model can do; [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0: models, requests, and what owners of a FreeBuds 5i and of Honor's Earbuds 3 Pro reported.

## JBL

- [jbl-control](https://github.com/AhmadRun/jbl-control), MIT, Copyright (c) 2026 Ahmad Elyan: messages recorded from Wave Buds 2, used in the tests. It has those from ncr/omarchy-headphones (MIT), and other knowledge from Asklios/jbl-vibe-buds-2-gnome (BSD-3-Clause), emperorbug46/JblTray (MIT) and FajkPes/JBL-Headphones-App (no licence file).
- [jblcli](https://github.com/Limplom/jblcli), Unlicense: the table of the equalizer's curves is taken over from it; messages recorded from a Live 770NC, used in the tests. It read JBL's own program, and took names out of it.
- [jbl-ctl](https://github.com/mauricioprado00/jbl-ctl), MIT, Copyright (c) 2026 Mauricio Prado: layouts.
- Facts only: [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0: models, what each can do, and messages that JblTray recorded.

## Nothing and CMF

- kde-headphones, MIT, Copyright (c) 2026 Rodion Adamenok: recorded messages and requests used in the tests, models.
- RePods (efficient-owl/repods), MIT, Copyright (c) 2026 RePods contributors: messages recorded from the maker's own app.
- omarchy-nothing-ear (r-witz), MIT, Copyright (c) 2026 Raphaël Witz.
- cmf-buds-pro-2 (iwtga), CC0: measured on CMF Buds Pro 2.
- Amplura-Windows (Saurabh1616), MIT, Copyright (c) 2026 amarsakore.
- Facts only: Gadgetbridge (AGPL-3.0, with recorded messages), ear-web (radiance-project, AGPL-3.0), nikiomori/nothing-x-macos (GPL-3.0), swift-nothing-ear (GPL-3.0), MR-1124/Nothing-Ear-PC (AGPL-3.0), romangobb/nothing-buds-windows (no licence file).

## Nothing and CMF (`nothing.rs`)

Only facts and recorded messages were taken; the code was written for TermiPlay.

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

## OnePlus, OPPO and realme (`oppo.rs`)

Only facts and recorded messages were taken; the code was written for TermiPlay.

- MacMelody (Omraj09), MIT, Copyright (c) 2026 Omraj Sawant: measured on OnePlus Buds 3 and Nord Buds 4 Pro.
- oneplus-buds-omarchy (GazzasaurusRex), MIT, Copyright (c) 2026 Gaz and contributors: measured on OnePlus Buds Pro, Buds Pro 2, Buds 4 and Nord Buds 3 Pro.
- OPPO-Earbuds-Mac-Controller (Zeno-cc), MIT, Copyright (c) 2026 Aniket Budhwani: measured on OPPO Enco Air5 Pro, Enco Free4 and realme Buds T500 Pro.
- Amplura-Windows (Saurabh1616), MIT, Copyright (c) 2026 amarsakore: the second list of models. By its own account it is made from [RawS-Music](https://github.com/QFDY-GZC/RawS-Music) (Apache-2.0: device profiles and equalizer names of HeyMelody), oppo-pods (Noctalia community plugin, MIT, Copyright (c) 2026 osp54: noise layouts, realme product numbers) and QuickBuds (model names).
- BudsPop (reedtang666), MIT, Copyright (c) 2026 BudsPop Contributors.
- realme-buds-t200 (cobaltcub), MIT, Copyright (c) 2026 realme Buds T200 reverse-engineering contributors: recorded messages.
- realme-buds-control (madesh-ops), MIT, Copyright (c) 2026 madesh-ops.
- realme-buds-mac (kalki-kgp), MIT, Copyright (c) 2026 Krishna Paikine.
- NordBudsWidget (akashlr92), MIT, Copyright (c) 2026 Akash L R.
- Facts only: QuickBuds (spizganed, GPL-3.0): the first list of models, what owners of each model tried, and recorded messages; Gadgetbridge (AGPL-3.0): recorded messages.

The two lists of models are not independent: both go back to the maker's app HeyMelody, and the second also took from the first.

## QCY

OpenQCY-Desktop (MIT, Copyright (c) 2026 GiorgioRafael; github.com/GiorgioRafael/OpenQCY-Desktop): numbers and recorded messages of a MeloBuds N70.
qcy-control (MIT, Copyright (c) 2026 Kangarroar), which itself is built on OpenQCY-Desktop, and 521C (MIT, Copyright (c) 2026 521C contributors): notes on
the MeloBuds Pro and others. Facts from PairFree (GPL-3.0): which models have which chip, JieLi's frame, and owners' reports.

## Samsung (`samsung.rs`)

- [Budsy](https://github.com/vedatkilic/budsy), MIT, Copyright (c) 2026 Vedat Kılıç: services, frame, status, switches.
- [Pinna](https://github.com/ZASAonSK/Pinna), MIT, Copyright (c) 2026 ZASAonSK: models and colour numbers, switches, recorded messages of the Buds3 Pro. It took the language from GalaxyBudsClient and Gadgetbridge and verified only the Buds3 Pro itself, so for other models it is no independent witness.
- [GalaxyBudsClient](https://github.com/timschneeb/GalaxyBudsClient), GPL-3.0: only facts (where each value stands in each generation, what each switch may be set to) and recorded messages, used in the tests. No code, comments or structure.

A switch is used when two of them agree on its number and values for a model. Left out because they disagree or only one offers it: the equalizer of the first Buds, noise cancelling of the Buds Live, its strength on Buds2, Buds2 Pro, Buds FE, Buds Core, Buds3 and Buds4, the ambient level of Buds2 Pro, Buds FE, Buds Core and Buds3 FE, low delay on Buds Pro, Buds FE and Buds Core, the custom equalizer, and everything but the battery of the Buds On.

## Sennheiser (`sennheiser.rs`)

- [momentum-control](https://github.com/Ariazonaa/momentum-control), MIT, Copyright (c) 2026 Ariazonaa: commands, order of the steps, recorded messages of a MOMENTUM 4 and a MOMENTUM 5.
- [momentum-5-control](https://github.com/Asfax03L/momentum-5-control), MIT or Apache-2.0, Copyright (c) 2026 Asfax03L: noise control of the MOMENTUM 5.
- [m4-ctl](https://github.com/flyingmetaspace/m4-ctl), MIT, Copyright (c) 2026 flyingmetaspace: compared with, for the MOMENTUM 4.
- [omarchy-momentum4](https://github.com/DanSmith888/omarchy-momentum4), MIT, Copyright (c) 2026 Daniel Smith: the values of the eight presets, which the other projects carry too.
- [sen-control](https://github.com/3ig/sen-control), Apache-2.0, Copyright Sen Control contributors: the presets in this form, batteries of the earphones, which noise control each model has. It is based on [omarchy-momentumctl](https://github.com/timmo001/omarchy-momentumctl), Apache-2.0.
- Only facts (numbers, layouts, values), because they have no licence: [sennheiser-control](https://github.com/xndbogdan/sennheiser-control), [hdb630-control-macos](https://github.com/hatemosphere/hdb630-control-macos), [sennheiser-desktop-client](https://github.com/Oein/sennheiser-desktop-client).
- [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0: only facts (names of models, which noise control each has). No code, comments or structure.

Left out: two devices on the MOMENTUM 5 (turning it off cut off the device that asked), low delay (nobody has seen it work), presets in eight bands (the sources differ), command `1002` (older firmware writes with it), and models that speak another language or only Bluetooth LE (MOMENTUM 3, True Wireless 1 and 2, CX, HD, PXC, ACCENTUM Clip).

## Sony (`sony.rs`)

- [sony-control](https://github.com/aResiy/sony-control), MIT, Copyright (c) 2026 Sony Control contributors: the second version. **Code adapted from it:** `pack` and `unpack`, which write and read the frame. Its language is from [SonyHeadphonesClient](https://github.com/mos9527/SonyHeadphonesClient), MIT, Copyright (c) 2026 mos9527, Amr Satrio and other contributors, which was also compared with: batteries in both versions, lengths of the messages.
- [SonyBridge](https://github.com/AmitRajput-Dev/SonyBridge), MIT, Copyright (c) 2020 Nir Harel, Mor Gal, Sem Visscher, jimzrt, guilhermealbm, and other contributors: both versions, example messages, recorded batteries of a WF-1000XM5. Much of its second version is from Gadgetbridge.
- [xm4-control](https://github.com/ilyaszk/xm4-control), MIT, Copyright (c) 2026 ilyaszk: the first version, recorded messages of a WH-1000XM4.
- Only facts: [Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge), AGPL-3.0 (batteries of earphones, the answers to the greeting, the other layout of the WF-1000XM4), and [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0 (batteries, lengths). No code, comments or structure.

Left out because they disagree or only one knows it: noise cancelling of the WF-1000XM4 (its answer has 8 bytes, which only Gadgetbridge read), everything but the battery of the WH-1000XM6, pausing when taken off, two devices at once, noise cancelling against wind, and the custom equalizer of the first version. Nobody tried the WH-XB910N; SonyBridge expects it to work, and its switches only appear if it answers in the known layout.

## Soundcore

- [soundcorebridge](https://github.com/mervin008/soundcorebridge), MIT, Copyright (c) 2026 Mervin: the table of the equalizer's curves is taken over from it; recorded messages used in the tests. It names OpenSCQ30 (GPL-3.0-or-later), SoundcoreManager and SonyBridge as its own sources.
- [mabel](https://github.com/luisfacarmo/mabel), MIT, Copyright (c) 2026 luisfacarmo: a recorded message used in the tests. What it knows comes from OpenSCQ30.
- Facts only: [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0: models, where each value sits, and answers of real earphones used in the tests; much of it from OpenSCQ30.

## SoundPEATS

OpenPeats (MIT, Copyright (c) 2026 OpenPeats contributors; github.com/Wasabules/OpenPeats): the numbers and the recorded messages of an H3.
Facts from PairFree (GPL-3.0), which has recordings that agree.

## Technics

technics-az100-windows-app (MIT, Copyright (c) 2026 technics-az100 contributors; github.com/benk7557/technics-az100-windows-app): numbers and
recorded messages of an AZ100. Facts from PairFree (GPL-3.0) and TechnicsPods (no licence): the other models.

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

## Xiaomi and Redmi

- [Komimi](https://github.com/muirbil/Komimi), MIT, Copyright (c) 2026 equi: layouts, measured on Redmi Buds 6 Lite, and recorded messages used in the tests. It names ElectronicCats/jieli-ble-badge-research for the background.
- [redmi-buds-linux](https://github.com/creeperkafasi/redmi-buds-linux), MIT, Copyright (c) 2026 Deniz Tunç: a recorded message used in the tests. Its login, which it worked out from Xiaomi's program, is left out.
- Facts only: [PairFree](https://github.com/Omega-Destroyer/PairFree), GPL-3.0, and [MiBudsClient](https://github.com/CesurPolat/MiBudsClient), GPL-3.0.
