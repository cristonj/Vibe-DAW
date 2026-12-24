## What's new in Vibe 0.11.1

Vibe has a new near-black look, a metronome, sound controls for its own instruments, a mixer that shows more and an export that can hit a loudness target. Recording with a count-in at the start of a song now stays in time. Mac and Linux got a round of fixes of their own.

![The Vibe studio in its new near-black look](https://raw.githubusercontent.com/cristonj/Vibe-DAW/v0.11.1/site/studio.webp)

### A darker, clearer look

- Near-black backgrounds and neutral greys replace the blue-greys. Text and icons are heavier, and track colors are stronger.
- The phone app, the app icon and [vibedaw.org](https://vibedaw.org) match.

### Playback and volume

- **Metronome** (**K**) clicks on every beat and follows tempo and meter changes. Right-click it for its volume, or to hear it only while recording. It is never part of an export.
- **Click the speaker** to mute everything you hear, including keys and previews. The song and its exports don't change.
- The song's volume is always in view. Click the number beside the slider to type an exact value, pick a preset or keep your own favorites.
- **Whole song** sets the loop back to the full song in one click.
- The toolbar shows the tempo at the playhead and edits it there. Right-click it to tap a tempo, halve or double it, or add a change at this bar.

### Mixer

- Meters show left and right and hold recent peaks. The clip light stays on until you click it.
- The master stays in view while the tracks scroll. Drag a strip by its name to move it.
- The compressor, gate and limiter show how much they turn the sound down.
- Keep two versions of a track's effects as **A** and **B** and switch between them while the song plays.

### Automation

- Automate the master volume. To end a song with a fade, right-click the master strip and choose **Fade out the ending**.
- Press **B** and drag to draw a curve. Only the points it needs are kept.
- The track's other lanes show faintly behind the one you edit, and places are written as bars and beats.

### Instruments, plug-ins and browser

- Every built-in instrument except the drum machine has four starting points, plus attack, decay, release, brightness and detune.
- **Load all** checks each VST 3 bundle in a separate process and adds the ones that work. A plug-in that crashes or hangs is listed with the reason, and your song stays open.
- Drag effects into a new order in the rack.
- The browser has its own preview volume, plus favorites and tags for the files you use often. Saved effects can be named.

### Writing and editing

- Choose the song key from 12 scales, including the modes, pentatonics and blues, or let Vibe suggest one from your notes. The piano roll names black keys to match, so F minor shows Ab instead of G#.
- **Find** ignores upper and lower case, steps through matches, finds notes by name such as F#3 and says what **Replace** will change.

### Export

- Export the whole song, the loop or selected bars. For a range, **Let the ending ring** keeps the reverb after the cut.
- Pick −14, −16 or −9 LUFS, or type your own target. Vibe stops short of clipping and reports the result.
- Add a title and artist to FLAC and compressed files, and a cover to FLAC, MP3 and AAC. 16-bit files get a little dither to keep quiet fades smooth.

### Fixed

- Recording from bar 1 with a count-in no longer plays automation, meter and key changes early.
- Tracks keep their colors when you add, delete or move other tracks.
- Clicking a piano key plays the track's own instrument, including sampler tracks and while the song plays.

### Mac

- **Cmd+Q** and quitting from the Dock save first, the same as closing the window.
- Double-click a `.vibe` file in Finder or drop it on Vibe in the Dock. Each song opens in its own tab.
- **Control+click** is a right-click.
- Shortcuts that macOS keeps for itself have new keys. **Option+Space** suggests what comes next, **Cmd+Shift+H** opens the history, and **Cmd+Shift+]** and **Cmd+Shift+[** switch projects.
- If an update can't be installed, Vibe tells you and your current version stays in place.

### Linux

- Resize the window from every side and corner.
- The DEB package opens `.vibe` files with a double-click. Updates tell DEB and TAR.GZ installs apart, and a DEB opens in your software installer.
- Paste pictures into Producer on Wayland desktops that support it.
- More audio interfaces work, including 24-bit ones, and playback asks the system for priority.
- If your account can't use MIDI devices, Vibe says so and shows the command that allows it.

### iPhone companion · TestFlight 2.0.0

- The new near-black look and icon, with heavier type.
- Timed lyrics are read the same way as on the desktop.

### Before sharing a project

Songs that use the new instrument sounds or master volume automation need Vibe 0.11.1. Older versions refuse to open them and leave the file alone. Other songs save as before.

### Which file to download

| System | File |
| --- | --- |
| Windows | `Vibe-Windows-x64.msi` installs Vibe. `Vibe-Windows-x64.exe` runs without installing. |
| macOS 12 or later, Apple silicon or Intel | `Vibe-macOS-universal.dmg` |
| Ubuntu, Debian and their relatives | `Vibe-Linux-x64.deb` or `Vibe-Linux-arm64.deb` |
| Other Linux | `Vibe-Linux-x64.tar.gz` or `Vibe-Linux-arm64.tar.gz` |

Windows packages are unsigned. The universal Mac image lacks Apple notarization. Compare your download with `SHA256SUMS.txt` before installing. Linux needs glibc 2.35 or newer.

Already have Vibe? Click **Update to 0.11.1** in the footer when it appears, or press **Check now** in **Settings → Updates & about**.

[Installation and platform notes](https://github.com/cristonj/Vibe-DAW/blob/v0.11.1/docs/guide.md#install) · [Project compatibility](https://github.com/cristonj/Vibe-DAW/blob/v0.11.1/docs/vibe-format.md) · [Full changes](https://github.com/cristonj/Vibe-DAW/compare/v0.11.0...v0.11.1)
