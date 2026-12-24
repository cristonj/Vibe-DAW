## What's new in Vibe 0.11.1

Vibe has a new look, a metronome, sound controls for its own instruments and a mixer that shows more. This release also fixes recording with a count-in at the start of a song.

### A darker, clearer look

- Near-black backgrounds with neutral greys. Text and icons are heavier, and track colors are stronger.
- The phone app and [vibedaw.org](https://vibedaw.org) match.

### Playback and volume

- **Click the speaker** to mute what you hear. The song and its exports don't change.
- The song's volume is always in view, with exact values, presets and your own favorites. Click the number beside the slider to open them.
- **Metronome** (**K**) follows tempo and meter changes and is never part of an export. Right-click it for its volume.
- **Whole song** resets the loop in one click.
- Recording with a count-in no longer moves the song, so automation, meter and key changes stay in place.

### Mixer and automation

- Meters show left and right, hold their peak and keep the clip light on until you click it. The master stays in view.
- Automate the master volume, or right-click the master strip and choose **Fade out the ending**.
- Press **B** to draw automation by hand. The track's other lanes show behind the one you edit, and places are written in bars.
- Drag strips and effects into a new order. Compare two versions of a track's effects with **A** and **B**.
- Compressor, gate and limiter show how much they turn the sound down.

### Instruments, plug-ins and browser

- Built-in instruments have starting points plus attack, decay, release, brightness and detune.
- Vibe checks each VST 3 bundle in a separate process first. One that crashes or hangs there is named, and your song stays open. **Load all** checks every bundle in one go.
- Set the preview volume in the browser, keep favorites, add tags and name saved effects.

### Writing and editing

- Pick the song key from a list with modes, pentatonics and blues, or let Vibe suggest one from your notes.
- The toolbar shows and edits the tempo at the playhead.
- **Find** steps through matches, finds notes by name and says what **Replace** will change.
- Track colors stay put when you add, delete or move tracks.
- Clicking a piano key plays the track's own instrument, also while the song plays.

### Export

- Export the whole song, the loop or selected bars, with or without the reverb tail.
- Aim for a loudness target. Vibe stops short of clipping and tells you the result.
- Add a title, artist and cover. 16-bit files get a little dither to keep quiet fades smooth.

### Mac and Linux

- **Mac:** quitting with **Cmd+Q** saves first, like closing the window. **Control+click** is a right-click. Shortcuts that macOS keeps for itself have new keys: **Option+Space** suggests, **Cmd+Shift+H** opens the history, and **Cmd+Shift+]** and **[** switch projects. Songs open from Finder and the Dock, each in its own tab.
- **Linux:** resize the window from every side and corner. The DEB package lets `.vibe` files open with a double-click. Updates choose the right package. You can paste pictures on Wayland, and Vibe tells you when your account can't use MIDI devices.

### iPhone companion · TestFlight 2.0.0

- The new near-black look and icon, and heavier type.
- Timed lyrics are read the same way as on the desktop.

### Before sharing a project

Songs that use the new instrument sounds or master volume automation need Vibe 0.11.1. Older versions refuse to open them and leave the file alone. Other songs save as before.

[Installation and platform notes](https://github.com/cristonj/Vibe-DAW/blob/main/docs/guide.md#install) · [Project compatibility](https://github.com/cristonj/Vibe-DAW/blob/main/docs/vibe-format.md) · [Full changes](https://github.com/cristonj/Vibe-DAW/compare/v0.11.0...v0.11.1)

Windows packages are unsigned. The universal Mac image lacks Apple notarization. Compare your download with SHA256SUMS.txt before installing.
