# Producer sample credits

The 64 starter recordings in the [sample catalog](../src/producer/sample_catalog.rs) come from six collections released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). Each entry pins a source revision, file path and SHA-256 digest. The table links to those exact revisions and their license files.

| Recordings | Collection | Credits | Files |
| --- | --- | --- | ---: |
| Electric guitar, sustained and staccato | [Black and Green Guitars](https://github.com/sfzinstruments/karoryfer.black-and-green-guitars/tree/b3b3249d37dc977a1a297bd2dc053e6d9b6b805c) · [License](https://github.com/sfzinstruments/karoryfer.black-and-green-guitars/blob/b3b3249d37dc977a1a297bd2dc053e6d9b6b805c/LICENSE) | Brian Wood recorded the black Höfner Club for Karoryfer Samples. | 15 |
| Acoustic nylon strings | [Spanish Classical Guitar](https://github.com/freepats/spanish-classical-guitar/tree/6f4eb1b092acc88f5448cea1a0001bd07b971af8) · [License](https://github.com/freepats/spanish-classical-guitar/blob/6f4eb1b092acc88f5448cea1a0001bd07b971af8/LICENSE) | Roberto for the FreePats project | 7 |
| Plucked electric bass | [Black and Blue Basses](https://github.com/sfzinstruments/karoryfer.black-and-blue-basses/tree/6e7d674cdb41be7a54dbccb15472401ad01099b9) · [License](https://github.com/sfzinstruments/karoryfer.black-and-blue-basses/blob/6e7d674cdb41be7a54dbccb15472401ad01099b9/license) | Karoryfer Samples | 8 |
| Kick, snare, toms and cymbals | [Virtuosity Drums](https://github.com/sfzinstruments/virtuosity_drums/tree/9f04cf9a734527edfbb0a4eee1f674e45bbf71bc) · [License](https://github.com/sfzinstruments/virtuosity_drums/blob/9f04cf9a734527edfbb0a4eee1f674e45bbf71bc/LICENSE) | Austin McMahon performed at Virtuosity Musical Instruments in Boston for Versilian Studios and Karoryfer Samples. | 14 |
| Steinway B grand, marimba, glockenspiel, claps, tambourine and shaker | [Versilian Community Sample Library](https://github.com/sgossner/VCSL/tree/c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e) · [License](https://github.com/sgossner/VCSL/blob/c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e/LICENSE) | Versilian Studios and contributors | 12 |
| Analog drum machine | [TR-808 Rhythm Composer](https://github.com/tidalcycles/sounds-tr808-fischer/tree/85fbecf1bec32553395625ea659e2a56dfd7c0e1) · [License](https://github.com/tidalcycles/sounds-tr808-fischer/blob/85fbecf1bec32553395625ea659e2a56dfd7c0e1/LICENSE) | Michael Fischer, distributed by TidalCycles | 8 |

## Extended search

The [index builder](../scripts/index_vcsl.py) uses the same pinned Versilian Community Sample Library revision and license linked above. It adds 4,180 searchable recordings, including winds, harps, organs, keyboards and percussion. Search runs locally. Only selected files download. Each must match its Git blob ID and the 8 MiB and 20-second limits. The index starts with the filename pitch. A [correction table](../scripts/vcsl_roots.tsv) overrides 40 likely octave errors found in a check of 112 cached pitched recordings. IDs and recording bytes stay the same. A strong harmonic can fool pitch detection. Check the actual sound before layering.

Producer can audition catalog, online, attached and project recordings without adding a track. Ask it to compare transients, pitch, decay and fit in the song. It can measure the recording even when the provider cannot listen to audio. A preview alone does not add an unused recording to the project credits.

## Online search

When the library lacks a sound, Producer can search two public collections: short sounds on [Freesound](https://freesound.org), through the [Openverse](https://openverse.org) index, and audio on [Wikimedia Commons](https://commons.wikimedia.org). Only recordings marked CC0, public domain or CC BY, up to 60 seconds and 16 MiB, are offered. Non-commercial and share-alike licenses are left out. Openverse allows about ten new searches a day without an account. Vibe remembers earlier results, and Commons keeps working after that. Freesound recordings arrive as its high-quality MP3 previews.

CC BY asks you to credit the author when you publish. Vibe saves that line with the song and lists it under **Sample credits** in **Export audio**, ready to copy. Licenses are stated by the people who uploaded the recordings, so open the linked page before a commercial release.

Producer receives titles and opaque IDs, never addresses. Vibe downloads only from `cdn.freesound.org` and `upload.wikimedia.org`, and remembers a digest of each file so a later download must match.

## The offline guitar

Vibe includes [`guitar-e3.wav`](../src/producer/sample_catalog/guitar-e3.wav), an unmodified 592,628-byte copy of [Brian Wood’s picked E](https://github.com/sfzinstruments/karoryfer.black-and-green-guitars/blob/b3b3249d37dc977a1a297bd2dc053e6d9b6b805c/Samples/black/ord/twang_e4_f_rr1.wav). The other 63 starter files are available on demand. The largest file is about 5 MiB.

The pitch in each starter ID is the **sounding** note, with C4 at MIDI 60. Source filenames follow several octave conventions. For example, the offline guitar’s source filename contains `e4`, but its fundamental is about 166 Hz, or E3. Unpitched drum hits have no root. The `sub-808` root approximates the sustained part of its falling pitch.
