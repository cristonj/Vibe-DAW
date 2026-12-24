# Vibe 0.11.1 release checklist

The 37 issues open on 2026-12-23 are the starting scope. Each issue links to its full report. The unchecked issues move to the next release. Check it off after reproducing or verifying the reported behavior, addressing the remaining items and recording test evidence.

## Recheck against 0.11.0 first

- #59 and #95 share key handling. Check the piano roll, status text and suggestions in F minor before changing spelling rules.
- #92 already has a higher insert limit. Check scan results and reordering separately.
- #121 already has a smoother score marker. Use the measurements in the report to check speed and backward motion.
- #99–101 include work beyond local take management, mixer feedback and the first accessibility pass.
- #105 now defaults to an unchecked box. Check session lifetime and the separate account deletion request.
- #106 needs a fresh comparison after the shortcut and import documentation updates.

## Timing, playback and editing

Record from bar 1 with a count-in across tempo, key, meter and automation changes. Compare playback and export against the same song without a count-in. Check sampler audition during playback and track colors after a reorder.

- [x] [#56](https://github.com/cristonj/Vibe-DAW/issues/56) Recording with a count-in at the start of the song plays automation, meter and key changes early
- [x] [#60](https://github.com/cristonj/Vibe-DAW/issues/60) Tempo controls ignore tempo changes: the toolbar and Tap tempo only edit the opening tempo
- [x] [#61](https://github.com/cristonj/Vibe-DAW/issues/61) Clicking a piano key plays the wrong sound on sampler tracks, and nothing during playback
- [x] [#77](https://github.com/cristonj/Vibe-DAW/issues/77) Add a metronome
- [x] [#58](https://github.com/cristonj/Vibe-DAW/issues/58) Track colors change when you add, delete or reorder tracks
- [x] [#76](https://github.com/cristonj/Vibe-DAW/issues/76) Find is case-sensitive, shows no count and asks for raw MIDI numbers
- [x] [#95](https://github.com/cristonj/Vibe-DAW/issues/95) Song key should be a picker, not free text
- [x] [#59](https://github.com/cristonj/Vibe-DAW/issues/59) Piano roll spells every black key as a sharp, even in flat keys

## Audio devices, recording and export

Exercise real input and output hardware, including device changes and monitoring. Compare tool previews with committed results and inspect exported ranges, fades, levels and tags.

- [ ] [#85](https://github.com/cristonj/Vibe-DAW/issues/85) Audio settings need buffer size, sample rate, output pair and ASIO
- [ ] [#86](https://github.com/cristonj/Vibe-DAW/issues/86) Recording: input monitoring, more than one input, and recording without a dialog
- [ ] [#89](https://github.com/cristonj/Vibe-DAW/issues/89) Audio tools: adjustable strength and a before/after preview
- [x] [#87](https://github.com/cristonj/Vibe-DAW/issues/87) Export: dither, loudness target, a range, fades and tags

## Mixer, instruments and automation

Compare live playback with offline renders. Reopen saved songs to check automation, routing, plug-in order and instrument settings. Test an older project before changing any file format.

- [x] [#79](https://github.com/cristonj/Vibe-DAW/issues/79) Automate the master volume, so a song can fade out
- [x] [#90](https://github.com/cristonj/Vibe-DAW/issues/90) Automation: several lanes at once, bars instead of beats, and freehand drawing
- [x] [#80](https://github.com/cristonj/Vibe-DAW/issues/80) Mixer meters: stereo bars, peak hold, a clip light that stays on, and gain reduction
- [x] [#81](https://github.com/cristonj/Vibe-DAW/issues/81) Mixer: keep the master visible, reorder strips and show the dB scale
- [x] [#88](https://github.com/cristonj/Vibe-DAW/issues/88) Built-in instruments have no sound controls or presets
- [x] [#92](https://github.com/cristonj/Vibe-DAW/issues/92) VST3 rack: move a plug-in later, load scan results and raise the limit
- [x] [#91](https://github.com/cristonj/Vibe-DAW/issues/91) Browser: sample preview volume, favorites and tags

## Score and desktop layout

Measure the score marker across sparse and dense bars before and after page turns. Check printing, keyboard navigation, focus and hit targets at the smallest window and multiple display scales.

- [ ] [#121](https://github.com/cristonj/Vibe-DAW/issues/121) Sheet music marker speeds up, slows down and drifts backwards during playback
- [ ] [#94](https://github.com/cristonj/Vibe-DAW/issues/94) Sheet music: print, PDF and a normal window
- [ ] [#122](https://github.com/cristonj/Vibe-DAW/issues/122) Sheet music window covers the toolbar and doesn't match the rest of the app
- [ ] [#113](https://github.com/cristonj/Vibe-DAW/issues/113) Settings: window changes size between pages, and other layout faults
- [ ] [#114](https://github.com/cristonj/Vibe-DAW/issues/114) Lists don't line up with their search box, and row details shift around
- [ ] [#115](https://github.com/cristonj/Vibe-DAW/issues/115) Switching between audio and MIDI recording moves the tabs under the pointer
- [ ] [#116](https://github.com/cristonj/Vibe-DAW/issues/116) At the smallest window size, session ideas are cut in half and labels lose their meaning
- [ ] [#117](https://github.com/cristonj/Vibe-DAW/issues/117) Positions, lengths and negative numbers are written differently in each panel
- [x] [#118](https://github.com/cristonj/Vibe-DAW/issues/118) Mixer and Effects panel: small visual faults
- [ ] [#119](https://github.com/cristonj/Vibe-DAW/issues/119) Piano roll, rack and automation: small visual faults
- [ ] [#120](https://github.com/cristonj/Vibe-DAW/issues/120) Wording and naming cleanup
- [ ] [#102](https://github.com/cristonj/Vibe-DAW/issues/102) Desktop accessibility: contrast, target size and color-only status

## Phone, web and documentation

Pair a real phone and check take placement, undo and VoiceOver. Measure image transfer on a narrow viewport. Test sign-in in a fresh browser profile and check the guide against the final controls.

- [ ] [#99](https://github.com/cristonj/Vibe-DAW/issues/99) Phone takes stay on the phone and can't be added to the song
- [ ] [#100](https://github.com/cristonj/Vibe-DAW/issues/100) Phone app: no way to undo a saved change, and other gaps
- [ ] [#101](https://github.com/cristonj/Vibe-DAW/issues/101) Phone app accessibility: missing labels, small text and small targets
- [ ] [#104](https://github.com/cristonj/Vibe-DAW/issues/104) Landing page sends 2880-pixel screenshots to phones
- [ ] [#105](https://github.com/cristonj/Vibe-DAW/issues/105) Web sign-in remembers the computer by default
- [x] [#106](https://github.com/cristonj/Vibe-DAW/issues/106) Guide and docs: mistakes and outdated statements

## Release checks

- [x] Verify BTC, ETH and XMR on the staged website. For each currency compare the displayed address with the copied value and the scanned QR payload.
- [ ] Run the desktop suite, live audio stress checks, sync tests, portal tests and phone tests on the release candidate.
- [ ] Validate Windows, both Linux architectures and both Mac architectures. Allow time for Apple silicon runner availability.
- [ ] Update release notes and compatibility guidance. Verify public package checksums before changing live download links.
