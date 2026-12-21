# Editing workflow audit

This compares the desktop editing paths in Vibe with the [FL piano roll menu](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_menu.htm), [mixer](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer.htm) and [export dialog](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/fformats_save_export.htm). A Producer prompt is counted separately from a direct editor control. FL Studio is a trademark of Image-Line. Vibe is independent of Image-Line.

## Current coverage

| Workflow | Vibe | Remaining differences |
| --- | --- | --- |
| Channel rack and patterns | Drum tracks have a step grid. The arrangement holds track-local clips with duplicate and repeat controls. | Linked copies share edits. There is no single rack sequencing multiple channels. |
| Piano roll | Selection, clip and multi-clip transforms with slider previews, groove extraction, velocity and duration tools, scale-degree transposition, key changes, controller lanes, bends, pressure, timbre, pan and articulation. | No note color groups or dedicated portamento events. |
| Playlist | Split, glue, group, link, crossfade, bounce and move clips between tracks. Select bars for ripple edits. Edit cues, tempo ramps, key changes and track folders. | Split uses the playhead. Consolidate works on one track at a time. |
| Audio editor | Warp and trim recordings, match tempo, tune, repair, normalize, align, quantize attacks or separate four estimated stems. | Separation is approximate. Vocal tuning works best on one voice. |
| Mixer | Bus outputs, two post-fader sends, sidechain ducking, channel and master effects, spectrum, integrated LUFS and true peak, freezing and bounce. | Two sends per strip. The spectrum and loudness readings use offline renders. |
| Automation | Searchable parameter lanes including VST 3 and EQ bands, five segment shapes, bypass, copy and paste, range moves and thinning. | No controller learn or live gesture recording. |
| Instruments | Pitch-mapped sample and velocity zones, slice and loop editing, ADSR, key audition, grid and transient slicing, VST 3 keyswitches. | Root detection works best on single notes. Slicing supports up to 92 slices. |
| Recording | MIDI input and computer piano with monitoring, count-in, overdub, replace and input quantize. Audio input selection, level check and single-pass recording from the playhead with optional backing. Each kept audio take becomes a track. | Takes stay on their clip with ratings and comping. Loop recording works one pass at a time. |
| Browser | Project picker, sample import and VST 3 scan and selection. | No unified docked sample and preset tree with synchronized preview. |
| Delivery | WAV mix, aligned stems with tail and level options, and MIDI export for the song, track or clip with tempo, lyrics, CC and MPE. | No compressed audio export. |
| Controllers and history | Per-tab undo and redo, and song versions you can branch, compare and merge. | No MIDI controller learn. |

## Using Tools

Enable **Ghost notes** to see overlapping notes from other melodic tracks behind the active clip. The overlay excludes muted clips, drums and audio. It only affects the display.

Open a melodic clip and choose **Tools**. With one note selected, choose **Use whole clip** for chord or phrase edits. Quantize starts from the current grid and has independent strength, ends and swing controls. Groove templates live in the project. Multi-clip selection aligns ghost patterns at their clip starts and applies the tool across all selected MIDI clips. Strum and arpeggiation group identical start times. Negative strum spacing starts with the highest pitch. Arpeggiation repeats through the longest chord tone. Glue joins touching equal pitches and keeps the first velocity. Pitch inversion uses the midpoint of the selected pitch range. Unsupported key labels disable highlighting and snap. Snap resolves equal distances downward.

The pure entry point is `editor::tools::apply(clip, indices, meter, edit)`. It returns replacement notes. An empty index list does nothing. Assign the result during the normal Studio frame so project validation and undo recording run together. Clear stale indices after structural changes.
