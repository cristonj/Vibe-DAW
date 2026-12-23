# Editing workflow audit

This compares the desktop editing paths in Vibe with the [FL piano roll menu](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_menu.htm), [mixer](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer.htm) and [export dialog](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/fformats_save_export.htm). A Producer prompt is counted separately from a direct editor control. FL Studio is a trademark of Image-Line. Vibe is independent of Image-Line.

## Current coverage

| Workflow | Vibe | Remaining differences |
| --- | --- | --- |
| Channel rack and patterns | **Rack** shows the steps of every instrument for the same bars. Drum tracks also have a step grid. **Patterns** in the Browser lists every phrase in the song. Drag one in for another linked copy, and edit one to change them all. | A pattern holds the notes of one instrument, not of the whole rack. |
| Piano roll | Selection, clip and multi-clip transforms with slider previews, groove extraction, velocity and duration tools, scale-degree transposition, key changes, controller lanes, bends, pressure, timbre, pan, articulation, note colors and slides between notes. | Slides and bends reach VST 3 instruments note by note, over MPE or with the pitch wheel. The plug-in decides which it can play. |
| Playlist | Split at the playhead or the pointer, glue, group, link, crossfade, bounce and move clips between tracks. Consolidate several tracks at once. Select bars for ripple edits. Edit cues, tempo ramps, key changes and track folders. | |
| Audio editor | Warp and trim recordings, match tempo, tune, repair, normalize, align, quantize attacks or separate four estimated stems. | Separation is approximate. Vocal tuning works best on one voice. |
| Mixer | Bus outputs, eight post-fader sends, sidechain ducking, channel and master effects, live spectrum and loudness, integrated LUFS and true peak, freezing and bounce. | Integrated loudness and true peak of the whole song use an offline render. |
| Automation | Searchable parameter lanes including VST 3 and EQ bands, five segment shapes, bypass, copy and paste, range moves and thinning. **Write** records fader, knob and controller moves while the song plays. | |
| Instruments | Pitch-mapped sample and velocity zones, slice and loop editing, ADSR, key audition, grid and transient slicing up to 128 slices, VST 3 keyswitches. | Root detection works best on single notes. |
| Recording | MIDI input and computer piano with monitoring, count-in, overdub, replace and input quantize. Audio input selection, level check, punch and loop passes, takes with ratings and comping. | |
| Browser | Docked tree of sounds, folders, patterns, effect presets, VST 3 presets and recent projects with search, drag and drop, and preview at the song's tempo. VST 3 plug-ins open in their own window. | Presets in a plug-in's private format are chosen in its window. |
| Delivery | WAV and compressed mixes, aligned stems with tail and level options, DAWproject, and MIDI for the song, track or clip with tempo, lyrics, CC and MPE. | |
| Controllers and history | MIDI controller learn for mixer, effect and plug-in controls. Per-tab undo and redo, and song versions you can branch, compare and merge. | |

## Using Tools

Enable **Ghost notes** to see overlapping notes from other melodic tracks behind the active clip. The overlay excludes muted clips, drums and audio. It only affects the display.

Open a melodic clip and choose **Tools**. With one note selected, choose **Use whole clip** for chord or phrase edits. Quantize starts from the current grid and has independent strength, ends and swing controls. Groove templates live in the project. Multi-clip selection aligns ghost patterns at their clip starts and applies the tool across all selected MIDI clips. Strum and arpeggiation group identical start times. Negative strum spacing starts with the highest pitch. Arpeggiation repeats through the longest chord tone. Glue joins touching equal pitches and keeps the first velocity. Pitch inversion uses the midpoint of the selected pitch range. Unsupported key labels disable highlighting and snap. Snap resolves equal distances downward.

The pure entry point is `editor::tools::apply(clip, indices, meter, edit)`. It returns replacement notes. An empty index list does nothing. Assign the result during the normal Studio frame so project validation and undo recording run together. Clear stale indices after structural changes.
