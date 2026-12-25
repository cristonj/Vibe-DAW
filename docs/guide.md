# Vibe user guide

Everything about using Vibe, from installing it to working with Cue. For building from source, see the [development guide](development.md).

- [Install](#install)
- [First session](#first-session)
- [Sheet music](#sheet-music)
- [Cue setup](#cue-setup)
- [Working with Cue](#working-with-cue)
- [Privacy and provider terms](#privacy-and-provider-terms)
- [Projects and sync](#projects-and-sync)
- [History](#history)
- [Moving from the web edition](#moving-from-the-web-edition)

See [the .vibe format](vibe-format.md) for how to share songs across versions.

## Install

Get [Vibe 0.12.1](https://github.com/cristonj/VibeDAW/releases/tag/v0.12.1) from GitHub Releases. For a file integrity check, compare the SHA-256 of your download with [SHA256SUMS.txt](https://github.com/cristonj/VibeDAW/releases/download/v0.12.1/SHA256SUMS.txt).

**Windows x64** · The [MSI installer](https://github.com/cristonj/VibeDAW/releases/download/v0.12.1/Vibe-Windows-x64.msi) adds Start menu and desktop shortcuts for your account. The [portable EXE](https://github.com/cristonj/VibeDAW/releases/download/v0.12.1/Vibe-Windows-x64.exe) runs without installation. Both files are unsigned. In PowerShell, use `Get-FileHash .\Vibe-Windows-x64.msi` to check the installer.

To pin Vibe, choose **File → Pin to taskbar…** and confirm with Windows. The prompt appears only if Windows allows it. Otherwise, right-click the running app on the taskbar and select **Pin to taskbar**.

**Mac** · [Universal DMG](https://github.com/cristonj/VibeDAW/releases/download/v0.12.1/Vibe-macOS-universal.dmg) for Apple silicon and Intel, macOS 12 or later. Open the disk image and drag Vibe to Applications. This build has an ad hoc signature and has not been notarized by Apple. macOS may block it on first launch. Review [Apple’s guidance on app security](https://support.apple.com/en-us/102445) before deciding whether to open it.

**Linux** · Use `uname -m` if you’re unsure which build to choose.

| Processor | Debian or Ubuntu | Other glibc desktops |
| --- | --- | --- |
| Intel or AMD (`x86_64`) | [x64 DEB](https://github.com/cristonj/VibeDAW/releases/download/v0.12.1/Vibe-Linux-x64.deb) | [x64 TAR.GZ](https://github.com/cristonj/VibeDAW/releases/download/v0.12.1/Vibe-Linux-x64.tar.gz) |
| ARM (`aarch64`) | [ARM64 DEB](https://github.com/cristonj/VibeDAW/releases/download/v0.12.1/Vibe-Linux-arm64.deb) | [ARM64 TAR.GZ](https://github.com/cristonj/VibeDAW/releases/download/v0.12.1/Vibe-Linux-arm64.tar.gz) |

Open the DEB with your software installer, or run `sudo apt install ./Vibe-Linux-x64.deb` in the folder it is in. For a portable copy, extract the archive and run `./Vibe/vibe` from the directory where you extracted it. Linux requires glibc 2.35 or newer, ALSA, OpenGL, an X11 or Wayland desktop and a desktop portal for file pickers.

On Mac use **Command** in place of **Ctrl** and **Option** in place of **Alt** for the shortcuts below, with a few exceptions that macOS keeps for itself. **Option+Space** suggests what comes next, **Command+Shift+H** opens the history, and **Command+Shift+]** and **Command+Shift+[** switch projects. **Command+Shift+Z** redoes an edit. **Control+click** is a right-click.

On Mac, double-click a `.vibe` file in Finder or drop it on Vibe in the Dock to open it in its own tab. When you log out or restart with Vibe open, macOS may say that Vibe interrupted it. Vibe saves and closes first. Then log out again.

### Uninstall and local data

On Windows remove Vibe from **Settings → Apps → Installed apps**. On macOS move the app from Applications to the Trash. On Linux remove the `vibe-daw` package or delete the extracted app folder. Your projects, recent files list, local Cue threads, exported conversations, provider credentials and preferences remain. To remove all local thread history, close Vibe and remove only the files in `~/.vibe/threads/`. To stop Vibe reconnecting while keeping the CLI signed in, open **Settings → Providers**, then **Disconnect** for each provider. Deleting `~/.vibe/producer.json` resets your choices, including the disconnect flags. Earlier builds used a separate Codex profile at `~/.vibe/codex`. Its contents stay untouched. See [Google accounts](#google-accounts) for shared sign-out.

### Updates

**Upgrading from an earlier version?** Save your work, quit Vibe and install the [download for your platform](https://github.com/cristonj/VibeDAW/releases/tag/v0.12.1). Older builds may reject the new download address after the repository rename. If you see **Unexpected download location**, use the same manual steps.

Vibe checks GitHub for a new release when it starts. When one is out, an **Update to** button with its number appears in the footer. Click it to download the update, then **Restart to update**. Vibe checks the download against the release's published SHA-256 checksums, saves your work, installs the new version and reopens. A Debian package install copies the package to your Downloads folder and opens it in your software installer instead. Restart Vibe when it has finished.

**Settings → Updates & about** shows the same controls. Codex, Antigravity and Claude Code update from **Settings → Providers**. Each card shows the installed version and its **Update** button runs the client's own updater, or npm if you installed it that way. If Vibe only found a copy of Antigravity that belongs to another app, updating gives you your own copy and leaves the other one alone. Turn off **Check for Vibe updates at launch** to check only when you press **Check now**. Update checks contact only GitHub and the npm registry and send nothing about you or your songs.

## First session

The first time Vibe opens, it offers a two-minute look around: playing the demo, tracks and clips, the editor and mixer, recording, sounds and signing in to an AI app for Cue. Each step waits for you to do it or press **Next**. **Back** returns to the step before and **Show me** does it for you. **Skip**, **Skip tour** or **Esc** leaves at any point. Take it again from **Settings → Updates & about → Look around**, or type "show me around" in **Find any action**.

1. **Play the demo.** Press **Space** to play or pause Afterglow. **Home** stops and goes back to where playback started. Press it again for bar 1.
2. **Move around.** Click a ruler to seek immediately. Drag the timeline or piano roll ruler to preview a position while the music keeps playing, then release to jump there. **Metronome** (**K**) clicks on every beat with a higher click on the first beat of the bar, following meter and tempo changes. Right-click it for its volume or to hear it only while recording. It is never part of an export. **Loop** repeats the bar range shown above the timeline. Open that range to change it or adjust swing. **Whole song** beside it appears when the loop is shorter than the song and sets it back. Click the speaker to mute everything you hear, keys and previews included, and again to bring it back. This never changes the song or its exports. The slider beside it is the volume of the whole song, the same as the **Master** fader in the mixer. It is in the top bar, or at the bottom of a narrow window. Double-click it for 0 dB, or hold **Shift** while dragging for small steps. Click the number for an exact volume, presets and your own favorites, which the bookmark adds and removes.
3. **Start your own.** **File → New project** opens a blank session. Choose **+ Add track**, drag in files or use **Import**. Several files come in together as one undo step. Files dropped on the arrangement land at that bar, and audio joins the audio track under the pointer when it has room. With **Import**, audio starts at the playhead and MIDI becomes editable tracks from beat zero.
4. **Arrange clips.** Double-click an empty bar to create a clip. On an audio track that offers **Record here** and **Import here…**. Hover over a short clip to see its full name. The grid menu beside the zoom control sets where clips land. Hold **Shift** while dragging to ignore the grid. Hold a clip or a file at the edge to scroll. Drag a clip to move it, or its right edge to resize it. With a clip selected, the **arrow keys** move it along the grid or to another track, **Shift+Left** and **Shift+Right** change its length and **Alt+arrows** go to the next clip. The same keys work on notes in the piano roll and on automation points. **Ctrl+D** duplicates the selected clip into the adjacent empty span. **Ctrl+C** and **Ctrl+V** copy clips to the playhead, also into another project. Use separate tracks to layer parts at the same time.
5. **Come back tomorrow.** Close Vibe and reopen it. Your tabs come back in order with the same song in front. Vibe restores the window, panel sizes, editor, selection, zoom and playhead. Playback stays stopped.

### Where your work goes

On the first edit or conversation in a new song, Vibe creates a portable `.vibe` file in `~/Music/Vibe Projects/`. The file includes the song’s audio. When you give an automatically named Untitled song a title, Vibe uses it in the filename on the next local autosave. The ID stays the same. It checks for collisions and copies history before retiring the placeholder. Open an existing desktop project and edits go back to that file. Hover over the check in the toolbar to see its location. Use **File → Save as** to choose another location or **Fork project** to branch before experimenting.

Vibe checks for changes every two seconds and finishes saving when you quit. If another program changes the original, Vibe keeps your edits in a separate file. The recovery copies of open tabs live in `~/.vibe/workspace/` and the window layout in `~/.vibe/ui.ron`. Keep separate backups for older versions. Undo history lasts for the current session. Finish a recording and let Cue finish before closing.

On your first launch after upgrading, open previous files from **Projects → Recent**. Earlier versions didn't record the open tabs. An untouched blank tab stays in the workspace without creating an empty song in Music.

### Make room for the music

Click a floating panel’s title to collapse or expand it. Drag the title to move it, or pin it to lock its position and size. Vibe remembers the layout for each saved project. In Master effects, Find or Paste lyrics, choose **… → Open pinned on new projects** to start with that panel in place.

The top toolbar doubles as the title bar. Drag empty space beside the transport to move the window. Double-click that space to maximize or restore. On Windows, click the square beside Close to maximize or restore. Hover over it for Snap Layouts where the window fits. On Mac, use the usual traffic lights. In a narrow window, the position sits above the tempo and a check mark shows the save status. Open **File** for Undo, Redo and export. Undo on a fresh, unsaved New Project tab returns to the previous tab. Redo brings it back. Song edits undo first. A saved, linked or busy tab or one with a conversation stays open.

Open or drop a DAWproject, REAPER RPP, Ableton Live ALS or LMMS MMP/MMPZ arrangement to work on a copy. Review notes, timing and sounds before saving. Vibe reads supported clips and initial tempo. Instruments use substitutes. Plug-ins, automation, warping, complex repeats and tempo changes do not transfer reliably. Keep relative audio below the project folder or embed it in DAWproject. Missing media gets a cue. Use stems for an exact rendered performance.

**Browser** in the Arrangement header opens patterns, sounds, your own folders, plug-in and effect presets and recent projects beside the arrangement. In a small window it opens on top. Click a sound to hear it. While the song plays, loops join in at its tempo when **Match tempo** is on. Drag a sound onto a track, or use its add button to place it at the playhead. **Add a folder…** lists the WAV, AIFF, FLAC, MP3 and other recordings in a folder of yours. New files appear by themselves while the browser is open. Right-click the folder to remove it.

**Volume** in the browser sets how loud previews are. It doesn't change the sound you add. Point at a row and choose the bookmark to keep it under **Favorites**, or right-click it to add **Tags…** that the search finds too. Favorites and tags stay on this computer in `~/.vibe/library.json`, and an entry waits there while its drive is unplugged. **Effects → Save this track’s effects** asks for a name. It saves the built-in effects only, not VST 3 plug-ins. Right-click a saved one to rename or delete it.

On Windows 11, if the pointer catches where two displays don’t line up, try **Settings → System → Display → Multiple displays → [Ease cursor movement between displays](https://blogs.windows.com/windows-insider/2022/02/16/announcing-windows-11-insider-preview-build-22557/)**. This setting applies to all apps.

Use the magnifiers in **Arrangement** or **Automation** for the shared timeline, from 1% to 6,400%. The piano roll, step grid and waveform have independent zoom controls. Drag the percentage left or right for continuous zoom, hold **Shift** for fine adjustments or click it to fit the song or clip. **Ctrl+=** and **Ctrl+-** zoom the shared timeline, **Ctrl+0** fits the song and **Z** zooms to the selection. **Ctrl+wheel** or a pinch zooms around the pointer in any timeline. **Alt+wheel** changes the height of the tracks or piano keys. You can also drag the lower edge of a track name. **Fit notes** shows every pitch in the clip. Double-click an editor tab to fill the window with it, and again to go back. To make text and buttons larger, open **Settings → General → Interface size**.

Drag the divider beside the track names, above the editor or beside Cue. Right-click the Cue button in the top bar to dock it on the left or right. Hide the track names with the button beside **Arrangement**. The arrow at the far right of the editor tabs folds the editor down to a strip. Click any tab to bring it back. The tabs share one height, so switching editors keeps the divider in place.

Open the **gear** in the top bar, **File → Settings** or **Ctrl+,** to set up Vibe. Settings are remembered between launches.

- **General** has the panels, Cue side, interface size, position display and what new projects open.
- **Audio & MIDI** picks the device Vibe plays through and records from, tests the sound, lists connected keyboards and sets the control sounds.
- **Editing** has the grid, new-note defaults and Tab suggestions. **Shortcuts** lists every key. You can change all but the standard ones, such as copy, paste, arrows and Esc. Tooltips and menus show the keys you chose.
- **Cue** sets what it may hear and look up, and **How you like to work** is sent with every message, such as your genre or how much to explain.
- **Providers** and **Usage** show your plans. See [Plans, limits and usage](#plans-limits-and-usage).
- **Files & sharing** shows what Vibe keeps on this computer and clears it.

**Reset layout** under **General** restores the default view. **Restore defaults** under **Updates & about** resets everything except projects, accounts and what you wrote to Cue.

![Settings with the plan limits of three providers](../site/settings.webp)

### Record a take

Move the playhead to where the take should start and click the round **Record** button beside Play, or press **R**. The first time, Vibe asks what to record. Choose your microphone or interface and an input. After that take, **Record** starts at once with the same choices. Right-click it and choose **Audio options…** to change them. **Settings → Audio & MIDI → Record starts right away** turns this off.

Press **Record** while the song plays and the take joins in without stopping it. Press it again to keep the take and play on. **Space** or **Stop & keep** keeps the take and stops. The bar at the bottom shows the time and the recent input level, and leaves the song in view.

- **Inputs.** Record one mono channel or a stereo pair. The **+** beside it adds another input, so a guitar and a voice become two takes on their own tracks that start together.
- **Record into** a track with room for the take, or a new one. If something is already there, the take goes to a new track and Vibe says which. Takes are numbered after the track, such as **Vocals · take 3**.
- **Count-in** plays one or two bars of clicks first. The song plays through it too, except before bar 1.
- **Between bars** starts at the first bar and stops at the beginning of the end bar.
- **Loop** in the top bar repeats the passes. The audio dock lists up to 64 complete passes with the last selected. Play, choose, rate or delete them there. If you stop during the first pass, Vibe keeps that partial recording. Later, an unfinished last pass stays outside the selected clip.
- **Check levels** shows the input meter without saving audio.
- **Play the song while recording** gives you the backing track. Use headphones to keep it out of the microphone.
- **Hear the input** plays your voice or instrument back to you. A smaller **Buffer** in Settings shortens the delay. If your interface can do this itself, use that instead: it has no delay at all.

**Keep & retry** keeps the take and gets ready at the same start. Undo removes a take in one step, with all its inputs. Lyrics appear above the bar while you record. Vibe saves 24-bit audio. If a take runs past the loop, Vibe turns repeat off so you can hear all of it. If your operating system asks, let Vibe use the microphone.

If your takes land early or late against the song, open **Settings → Audio & MIDI → Round-trip delay**, hold the microphone near the speaker or connect an output to an input, and choose **Measure**. Vibe plays a few clicks, finds them in the recording and moves later takes by the difference. The same page sets the sample rate, the buffer and which outputs an interface plays through.

![Recording setup with channel selection, meter and backing-track switch](../site/recording.webp)

### Change the time signature

Click the signature beside the tempo. For a verse in 7/8 and a chorus in 4/4, apply **7/8** from bar 1, then **4/4** from the first bar of the chorus. Click an existing marker to edit it or choose **Remove change** for any marker after bar 1.

Changing the meter redraws the bar lines. Clips, automation points and lyrics stay at their musical positions. A loop aligned to whole bars follows those bar numbers. The tempo is measured in quarter notes per minute throughout. The BPM in the toolbar is the tempo at the playhead. Right-click it to tap a tempo, halve or double it, or add a change at this bar.

### Notes and drums

Right-drag across the arrangement to pan. In any view that scrolls, **middle-click** and move the pointer to scroll in that direction, or hold and drag. Click to stop. **Follow** holds the playhead in the middle of the view while the song plays and moves the timeline under it, or turns a page at a time when the playhead reaches the edge. Right-click **Follow** (or open **Settings → General → Follow style**) to switch between **Center playhead** and **Page scroll**. At the start and end of the song the view stays put and the playhead moves instead. Scroll away and it lets go until the playhead catches up or you press Play again. **Ctrl+L** turns it on or off. Right-click a track header, clip or mixer strip and open **Color** to choose a hue, adjust saturation and brightness, enter RGB values or paste a hex color. **Apply** colors the selection in one edit. **Default** restores the track palette or lets clips and mixer strips follow their track. The picker remembers your last ten colors during the session.

Select a clip to open its editor. **Listen** (Shift+Space) plays the selected clips once in isolation. **Loop selection** (Ctrl+Shift+Space) repeats them while you edit. Both are in the Clip menu and on the audio toolbar. Stop returns to the previous playhead without changing the song loop. Change these defaults in **Settings → Shortcuts**. Click a grid cell to write a note, and drag a note or either edge to move or resize it. [Draw notes](#draw-notes) has the pen, brush, eraser and chords. The grid menu has whole bars, triplets, dotted values and **Off**. Hold **Shift** while dragging to ignore it once. Click or drag across drum steps to paint or clear hits in one stroke. Dragging **Vel** with several notes selected shifts them together so accents stay intact. Scroll or use the octave arrows above the keyboard to reach all pitches, and click the keyboard to audition a note while stopped. Edit instrument and track settings from the colored track name in the dock.

**Select several notes** with **Ctrl+click** to toggle, **Shift+click** to extend or a drag on empty space to draw a selection box. Hold **Shift** or **Ctrl** to add the box to what is selected. **Ctrl+A** selects the whole clip. Drag, resize or delete the selection together. **Up/Down** moves it a semitone, **Shift+Up/Down** an octave, and **Left/Right** one snap step. The same selection works for clips in the arrangement, tracks in the arrangement, mixer and step rack, lines in **Notes & lyrics** and points in **Automation**. With several tracks selected, volume, pan, mute, solo, color, duplicate and delete apply to all of them. In **Automation**, hold **Ctrl** and drag to select points with a box.

**Tools** edits the selected notes. Clear the selection to edit the whole clip. Select several MIDI clips in the arrangement to transform them together. The other selected patterns appear faintly at the same local start. **Ghost notes** shows overlapping parts from other melodic tracks when editing one clip.

- Drag a tool slider to preview the result. Release to commit one undo step. Buttons apply the displayed settings. Quantize can move releases and delay offbeats with swing. Humanize uses a repeatable seed.
- **Groove** captures timing and dynamics from the active MIDI clip or detected attacks from an audio clip. Choose a grid, name the pattern and extract it. Reusing a name replaces that groove. Choose a saved groove and adjust strength, or remove it from the song.
- Scale, ramp or compress velocity. Set fixed lengths, scale durations or choose legato or staccato. Transpose by semitones, octaves or scale degrees. Key shading and snap follow the key at each position. Strum, arpeggiate, chop, glue, reverse and invert are also available.

**Show lane** opens velocity, pitch bend, modulation, expression, sustain, pressure or a numbered CC. Drag the divider to resize it. Draw freely, draw a line, paint grid steps, move a point or erase a range. Erasing velocity sets it to zero. A point holds its value unless Glide connects it to the next point. Right-click a point to type a value or change its glide. Bend uses semitones. The other lanes use 0 to 1.

Select notes to adjust the incoming and outgoing bend, pressure, timbre, pan and articulation. In compact layouts open **Note** or right-click a note and choose **Expression**. Drag either round bend handle vertically on a wide selected note.

### Draw notes

A faint note shows what a click will write and where. The next note takes the length and velocity of the last one you drew, changed or clicked.

| Tool | What a drag does |
| --- | --- |
| **Select** | Draws a selection box. A click on empty space still writes a note. |
| **Draw** (B) | Writes a note the moment you press. Go sideways for its length, up or down for its pitch. |
| **Paint** (P) | Writes a run of notes that follows the pointer. Keep it level for repeats or draw a curve for a melody. Hold Shift to stay on one pitch. |
| **Erase** (E) | Removes every note it crosses. |

These work with every tool:

- **Drag with the right button** to erase. It clears drum steps too. A right-click without a drag opens the note's menu. To remove notes with a click instead, turn on **Settings → Editing → Right-click removes a note** and open the menu with Ctrl+right-click.
- **Roll the mouse wheel while holding a note** to make it louder or softer. **Ctrl+Shift+drag** up or down does the same for the whole selection.
- **Alt+drag** leaves a copy behind.
- **Esc** takes back the stroke you are drawing. Each stroke is one undo step.

Turn on **In key** and everything you draw or move lands in the song's key. Chords keep their place in the key when you move them. **Chords** writes a whole chord with each press. **Chord in key** and **7th chord in key** pick the right kind of chord for the note you click. The others, such as **Minor** and **Sus4**, stay the same anywhere. Chords work with the pen and the brush.

### Record MIDI

Plug in a MIDI keyboard, pads or a controller. It connects by itself, shows in the footer and plays the selected instrument track straight away. Press **Record** with that track selected to record its notes. Without a keyboard, right-click Record and choose **MIDI options…**, then play the computer keys from A through P. A starts on middle C. **Z** and **X** move the keys down or up an octave, **C** and **V** play softer or harder. On Linux, if Vibe says that MIDI devices are blocked, run `sudo usermod -aG audio $USER` and restart the computer.

Choose a one- or two-bar count-in and optional timing snap to the piano grid. Snap moves where a note starts and keeps the length you played. For notes already there, **Keep** adds the take to them and **Replace** removes attacks and controller points in the recorded interval. Empty gaps get new MIDI clips. Press **Record**, then Space or **Stop & keep**. **Discard** leaves the song unchanged. If a device disconnects, plug it back in and it reconnects. The take captures velocity, bend, CC including sustain, channel pressure and per-note pressure. Input bend assumes a two-semitone range.

![Piano roll with a broken F minor chord and a short answering phrase](../site/piano.webp)

![Step grid with a three-clap fill at the end of bar eight](../site/drums.webp)

### Mixer

Each channel has level, pan, mute and solo, plus low pass, drive, echo and space. Right-click the strip name and choose **Routing and sends**. Pick a bus for **Output**, route up to eight sends to buses and turn their level dials, or choose a **Sidechain** source and adjust the ducking amount and release. Vibe refuses routings that would loop back on themselves. Grab a fader by its cap to move it from its current level, or click the slot to jump. Drag an effects dial up or down, and hold **Shift** for finer adjustments. Double-click to return a fader to 0 dB, center a pan slider or reset a dial. Right-click any knob, fader or slider to reset it, type a value, copy or paste a value, or open its automation lane.

Drag a strip by its name to move it. The master stays at the right while the tracks scroll. Each meter shows left and right, with a line that holds the recent peak. The number above it is the highest level so far. It lights up when the sound passes 0 dB and stays lit until you click it. A track can go over 0 dB without harm, because only the master can clip.

Choose **File → Control sounds…** to adjust the clicks for switches and keys and the ticks as a dial or fader moves. Use **Test click** to hear the level. They start at 42% and stay quiet during playback and auditions unless you enable **Also during playback**. Control sounds go only to your speakers or headphones. They stay out of exports and the audio you attach to a Cue message.

Open **Effects** on a track, bus or master. Start with a preset or double-click the EQ to add a band. Drag a node to change frequency and gain, scroll over it to change Q, or right-click for filter type, reset and removal. A high pass, low pass or notch has no gain, so dragging it up or down changes Q. Press Play to see the spectrum. It stays after you stop. The response line shows the EQ and high pass at the 48 kHz export rate.

Switch the compressor, gate, echo, reverb or limiter on to reveal its settings. Drag a number or click to type. On tracks, set **Wet** above zero for audible echo or reverb. **Copy** and **Paste** transfer the channel effects. Track wet levels and routing stay local. The bar beside the compressor, gate and limiter shows how much each one turns the sound down. **A** and **B** hold two versions of the effects. Click **B** to start one from a copy, change it, then switch between them while the song plays. On the master, choose **Measure loudness** to render the song and compare integrated LUFS against -14 or -9. The peak reading is in dBTP. Measure again after changing the mix.

Right-click a strip name for **Channel** to disable it, label its folder or override swing. **Freeze** renders a track in the background and keeps the original clips for **Unfreeze**. **Bounce to audio** creates an audio track. You can keep editing while it renders, and **Cancel** stops it. Fader and pan moves never cost you a freeze. If you change the notes or effects it is made from, Vibe asks whether to use the result anyway or run it again.

### Build a sampler

Right-click a MIDI strip name and choose **Instrument**. Pick a built-in voice. **Sound** has starting points for it, and **Attack**, **Decay**, **Release**, **Brightness** and **Detune** adjust it. Click the keys below to hear it. **Original** brings the plain voice back. The drum machine has no sound controls.

You can also load recordings with **Add files** or **Project samples**. To use a clip, select it in the arrangement and right-click the destination MIDI strip without changing the selection. Choose **Selected clip**. For a VST 3 instrument, expand **VST 3 keyswitches** to map articulations to MIDI pitches. Bypass the plug-in to hear the sampler.

Vibe estimates each root from the first two seconds of audio and falls back to middle C for unpitched material. **Map by root** splits the keyboard between roots and assigns velocity layers to repeated roots. Choose a zone, drag its white key limits and amber root, then click a key to audition while stopped. Adjust velocity, gain, pan, tuning and the envelope. Drag the top waveform handles to trim the slice. Enable **Loop** for the lower loop boundaries and drag the white handle near the loop end to set crossfade.

On an audio strip choose **Slice clip to sampler**, select a recording and choose transients or a beat division. This creates a one-shot sampler and matching MIDI pattern starting at note 36. Render repeated clips before slicing.

### Give a track some movement

Select a track and open **Automation**. Draw a volume swell into the chorus, sweep the low-pass filter or send the last word of a verse into an echo. Use **More** or the current parameter name to search basic controls, sends, channel effects, existing EQ bands and available VST 3 parameters. Enable the corresponding effect or connect a send to hear its lane.

The menu with the track's name picks whose lanes you see. **Master** is at the top of it and has a volume lane. To end a song with a fade, right-click the master strip in the mixer, choose **Fade out the ending** and pick how many bars it takes. This draws an ordinary lane that you can reshape. The fade comes before the master effects.

Turn on **Write** and play the song to record fader, knob and controller moves as automation. To use a hardware knob, right-click a control in Vibe, choose **Learn controller** and move the knob.

Open **Rack** to see every instrument's steps for the same bars together and program them in one place. [Patterns](#reuse-patterns) can hold the whole rack.

Click to add a point. Drag it to change the value or timing, holding **Shift** for free timing. Right-click a point to delete it or set the curve to the next point to linear, hold, ease in, ease out or smooth. A dot beside a tab means that lane has points. Press **B** or click the pencil to draw a curve by dragging. A stroke replaces what it passes over and keeps only the points it needs. The track's other lanes show faintly behind the one you edit. Click a name to switch to it. The lane also shows over the clips in the arrangement, so you can line it up with them. **Lane tools** copies or pastes a whole envelope, moves the points between two places in the song, and removes points the curve can do without. Places are written as bar, beat and sixteenth. They start with the bars you selected, then the loop, then the whole song. Pasting into another parameter scales the envelope to its range. Turn the dial to edit the selected point or write at the playhead. The first and last values hold outside the drawn section. **Bypass** lets you compare the curve with the static mix. Clicking an automated mixer control opens its lane.

![A low-pass filter sweep with editable cutoff points](../site/automation.webp)

### Reuse patterns

**A pattern for the whole rack.** Open **Rack** and choose **New pattern** from the menu at the left. Draw steps on any instrument or drum. **Add after** plays the pattern once more, and every copy changes when you change one. A track you add later joins every copy. **Loop** repeats only this pattern while you work on it.

- **New variation after it** makes a copy that you can change without touching the original, such as a fill.
- **Make one from these bars** turns bars that already play into a pattern. The song sounds the same.
- **1, 2, 4 or 8 bars** sets its length. A longer pattern repeats what it had. A shorter one keeps the beginning.
- The arrows step between its copies. Drag a copy in the arrangement and all of its tracks move together.
- Drag across the steps to draw them in one stroke, or with the right button to clear them.

**Browser → Patterns** lists the patterns for the whole rack first, then each phrase on a single track, with how often the song uses it. Click one to open it. Drag it onto a track, or use its add button, for a linked copy: an edit to one copy changes them all. Right-click to rename every copy. A linked pattern stays in the list after its last clip is gone, marked **Not in song**, until you delete it there. **New pattern** starts an empty one on the selected track.

### Play an instrument or add effects with VST 3

<img src="../site/vst-compatible.svg" alt="VST Compatible" width="96" />

Vibe hosts VST® 3 instruments and effects. VST is a registered trademark of Steinberg Media Technologies GmbH.

Select a track and open **Mixer → VST 3**. **Scan installed** lists bundles in the standard locations. You can also choose a file or folder. On Linux, choose the bundle’s folder. **Load** checks a bundle and adds its plug-in to the track. If the bundle holds several, choose one with **Add**. **Load all** checks every bundle in a separate process and adds the ones that work to your library. A plug-in that crashes or hangs is listed with the reason, and the rest continue.

- A MIDI track can start with one instrument in place of its built-in sound. MIDI and audio tracks can both host effects. The rack holds up to 16 inserts in total and feeds the built-in mixer.
- Pick a slot to search its controls, drag a slider, or double-click to restore its starting value. Use the switch to bypass it. Drag the dots beside an effect to change the order, or select them and press **Up** or **Down**.
- Load only trusted plug-ins. They run inside Vibe and a faulty plug-in can interrupt the app. Wait for the saved check before trying a new plug-in. Vibe hosts them in stereo.
- **Open window** shows the plug-in's own window. Moves there reach the song as you make them and can be undone. The window runs on a silent copy, so keys and meters in it make no sound.
- **Presets** opens the plug-in's sounds in the **Browser**: its built-in programs and the `.vstpreset` files in the standard folders. Click one to hear it on the selected track. Many plug-ins keep sounds in a format of their own. Choose those in the plug-in's window.
- **Slides** sets how an instrument hears slides and bends. **Automatic** bends each note by itself when the plug-in can. Otherwise it turns the pitch wheel, two semitones each way. For longer slides choose **Pitch wheel** and set the same range in the plug-in, or choose **MPE** if the plug-in has it switched on.
- Vibe remembers your module locations locally in `~/.vibe/vst3.json`. A project carries the class IDs, rack order, bypass settings, normalized parameter edits and the name of a preset. The preset itself stays in `~/.vibe/plug-in-sounds` on this computer. On a different computer, install and locate the same plug-ins or bypass missing ones, and choose the preset again. An unavailable insert silences its track during playback and blocks an affected WAV render.

Vibe opens earlier projects directly. Songs with tempo maps, timed words, sampler instruments or frozen tracks need 0.6.0 or newer. Note colors, plug-in presets, custom slide settings, extra sends, controller bindings and stored patterns use [format 5](vibe-format.md) and require the 0.10.0 release or newer. Names of sampler recordings are kept from 0.10.0 on. Changed built-in instrument sounds and automation on the master need 0.11.1. Songs with more than 48 tracks, more than eight inserts per track, more than ten minutes of audio or gaps in frozen tracks use format 6 and require Vibe 0.11.0 or newer. Use **File → Save as** before editing if you need to keep a copy for an older installation. Songs that only use earlier features still save in the corresponding older format.

### Notes & lyrics

Choose **+ Note** or **+ Lyric** to add a cue at the playhead. Click the time beside a cue to jump there. Drag its **Bar** or **Beat** to reposition it, or type a value and press Enter. Click a cue on the timeline to edit its text.

### Lyrics and teleprompter

Open **…** beside **+ Lyric** to paste several lines at the playhead. Each line gets two bars by default. A heading such as **[Chorus]** adds a section note without using a bar. The same window imports timestamped LRC files and exports LRC or plain text.

To start from a recording, right-click a vocal clip and choose **Write lyrics from vocal**. Parakeet listens on your computer and adds a timed line for each phrase, in English. Lines you already wrote stay as they are. Vibe checks the vocal a second time with some bass and treble removed. It marks runs of three or more disputed words as *indistinct*. Both passes can agree on a mistake. Check the words afterwards: a solo vocal reads best, and a full mix or heavy effects cause mistakes.

Choose **Time words** to spread a line to the next lyric. Drag blocks or their edges to adjust timing. Hold **Alt** for free movement. Select a word to enter **Say it like** (for example, FY-uh), mark stress, or pick the note sounding on a melody track. **After** sets the letter where **Split syllable** cuts. Select the continuation to join it back. Editing line text preserves matching words.

**Tap along** starts playback up to one bar early. Hold **Space** or the word button while you sing each word. **Backspace** undoes a tap and **Esc** finishes. Nudge shifts future taps in milliseconds.

Press **L** outside a text field or choose **Prompter** in the lyrics dock. Drag the top bar to move Vibe. Choose **Back to studio** or press **Esc** to return. The sliders icon opens **Display**, which controls size, weight, line spacing, visible lines, palette, lighting, motion, pronunciation, syllable timing, rest markers, mirror glass and lead time. Split and time syllables for precise entrances. A dot follows the current hold, and dashes mark pauses between lines and light up on the beat during rests. Pronunciation shows the words you entered in **Say it like**. Use the transport to rehearse a line. Press **Esc** to leave the display.

![Notes and lyrics pane with a timed verse](../site/lyrics.webp)

### Export

The footer shows the format and percentage of a running export, with **Cancel**. When it is done, **Show in folder** opens the place. You can keep working meanwhile.

- **Export audio** defaults to 48 kHz, 24-bit stereo WAV. WAV, FLAC and AIFF work natively without extra software, in mono or stereo at 44.1–96 kHz (16-bit or 24-bit, plus 32-bit float for WAV). MP3, AAC, Opus and Vorbis need an installed FFmpeg. Rate, depth and bitrate options depend on the format. The size estimate follows the whole song, loop or selected bars. For a range, turn on **Let the ending ring** to keep the reverb after the cut. Whole songs always keep it.
- **Loudness** is off by default. Pick a target in LUFS to adjust the file with one gain change. If peaks would exceed −1 dBTP, Vibe stops short and reports the result. Native 16-bit exports add a little dither to keep quiet fades smooth.
- Add a title and artist to FLAC or compressed audio, plus a PNG or JPEG cover for FLAC, MP3 or AAC. Vibe remembers the artist, export settings and folder.
- **Vibe project** writes a separate `.vibe` copy with its audio included. You keep working in the original, unlike **Save as**. In compact windows use **File / Arrangement / Export Vibe project**.
- **DAWproject** packages arrangement notes and source audio for another compatible editor. Use stems alongside it to preserve the sound of your mix.
- **Stems** renders each track to its own WAV in a folder you choose, with or without master processing, an adjustable tail and optional normalization.
- **MIDI** exports written notes, tempo and meter changes, lyrics, CC and MPE expression. Choose **MIDI selection** under Export for just the selected track or clip, retaining song positions. In compact windows use **File / Arrangement / MIDI selection**. Audio and effects stay in Vibe.

### Right-click everything

Every surface has a context menu with the actions you would expect from a full DAW:

- **Clips:** cut, copy, paste, duplicate, delete, split at the playhead, slice every track at the playhead, consolidate, rename, color, mute, quantize and open in the editor.
- **Empty arrangement space:** paste, add a MIDI clip, loop this bar or move the playhead.
- **Track headers:** rename, color, duplicate, delete, insert above or below, reorder, mute, solo and change instrument.
- **Ruler and markers:** set the loop, move the playhead, add, rename or delete a marker.
- **Notes:** edit, transpose, set velocity, legato, reverse and every piano roll tool.
- **Automation points, mixer channels, effect slots, knobs and faders**, and **project tabs** (close others, close to the right, reveal the file, duplicate).

### Autocomplete

Vibe suggests music only in the part you’re editing. A phrase can run for several bars. Click **Play** in the suggestion or press **Alt+P** to hear it in the mix. Playback returns to the original playhead and leaves your loop intact. Lyric suggestions play the backing track without singing the words. Use **Tab** to accept, **Ctrl+Right** to take a step or **Esc** to dismiss. Drums, melodies, lyrics and arrangement suggestions run locally. Turn Tab suggestions off in **Settings → Editing → Suggestions**.

### Shortcuts

| Keys | Action |
| --- | --- |
| **Space** / **Home** | Play or pause / stop, twice for bar 1 |
| **R** / **C** | Record / turn the loop on or off |
| **K** | Turn the metronome on or off |
| **PageUp** / **PageDown** | Back / forward one bar |
| **Shift+PageUp** / **Shift+PageDown** | Previous / next section |
| **Shift+Space** | Listen to the selection |
| **Ctrl+Shift+Space** | Loop the selection |
| **Ctrl+Space** | Suggest what comes next |
| **Ctrl+,** | Open Settings |
| **Ctrl+L** | Follow the playhead |
| **Ctrl+N** / **Ctrl+O** | New / open project |
| **Ctrl+Shift+O** | Projects, sync and web recovery |
| **Ctrl+Tab** / **Ctrl+Shift+Tab** | Next / previous project |
| **Ctrl+Shift+N** / **Ctrl+W** | Fork / close the current project |
| **Middle-click** a tab | Close that project |
| **Ctrl+P** / **Ctrl+T** | Find threads in open and recent projects / new thread |
| **Ctrl+Shift+P** | Find any action, setting, thread or project by name |
| **F2** | Rename the active project |
| **Ctrl+S** / **Ctrl+Shift+S** | Save immediately / choose a new local file |
| **Ctrl+I** / **Ctrl+E** | Import / export audio |
| **Ctrl+Z** / **Ctrl+Y** | Undo / redo (**Ctrl+Shift+Z** also redoes) |
| **Ctrl+C** / **Ctrl+X** / **Ctrl+V** | Copy / cut / paste clips or notes |
| **S** | Split selected clips at the playhead |
| **M** / **Shift+S** | Mute / solo the selected tracks |
| **Ctrl+Shift+T** | Add a track |
| **Ctrl+=** / **Ctrl+-** / **Ctrl+0** / **Z** | Zoom in / out / to fit / to the selection |
| **B** / **P** / **E** | Draw, paint or erase notes (press again for Select). **B** also draws on an automation lane |
| **Right-drag** | Erase notes or drum steps |
| **Ctrl+Shift+drag** a note | Make the selection louder or softer |
| **Ctrl+wheel** / **Alt+wheel** | Zoom the timeline / change row height |
| **Alt+1** / **Alt+2** / **Alt+3** / **Alt+4** / **Alt+5** | Notes / rack / mixer / automation / lyrics |
| **L** | Teleprompter |
| **Ctrl+F** | Find and replace names, lyrics or pitches |
| **Shift+drag** on the ruler | Select whole bars across tracks |
| **Alt+drag** a clip or note | Leave a copy behind (a clip can go to a compatible track) |
| **Ctrl+D** / **Delete** | Duplicate the selection / delete it |
| **Ctrl+K** / **Ctrl+Enter** | Focus the Cue prompt / send |
| **Ctrl+B** | Show or hide the Cue thread list |
| **Ctrl+H** | Open the history |
| **Ctrl+A** / **Esc** | Select all notes in the clip / clear the selection |
| **Arrows** | Nudge selected notes by a semitone or snap step (**Shift** for an octave) |
| **Alt+P** / **Alt+[** / **Alt+]** | Hear a suggestion / previous / next |
| **Tab** / **Ctrl+Right** / **Esc** | Accept / partly accept / dismiss an autocomplete suggestion |

### Arrange a section

Drag a marquee across clips, then drag their bodies to move them together or either edge to trim them. Hold **Alt** while moving to copy. Press **S** to split at the playhead. Right-click a clip and open **Arrange** to glue compatible clips, group them, crossfade adjacent audio, or render a bounce. Moving audio into an overlap creates a crossfade. **Duplicate as linked** shares content across copies. Look for the chain mark. **Make unique** detaches a copy. **Takes** collects alternative performances and lets you choose or flatten them.

Drag along the bottom edge of the ruler to set and enable a loop. Shift-drag anywhere on the ruler to select whole bars without changing playback. Choose **Bars → Loop selected bars** to loop that range or **Clear selection** to remove the highlight. Cue receives the selected bars, tracks, clips and notes as context and can still work on the whole song. For more actions, open **Bars > Time selection and song tools**. Cut, copy, duplicate, delete, insert empty bars, loop or export the range as a WAV. Paste starts at the playhead. Enable **Ripple** to move later material with the edit. Without a time selection these commands use the loop bounds.

In the same menu, enable **Tempo and key lane**. Double-click to add a tempo and type its BPM, or double-click a point to type a new one. Drag a point to change its time and BPM, holding **Shift** for tenths. Right-click it for a ramp or deletion. Right-click the lane to set a key from there on. Drag a cue to move it, double-click to jump, or right-click to rename or delete it. **Find and replace** looks through track names, clip names and lyrics, or for a note such as F#3. **Enter** goes to the next match and **Shift+Enter** to the previous one. **Check song** lists possible problems. Click a result to jump to its track and bar.

The song key sits above the arrangement. Pick a root and a scale, or type a key such as F# minor or D dorian. Scales include the modes, harmonic and melodic minor, the pentatonics and blues. **Detect from notes** suggests a key from your MIDI notes, or says when none is clear. The key sets the highlighted rows in the piano roll, how black keys are named and the signature in sheet music.

Click a track name to select the track. **Delete** then removes it, and Undo brings it back. Drag a track name to reorder. A line shows where it will land. Right-click it for color, playback and duplication controls. Give consecutive tracks the same folder in **Track settings**. Click the folder header to fold it or use its mute and solo buttons.

### Edit a recording

Select an audio clip and open **Audio**. Use the magnifiers or drag the percentage for detail. On narrower screens, switch between Pitch & time, Level & fades and Loop. Click the arrows beside a value for small changes or drag the value for a larger change. Short amber ticks mark attacks and taller light ticks mark estimated beats. Double-click the waveform to pin a warp marker, drag it to retime the sound, or right-click to remove it. The upper handles set fades and the lower handles trim the clip. Enable **Loop region** to adjust the source boundaries and crossfade. Scroll down or expand the dock for more controls.

**Match song tempo** lets you correct detected BPM, halve or double it, follow tempo changes, or fit a bar count. Stretch preserves pitch. Varispeed changes pitch and speed together. Enable **Keep voice character** to adjust formants independently. While processing, the raw waveform remains visible.

**Audio tools** includes repair, tuning, alignment, stem separation, key and tempo detection, peak or loudness normalization, attack quantization and silence removal.

**Split into stems** puts drums, bass, vocals and everything else on tracks of their own and mutes the original. Together they add up to it exactly. It uses the BS-RoFormer model by ZFTurbo, which Vibe downloads once in the background after it opens, about 175 MB. If you split a clip before that finishes, the split waits and shows the progress. Vibe 0.12.0 cannot download the model, so update to 0.12.1 or later. Splitting is not available on Linux ARM64. Cue uses the same model. If the graphics card cannot finish, the same model runs on the processor. A three-minute song takes a few minutes on a graphics card, and 20 minutes or more without one. You can keep working meanwhile. Some bleed remains, mostly between instruments that share a range.

Repair, tuning, normalizing, quantizing and silence removal open a small panel first. Set the strength with a slider or type it. The loop button plays the clip on its own while you switch between **Before** and **After**, and the song changes only when you press **Apply**. For noise, clicks, hum, sibilance and breaths, **Removed** plays just what the tool takes out, so you can hear whether it takes too much. **Normalize** has targets for streaming, podcasts and broadcast, or type your own. The panel starts with the settings you applied last.

Repair and tuning use the original recording and preserve timing edits. Undo restores the previous recording. Alignment works between recordings with different sample rates. You can keep editing while a tool runs. Its result lands next to your edits. If you change the clip it is working on, Vibe asks whether to use the result anyway or run it again.

### Formats and limits

| Area | Support |
| --- | --- |
| Import | WAV, FLAC, MP3, OGG, M4A, AIF, AIFF, MID and MIDI. MP4, M4V and MOV bring in their soundtrack |
| Open | VIBE, DAWPROJECT, ALS, RPP, MMP and MMPZ projects |
| Song | Tempo from 30 to 300 BPM, with changes and ramps. Up to 128 tracks and 4,096 quarter notes (1,024 bars in 4/4) |
| Time signatures | 1–32 beats per bar, with a denominator of 1, 2, 4, 8 or 16. Changes start on a bar line |
| Automation | Six lanes per track, up to 4,096 points per lane |
| Audio | 8 to 192 kHz. Mono or stereo, with surround folded to stereo. Up to 30 minutes of total decoded audio at 48 kHz (stored losslessly as FLAC) |
| Project file | Up to 256 MiB |
| MIDI | PPQ format 0 or 1 with tempo changes, lyrics, pitch bends and controllers |
| Voices | Up to 128 at once on each channel |

An empty project adopts the MIDI tempo map and bar-aligned time signatures. In an existing song choose whether to adopt the file tempo map or keep the current one. The existing meter stays in place. Vibe skips a time signature it cannot use, keeps the notes and says which one it skipped.

The logo responds to the pointer and follows the beat during playback. It stays still when Windows animation effects are off at launch.

## Sheet music

Open **File → Sheet music** or use the button in **Notes & lyrics**. In a compact File menu, look under **Arrangement**. Select clips in the arrangement and choose **Selected** to see just their tracks. **Current** isolates one staff. Switch individual parts on or off and select the part name to edit its notation.

Vibe can also write down recordings. Audio tracks are on from the start. Vibe listens to them in the background, then adds their notes to the page. Switch off any you do not want written down. The notes follow the clip's trim, loop, stretch and pitch, and the recording stays unchanged. It works best on one voice or instrument at a time, playing a line or simple chords. A recorded drum kit is written on a percussion staff: kick, snare, hats, toms and cymbals. Noise and full mixes have no clear notes to write. Vibe leaves out what it is not sure about. Check fast runs, dense chords and quiet notes by ear.

**Section** offers the whole song, current clip, loop, selected bars and named markers. You can also enter inclusive start and end bars. Click a bar to seek. Display options control paper color, note labels, playback following, markers and muted clips. During playback the marker glides from note to note while the page stays still, then the page moves ahead when the next bar needs room. The clef, key and meter stay at the left edge. **Display → Even timing** gives every beat the same room instead, so the music slides past at one speed. Zoom from 25% to 200% with the buttons, a pinch or Ctrl+wheel.

**Pages** shows the music as it prints, with the marker moving from line to line. Click a bar to seek. **Title & paper** sets the title, subtitle, composer and a footer, which are saved with the song. Choose A4 or Letter, the size of the notes, and whether each part gets its own pages to hand out.

**Export** has three choices for the chosen parts and bars. **PDF** saves the pages with sharp lines and text you can search. **Print** opens those pages in your PDF viewer, ready to print. **MusicXML** is for editing the notes in another notation program.

**Grid** sets the shortest note Vibe writes. With **Triplets** on, beats played in thirds are written as triplets.

Pick an instrument to set the clef and written transposition, or supply your own name, clef and offset. Turn off **Concert pitch** to see transposed parts. **Written pitch** shows how far above or below the sound the player reads, such as +2 semitones for a trumpet in B♭. Piano parts get two staves, with the notes shared between the hands.

Choose **Guitar** for a guitar recording to use the listener trained on repeated strums. Check fast solos and quiet notes by ear. Guitar and bass guitar show tablature under the notes. Lines are strings with the lowest at the bottom, and numbers are frets. A number in brackets is still ringing from before. **Show** switches between notes, tab or both. **Tuning** picks the simplest tuning that reaches every note, or you can choose one, such as drop D or five strings. Vibe places the frets so the hand moves as little as it can.

**Chord diagrams** shows how to hold each new guitar chord on a piece of the neck, with its name, above the staff. The letters below are the strings. Numbers on the dots are fingers, 1 for the index. For the next eight bars, a repeated shape shows only its name. A chord needs three strings struck together, so picked melodies get none. Diagrams follow the tuning and the frets in the tab. They are not part of the MusicXML export.

**Fingering** adds finger numbers for piano, violin, viola, cello and double bass, valves for trumpet and tuba, and slide positions for trombone. The line under the switch explains the numbers. They are a starting point. Check them against the phrase and your own hands.

A MusicXML file has the chosen parts and bars with the displayed rhythm grid, key and meter, and the title, composer and footer. The grid rounds performance timing for reading. Sustained notes crossing other attacks are tied. Tab, tuning, triplets and fingering are included. Score settings leave the arrangement and playback unchanged.

## Cue setup

Cue is the new name for Producer. Your existing conversations and keyboard shortcuts still work.

Open the model menu at the bottom of the prompt. It lists the models of every provider you are signed in to. Choose **Sign in** next to a provider to add it. All of them work at the same time: give one thread Codex, another Gemini and a third Claude, in the same song or in different ones. Open **Settings → Providers** to manage them.

| Provider | Install | Sign in | Plan details |
| --- | --- | --- | --- |
| **OpenAI** | [Codex CLI](https://developers.openai.com/codex/cli/) | **OpenAI · Codex → Sign in** | [Codex with ChatGPT plans](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan) |
| **Google** | [Antigravity CLI](https://antigravity.google/docs/cli/) | **Google · Antigravity → Sign in** | [Antigravity plans](https://antigravity.google/docs/plans/) |
| **Claude** | [Claude Code](https://code.claude.com/docs/en/overview) | **Anthropic · Claude Code → Sign in** | Listening disabled |

Vibe looks for the native executable on PATH, in the folders each client installs to and in npm's official packages. If you have no Antigravity of your own, it uses the copy installed by T3 Code. To use another location, set `VIBE_CODEX`, `VIBE_AGY` or `VIBE_CLAUDE` to an absolute path before launching Vibe.

### Plans, limits and usage

**Settings → Providers** has a card for each provider. It shows the installed version, who is signed in, how much of each limit is used and when it starts over. The switch turns a provider off in Vibe only and leaves its client signed in. A provider that is answering a thread cannot be turned off or updated until it finishes. The others are not affected. **Sign out…** signs its client out for every app on this computer, after asking. Vibe reads limits through the client itself, when you open the page or press **Refresh**, and sends no message to do it.

**Settings → Usage** adds up every message Vibe sent through all three: messages, tokens, how many tokens came from the cache, time spent, a chart by day and a table by model. Choose 7 days, 30 days or all time. With ChatGPT connected it also shows your whole Codex account as OpenAI counts it. Other apps on your Google and Claude plans count toward their limits but not toward these totals.

The totals start with the first message you send after updating Vibe.

### OpenAI accounts

Vibe asks the official Codex App Server for the current ChatGPT sign-in. It uses the same profile as the CLI, including a configured `CODEX_HOME`. API key sessions cannot run Cue. The switch on its card turns it off in Vibe. **Sign out…** requires confirmation and signs out the shared CLI.

### Claude Code

Install [Claude Code](https://code.claude.com/docs/en/overview) and press **Sign in** on its card in **Settings → Providers**. Claude Code opens its own sign-in. You can also run `claude auth login` in a terminal. Pick Sonnet, Opus or Haiku according to your access. Each request starts a separate client process. Queue another message to follow up.

Listening is disabled for Claude. Cue can work with the arrangement, MIDI notes, text, images and locally measured audio features. It cannot attach the mix to Claude. To change accounts, sign out on the same card and sign in again. See [Anthropic’s Claude Code terms and authentication guidance](https://code.claude.com/docs/en/legal-and-compliance).

### Google accounts

Personal Google sign-in runs through Antigravity's [ACP server](https://antigravity.google/docs/ide/extensions/acp/). The green connection indicator means a session opened successfully. ACP does not identify the Google email, so Vibe cannot detect an external account switch. If you are unsure which account is active, switch before sending.

The switch on the card turns Google off in Vibe only. To switch accounts, press **Sign out…** on the Google card in **Settings → Providers** and confirm. This runs `agy logout`. Local conversations stay on your computer. The [official sign-out](https://antigravity.google/docs/install/) clears shared Antigravity credentials, which can sign out other local clients. Sign in again from Vibe.

Vibe keeps its local Antigravity sessions in `~/.gemini/vibe-desktop`. To clear them, close Vibe, back up any sessions you need and remove only that directory. This does not remove provider-side history.

## Working with Cue

Cue edits the open song while you watch. Each batch of changes lands as soon as it is ready, lights up for a moment and plays on the next pass, even while the song is running. If the edit is out of view, **Go to edit** takes you there. You can keep editing at the same time, and Vibe combines both. One undo takes back the whole reply, and **History** keeps the song as it was before. Cue can check notes, lyrics, audio, timing, levels, frequency balance, automation and approved plug-in parameters. A bad batch changes nothing while Cue retries. Stop whenever you like. The edits already made stay in the song as one undo step.

Open a step in the conversation to see the request and result, copy details or jump to a target. Press ↑ in an empty composer to recall your last prompt. Use **Jump to latest** after scrolling up. Tool calls start folded into one summary per reply. Turn on **Expand work logs** in Settings to open them automatically. Each thread keeps its own short plan. A new thread starts fresh.

In **Settings**, **Let Cue listen to the song** lets compatible models request audio of your song or draft, up to 90 seconds at a time, even without an initial attachment. **Web research and online samples** lets Codex search for references and lets Cue look for free recordings online with any provider. Both start on. Turn listening off and leave **Attach mix** off to share only text and measurements. Antigravity has no web option in this integration.

Ask for playback, a selection, a transport jump or an editor panel. You can also request a loop, undo, redo, a named version, recording setup, import or export. These happen once the reply is finished. You choose files and press Record yourself.

Pick a model from any provider and how long it should think. Star the ones you use often to keep them on top. The current chat follows you across providers. Each answer identifies the model that wrote it. Vibe asks before transferring recent chat to another provider and offers **Send without chat history**. The new request still includes the current project.

**Cue can ask.** When a choice is yours, Cue stops and shows a question with a few answers. Click one, press its number or type your own. For longer work it keeps a checklist you can follow. When a thread finishes or asks something while Vibe is in the background, the taskbar or dock icon lets you know.

In a new thread, **Session ideas** suggests moves based on your song and selection. The first ones use everyday words, so you can start without knowing music terms. Try picking a drum clip, then a melody. Click an idea to add it to your draft, or **Refresh** to see more. Vibe generates these suggestions locally without using your plan.

**Watch Cue work.** The green dot pulses on real provider updates, including during Thinking. The little meter shows the last minute, with the newest activity on the right. Each bar represents two seconds. Gaps mean Vibe received no signals during that interval. Click the live status to see the meter, earlier steps and any public summaries the provider sends. The active row shows total elapsed time.

Hover a reply to see the model and elapsed time. A card under the reply lists the tracks it changed, with **Listen** and **Undo**. Open **Checks** to see the steps it took. **Go back to this** takes the song back to how it was right after that reply. Take as long as you like to audition the result. The clock has already stopped. Saved threads retain these times for new replies.

After a minute without an update, **Quiet for** shows how long it has been. You can keep waiting or press **Stop**. If a follow-up is already in the composer, choose **Restore stopped request** to recover the original prompt. Vibe has no time limit on a submitted turn. The provider can still reject or disconnect a request.

![Cue explains how it fitted a verse to the guitar part](../site/activity.webp)

Use the chat bubble in the toolbar to toggle Cue. **Threads** or **Ctrl+P** shows every project and its threads. **Ctrl+B** keeps the same list beside the chat. It holds the open songs and the recent ones you closed. Click a closed project's thread and Vibe opens the song and goes to it. Click a project to fold it. Pinned threads come first, then the newest. Search looks through titles and messages as you type. Rename, pin, archive or delete from the right-click menu. **Working** shows active requests and **Attention** shows threads that finished, stopped or ask something. Cue suggests a short title with its first reply. Renaming the thread takes precedence. The three dots next to a thread title let you rename, pin, export, import or delete it. Use the branch icon below a reply to continue from there or its pencil to start just before that turn with the question ready to edit. The paperclip opens file, microphone, song context and prompt shortcuts.

**One composer.** Ask a question, request a plan or describe a change. Cue infers the intent. For measurements, ask for a chart. Hover a point or bar to compare values, or select **Data** for the full list.

- Type **@** and search by name or category, such as `@reverb master`, `@sample guitar` or a clip name. The paperclip also inserts the playhead or selected bars. Mentions give context across the song.
- Type **$** to search skills. Combine them in a message, for example `$groove $mix`. Use the arrow keys and Enter or Tab to accept a suggestion, or Esc to dismiss it.
- Type **/** for commands such as `/new`, `/model`, `/plan`, `/explain`, `/variations` or `/compare`. Each one says what it does.
- Choose **Attach files**, drop files on the composer or choose **Paste image**. Each message accepts up to eight files and 24 MiB. Vibe sends UTF-8 text and supported images. Cue can request further text or binary chunks from those files during this turn. For a decodable MP4, Vibe extracts its soundtrack locally. Ask Cue to place or chop it in the same message. Cue can use the full decoded recording during that request, even if the provider only receives measurements or a short preview. The attachment name appears immediately and stays in the conversation. To reuse the audio later, place it in the project or attach it again. For audio, Vibe estimates tempo and key locally and sends measurements plus up to 30 seconds of mono audio when supported. Only attach material you want your provider to process. Attachments stay in memory until sent or removed and are excluded from saved drafts.
- Click the **microphone** and choose **Transcribe speech** or **Record audio**. Choose **Done** when you finish or **×** to discard. A transcript of up to 90 seconds goes into your draft, ready to edit. A recording of up to 30 seconds is attached as a file, so you can hum a melody or play a riff. Providers that cannot listen get its tempo, key and length instead. Speech is transcribed on your computer by NVIDIA Parakeet, which understands English. Vibe downloads it once, about 750 MB, the first time you use it. For other languages, use whisper.cpp instead: set `VIBE_WHISPER_MODEL` to a local model file and put `whisper-cli` on PATH or set `VIBE_WHISPER_CLI` to its executable.

The model picker sits in the composer and is remembered per thread. While Cue works, **Tell it now** (Enter) corrects the reply in progress and **Up next** (Ctrl/Cmd+Enter) sends your message by itself after this reply. Codex accepts a correction mid-turn. With Google, Vibe interrupts the current prompt and continues in the same session with your correction and selection. This uses another prompt on your plan. Claude finishes first, so Enter means **Up next**. Waiting messages are listed above the composer, where you can edit, remove or send one early. Up to eight can wait in order. Each one uses your provider plan. The square button stops that thread.

Ask for variations to hear different directions from the same starting point. Each one appears in the song in turn and is saved in History, where you can play and compare them. The original comes back at the end. **Compare with thread start** uses the checkpoint before the thread’s first applied edit.

With a supported Codex client you can explicitly ask Cue to consult subagents on separate parts. Cue applies their suggestions to the song. Delegation can use additional provider capacity.

Cue can write tracks, sampled audio clips, MIDI clips, note changes, drum patterns, repeated phrases, mix settings, automation curves, time signatures, tempo and cues. Cue can read the files you attach through Vibe. Its song tools cannot browse the rest of your computer.

**Scripts.** For repetitive or measured work Cue can write a short script: change every clip that matches, balance a track until it reaches a level, or build a sound from raw audio such as a plucked string, a room's echo or a riser. Scripts run inside Vibe in a closed engine with no files, network or other programs. They can only read and change this song, and a script that fails changes nothing. Open the step in the thread to read the script.

**Measurements and scripts.** Try “Match the level of each backing vocal to the first one” or “Make a glass bell and put it on beat four.” Cue can measure several passages in parallel and run JavaScript locally to process samples and edit the song in one step. The script runs without file or network access.

**Learning from edits.** Cue can save a useful, verified technique, revise it after a correction and undo a revision. Ask “What skills have you learned?” or “Undo the last revision of the drum-room skill.” It keeps up to eight revisions of each of 64 learned procedures in `~/.vibe/producer-skills.json` on the host. Ask mode and clip lock disable these writes. Your own skill files and built-in procedures are protected.

**Skills.** Cue has a library of short procedures for composition, groove, harmony, arrangement, transitions, development, mix, sound design, samples, tempo and meter, lyrics, selection and listening, plus 18 styles. It decides which ones a request needs. Mentioning a genre is treated as context, not an instruction to apply that genre's recipe. Open **Paperclip → Pinned skills & clip lock** to pin a focus or style so it is always included. To add your own, save instructions as `~/.vibe/skills/<name>/SKILL.md` and reopen Vibe. Cue uses them only in messages that include `$name` or `/name`, on the computer or a paired phone. They stay out of songs and exports. Both clients use the same [musical instructions](../src/producer/instructions.md), [sample instructions](../src/producer/sampling.md), [editing contract](../src/producer/edits.md) and [skills](../src/producer/skills.rs).

- **Review an edit.** Changes are grouped in one summary. Use **Details** on the computer or **Show details** on the phone to see individual tracks and jump to them. Listen and Undo stay available on the computer when applicable.
- **Read the score.** Ask “Check bars 9–16 for awkward chord changes.” Cue can inspect notation, guitar shapes and chords for up to 32 bars at a time using the desktop score engine. Transcribed notes from recordings are estimates.
- **Cut a sample.** Try “Chop the last two seconds of my recording, pitch it down an octave and reverse it into the chorus.” Or ask for a sampled guitar riff over a live kit. Cue can use audio already in the song, [thousands of searchable CC0 recordings](samples.md) and free recordings it [finds online](samples.md#online-search). Cue is instructed to synthesize vocals only on explicit request. It can layer hits, change pitch and velocity, reverse slices and repeat clips. Results are embedded as audio, so they still play offline.
- **Make a surgical edit.** Select a MIDI clip, choose **Paperclip → Pinned skills & clip lock → Edit selected clip only**, click a note and ask “Move this note up a semitone. Keep the timing and velocity.” Vibe rejects changes outside the selected clip. The rest of the project still supplies musical context.
- **Sketch a song idea.** Try “Write eight bars of neo-soul with a two-bar keyboard motif. Leave room for vocals and give bar eight a different ending.” Repeated phrases become separate editable clips and require empty space.
- **Build a transition.** Try “Drop the keys by 6 dB across bar four, then bring them back on the downbeat of bar five.” Automation proposals can write up to 1,024 points per edit and 4,096 per request. Points outside the supplied span stay in place.
- **Check the mix.** Set the playhead, choose **Paperclip → Attach mix**. Try “In the first four bars, what competes with the bass? Give me one change to audition.”

**Attach mix** is off by default and resets after each send. It sends up to 12 seconds of mono WAV from the position captured when attached, along with its peak and RMS levels. Vibe attaches audio only when the Codex model or Antigravity client advertises audio input. Client versions and model access vary, and a declined attachment stops the request. Cue reviews audio and proposes editable parts. Vibe synthesizes and mixes the sound locally. Treat its mix advice as a starting point and judge the result by ear.

### Compare changes by ear

Ask Cue to compare the chorus before and after an edit. On a
[listening card](listening-cards.md), click either waveform to hear that version.
Choose **Keep** to leave the edit in place or **Discard** to undo the change.
The decision applies to the whole edit, including its other comparison cards.

### Let Cue show you

Ask where something is or how to do it, and Cue opens the right place and outlines it. The music, your selection and undo are left alone. Try:

- "Where do I change how loud my export is?"
- "Show me the notes that clash in the chorus."
- "How do I make the bass duck under the kick? Walk me through it."
- "Give me a tour of the mixer using this song."

**Back** in the line at the bottom returns to where you were. Scroll or press a key and the view stops moving. If you are in the middle of something, Vibe asks first with **Show me** and **Not now**. After **Not now** a button stays in the chat.

Longer answers come as a tour, a few steps you do yourself in your own song. **Show me** on a step makes that change for you, and one undo takes it back. **Save tour** on the last step keeps it, and **Find any action** runs it again.

**Settings → Behavior → Show things on screen** sets whether Vibe goes there by itself or always asks. **Settings → General → Reduce motion** turns off the gliding and drawing.

**Find any action** also finds controls. Type what you are looking for, such as "loudness", and choose the **Show** line to be taken to it.

### Working at the same time

Threads edit their own project even while another tab is active, and several threads can work on one song. When you and Cue change the same thing, Vibe keeps both where it can and names the conflict in the reply. Edits wait while you hold the mouse button or record, then land when you let go. To protect everything except one part, choose **Paperclip → Pinned skills & clip lock → Edit selected clip only**.

## Privacy and provider terms

**The iPhone app collects nothing.** It has no account and no analytics. It talks only to the computer you pair it with, over the same encrypted Vibe Connect link, and keeps its device key and cached previews on the phone. Messages you send to Cue go to that computer, which sends them with the song's structure and recent conversation to the AI provider connected there. The camera scans the pairing code. The microphone is used when you start a vocal take. Takes are stored on the phone and you choose whether to share them or send them to your song. **Unlink this phone** in the app deletes its key.

**Project sync is optional.** Vibe starts locally. Vibe Connect stores shared projects on the computer you choose. Paired devices use encrypted connections and retain local copies of open sessions. Discovery and relay services can see connection metadata such as IP addresses and device IDs. When you choose a cloud destination, that song and its audio sync automatically through the signed-in browser. Firebase sign-in stays in the browser. Cue chats, preferences and provider credentials stay out of cloud projects. Recent file paths live in `~/.vibe/recent.json`. See the [cloud terms](https://vibedaw.org/connect/terms.html) and [privacy policy](https://vibedaw.org/connect/privacy.html).

**Sample downloads.** One electric guitar recording ships with Vibe. Other catalog sounds download in the background from pinned files on GitHub when Cue uses them. Vibe checks the starter set against SHA-256 digests and the extended collection against pinned Git blob IDs and caches them in `~/.vibe/samples/`. The request to GitHub identifies the recording. It carries no song, chat, or provider credentials.

**Online sample search.** When Cue looks for a sound online, Vibe sends a few search words to Openverse and Wikimedia Commons, then downloads the chosen recording from Freesound or Wikimedia. Those services see your IP address and the words. Vibe sends no song, chat, account or device details. Recordings and their credits are kept in `~/.vibe/samples/`. Turn off **Web research and online samples** in **Settings** to stop these searches. Cue can choose a catalog ID or audio already in the project. It cannot run a shell, open arbitrary URLs or browse local folders.

**Your plan, through the provider's own app.** Cue runs on the unmodified [Codex CLI](https://developers.openai.com/codex/cli/), [Antigravity CLI](https://antigravity.google/docs/cli/) or [Claude Code](https://code.claude.com/docs/en/overview) that you install and sign in to yourself. Vibe is a window onto that agent, in the way an editor extension is.

- The provider's client signs in, stores credentials, picks its own steps and calls the model. Vibe never reads, copies or stores a token, and never contacts a model service itself.
- Each message you send becomes one prompt to that client. Vibe offers it a small set of song tools over the [Model Context Protocol](https://modelcontextprotocol.io): inspect, edit, script, act and note. The client decides when to use them.
- Vibe has no API key field, hosted relay, account pool, account rotation or way around a usage limit. If your plan runs out, Cue waits until your provider lets you continue.
- Vibe keeps the client open between messages so replies start sooner, and closes it after fifteen minutes. Opening it sends no prompt and nothing about your song.
- Nothing is sent without your action. An extra pass you allowed or a follow-up you scheduled is a separate prompt on your plan, and Stop ends all of them.

Your provider decides your limits, charges and data policy. A work or school plan may have extra rules. Use only your own account.

**What a request sends.** Vibe sends the prompt, the project structure (including names, notes, lyrics and mix settings), the selection and the recent part of the conversation, up to about 48,000 bytes. Project context can include the time-signature map, automation points and plug-in display names, instrument flags and bypass states. An inspection can share parameter names, IDs and normalized values. Vibe excludes module paths and plug-in UIDs. The initial snapshot includes up to 2,048 notes, or 12,000 with a locked edit target. Complete clips near the selection and playhead take priority. Cue can request omitted notes, editing instructions, skill procedures and sample results as needed. Denser clips can be summarized by count, and rewrites of omitted notes are rejected. Sessions over 600,000 bytes of structured context are declined. Imported audio files are never sent as files. **Let Cue listen to the song** is on by default and lets a model that accepts audio hear mono excerpts of the mix, up to 90 seconds at a time, which can contain your recordings. Turn it off in Settings and leave **Attach mix** off to send only text and measurements. Share only material you have permission to share.

**What is kept.** Cue remembers your selected provider, model, reasoning level, mode, skill preferences, control sound settings and disconnect choices in `~/.vibe/producer.json`. It never puts credentials, email, audio, chat or drafts in that file. Vibe checks every enabled client on launch. Switching threads leaves those checks running. A silent check can contact the client without sending your music. Connecting explicitly may open the provider's sign-in flow.

**Usage counts stay on this computer.** `~/.vibe/usage.json` keeps the number of messages, tokens and seconds per day and model for 400 days. It holds no prompts, songs or account details. Delete it to start over.

**Thread history stays on this computer.** Saved projects remember messages, work details, Cue notes, drafts, pins, mode, model and reasoning preferences as plain JSON in `~/.vibe/threads/`. Local projects are matched by file path, cloud projects by account and project ID. Moving a file outside Vibe can leave its previous history behind. The song file and cloud sync exclude this archive. Starting a conversation in a new song creates a local project for its history. Use the pencil menu to export a private `.vibechat` file, delete a thread or clear a project's threads.

Sending a message shares the recent chat with the provider you picked, including parts that came from another provider, an import or an earlier sign-in. Start a new thread to leave them out. An interrupted request can be recovered as a draft. Disconnecting keeps your local history. Official clients and providers may retain logs or conversations. Stopping a request cannot recall information already sent.

**How clients run.** Vibe starts the client in a temporary work directory with a read-only Codex session, the Antigravity sandbox or Claude Code with built-in tools disabled. It approves only its own song tools and declines every other permission request. Tools you set up for coding in Codex are left out of song sessions. Vibe can keep a client open between messages to speed up follow-ups. The song tools listen only on this computer, use a random key per session and reject calls while idle. Signing out or quitting Vibe closes idle clients. The clients are local programs with their own permissions, so install them only from a trusted source.

**OpenAI.** Vibe is a local, open-source app that signs in through the [Codex App Server](https://learn.chatgpt.com/docs/app-server). OpenAI says such apps can continue using it and that it is not for commercial or hosted services, so Vibe is neither. Use falls under [OpenAI's terms](https://openai.com/policies/terms-of-use/). See [your usage](https://chatgpt.com/codex/settings/usage).

**Google.** [Antigravity's terms](https://antigravity.google/terms) allow a third-party interface over its Agent Client Protocol and tools added through MCP. You must be 18 or over. On personal plans Google may review and use your interactions unless you turn that off in Antigravity's settings.

Vibe is an independent project. OpenAI, Google, Anthropic and Steinberg do not make, sponsor or endorse it. Terms change, and each provider makes its own decisions about its accounts, so read them before you connect one you depend on.

## Projects and sync

Press **Ctrl+Shift+O** or choose **File → Projects**. **Recent** keeps shortcuts to the last 50 local files and shows when each was last edited. Search by song title, filename or folder. Drag project tabs to reorder them without switching songs. Close any tab with its **×** or a middle-click. Tabs with the same name also show their folder. **Remove from recents** removes a shortcut and leaves the file alone.

### Vibe Connect

![Host a library or pair with another computer](../site/projects.webp)

1. On the computer that has your songs, choose **Projects → Connect → Host on this computer**. Leave Vibe running.
2. Choose **Copy code** and paste it into **Projects → Connect** on your other computer. Click **Link**. A code works once and expires after five minutes. Use **Pair a device** to generate another.
3. Open any project from the list. Edits sync back to the host. **Save as** makes an independent local copy.

There is nothing to share one by one. The host lists every project in `~/Music/Vibe Projects`, plus recent files you keep elsewhere, and new projects appear by themselves. Edits from a paired device go into the project file on the host. If that project is open there with no newer edits, it updates in place. **Undo** brings back the earlier version.

To move a project from a linked computer to the host, open it and choose **Share this project**. The host keeps those in `~/Music/Vibe Connect`.

Nothing in this flow uploads to Firebase. Each paired device can read and edit every project on the host, so pair only your own devices and keep the code private. File locations never leave the host. **Disconnect → Unlink** on the host revokes all pairings and leaves the files in place. Device identities are saved in `~/.vibe/connect.link` using the same file protections as browser pairing.

Vibe remembers the link across restarts. The host must be online to open or sync a shared song. When you lose contact, save your edits locally before leaving. If another device saved first, keep a separate copy and reopen the latest revision to compare. The host does not combine simultaneous edits automatically.

#### Vibe on your phone

The iPhone app is in testing and not on the App Store yet. Choose **Pair a device** on the hosting computer and scan the code in Vibe on your iPhone. Keep Vibe running on the computer. **Songs** lists projects on the computer, newest first. Search by name or tap **Recent** to sort alphabetically. Pull down to refresh.

Open a song to see its arrangement. The phone can show a saved copy while it checks for changes. Once the arrangement is current you can edit while the computer prepares the mix. Tap **Play** at any time after that check. If the mix is still loading, the phone asks for a short passage from the playhead and switches to the full mix when it arrives. Tap the arrangement to seek. Drag it to look ahead. **Follow** picks up again when you press Play or bring the playhead back into view. Adjust levels, pan, mute and solo in **Mixer**. Open **Score** to read MIDI or choose a recording to have the computer write out the notes. The magnifiers zoom from 25% to 200%.

Choose **New song** to start a project. In **Arrange**, choose **+ MIDI** to make a track. Tap a track name and choose **Piano roll** to edit the clip under the playhead or hold a clip to open it directly. **+ Clip** adds a new pattern to the selected MIDI track. Tap the grid to place notes, drag to move them, then audition, quantize or duplicate the pattern. Choose **Select** to draw a box around several notes, then move, stretch, copy or delete them together or set their velocity. **8 steps** switches the page to 16 or 32. Save writes the change to your computer. Save any desktop changes first. If a save conflicts with a computer edit, the phone refreshes the song and keeps your draft open. If the same MIDI clip changed, choose **Save copy** to keep your version on a new track.

In **Arrange**, open **Rack**, choose an instrument or drum, and tap sixteenth notes to switch them on or off. You can change several instruments before saving. The arrows move between bars, and **Copy to next bar** repeats a pattern. **Save** writes every bar you changed to the same notes you see in the piano roll. In **Mixer**, the bar at the bottom sets the master level. Also in **Mixer**, tap **Inserts** to adjust Drive, Delay, Space or an existing compressor’s mix. Tap the effect name to bypass it. Open plug-in windows on the computer.

The arrows at the top of a song undo and redo what you changed from the phone, one step at a time. A change made on the computer in between counts as a step too. Tap the repeat button beside **Play** to loop the whole song, a section or any bars.

Tap the three dots beside a song to rename, duplicate or delete it. Deleting moves the file into a **Deleted songs** folder next to your other songs on the computer. Move it back to restore it.

In **Score**, tap a measure to seek. Choose **Focus** for more room or open **Score settings** for light paper, playback following and section jumps. With a current desktop host, select a bar range, grid and triplets, concert or written pitch, note names, fingering, markers and muted clips. Each part can use its own instrument, clef and transposition. String parts also offer staff, tab and tuning choices. These settings change the page without editing the performance. Turn on **Chords** to see names by bar. Guitar parts include fingerings, with the bass string on the left. A repeated shape within eight bars shows just its name.

In **Lyrics**, use **+ Lyric** to write, paste or import timestamped lines. Tap **Edit** to set the singer, pronunciation, pitch, syllables and timing. **Tap along** times words as the song plays: hold each one, or choose **Tap** to tap once as each word starts. In **Prompter**, tap a word to seek, loop a line or open **Display** to change the lead time and mirror the text. The record dot captures a local vocal take on iPhone, after a one-bar count-in you can switch off under **Takes**. Use headphones. Open **Takes** to play, share or delete them, tap a name to rename one, or bookmark the ones to keep. Each take notes the bar where it starts. **Send to song** puts a take in the arrangement at that spot, on an audio track with room or a new one. Phones and Bluetooth headphones add delay, so if takes land late set **Move earlier**. The phone remembers it. A take stays on the phone until you delete it.

Choose **Write lyrics from vocal** and pick a recorded voice track up to ten minutes long. The computer writes timed lines where there’s room, keeping existing lyrics. If the song is open on the computer you can undo the edit there.

In **Cue**, search the song’s threads and messages, open an archived conversation or start a new one. Ask a question, request a plan or describe a change in the same message field. Cue runs on the computer using its AI connection. Its edits land in the song as they are made. Tap the model name above the keyboard to choose a connected provider, model and reasoning effort for this thread. Sending includes song details and recent chat with that provider. Follow a plan as it runs, answer a question by tapping an option or typing a reply, and check **Changes** under an edit. Use **@ Track** and **$ Skill** to add context. While Cue is busy, the messages you send wait in line. Tap the count above the keyboard to edit, reorder or remove them. Tap a track name in a reply to find its lane, or switch between piano roll and sheet music. See the [protocol](connect-protocol.md) for details.

Tap the microphone in an idle chat. **Dictate message** sends up to 90 seconds to your paired computer for local transcription. Edit the text before sending. The first transcription downloads a speech model on the computer. **Record audio file** keeps up to 30 seconds on the phone until you send the attachment to Cue and its selected provider.

From the Songs menu, **Settings** shows Vibe messages and tokens by provider over seven days, 30 days or all recorded history. These tools appear when the paired computer supports them.

This feature is experimental. It uses [iroh](https://docs.iroh.computer/add-a-relay) for discovery, direct connections and encrypted relay fallback. Default public relays are intended for development and testing. For a dedicated relay, set `VIBE_RELAY_URL` to your iroh relay URL on both computers before launching. The phone requests a compact arrangement and downloads the mix separately.

### Existing browser cloud accounts

![A demo account with desktop songs and original web projects](../site/cloud.webp)

1. Choose **Connect → Use existing Vibe cloud**. Match the code on `vibedaw.org`, sign in and approve the connection. On a personal device, check **Remember this computer**. Approve once after upgrading from a version before 0.4.0.
2. Open a song or choose **Save to cloud** to link the current project and its audio. Your original local file stays where it was. Edits to the linked copy sync after a short pause.
3. Keep the connection tab open in the background. Vibe reconnects on launch. If you closed the tab, choose **Resume in browser** in the same browser profile. Vibe keeps your open projects locally while sync is paused.
4. On a second computer, open **Projects → Refresh** to see the latest version. If someone edited the song first, sync pauses. Keep your version with **Save as** or create a separate cloud copy before reopening theirs.

Vibe waits up to 10 minutes for the browser to confirm a transfer. If your browser stops responding, choose **File → Projects → Stop waiting** or use **Save as** to save locally. An upload already sent may still finish. Check the cloud copy before retrying.

**Forget browser** removes the desktop pairing. **Disconnect** on the browser page also clears its pairing. On a shared computer, leave **Remember this computer** unchecked and sign out before leaving. The desktop pairing lives in `~/.vibe/browser.link`, protected by your Windows user account or a file readable only by your account on macOS and Linux. Changing browser profiles, clearing site data or signing out can require another approval.

Vibe does not merge simultaneous edits. The cloud limit is about 900 KB of project metadata, with larger recordings stored separately. Older or interrupted uploads may leave audio in the account.

## History

Choose the clock beside **Undo** and **Redo**, open **File → History**, or press **Ctrl+H** (**Cmd+Shift+H** on macOS) to browse checkpoints. Select a row to read the full summary. Double-click to restore, or right-click for **Restore** and **Copy summary**. Restore keeps later work in the timeline and takes one undo step. **Revert to here** in a Cue work log restores the song as it sounded just after that turn.

Type `/variations` for independent alternatives, or `/compare` to ask what changed. Cue stages alternatives privately until the turn is accepted. Each starts from the original mix. Each song owns its versions. Threads share the current arrangement. In **History**, choose **Compare with thread start** to hear the song before that thread’s first applied edit. Use the **Version** menu to create, switch or combine versions. Alternate version names appear on the song tab. Select **More → New version from here** to start from an earlier checkpoint. **Name this** gives a checkpoint a permanent label. Switch away from a draft before deleting it. **Recently deleted** can recover it for 30 days.

**Compare with current** outlines changed parts in the arrangement and piano roll. Use the strip to jump to a track. Switch between **A · Current** and **B · Checkpoint** to listen at the same beat, then choose **Done**. Search by author or summary, select a checkpoint and choose **Review edits**. Check the changes you want to undo, then choose **Revert selected**. For example, undo a bass level change and keep the drums you edited afterward. **Take selected changes** applies those edits to your current mix. Cue can inspect and revert those same edits. If a newer edit conflicts, Vibe leaves the song alone. **Export → Export log** writes the [JSON history index](versions.md) for other tools. **Revert checkpoint** applies the inverse of that checkpoint and keeps unrelated later edits.

When both versions edit the same note differently, look for a muted **Alternate** below the original. Click its badge to audition it and right-click to keep the original, the alternate or both.

Vibe records settled edits, applied proposals and saves locally. Keep `Song.vibe-versions/` beside `Song.vibe` when moving or backing up a song. The folder can contain deleted recordings, thread titles and proposal messages. Sharing the song alone leaves its history private. See the [format guide](versions.md).

Cue can review up to four proposed edits to the same starting mix in parallel. Try “Work on the bass and drums separately. Show me the changes, then combine the ones that don’t conflict.” Cue can inspect each proposal, take individual changes, keep a separate version or discard it. If two proposals change the same thing, the merge needs a choice. These reviews stay inside the project. A provider needs native delegation support to run separate models.

### Git and GitHub

Open **History → Export → Save to Git** for a local backup. Choose an existing Git checkout or a parent folder for a new `vibeprojects` repository. Each save commits just this song in its own folder. To reopen a backup, open `song.vibe` alongside `song.vibe-versions`. To share an index without recordings, use **Export log**.

For GitHub, install [Git](https://git-scm.com/downloads) and [GitHub CLI](https://cli.github.com/), then open **History → Export → GitHub**. Check the account, sign in through the browser if needed and create the private `vibeprojects` repository. Creating it leaves it empty. **Save to GitHub** uploads the current song and its history. After the first save, **Open pull request** puts the snapshot on a separate Git branch for review.

Everyone with repository access can read the recordings, lyrics, checkpoint details and thread titles in the backup. Old commits can retain material you later delete. Vibe skips local recovery refs and rejects individual files over 100 MiB. If a backup has diverged, reconcile the versions before saving again. Close the song in Vibe before editing its working file with another tool, then reopen it to load the new version.

## Moving from the web edition

Use the same sign-in method and browser profile you used for the web studio. Keep that profile and its site data until you have verified your backups.

- **Vibe cloud** lists projects saved to your original account.
- **Old browser projects** reads the local database in the browser that opened the connection. Choose **Recover browser projects only** for songs without an account. Sign in to see songs associated with your account.
- **File → Open…** imports a portable `.vibe` file you already exported.

Older songs open as separate desktop copies and save locally. Choose **Save to cloud** if you want to sync one. The original web project stays intact. Check the instruments, timing and effects. Look in **Notes & lyrics** for missing or unreadable recordings.

To delete your account, sign in on that page and choose **Delete account…**. It removes your cloud songs and their audio, and leaves the files on your computers. For recovery help or data requests, [contact support](mailto:jacksoncris44@gmail.com?subject=Vibe%20web%20account). Never email passwords or sign-in codes.

| Web project | In the desktop app |
| --- | --- |
| Timing, notes, embedded audio clips, track mix, loop and lyric cues | Imported |
| Instruments and drums | Approximate native sounds |
| Section names | Timestamped cues |
| Audio clips without embedded audio | Warning cues at their positions |
| Values outside desktop ranges | Limited to the desktop range |
| Notes starting beyond the trimmed region | Omitted |
| Custom kits, web effects, sample warping, automation and browser libraries | Not transferred |

The previous web code remains in Git history at `a178ba1`.
