<div align="center">

<img src="site/mark.svg" alt="" width="72">

# Vibe

**The open-source agentic DAW. Not a music generator.**

Write, arrange, mix and produce on Windows, macOS and Linux, with an AI producer that edits your song with you, one note, clip and mix move at a time, instead of generating a finished track for you.

**[Download](https://vibedaw.org/)** · [User guide](docs/guide.md) · [Releases](https://github.com/cristonj/Vibe-DAW/releases) · [Contributing](CONTRIBUTING.md)

![Last Light with the arrangement, mixer and a Producer conversation](site/studio.webp)

</div>

## What it feels like

> Chop a recorded guitar into a late-night riff. Give it a heavy bass line and half-time drums. Leave room for a vocal.

Producer picks the tempo, pulls real recordings from its [sample library](docs/samples.md), cuts them to the groove and lays the parts out on separate tracks. You audition the proposal, keep it or throw it away, and every part stays editable.

> Keep the melody. Make the bass heavier. Let everything fall away for two bars before the chorus.

## Highlights

**A real studio, locally, for free.** A Rust audio engine with MIDI and audio tracks, a piano roll and drum grid, automation, VST® 3 instruments and effects, bus routing with sends and sidechain ducking, mixed meters, punch and loop recording, DAWproject exchange, stems and MIDI. Export native WAV or use an installed FFmpeg for FLAC, AIFF, MP3, AAC, Opus and Vorbis. No account needed.

**Producer, your second pair of ears.** Ask, plan or let it edit. It reads the whole arrangement, measures and listens to what it is working on, writes scripts for the fiddly parts, and makes changes you can undo in one step. It runs on your existing ChatGPT or Google AI plan through the official Codex or Antigravity client.

**Tab to complete music.** Autocomplete suggests the rest of a drum bar, the next phrase of a melody, the next lyric line or the next section of the arrangement, built from your song's own material. It runs on your computer.

**Pro editing.** Multi-note and multi-clip selection, right-click menus on everything, and FL-style tools: quantize, humanize, strum, arpeggiate, chop, glue, flip and snap to key.

**Version control for songs.** Vibe records checkpoints as you and Producer work. Branch a version from any point, compare versions as a musical diff with A/B playback, merge by ear when both sides changed the same part, and revert a single change while keeping everything after it. Press **Ctrl+H** for the history. See the [format guide](docs/versions.md).

**Deep audio editing.** Listen to selected clips once or loop them while you edit. Remap playback and editing keys in **Settings → Shortcuts**. Audio tools include warp markers, time-stretching, pitch and formant shifts, beat and key detection, vocal tuning, noise repair and estimated stem separation, all on your computer.

**Lyrics that sing.** A word lane with timing, "say it like" pronunciation, tap-along sync, a customizable teleprompter with syllable cues and breath countdowns, and quick retakes.

**Steer Producer as it works.** With Codex, send a correction mid-turn or queue a follow-up. Expand the status to inspect measurements and edits. Ask for multiple takes to compare them alongside your original.

**Many songs, many threads.** Keep several songs open in tabs, each with its own Producer threads. Threads keep working in the background, and **Ctrl+P** finds any song, thread or message.

<table>
<tr>
<td><img src="site/piano.webp" alt="Piano roll with a broken F minor chord"></td>
<td><img src="site/threads.webp" alt="Producer threads across three projects"></td>
</tr>
<tr>
<td><img src="site/automation.webp" alt="A low-pass filter sweep"></td>
<td><img src="site/activity.webp" alt="A Producer reply with its work log"></td>
</tr>
</table>

## Get started

1. **[Download Vibe](docs/guide.md#install)** for Windows, macOS or Linux.
2. Press **Space** to play the *Afterglow* demo, then **File → New project** to start your own.
3. Optionally [connect Producer](docs/guide.md#producer-setup) with the Codex or Antigravity CLI.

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

VST is a registered trademark of Steinberg Media Technologies GmbH. Vibe is an independent project. OpenAI, Google and Steinberg do not make, sponsor or endorse it.
