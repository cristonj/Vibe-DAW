# Versions

Version control for songs. Every change can be undone, compared, branched and
combined, whether a musician or an agent made it. Agents can work in parallel
without stepping on each other or on the musician.

This document describes the model, the merge rules and the on-disk format. The
format is documented so other tools can read and write it.

## Goals

- **Nothing is lost.** Every meaningful change becomes a checkpoint you can
  return to, including ones you later undo.
- **Parallel work is normal.** Each Producer thread, and anyone else, can work
  on its own version of the song. Versions combine at the musical level:
  tracks, clips, notes, automation points and cues, not lines of text.
- **Conflicts are musical, not textual.** When two versions change the same
  thing, both results stay playable side by side and the musician chooses by
  ear. There are no conflict markers.
- **Cheap.** Unchanged tracks, clips and audio are stored once. Recording a
  checkpoint must never stall the UI or the audio thread.
- **Open.** Plain, documented files. A song without its history is still an
  ordinary `.vibe` file.

## Vocabulary

| Term | Meaning | Git analogue |
| --- | --- | --- |
| Checkpoint | An immutable snapshot of the song plus who made it, why and when | commit |
| Version | A named, movable pointer to a checkpoint: `Main`, `Producer · Brighter hook` | branch |
| Combine | Bring one version's changes into another | merge |
| Alternate | A conflicting clip kept next to the original so you can pick one | conflict |
| Compare | Show what changed between two checkpoints in the arrangement and piano roll | diff |
| Restore | Make the current version match an earlier checkpoint, as a new checkpoint | revert |

## Identity

Merging needs stable identities. Positional addresses alone would change when a track is deleted.

- **Tracks, clips, cues, automation lanes and inserts** get a permanent 64-bit
  random ID, serialized as a 16-digit hex string (`"id": "9f2c41d07a3b5e10"`).
  IDs are assigned on creation and preserved by copy, move and edits.
  *Duplicate* and *paste* create new IDs.
- **Notes do not get IDs.** A note is identified within its clip by
  `(pitch, start)` and compared by `(duration, velocity)`. Notes are numerous,
  and their identity in music *is* their pitch and position. Two notes with the
  same pitch and start in one clip are treated as a multiset.
- **Automation points** are identified by beat within their lane.
- **Audio** is content-addressed: the SHA-256 of the source bytes. Clips refer
  to samples by hash in the history store. The `.vibe` file keeps its existing
  sample list for compatibility.
- **Loading older files** assigns IDs deterministically from position and the
  file's content hash. Opening the same old file twice yields the same IDs, so
  two people who open an old song and branch from it can still combine.

Positional IDs remain what Producer sees in its prompt. The app maps them to
permanent IDs at the boundary, so prompts stay compact.

## Checkpoints

A checkpoint records:

```json
{
  "parents": ["<checkpoint hash>", "..."],
  "root": "<project object hash>",
  "author": { "kind": "musician" } | { "kind": "producer", "thread": "<id>", "model": "gpt-6.3-astra" },
  "summary": "Denser hats in bars 5–8",
  "time": "2026-12-20T21:04:11Z"
}
```

When one is recorded:

- After each Producer proposal is applied (one checkpoint per proposal).
- After a burst of musician edits settles. The undo history's existing grouping
  decides the boundary; a checkpoint is cut when there is a pause, or a switch of
  editor or tool, after editing. Fine-grained undo stays in memory as today.
  Checkpoints are the durable layer above it.
- Before and after anything destructive: Restore, Combine, a meter change,
  importing over a song.
- On save.

The summary for musician edits is generated locally from the diff
("Edited Velvet keys · Fm7, 6 notes"). Producer checkpoints use the proposal's
message.

## Objects and storage

History is stored in content-addressed objects, like git, but split along the
song's own structure so that a typical edit writes only a few kilobytes.

```
Afterglow.vibe                  ← the song, unchanged format
Afterglow.vibe-versions/        ← history (optional; delete it and the song still opens)
  FORMAT                        ← "vibe-versions 1"
  versions.json                 ← { "Main": "<checkpoint>", "Producer · Brighter hook": "<checkpoint>", "HEAD": "Main" }
  objects/ab/cdef….json.zst     ← checkpoint, project, track, clip, lane, cue objects
  audio/12/3456….bin            ← original encoded bytes, stored once
```

Object kinds, each canonical JSON (sorted keys, shortest round-trip floats),
zstd-compressed, named by the SHA-256 of the uncompressed bytes:

- `project`: scalar session fields (name, bpm, key, swing, loop, master,
  meter) plus ordered lists of track and cue hashes.
- `track`: settings, mixer, inserts and automation lane hashes, plus an ordered
  list of clip hashes.
- `clip`: fields plus the note rows `[[pitch, start, duration, velocity], …]`
  sorted by `(start, pitch)`.
- `lane`: automation points.
- `checkpoint`: as above.

Unchanged tracks and clips keep their hashes, so a checkpoint after a one-note
edit writes one clip, one track, one project and one checkpoint object.

Writes happen on a background thread from the existing immutable `SharedList`
snapshots, so the UI never waits on disk. Objects are written before the
version pointer is updated, and the pointer is updated atomically, so a crash
never leaves a dangling version.

**Cloud and sharing.** A song can be exported with history as a single
`.vibez` zip of the song file and its versions folder. Cloud sync uploads
objects by hash, so only new objects travel.

**Garbage collection.** Unreachable objects older than 30 days are removed.
Restore and Combine never delete anything immediately.

## Format 1 implementation

The desktop app implements checkpoints, version management, comparison,
selective application and three-way combination. Per-thread Producer automation,
variant generation, history export and cloud transfer are separate integrations.

### Extended objects and references

Format 1 carries optional version 4 song fields. Expression is an optional
fifth element on a note row. Takes, sampler zones and frozen tracks use the
same hash and optional duplicate index as a clip. The ordered sample pool
remains the garbage collector's audio root. Tempo, key changes, grooves,
effects, controls, treatments and word timings live on their owning object.

The flat reference file reserves HEAD, Main, tag/NAME and
deleted/UNIX_SECONDS/NONCE/NAME. Deletion moves a pointer into the last
namespace atomically. Collection drops expired pointers after 30 days.
Tags retain all parents. A combination has destination and source parents
in that order. A checkpoint's own change is measured against its first parent.

Timeline::repo returns a cloneable worker handle. Use checkout to read a
Project without moving HEAD and commit to advance a named version. Log accepts
a limit and an optional starting reference. Show returns metadata, parents,
version names and tags. References support HEAD, names, tags, unique reachable
hash prefixes and first-parent suffixes such as HEAD~2. Calls wait for earlier
work on the background queue. Keep blocking calls off UI and audio threads.

The diff returns slash-separated keys. Track, clip, lane, cue and insert
components are hex IDs. Note components include pitch and start with an
occurrence suffix for duplicates. A conflicting clip is muted on an adjacent
track ending in “ · alternates”. Its group is the original clip ID.
If a combination violates song limits or routing constraints it keeps the
current song and reports the validation error. Both inputs remain in history.

### Song compatibility and identity

Song versions 2 and 3 keep their existing selection rules. The track, clip,
cue and automation lane carry an optional `id`. The document's optional
`insert_ids` is an array of arrays of IDs indexed by track and then slot.
Include empty arrays for tracks without inserts when emitting this field.
Older readers reject extra fields in slots, so the document keeps those IDs
outside the rack. Older builds may discard IDs when re-saving. History track
objects include each insert's ID directly. A split preserves the left ID.
Copying a track also renews its children's IDs. Notes remain unchanged.

Use nonzero random 64-bit IDs, written as exactly 16 lowercase hex digits.
For missing, zero or repeated IDs, visit tracks in order, each followed by its
clips, automation lanes and inserts in order, then visit project cues. Use
zero-based decimal indices. The paths are `track/i`, `track/i/clip/j`,
`track/i/lane/j`, `track/i/insert/j` and `cue/i`. Hash the 32 raw bytes
of SHA-256 of the original file concatenated with UTF-8 `path/nonce`. Take
the first eight bytes of that SHA-256 digest in big-endian order. Start the
decimal nonce at 0 and increment on zero or collision. Version 1 uses these
paths after conversion. For cloud input without original bytes, Vibe uses
the compact JSON encoding of the received value.

### Reading and writing a sidecar

- FORMAT contains the ASCII text `vibe-versions 1`. Read HEAD as a key in
  versions.json, then follow that key's checkpoint hash. Follow first parents
  for the timeline. An empty parents array starts history. Each hash is 64
  lowercase hex characters. The first two form the directory and the other 62
  form the filename stem.
- Hash compact UTF-8 JSON with recursively sorted keys, no whitespace or BOM.
  Use serde_json's escaping and shortest round-trip number formatting. Emit
  song f32 values at their source precision before parsing into the JSON tree.
  For example, `{"z":1.2500,"a":2}` becomes `{"a":2,"z":1.25}`. Compress the
  canonical bytes with zstd. Verify SHA-256 after decompression.
- Project, track, clip, cue and lane objects have a `kind` equal to the
  lowercase object name. Start with the corresponding song JSON. Replace
  project tracks and cues and track clips and automation with ordered arrays
  of object hashes. Empty automation and inserts may be omitted. Cue and
  lane fields are otherwise unchanged.
- Project `samples` lists source hashes. A clip's `sample` is its hash or null.
  For repeated sources, optional `sample_index` selects a later matching entry.
  No FLAC encoder is required. The .bin file contains the exact source bytes,
  including any original container metadata. Hash those bytes directly.
- Clip notes are sorted stably by start and pitch. Optional `order[i]` gives
  sorted row i's original zero-based index to recover editor order. Omit the
  permutation when already sorted.
- Checkpoints use the schema above without a kind field. Time is UTC RFC 3339.
  Producer authors also carry `title` and `turn`, a random 16-digit hex key
  shared with the local work log. Thread IDs are persistent across restarts.
  A missing sidecar leaves the song playable and the affected turns unavailable.
- Serialize writes and collection using an exclusive lock on `.lock`. Write
  each missing object via a synced temporary file and rename it before replacing
  versions.json the same way. Preserve other version keys. On opening a history,
  trace all version tips, all parents, roots, song objects and sample hashes.
  Only unreferenced files older than 30 days qualify for collection.

The background writer consumes shared snapshots. A 700 ms pause outside a
pointer drag settles an edit burst. Changing editor, track, clip or project,
applying a proposal, undoing and saving also separate edits. Unsaved songs use
`~/.vibe/versions/<uuid>/` with a compact UUID v4 retained in workspace
recovery. First local save moves that history beside the song. Save As copies
the existing history. Cloud saves retain a local history only.

## Combine (three-way merge)

Combining version B into version A finds their nearest common checkpoint O, then
merges field by field:

1. **Project scalars** (bpm, key, swing, meter, loop, master): take whichever
   side changed. If both changed to different values, keep A's and report the
   conflict in the result ("Tempo stayed 96 BPM; Producer's version used 140").
   Tempo and meter are never averaged.
2. **Tracks**, keyed by ID:
   - Added on one side: added. Added on both: both kept.
   - Removed on one side and unchanged on the other: removed. Removed on one side
     and edited on the other: kept with the edits and reported.
   - Settings and mixer values merge per field as for project scalars.
   - Track order follows A, with B's new tracks inserted after their nearest
     preceding common neighbour.
3. **Clips**, keyed by ID within a track, with the same add, remove and edit
   rules. Clip fields (start, length, name, mute, tint, audio settings) merge
   per field.
4. **Notes** within a clip that both sides changed: a three-way multiset merge
   keyed by `(pitch, start)`.
   - A note added or removed on one side is applied.
   - A note whose duration or velocity changed on one side takes that change.
   - Both sides changing the same note differently is a **note conflict**.
5. **Note conflicts and overlapping clip changes become alternates.** The clip
   keeps A's notes, and B's version of the clip is placed on a new muted
   *alternate* lane under the same track, named "Hook · from Producer". The
   arrangement shows a small "2 alternates" badge. Swap, audition, keep one or
   keep both. Nothing is silently dropped and the song always stays playable.
6. **Automation lanes** merge per point by beat, like notes.
7. **Cues** merge by ID. Lyric text both sides edited differently keeps A's
   text and offers B's as an alternate line in the lyric editor.

A combine produces a checkpoint with two parents and a short report the UI shows
as a toast and the history panel keeps: "Combined *Brighter hook*: 3 clips,
1 new track. 1 alternate to review."

The merge is a pure function `combine(base, ours, theirs) -> (Project, Report)`
with no UI or I/O, which keeps it exhaustively testable.

## How agents use it

This is the main reason for the design.

- **Every Producer request records its base checkpoint.** When the proposal
  arrives, the app no longer requires the song to be unchanged since the
  request. It combines the proposal onto the current song using the request's
  base as O. The musician can keep editing while Producer works, and the
  proposal still lands cleanly.
- **Each thread works on its own version** (`Producer · <thread title>`) when
  the musician enables *Work in parallel*. Several threads can draft
  alternatives at once. Applying a proposal combines that version into Main.
- **Producer sees what changed.** Its context gains a compact `since_last_turn`
  diff ("You moved Pocket to bar 9 and muted Air"), so it builds on the
  musician's edits instead of overwriting them.
- **Producer can branch for comparison.** A future edit operation,
  `{"op":"try","variants":[…]}`, asks for two or three alternatives as separate
  versions. The musician auditions them A/B and keeps one.
- **Revert is exact.** "Revert to here" on a turn restores that turn's
  checkpoint as a new checkpoint, or reverts only that turn's changes while
  keeping later edits (an inverse combine). It no longer depends on in-memory
  undo depth.

## Interface

- **History panel** (Ctrl+H): a vertical timeline of checkpoints grouped by
  version, each with author, summary and relative time. Hover a checkpoint to
  preview it as a translucent overlay in the arrangement. Double-click to
  restore. Right-click for *Compare with current*, *Restore*, *Revert only this
  change*, *New version from here*.
- **Compare mode**: the arrangement and piano roll show additions in a soft
  green outline, removals as hollow ghosts and moves as a faint trail. A strip
  above the transport lists changed tracks; click one to jump to it. Playback
  can switch between the two versions on the fly, sample-accurate and in sync,
  for true A/B listening.
- **Version switcher** next to the project tab: current version name, list of
  versions, *New version*, *Combine into Main*.
- **Alternates**: a badge on clips with alternates; click it to cycle,
  right-click to keep one.

## Delivery plan

1. **Identity and checkpoints.**
   - Permanent IDs for tracks, clips, cues, lanes and inserts, with
     deterministic IDs for old files.
   - The object store, background writer and checkpoint recording.
   - A history panel with Restore.
   - Move "Revert to here" onto checkpoints.
2. **Compare.** A diff engine plus compare mode in the arrangement and piano
   roll, with A/B playback.
3. **Combine and versions.** The three-way merge with alternates, the version
   switcher, and proposals combined onto edited songs instead of rejected.
4. **Agents.** Per-thread versions, the `since_last_turn` context and the
   `try` operation for variants.

Each phase ships on its own and leaves the song file format readable by the
previous release.

## Non-goals

- Line-based text merging of `.vibe` files. The `.vibe` file stays a plain
  snapshot. Use Combine, not git, to merge songs.
- Real-time collaborative editing. Versions make it possible later, but it is a
  separate problem.

## Open history log (version 1)

Export a UTF-8 JSON file to inspect a song's history in a different application.
The export flushes pending edits, takes a consistent view of live references
under the history lock, and replaces the destination atomically. Save it outside
the sidecar. It contains no playable project, patches, audio, chat, credentials,
track names, or free-form checkpoint summaries. Review branch and tag names
before sharing. They are copied verbatim. Timestamps and IDs can also correlate
activity across exports.

The required top-level fields are

| Field | Meaning |
| --- | --- |
| `format` | Literal string `vibe-version-log` |
| `version` | Integer `1`, independent of the sidecar format |
| `current` | Current branch name, initially `Main` even before the first checkpoint |
| `branches`, `tags` | Separate objects mapping names to checkpoint ID strings |
| `checkpoints` | Array containing each node reachable from either map once, excluding deleted-only history |

Index nodes by `id` before resolving links. Array order has no meaning.
Each node contains a 64-character lowercase hexadecimal `id`, an ordered
`parents` array of checkpoint IDs (empty for a root), RFC 3339 `time`,
`author` (`musician` or `producer`), `song_keys` and `tracks`. Treat IDs as
opaque strings. They identify original objects and cannot be recomputed from
this reduced log. Use the parent links for ancestry, even when clocks disagree.

Changes compare a node to its **first parent**, including at a merge. Additional
parents record merged history. A root compares against an empty song.
`song_keys` lists changed top-level project fields, including `tracks` when
track membership or order changes. Each changed track appears once in
`tracks` with a stable song-local 16-character lowercase hexadecimal `id`,
an `op` of `added`, `removed`, or `modified`, and a `keys` array. Only
modified tracks list changed fields. For example, editing a note changes
`clips`, while adjusting pan yields `["pan"]`. These are storage field names,
so nested edits are grouped and a representation change can appear even when
playback sounds identical. The exporter reads project and track metadata
for one comparison at a time and holds the checkpoint graph in memory.
It does not verify audio or nested clip integrity.

Readers should reject unsupported formats or versions, tolerate extra fields
and unfamiliar change keys, and reject duplicate IDs, dangling links and cycles.
Render names as plain text. This Python example prints the current branch's
first-parent history from a trusted export.

```python
import json

with open("history.json", encoding="utf-8") as stream:
    log = json.load(stream)
if (log["format"], log["version"]) != ("vibe-version-log", 1):
    raise ValueError("Unsupported history log")
nodes = {row["id"]: row for row in log["checkpoints"]}
tip = log["branches"].get(log["current"])
while tip:
    row = nodes.pop(tip)
    print(row["time"], row["author"], row["song_keys"])
    for track in row["tracks"]:
        print(" ", track["id"], track["op"], *track["keys"])
    tip = next(iter(row["parents"]), None)
```
