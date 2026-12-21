<div align="center">

<img src="site/mark.svg" alt="" width="72">

# Vibe

**The open-source agentic DAW. Not a music generator.**

Record, arrange and mix on Windows, macOS and Linux. Work offline on your own or invite Producer to edit the same notes, clips and effects you do.

**[Download](https://vibedaw.org/)** · [User guide](docs/guide.md) · [Releases](https://github.com/cristonj/Vibe-DAW/releases) · [Contributing](CONTRIBUTING.md)

![Last Light with the arrangement, mixer and a Producer conversation](site/studio.webp)

</div>

## Why I built Vibe

Somewhere in the middle of building Vibe with AI, I caught myself going back and forth over the weight of a plus sign. I knew exactly how I wanted it to look. I’d try a change, see it in context, change my mind and try again. I had my hands in every little decision because I cared about every little decision.

And I kept thinking, **what if I could work on a song like this?**

Say you record a rough vocal on your first take. Your voice cracks on the last word of the chorus. You were about to record it again, but there’s something in that half second you couldn’t do twice if you tried.

> Keep that take. Drop the drums right before my voice cracks.

Producer edits the drum clips in your arrangement. You hit play. For a second it’s just your voice in the room. Now you’ve got three more ideas.

> What if the bass stayed in? Try that on another version. Bring the drums back one beat late.

You switch between the two. The first one hits harder, but you love how the drums come back in the second. Keep that entrance. Grab the kick in the piano roll and slide it a little closer. Spend twenty minutes on it if you want. It’s your song.

That’s the part of making music I want more of. The moment you hear one tiny thing and suddenly know where the whole song could go. If you’re new to production, you can follow that instinct before you know the name of the technique. If you’ve spent years behind a mixing desk, you can try the wild arrangement you’d usually talk yourself out of because it would take an hour to set up.

Vibe gives Producer access to the same editable song you see. You can [inspect its changes](docs/versions.md), take over at any point, or turn it off and keep working offline. Your recording, your timing, your taste and even the imperfections you fought to keep are what make the song yours.

**You should be able to make the music you hear in your head, even when you don’t yet know how to make it with your hands.**

This page describes the latest work on `main`. See the [release notes](https://github.com/cristonj/Vibe-DAW/releases/latest) for what’s in the current download.

## Highlights

**A real studio, locally, for free.** A Rust audio engine with MIDI and audio tracks, a piano roll and drum grid, automation, VST® 3 instruments and effects, bus routing with sends and sidechain ducking, mixed meters, punch and loop recording, DAWproject exchange, stems and MIDI. Export native WAV or use an installed FFmpeg for FLAC, AIFF, MP3, AAC, Opus and Vorbis. No account needed.

**Producer, your second pair of ears.** Ask, plan or let it edit. It reads the whole arrangement, measures and listens to what it is working on, writes scripts for the fiddly parts, and makes changes you can undo in one step. It works with supported ChatGPT or Google AI plans through the official Codex or Antigravity client.

**Tab to complete music.** Autocomplete suggests the rest of a drum bar, the next phrase of a melody, the next lyric line or the next section of the arrangement, built from your song's own material. It runs on your computer.

**Pro editing.** Multi-note and multi-clip selection, right-click menus on everything, and FL-style tools: quantize, humanize, strum, arpeggiate, chop, glue, flip and snap to key.

**Bring a session across.** Open a copy of a DAWproject, REAPER, Ableton Live or LMMS arrangement. For exact sounds, bring stems too. See [what transfers](docs/guide.md#formats-and-limits).

**Keep your tools close.** Pin Master effects, collapse it by clicking the title and choose **Open pinned on new projects** from its menu. Vibe remembers floating panels for each saved project.

**Deep audio editing.** Listen to selected clips once or loop them while you edit. Remap playback and editing keys in **Settings → Shortcuts**. Audio tools include warp markers, time-stretching, pitch and formant shifts, beat and key detection, vocal tuning, noise repair and estimated stem separation, all on your computer.

**Lyrics that sing.** A word lane with timing, "say it like" pronunciation, tap-along sync, a customizable teleprompter with syllable cues and rest markers, and quick retakes.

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
