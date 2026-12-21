# FL Studio workflow audit

This compares the desktop editing paths in Vibe with the [FL piano roll menu](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_menu.htm), [mixer](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer.htm) and [export dialog](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/fformats_save_export.htm). A Producer prompt is counted separately from a direct editor control.

## Current coverage

| Workflow | Vibe | Remaining differences |
| --- | --- | --- |
| Channel rack and patterns | Drum tracks have a step grid. The arrangement holds track-local clips with duplicate and repeat controls. | Linked copies share edits. There is no single rack sequencing multiple channels. |
| Piano roll | Draw, resize, audition and set velocity. Tools adds partial quantization, seeded timing and velocity variation, strum, directional arpeggiation, chop, glue, reverse, pitch inversion and scale snap. Major and natural minor rows follow the project key. | Single-note or whole-clip scope. No marquee subset, groove templates, independent note pan, color groups, slide or portamento events. |
| Playlist | Split, glue, group, link, crossfade, bounce and move clips between tracks. Select bars for ripple edits. Edit cues, tempo ramps, key changes and track folders. | Split uses the playhead. Consolidate works on one track at a time. |
| Audio editor | Warp and trim recordings, match tempo, tune, repair, normalize, align, quantize attacks or separate four estimated stems. | Separation is approximate. Vocal tuning works best on one voice. |
| Mixer | Bus outputs, two post-fader sends, sidechain ducking, channel and master effects, spectrum, integrated LUFS and true peak, freezing and bounce. | Two sends per strip. The spectrum and loudness readings use offline renders. |
| Automation | Searchable parameter lanes including VST3 and EQ bands, five segment shapes, bypass, copy and paste, range moves and thinning. | No controller learn or live gesture recording. |
| Instruments | Pitch-mapped sample and velocity zones, slice and loop editing, ADSR, key audition, grid and transient slicing, VST3 keyswitches. | Root detection works best on single notes. Slicing supports up to 92 slices. |
| Recording | Input selection, level check and single-pass recording from the playhead with optional backing. Each kept take becomes a track. | No loop take lanes, comping or bounded punch-in and punch-out range. |
| Browser | Project picker, sample import and VST3 scan and selection. | No unified docked sample and preset tree with synchronized preview. |
| Delivery | WAV mix and MIDI export. | No batch stem export, selectable compressed audio formats, normalize switch or tail handling selector. |
| Controllers and history | Per-tab undo and redo with session history. | No MIDI controller learn or browsable undo panel. |

## Priority order

Impact estimates reflect how many everyday workflows are affected. Effort includes persistence, playback and undo where applicable.

| Rank | Gap | Impact | Effort | First useful increment |
| --- | --- | --- | --- | --- |
| 1 | Multi-note selection | High | Medium | Marquee and additive selection feeding the existing note-index API |
| 2 | Playlist splitting and consolidation | High | Medium | Split at playhead while preserving sample offsets and note tails |
| 3 | Stem export | High | Medium | Render aligned per-track WAVs with explicit tail policy |
| 4 | Expanded send routing | Medium | Large | Allow more than two sends per channel |
| 5 | Linked patterns | High | Large | Add linked duplication and make-unique commands |
| 6 | Recording takes and punch | High | Large | Capture a loop into separate passes |
| 7 | Browser and preview | Medium | Medium | Audition files before importing |
| 8 | Controller learn and history panel | Medium | Medium | Expose undo entries and map continuous mixer controls |
| 9 | Note expression and tempo lanes | Medium | Large | Define playback and export semantics before extending the project format |

## Using Tools

Enable **Ghost notes** to see overlapping notes from other melodic tracks behind the active clip. The overlay excludes muted clips, drums and audio. It only affects the display.

Open a melodic clip and choose **Tools**. With one note selected, choose **Use whole clip** for chord or phrase edits. Quantize uses the current grid. Strum and arpeggiation group identical start times. Negative strum spacing starts with the highest pitch. Arpeggiation repeats through the longest chord tone. Glue joins touching equal pitches and keeps the first velocity. Pitch inversion uses the midpoint of the selected pitch range. Unsupported key labels disable highlighting and snap. Snap resolves equal distances downward.

The pure entry point is `editor::tools::apply(clip, indices, meter, edit)`. It returns replacement notes. An empty index list does nothing. Assign the result during the normal Studio frame so project validation and undo recording run together. Clear stale indices after structural changes.
