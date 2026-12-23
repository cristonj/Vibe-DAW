## What's new in Vibe 0.11.0

This release gives you more room to arrange, record and undo. It also adds offline Tab suggestions, two ways to follow playback and a way to share a complete song without switching away from your working file.

### Bigger songs and smaller project files

- **128 tracks** per song, up from 48. Each track can hold **16 plug-in inserts**, up from eight.
- **30 minutes of recorded audio** at 48 kHz, up from ten. Reusing the same recording across clips counts it once. Vibe now tells you whether you hit the audio duration or file size limit.
- **Up to 1,000 undo steps.** Vibe can move older audio out of memory and onto temporary storage to keep the undo history manageable.
- New recordings use lossless FLAC. On save, Vibe can also compress eligible WAV recordings and merge duplicates. Stereo stays stereo.
- Printing skips stretches of digital silence and places the resulting clips at their original positions. Quiet notes and reverb tails stay intact.

### Arrangement and playback

- Right-click **Follow** to keep the playhead centered or scroll a page at a time. **Ctrl+L** toggles Follow. Clips and waveforms move more smoothly, and closing a floating window no longer interrupts following.
- **Ctrl+wheel** or pinch to zoom around the pointer. **Alt+wheel** changes track or piano key height. You can also drag the bottom edge of a track header.
- Import several files at once. Drop files where you want them to start, preview clip positions as you drag and hold at the edge to scroll.
- **Stop** or **Home** returns to where playback started. Press it again for bar 1. **Space** still pauses and resumes.
- In the score, the playback marker glides between notes. The page stays still until the next bar needs room.

### Piano roll, MIDI and editing

- Choose bar, triplet, dotted or free timing. Set the arrangement and Rack grids independently. Hold **Shift** while dragging a clip to ignore snapping.
- Press **B** to draw notes to length, resize notes from either edge, draw drum hits in a single stroke and adjust several velocities while preserving their relative differences.
- When recording MIDI, snap moves note starts and keeps the lengths you played. MIDI import handles odd time signatures, and note names follow the song key.
- Use **Ctrl+C**, **Ctrl+X** and **Ctrl+V** with clips and notes. You can paste clips at the playhead in another project. Change shortcuts in **Settings → Shortcuts**.
- Delete acts on the selected clip more reliably. Typing in a field no longer triggers editing commands, and clicking inside **Rename** keeps the menu open.

### Recording, export and project management

- Takes use the track name and take number. If the destination is occupied, Vibe puts the take on a new track and tells you where it went.
- Recordings at different sample rates stay aligned. Higher-quality resampling improves playback, and multichannel imports fold down to stereo.
- Export **FLAC or AIFF** directly in 16-bit or 24-bit, mono or stereo. The export window detects FFmpeg for formats that need it. Watch progress, cancel an export or open the destination folder when it finishes.
- **Export Vibe project** writes a separate `.vibe` file with the audio included. You keep working in the original song.
- Close any project tab with **×** or middle-click. Same-named tabs show their folders, and **Recent** remembers up to 50 local files.

### Producer and suggestions

- A built-in model powers offline musical suggestions. **Tab** accepts a suggestion, **Ctrl+Right** takes part of it and **Esc** dismisses it.
- Producer can load up to 256 recordings and create up to 384 sample clips per request. Those counts reset with each message.
- Chat messages show the selection you were working on when you sent them. The conversation fades into the input box, with the current selection underneath.

### iPhone companion · TestFlight 2.0.0 build 16

- Keep listening in the background, use Now Playing controls and reach playback from the mini-player.
- Mixer moves appear immediately and reach the computer in order. Name, keep and audition individual vocal takes with their original start positions.
- Larger touch targets, more spoken labels and flats in flat keys make the controls and score easier to use.

### Desktop and web details

- Waveforms use the clip color, short clips show their full names on hover, and menus and switches have clearer visual cues.
- On the web, **Remember this computer** starts unchecked. Leave it off to end the sign-in when you close the tab.

### Before sharing a project

Songs with more than 48 tracks, more than eight inserts per track, more than ten minutes of audio or gaps in frozen tracks use **format 6**. Everyone editing those songs needs Vibe 0.11.0 or newer. If a collaborator still uses an older version, use **Save As** before editing to preserve the original. Songs that only need earlier formats still save in those formats.

[Installation and platform notes](https://github.com/cristonj/Vibe-DAW/blob/main/docs/guide.md#install) · [Project compatibility](https://github.com/cristonj/Vibe-DAW/blob/main/docs/vibe-format.md) · [Full changes](https://github.com/cristonj/Vibe-DAW/compare/v0.10.0...v0.11.0)

Windows packages are unsigned. The universal Mac image lacks Apple notarization. Compare your download with SHA256SUMS.txt before installing.
