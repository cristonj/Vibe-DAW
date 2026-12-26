## What's new in Vibe 0.13.0

**Cue works faster and wastes less of your plan.** In our nine everyday tests with Astra 6.3 it took 25 steps instead of 79, about a fifth less time and a quarter of the input tokens.

- Edits fail far less often. When one does, Cue is told the right form and fixes it.
- Cue remembers your taste, your corrections and the plan for each song. The notes stay on your computer. See and forget them in **Settings → Cue → What Cue remembers**.
- Gemini models can hear your song again.
- Scripts can take longer to measure audio, and no longer freeze Vibe's work.

**Library instruments sound right.**

- Most instruments from the online library played an octave too high. New ones play at the right pitch. Instruments already in your songs keep the tuning you heard.
- Library recordings come in at a normal level instead of very quiet.
- Search shows each pitched instrument once, at a normal playing strength.

**Also fixed**

- A song Cue built in several steps could end up looping only its first bar. A loop around the whole song now grows with it.
- Updating inside Vibe works again, starting with this version.

**Removed:** Cue no longer reviews its own work with parallel reviewers, and it no longer picks built-in skills by itself. Type `$` to add one.

### Which file to download

| System | File |
| --- | --- |
| Windows | `Vibe-Windows-x64.msi` installs Vibe. `Vibe-Windows-x64.exe` runs without installing. |
| macOS 12 or later, Apple silicon or Intel | `Vibe-macOS-universal.dmg` |
| Ubuntu, Debian and their relatives | `Vibe-Linux-x64.deb` or `Vibe-Linux-arm64.deb` |
| Other Linux | `Vibe-Linux-x64.tar.gz` or `Vibe-Linux-arm64.tar.gz` |

Windows packages are unsigned. The universal Mac image lacks Apple notarization. Compare your download with `SHA256SUMS.txt` before installing. Linux needs glibc 2.35 or newer.

**Upgrading from 0.12.1 or earlier?** Save your work, quit Vibe and install the package for your platform from the assets below. The updater in those versions rejects the download, because the repository was renamed.

[Installation and platform notes](https://github.com/cristonj/VibeDAW/blob/v0.13.0/docs/guide.md#install) · [Project compatibility](https://github.com/cristonj/VibeDAW/blob/v0.13.0/docs/vibe-format.md) · [Full changes](https://github.com/cristonj/VibeDAW/compare/v0.12.1...v0.13.0)
