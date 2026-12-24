<div align="center">

<img src="site/mark.svg" alt="" width="72">

# Vibe

**The open-source agentic DAW. Not a music generator.**

A complete music studio for Windows, macOS and Linux, with an AI producer that edits the same notes, clips and effects you do. Native, offline-first and free for good.

**[Download](https://vibedaw.org/)** · [User guide](docs/guide.md) · [Releases](https://github.com/cristonj/Vibe-DAW/releases) · [Contributing](CONTRIBUTING.md)

![Last Light with the arrangement, mixer and a Producer conversation](site/studio.webp)

</div>

## How AI works in Vibe

Vibe applies the idea behind AI coding tools to music production. A coding assistant edits source files you can read and change. Vibe’s optional AI assistant, Producer, edits the notes, clips, tracks and effects in your project.

You can describe a musical goal even if you don’t know the technique to achieve it. Ask Producer to make the vocal easier to hear, or specify exactly which frequencies to cut on the guitars. You can inspect the resulting EQ settings, adjust them yourself and hear the difference.

You decide how much to delegate. Producer can help arrange a whole song, edit a few selected bars or explain a mix without changing anything. The full studio works offline without AI.

This page describes the latest work on `main`. See the [release notes](https://github.com/cristonj/Vibe-DAW/releases/latest) for what’s in the current download.

## Highlights

### Producer works inside your song

- **Real edits, live.** Producer reads the whole arrangement, measures levels and frequency balance, and changes the actual notes, clips, automation and effects. Each edit lights up as it lands and plays on the next pass. You can keep editing at the same time. One undo takes back the whole reply.
- **All your AI plans at once.** Connect the official Codex, Antigravity and Claude Code clients. Give each thread a different one, in the same song or across several. Models that accept audio can listen to the mix. Listening is disabled for Claude, which can still use local measurements.
- **Steer it mid-reply.** Send a correction or queue what comes next. Codex takes live updates and Gemini resumes with your new prompt. Ask for several takes and compare them with your original.
- **Scripts for the fiddly parts.** Producer writes short scripts to accent every downbeat, match vocal levels or synthesize a sound from raw samples. They run in a closed engine with no files or network. A script that fails changes nothing.
- **Precise context.** Mention a track, sample or effect with `@`. Combine skills like `$groove` and `$mix`. Attach a reference recording, screenshot or lyric sheet, or [dictate on your own computer](docs/guide.md#working-with-producer).
- **Know what is left.** See each plan's limits, update its client in one click and follow usage by day and model. [Plans and usage](docs/guide.md#plans-limits-and-usage)

### A complete studio without it

- **An engine that keeps up.** The audio engine is native Rust. Our [stress test](docs/development.md#performance-checks) plays 98,304 notes on 48 channels while making more than 900 edits in eight seconds, with no missing audio frames.
- **Compose.** Piano roll, step grid, a rack for every instrument, linked patterns, ghost notes, groove extraction, strum, arpeggiate, humanize, scale tools, and bends and slides for each note. Mix odd meters, tempo ramps and key changes in one song.
- **Tab to complete music.** Write a couple of bars and press **Alt+P** to hear a continuation in your mix. Keep a word, a bar or the whole phrase with **Tab**. It runs locally for drums, melodies, lyrics and arrangements.
- **Record.** 24-bit takes with a metronome, count-in, punch, loop passes, ratings and comping. MIDI keyboards, pads and controllers connect by themselves.
- **Edit audio.** Warp markers, time-stretch, pitch and formant shifts, vocal tuning, noise repair, beat and key detection, transient slicing and estimated stem separation, all on your computer.
- **Mix and export.** VST® 3 instruments and effects, buses, eight sends per track, sidechain ducking, EQ, compression, gate, limiter, LUFS and true peak. Automate anything by drawing it or performing it on a hardware knob. Freeze heavy tracks. Export the song or a range to a loudness target.
- **Select anything together.** Hold **Ctrl** to pick clips, tracks, notes, automation points or lyrics, then change them in one move. Right-click for a menu on everything.

### From performance to page

- **Recordings become sheet music.** Vibe listens to an instrument or a drum kit on your computer and writes down what it is sure of.
- **Notation for players.** Guitar and bass get real tab with optional chord diagrams. Other instruments get fingerings, valves or slide positions. Transpose each part, then print it, save a PDF or export MusicXML.
- **Lyrics that sing.** Turn an English vocal into timed lines without uploading it. Tap along to time each word, add pronunciation cues and perform with a full-screen teleprompter.

### Version control for songs

- **Nothing is lost.** Branch an idea, hear two mixes at the same beat and merge at the level of notes and tracks. Undo a bass edit and keep the drums you changed later.
- **An open format.** History is stored in [Music Version Control (MVC)](https://github.com/cristonj/mvc), a separate open standard with its own specification, Rust library and command line. You can also [back up songs in Git or review them on GitHub](docs/guide.md#git-and-github).

### Your songs go where you go

- **Bring a session across.** Open a copy of an Ableton Live, REAPER, LMMS or DAWproject arrangement. See [what transfers](docs/guide.md#formats-and-limits).
- **Export everything.** WAV up to 96 kHz and 32-bit float, aligned stems, DAWproject and expressive MIDI. With FFmpeg installed, also FLAC, AIFF, MP3, AAC, Opus and Vorbis.
- **Edit on another computer.** [Vibe Connect](docs/guide.md#vibe-connect) opens every project on your main computer from another one, or from your phone, after pairing once with a private code. It is experimental and needs no account.
- **Take it to the couch.** An iPhone app, now in testing, pairs the same way to play mixes, record vocal takes, follow lyrics and sheet music, and chat with Producer.

<table>
<tr>
<td width="50%"><img src="site/threads.webp" alt="Producer threads grouped by project"></td>
<td width="50%"><img src="site/score.webp" alt="Last Light in sheet music view with guitar tab, track selection and MusicXML export"></td>
</tr>
<tr>
<td><img src="site/usage.webp" alt="Messages, tokens and working time for three AI plans over 30 days"></td>
<td><img src="site/history.webp" alt="Song history with a harmony on its own branch merged into Main"></td>
</tr>
</table>

<table>
<tr>
<td width="50%">
<img src="site/mixer.webp" alt="Mixer with effect dials, faders and meters">
<img src="site/rack.webp" alt="Rack with the steps of every instrument for one bar">
</td>
<td width="50%">
<img src="site/automation.webp" alt="A low-pass filter sweep">
<img src="site/lyrics.webp" alt="Word timing for the first line of a verse">
</td>
</tr>
</table>

## Get started

1. **[Download Vibe](docs/guide.md#install)** for Windows, macOS or Linux.
2. Press **Space** to play the *Afterglow* demo, then **File → New project** to start your own.
3. Optionally [connect Producer](docs/guide.md#producer-setup) with Codex, Antigravity or Claude Code.

Take apart a finished song: compare the [two-track sketch](examples/last-light/sketch.mp3) with the [full mix of *Last Light*](examples/last-light/last-light.mp3), then [open the editable project](examples/last-light/last-light.vibe).

## Documentation

| | |
| --- | --- |
| [User guide](docs/guide.md) | Install, editing, mixing, recording, Producer, privacy and sync |
| [Development](docs/development.md) | Building, testing, packaging and the codebase |
| [Autocomplete](docs/autocomplete.md) | How music autocomplete works |
| [Versions](docs/versions.md) | Version control for songs: checkpoints, versions and musical merging |
| [Samples](docs/samples.md) | The CC0 sample library and its sources |
| [Editing workflow audit](docs/fl-parity.md) | What Vibe has, and what is next |

## Privacy

Vibe works offline. Producer is optional; when you use it, Vibe sends the prompt, the song's structure and recent conversation to your provider through its official client. Models that accept audio can also listen to short excerpts of the mix; turn that off in Settings. Threads stay on your computer. Cloud sync is opt-in. Details are in the [privacy section of the guide](docs/guide.md#privacy-and-provider-terms).

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md) and the [development guide](docs/development.md).

```sh
cargo run --release --locked
```

## License

Vibe is [MIT licensed](LICENSE). The bundled [Inter typefaces](https://github.com/rsms/inter) use the [SIL Open Font License](src/skin/inter/LICENSE.txt). Built with [egui](https://github.com/emilk/egui). Icons from [Shared Icons](https://github.com/cristonj/shared-icons). Every other dependency and its license is listed in [third-party.txt](legal/third-party.txt).

<img src="site/vst-compatible.svg" alt="VST Compatible" width="96" />

VST is a registered trademark of Steinberg Media Technologies GmbH. Vibe is an independent project. OpenAI, Google, Anthropic and Steinberg do not make, sponsor or endorse it.
