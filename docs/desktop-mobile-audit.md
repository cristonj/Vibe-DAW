# Desktop and phone code audit

This review counted twelve areas where the same behavior appears on both platforms. Four share a source or host implementation, six still have independently maintained rules, and two use separate platform-specific renderers. These counts describe the areas reviewed. Matching lines would miss most of the overlap between Rust and TypeScript.

## Six places where the rules can drift

| Priority | Evidence | Effect and next step |
| --- | --- | --- |
| 1. Timed lyrics | [Phone paste](../mobile/app/src/lyrics/model.ts#L85), [desktop editor](../src/editor/cues/exchange.rs#L16), [desktop edit commands](../src/edit/lyrics.rs#L372) | Three timestamp parsers. The phone recognizes line stamps but treats embedded word timestamps as lyrics. The desktop command also supports repeated stamps and syllables. Send enhanced LRC to the same host parser and share fixtures covering joined syllables, repeated lines and the trailing release tag. |
| 2. Musical clock | [Rust tempo](../src/model/tempo.rs#L69), [meter](../src/model/meter.rs#L111), [phone clock](../mobile/app/src/motion.ts) | The arrangement ruler, MIDI fallback and legacy score seeking assumed a fixed opening tempo. They now use the phone playhead's clock, including ramps and meter changes. New hosts supply exact score bar start times. Keep the phone clock for offline animation and compare both implementations on the same songs. |
| 3. Visual states | [Desktop keys](../src/skin/hardware.rs), [theme](../src/skin/theme.rs), [phone theme](../mobile/app/src/theme.ts), [phone keys](../mobile/app/src/Hardware.tsx#L208) | A shared white primary color had been used for both Pause and ordinary selected buttons. Selection and emphasis now have their own dark surfaces. Generate color and spacing constants from a single palette and retain native press behavior. |
| 4. Change summaries | [Desktop formatting](../src/panel/cards.rs#L105), [phone formatting](../mobile/app/src/state.ts#L260), [wire data](../src/panel/remote.rs) | Two readers parse English strings such as “Tracks 3” and “Changed 3 tracks”. Both now collapse changed tracks. Send structured counts and keep string parsing only for old turns. The host still sends detailed note previews even when the phone hides them. Fetch those on expansion for long chats. |
| 5. Pitch labels | [Desktop](../src/model/clip.rs#L37), [phone](../mobile/app/src/midi/model.ts#L7) | Both implement the MIDI octave offset and chromatic table. One uses #, the other ♯. Keep typography local and test all 128 pitches against one fixture. |
| 6. Beat animation | [Desktop](../src/skin/wordmark.rs#L91), [phone](../mobile/app/src/motion.ts#L62) | The same timing curve lives in two languages. Share expected timing samples, including silence and reduced motion. Per-frame network calls would add latency. |

## Four areas with shared logic

* [Connect](../shared/connect.rs) supplies pairing-code parsing, protocol constants, message limits and stream exchange to desktop and mobile Rust. Each platform keeps its storage, connection lifecycle and audio cache.
* [Score reading](../src/studio/score/reading.rs) maps phone options to the desktop notation model. [MusicXML](../src/studio/score/xml.rs) and Producer's score inspection use the host score engine. The phone receives valid instrument and tuning choices from that host.
* [Chord shapes](../src/studio/score/chords.rs) are calculated on the computer. The phone draws the supplied strings, frets, fingering and barre. The offline demo contains sample shapes.
* [The score page](../mobile/app/scripts/score-page.js) supplies the viewer logic for the phone's WebView and web iframe, including inline Producer scores. Change the source and regenerate the embedded HTML. Counting the generated bundle as handwritten duplication would overwhelm the comparison.

## Two platform boundaries worth keeping

* Desktop engraving uses native painting and phone engraving uses OpenSheetMusicDisplay. They can share score data and glyphs while keeping independent page layout, scrolling and hit testing. Line breaks can differ.
* Desktop transport, recording and plug-in hosting use the local audio engine. The phone plays cached mixes, starts with an excerpt and can synthesize a quick MIDI preview. The host remains authoritative for the saved sound. Audition a rendered mix when a plug-in's exact sound matters.
