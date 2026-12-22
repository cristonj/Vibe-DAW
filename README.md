<div align="center">

<img src="site/mark.svg" alt="" width="72">

# Vibe

**The open-source agentic DAW. Not a music generator.**

Record, arrange and mix on Windows, macOS and Linux. Work offline on your own or invite Producer to edit the same notes, clips and effects you do.

**[Download](https://vibedaw.org/)** · [User guide](docs/guide.md) · [Releases](https://github.com/cristonj/Vibe-DAW/releases) · [Contributing](CONTRIBUTING.md)

![Last Light with the arrangement, mixer and a Producer conversation](site/studio.webp)

</div>

## How AI works in Vibe

Vibe applies the idea behind AI coding tools to music production. A coding assistant edits source files you can read and change. Vibe’s optional AI assistant, Producer, edits the notes, clips, tracks and effects in your project.

You can describe a musical goal even if you don’t know the technique to achieve it. Ask Producer to make the vocal easier to hear, or specify exactly which frequencies to cut on the guitars. You can inspect the resulting EQ settings, adjust them yourself and hear the difference.

You decide how much to delegate. Producer can help arrange a whole song, edit a few selected bars or explain a mix without changing anything. [Music Version Control (MVC)](docs/versions.md) lets you hear two mixes at the same beat, combine versions or undo a bass edit while keeping the drums you changed later. You can [back up songs in Git or review them on GitHub](docs/guide.md#git-and-github). The full studio works offline without AI.

This page describes the latest work on `main`. See the [release notes](https://github.com/cristonj/Vibe-DAW/releases/latest) for what’s in the current download.

## Highlights

**A real studio, locally, for free.** A Rust audio engine with MIDI and audio tracks, a piano roll and drum grid, automation, VST® 3 instruments and effects, bus routing with sends and sidechain ducking, mixed meters, punch and loop recording, DAWproject exchange, stems and MIDI. Export native WAV or use an installed FFmpeg for FLAC, AIFF, MP3, AAC, Opus and Vorbis. No account needed.

**Producer, your second pair of ears.** Ask, plan or let it edit. It reads the whole arrangement, measures and listens to what it is working on, writes scripts for the fiddly parts, and makes changes you can undo in one step. Connect through the official Codex, Antigravity or Claude Code client. Listening is disabled for Claude, which can still use local measurements.

**Tab to complete music.** Write a couple of bars and press **Alt+P** to hear the suggested continuation in your mix. Vibe shows one idea at a time, including every proposed lyric line. Keep a word, a bar or the whole phrase. Suggestions run locally in the part you’re editing.

**Read the parts.** Open Sheet music for the full MIDI arrangement or choose the tracks and bars you need. Guitar and bass parts come with tab. Vibe can also listen to a recording and write down its notes or drum hits. Set a clef and instrument for each part, switch between concert and written pitch, then export MusicXML for printing or editing.

**Pro editing.** Multi-note and multi-clip selection, right-click menus on everything, and FL-style tools: quantize, humanize, strum, arpeggiate, chop, glue, flip and snap to key.

**Bring a session across.** Open a copy of a DAWproject, REAPER, Ableton Live or LMMS arrangement. For exact sounds, bring stems too. See [what transfers](docs/guide.md#formats-and-limits).

**Keep your tools close.** Pin Master effects, collapse it by clicking the title and choose **Open pinned on new projects** from its menu. Vibe remembers floating panels for each saved project.

**Deep audio editing.** Listen to selected clips once or loop them while you edit. Remap playback and editing keys in **Settings → Shortcuts**. Audio tools include warp markers, time-stretching, pitch and formant shifts, beat and key detection, vocal tuning, noise repair and estimated stem separation, all on your computer.

**Vibe Connect.** Keep shared songs on your own computer. Pair another computer once with a private code, then open and edit shared copies over the internet while the host is running. This experimental mode needs no account, browser tab or Firebase storage. An iPhone app, now in testing, pairs the same way to play mixes, show lyrics and sheet music, and chat with Producer. [Pair your devices](docs/guide.md#vibe-connect).

**Plug in and play.** MIDI keyboards, pads and controllers connect by themselves and play the selected instrument. Press Record to keep the notes.

**Lyrics that sing.** A word lane with timing, "say it like" pronunciation, tap-along sync, a customizable teleprompter with syllable cues and rest markers, and quick retakes.

**Give Producer context.** Mention a track, sample or effect with `@`, combine skills like `$groove` and `$mix`, or attach a reference recording, screenshot or lyric sheet. Dictate locally and review the text before sending. Ask for a chart to compare levels before and after an edit. [Composer shortcuts and local dictation](docs/guide.md#working-with-producer)

**Steer Producer as it works.** Send a correction mid-turn or queue a follow-up. Codex takes live updates. Gemini resumes on the same draft with a new prompt. Expand the status to inspect measurements and edits. Ask for multiple takes to compare them alongside your original.

**See what your plans have left.** Settings shows the limits of each provider, updates its client and adds up what Vibe used across all three. [Plans and usage](docs/guide.md#plans-limits-and-usage)

**Many songs, many threads.** Keep several songs open in tabs, each with its own Producer threads. Threads keep working in the background, and **Ctrl+P** finds any song, thread or message.

<table>
<tr>
<td width="50%"><img src="site/threads.webp" alt="Producer threads grouped by project"></td>
<td width="50%"><img src="site/score.webp" alt="Last Light in sheet music view with track selection and MusicXML export"></td>
</tr>
</table>

<table>
<tr>
<td width="54%">
<img src="site/piano.webp" alt="Piano roll with note velocities">
<img src="site/automation.webp" alt="A low-pass filter sweep">
<img src="site/lyrics.webp" alt="Word timing for the first line of a verse">
</td>
<td width="46%"><img src="site/activity.webp" alt="Producer explains the timing of the verse and where to breathe"></td>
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
