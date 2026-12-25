## What's new in Vibe 0.12.0

Producer is now **Cue**. Your conversations, settings and shortcuts carry over. Press **Ctrl+K** to ask Cue for a change, or search for either name in **Find any action**.

### Hear an edit before deciding

- Ask Cue to compare a passage before and after an edit. Click a waveform to loop it, then click the other to switch at the same beat. Press Space to stop.
- **Keep** leaves the edit in place. **Discard** takes back the whole reply in one undoable step, even when the card shows several passages. If later edits overlap, Vibe leaves the song alone.

### Draw notes and build patterns

- In the piano roll, press **B** to draw, **P** to paint repeated notes or **E** to erase. Scroll while dragging to change velocity. Use **Chords** to write several notes at once and **In key** to stay in the song's key.
- Save several tracks as one rack pattern. Edit linked copies together, or make a variation for the next section. Older versions can play the underlying clips if they support your song's file version, but editing there may break the pattern links.

### Audio and notation

- Guitar transcription uses a dedicated model. The score keeps short, successive notes separate when grouping chords.
- Vocal transcription checks the words twice and flags uncertain passages. Echo reduction handles distinct repeats.
- **Split into stems** now requires BS-RoFormer. The old splitter has been removed. The model is not included or automatically downloaded, so splitting is disabled on a fresh install. Existing stem tracks and normal track export still work.

### Which file to download

| System | File |
| --- | --- |
| Windows | `Vibe-Windows-x64.msi` installs Vibe. `Vibe-Windows-x64.exe` runs without installing. |
| macOS 12 or later, Apple silicon or Intel | `Vibe-macOS-universal.dmg` |
| Ubuntu, Debian and their relatives | `Vibe-Linux-x64.deb` or `Vibe-Linux-arm64.deb` |
| Other Linux | `Vibe-Linux-x64.tar.gz` or `Vibe-Linux-arm64.tar.gz` |

Windows packages are unsigned. The universal Mac image lacks Apple notarization. Compare your download with `SHA256SUMS.txt` before installing. Linux needs glibc 2.35 or newer.

**Upgrading from an earlier version?** Save your work, quit Vibe and download the package for your platform from the assets below. The in-app updater may reject the new download address after the repository rename.

[Installation and platform notes](https://github.com/cristonj/VibeDAW/blob/v0.12.0/docs/guide.md#install) · [Project compatibility](https://github.com/cristonj/VibeDAW/blob/v0.12.0/docs/vibe-format.md) · [Full changes](https://github.com/cristonj/VibeDAW/compare/v0.11.2...v0.12.0)
