## What's new in Vibe 0.11.2

Vibe now shows new users around and helps them connect an AI app. Producer can point at anything in the app or your song. Record starts with one click, sheet music prints and saves as PDF, and audio tools let you hear the result first.

![The Vibe studio](https://raw.githubusercontent.com/cristonj/Vibe-DAW/v0.11.2/site/studio.webp)

### Getting started

- The first launch offers a two-minute tour of the demo song. Each step waits for you to try it, or press **Next**. **Skip** or **Esc** leaves at any point.
- Sign in to Codex, Antigravity or Claude Code from the tour.
- Take it again from **Settings → Updates & about → Look around**.

### Producer can show you

- Ask "where do I change this?" and Producer opens the right place and outlines the control, clip, bars or notes. Your song and undo are left alone, and **Back** returns to where you were.
- For something with several steps, Producer runs a short tour in your own song. **Show me** does a step for you, and one undo takes it back.
- When you ask to be shown something, it goes straight there. When showing it was Producer's idea and you are busy, Vibe asks first.
- **Find any action** (**Ctrl+Shift+P**) also finds buttons and settings, and takes you to them.

### Recording

- After the first take, **Record** starts right away with the same choices, also while the song plays. Right-click it to change them.
- Record several inputs of an interface at once, each on its own track.
- Hear your input through headphones while you record.
- Choose the sample rate, buffer and output pair in **Settings → Audio & MIDI**. **Measure** finds the round-trip delay and lines later takes up with the song.

### Audio tools

- Repair, tuning, normalizing, quantizing and silence removal open a panel where you set the strength and switch between **Before** and **After** while the clip loops. The song changes only when you press **Apply**.
- **Removed** plays just what a repair takes out. Loudness targets can be typed.

### Sheet music

- **Pages** shows the music as it prints. Add a title, subtitle, composer and footer, choose A4 or Letter, and print or save a PDF.
- **Even timing** moves the music at one speed.
- The window sits below the transport, so Play and the tempo stay in reach.

### Easier to read and use

- Positions, lengths, levels and negative numbers are written the same way in every panel.
- Fader marks are evenly spaced, and nothing shows through beside the master.
- **Settings** keeps one size on every page and groups the shortcuts.
- Lists line up with their search box. Threads show whether they are working, waiting, stopped or done by shape as well as color.
- The arrow keys move and resize clips, notes and automation points.
- Controls have names that screen readers can say. **Settings → General → Reduce motion** turns off animation.

### Phone app

These need the next TestFlight build of the iPhone app and Vibe 0.11.2 on your computer.

- Send a take to the song. It lands where you sang it.
- Undo and redo what you changed from the phone.
- Loop a section, set the master level, and rename, duplicate or delete songs.
- Select several notes and edit them together, and fill several bars of the rack before saving.

### Website

- Phones and small windows download much smaller pictures.
- **Delete account…** on the web account page removes your cloud songs and their audio.

### Before sharing a project

Songs save as before, and Vibe 0.11.1 opens them.

### Which file to download

| System | File |
| --- | --- |
| Windows | `Vibe-Windows-x64.msi` installs Vibe. `Vibe-Windows-x64.exe` runs without installing. |
| macOS 12 or later, Apple silicon or Intel | `Vibe-macOS-universal.dmg` |
| Ubuntu, Debian and their relatives | `Vibe-Linux-x64.deb` or `Vibe-Linux-arm64.deb` |
| Other Linux | `Vibe-Linux-x64.tar.gz` or `Vibe-Linux-arm64.tar.gz` |

Windows packages are unsigned. The universal Mac image lacks Apple notarization. Compare your download with `SHA256SUMS.txt` before installing. Linux needs glibc 2.35 or newer.

Already have Vibe? Click **Update to 0.11.2** in the footer when it appears, or press **Check now** in **Settings → Updates & about**.

[Installation and platform notes](https://github.com/cristonj/Vibe-DAW/blob/v0.11.2/docs/guide.md#install) · [Project compatibility](https://github.com/cristonj/Vibe-DAW/blob/v0.11.2/docs/vibe-format.md) · [Full changes](https://github.com/cristonj/Vibe-DAW/compare/v0.11.1...v0.11.2)
