## What's new in Vibe 0.12.1

**Split into stems** works on a fresh install again. Vibe 0.12.0 needed the BS-RoFormer model but could not download it.

- Vibe now downloads the model in the background after it opens, about 175 MB once. If you close Vibe partway, the download continues next time.
- If you split a clip before the download finishes, the split waits and shows the progress. You can cancel it.
- Cue can split audio without any setup.
- Splitting is still not available on Linux ARM64.

For everything else that is new, see the [0.12.0 notes](https://github.com/cristonj/VibeDAW/releases/tag/v0.12.0).

### Which file to download

| System | File |
| --- | --- |
| Windows | `Vibe-Windows-x64.msi` installs Vibe. `Vibe-Windows-x64.exe` runs without installing. |
| macOS 12 or later, Apple silicon or Intel | `Vibe-macOS-universal.dmg` |
| Ubuntu, Debian and their relatives | `Vibe-Linux-x64.deb` or `Vibe-Linux-arm64.deb` |
| Other Linux | `Vibe-Linux-x64.tar.gz` or `Vibe-Linux-arm64.tar.gz` |

Windows packages are unsigned. The universal Mac image lacks Apple notarization. Compare your download with `SHA256SUMS.txt` before installing. Linux needs glibc 2.35 or newer.

**Upgrading from an earlier version?** Save your work, quit Vibe and download the package for your platform from the assets below. The in-app updater may reject the new download address after the repository rename.

[Installation and platform notes](https://github.com/cristonj/VibeDAW/blob/v0.12.1/docs/guide.md#install) · [Project compatibility](https://github.com/cristonj/VibeDAW/blob/v0.12.1/docs/vibe-format.md) · [Full changes](https://github.com/cristonj/VibeDAW/compare/v0.12.0...v0.12.1)
