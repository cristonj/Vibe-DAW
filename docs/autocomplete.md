# Inline completion for Vibe

A preview is silent, transient and scoped to the focused editor. Paint it in neutral ACCENT at 30% opacity with a dashed outline and a small Tab hint on the first item. Never put a ghost in playback, export, autosave, hit testing or the accessibility selection. Announce the proposed change and shortcut once. The Rust prototype implements only the deterministic prediction layer. Rendering, scheduling, keyboard handling and remote inference are integration work.

## What the musician sees

| Gesture | Preview | Ctrl+Right |
| --- | --- | --- |
| Toggle a drum step | Remaining hits in that lane, using the prior bar's spacing and accents | Next hit group |
| Finish a pattern or move to a blank bar | The kit's next bar, including a softer pickup in a vacant subdivision before a section marker | One bar |
| Finish a melodic or bass phrase | The previous rhythm with pitches drawn from recent transitions in the same register | Next onset, including simultaneous notes |
| Enter a root and third or fifth together | The missing diatonic triad tone, held for the common duration | Whole voicing |
| Type at the end of a lyric or press Enter | Faint continuation after the caret or a rhyming line underneath it, with the same font and wrapping | Through the next word boundary |
| Add a track | A translucent first clip over the busiest compatible bar before the next marker | One clip |
| Extend a section | Outlined clips on their destination lanes, with a pad left out for contrast and a drum pickup at the end | One bar across tracks |
| Stop at an unlabelled section boundary | A label in the marker strip, for example Verse after Hook | Whole label |

Tab accepts the visible proposal. Esc clears it and suppresses regeneration for this revision and anchor. Only consume those keys and Ctrl+Right while a matching preview is visible and its editor owns focus. Preserve ordinary navigation, IME composition, selection replacement and modal shortcuts. A partial acceptance commits a complete musical unit, advances the anchor and recomputes the remainder. For multi-bar clips split at the bar line, clipping crossing notes and preserving the remainder for subsequent acceptance. Never cut a UTF-8 sequence or split a chord. Typing through a matching lyric consumes that prefix naturally.

## Scheduling and privacy

After a committed click, drag release, recorded phrase ending, track insertion, section extension or text change, take a read-only snapshot. Do not trigger on transport ticks or pointer hover. Coalesce grid edits for 20 ms and lyric keystrokes for 120 ms. Aim for local prediction under 50 ms from dispatch to paint, including the next frame. Run expensive scans off the audio and UI threads. Allow one pending request per editor and skip work during active drags or recording.

Key each job by project generation, edit revision, surface, target indices and caret or beat. On **every** new edit, undo, redo, focus or anchor change, discard the old preview, invalidate its token and cancel pending work. Drop late answers even if cancellation raced completion. Recheck the exact snapshot before committing. Keep a displayed suggestion stable while the musician is reading it.

Local mode requires no account, network, logging or telemetry. Nothing leaves the machine unless Producer is signed in **and** the musician explicitly enables model suggestions, off by default. Check both conditions again at dispatch and cancel on logout or opt-out. After 350 ms idle with weak or absent local evidence, use a dedicated Producer request through providers::Job::start and the selected official Codex or Antigravity CLI. Keep it separate from chat history and cancel by dropping the job on invalidation. Send only the relevant few bars or lyric lines, key, meter, swing and allowed target range. Exclude paths, recordings, plugin state, unrelated text and credentials. Require structured insertions, reject other actions, validate limits and collisions locally, and never auto-apply. Target less than 1.5 s from dispatch to paint. On timeout, malformed output or sign-in failure keep the local result or stay silent.

## Local evidence and limits

- The note APIs use zero-based track and clip indices and clip-relative quarter notes. Convert through the meter map at the clip's absolute origin. Keep offsets and velocities intact so playback applies swing once. Restrict insertions to the current bar and clip. Prefer silence over overwrites. The prototype uses the current bar width as the lookback and only reads this clip. The first bar after a signature change stays silent.
- The melody predictor uses a first-order Markov model with the most recent matching transition as tie-breaker. Reuse the source rhythm, filter learned pitches by major or natural minor, and keep polyphonic phrases together. The voicing branch assumes root position and exact simultaneous attacks. A later ranker can favor active chord tones on strong beats, compare longer suffixes across related clips and penalize repeated identical bars. Preserve deliberate chromatic source notes.
- Lyrics use the song's earlier lyric cues and earlier lines of the active cue. Match a typed prefix literally or compare the last three alphabetic characters ignoring case and punctuation. This spelling heuristic can miss spoken rhymes. It reuses lines and never generates vocabulary. Prefer a repeated chorus over unrelated stock text.
- Arrangement takes an absolute quarter-note cursor and LastAction. AddedTrack searches up to 16 bars from the cursor, favoring active layers and matching instruments. It needs a compatible MIDI source. ExtendedSection shifts whole MIDI clips from the preceding marked interval, skips occupied space, omits pads when another part carries the return and adds a quiet final pickup where possible. Boundary uses a small section-order heuristic. Audio, arbitrary labels and creating new tracks are outside the prototype.

## Three editor hooks

1. In src/editor.rs, Studio::roll, use the snapped grid_cell position minus origin after the add, remove or drag branch. Call suggest_drum_lane with Some(lane pitch) for one lane, suggest_drum_steps for a kit or suggest_notes for the piano roll. Paint Add beside the c.notes loop using x0, ppb, row and the existing drum lane mapping. Accept via selected_mut().add for each note.
2. In src/editor/cues.rs, cue_editor, switch the multiline TextEdit to show so the galley and cursor range are available. Require a lyric cue, collapsed selection and end caret. Paint Append clipped to the body after layout. Apply through the existing draft buffer, respecting the 4096-byte cap, and reset stale TextEdit state on undo.
3. In src/editor.rs, Studio::arrangement, dispatch AddedTrack after add_track, ExtendedSection after a committed resize and Boundary at a snapped marker position. Paint Clips using draw_clip geometry and Label in the cue strip. Apply with track.clips.push or project.cues.push after verifying empty destinations.

For all three, consume shortcuts before egui focus traversal in the frame that owns the edit. Stage the entire accepted batch on a project clone, validate it, then swap once inside the existing src/studio.rs before/project comparison. Finish any previous typing or drag group first. Let History::record capture the original project and selection once per acceptance. Never record previews or add a second manual snapshot. Undo restores the whole batch and selection, redo reapplies it, and both invalidate pending predictions.

## Offline replay

Run `cargo test suggest`. Start from Project::demo(), hide a known bar, restore only earlier context and compare the output with the held-out notes. The demo has section markers only, so add lyric fixtures and hold out their endings. Test offset clips, duplicate destinations, invalid cursors, empty evidence and deterministic repetition. Apply accepted batches to clones and call Project::validate.

For evaluation across demo variants, replay each cut with fixed ordering, no provider and no network. Report coverage alongside onset/pitch precision and recall within one snap, collision count, repeated-bar rate, chord membership, lyric prefix accuracy, layer placement and p50/p95 prediction time. Compare with simply copying the prior bar. Listen blind to fills and bass resolutions, since a useful variation may score poorly against one recorded take. Keep results local to the test run. Latency targets still need benchmarking.
