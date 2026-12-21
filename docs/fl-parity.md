# FL Studio workflow audit

This compares the desktop editing paths in Vibe with the [FL piano roll menu](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_menu.htm), [mixer](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer.htm) and [export dialog](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/fformats_save_export.htm). A Producer prompt is counted separately from a direct editor control.

## Current coverage

| Workflow | Vibe | Remaining differences |
| --- | --- | --- |
| Channel rack and patterns | Drum tracks have a step grid. The arrangement holds track-local clips with duplicate and repeat controls. | No single rack sequencing multiple channels or shared pattern pool where editing a pattern updates all instances. |
| Piano roll | Selection, clip and multi-clip transforms with slider previews, groove extraction, velocity and duration tools, scale-degree transposition, key changes, controller lanes, bends, pressure, timbre, pan and articulation. | No note color groups or dedicated portamento events. |
| Playlist | Move and resize clips, edit sample offsets and reverse, add timed cues and change time signatures by bar. Tap tempo changes the global BPM. | No dedicated razor, selection bounce, named navigation marker strip or tempo automation. |
| Mixer | Track and master meters, pan, level, low pass, drive, echo and space. Reorder and bypass up to eight VST3 slots per track. Six built-in automation lanes. | No arbitrary bus routing, configurable send destinations, sidechain inputs or plug-in parameter lanes. |
| Recording | MIDI input and computer piano with monitoring, count-in, overdub, replace and input quantize. Audio input selection, level check and single-pass recording from the playhead with optional backing. Each kept audio take becomes a track. | No loop take lanes, comping or bounded punch-in and punch-out range. |
| Browser | Project picker, sample import and VST3 scan and selection. | No unified docked sample and preset tree with synchronized preview. |
| Delivery | WAV mix and MIDI export for the song, track or clip with tempo, lyrics, CC and MPE. | No batch stem export, selectable compressed audio formats, normalize switch or tail handling selector. |
| Controllers and history | Per-tab undo and redo with session history. | No MIDI controller learn or browsable undo panel. |

## Priority order

Impact estimates reflect how many everyday workflows are affected. Effort includes persistence, playback and undo where applicable.

| Rank | Gap | Impact | Effort | First useful increment |
| --- | --- | --- | --- | --- |
| 1 | Note color groups | Medium | Medium | Filter or select by note color |
| 2 | Playlist splitting and consolidation | High | Medium | Split at playhead while preserving sample offsets and note tails |
| 3 | Stem export | High | Medium | Render aligned per-track WAVs with explicit tail policy |
| 4 | Mixer routing and sidechain | High | Large | Add bus destinations and reject cycles before playback |
| 5 | Linked patterns | High | Large | Add linked duplication and make-unique commands |
| 6 | Recording takes and punch | High | Large | Capture a loop into separate passes |
| 7 | Browser and preview | Medium | Medium | Audition files before importing |
| 8 | Controller learn and history panel | Medium | Medium | Expose undo entries and map continuous mixer controls |
| 9 | Extended articulation mapping | Medium | Medium | Expose custom keyswitch maps in the instrument editor |

## Using Tools

Enable **Ghost notes** to see overlapping notes from other melodic tracks behind the active clip. The overlay excludes muted clips, drums and audio. It only affects the display.

Open a melodic clip and choose **Tools**. With one note selected, choose **Use whole clip** for chord or phrase edits. Quantize starts from the current grid and has independent strength, ends and swing controls. Groove templates live in the project. Multi-clip selection aligns ghost patterns at their clip starts and applies the tool across all selected MIDI clips. Strum and arpeggiation group identical start times. Negative strum spacing starts with the highest pitch. Arpeggiation repeats through the longest chord tone. Glue joins touching equal pitches and keeps the first velocity. Pitch inversion uses the midpoint of the selected pitch range. Unsupported key labels disable highlighting and snap. Snap resolves equal distances downward.

The pure entry point is `editor::tools::apply(clip, indices, meter, edit)`. It returns replacement notes. An empty index list does nothing. Assign the result during the normal Studio frame so project validation and undo recording run together. Clear stale indices after structural changes.
