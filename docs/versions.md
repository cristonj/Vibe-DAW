# Versions

Version control for songs. Every change can be undone, compared, branched and
combined, whether a musician or an agent made it. Agents can work in parallel
without stepping on each other or on the musician.

Vibe stores history in **Music Version Control (MVC)**, a draft open standard
that any tool can implement. Its specification, JSON Schemas, Rust CLI and
conformance suite live in the separate `mvc` repository. This document covers
what Vibe adds: when it records, how it combines and how agents use it.

Close the project in Vibe before modifying it with the CLI. Reopen it to
load the new history. Keep linked `mvc work` copies in the CLI for now.
Vibe opens those as separate projects with independent histories.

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
- **Open.** Plain files in a documented format. A song without its history is
  still an ordinary `.vibe` file.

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

Tracks, clips, cues, automation lanes and inserts keep a permanent random ID.
Notes are matched by pitch and start, and automation points by beat. The MVC
specification defines both.

Positional IDs remain what Producer sees in its prompt. The app maps them to
permanent IDs at the boundary, so prompts stay compact.

## Checkpoints

Vibe records a checkpoint:

- Before a Producer turn's first edit, and again when the turn ends or stops. Its
  edits land one batch at a time and share one checkpoint.
- After a burst of musician edits settles. The undo history's existing grouping
  decides the boundary; a checkpoint is cut when there is a pause, or a switch of
  editor or tool, after editing. Fine-grained undo stays in memory as today.
  Checkpoints are the durable layer above it.
- Before and after anything destructive: Restore, Combine, a meter change,
  importing over a song.
- On save, locally or to the cloud.

The summary for musician edits is generated locally from the diff
("Edited Velvet keys · Fm7, 6 notes"). Producer checkpoints use its reply.

A 700 ms pause outside a pointer drag settles an edit burst. Changing editor,
track, clip or project, a Producer edit, undoing and saving also separate
edits.

## Storage

`Song.vibe-versions/` beside `Song.vibe` is an MVC store, version 1. Delete it and
the song still opens. Checkpoints share unchanged parts, so a one-note edit writes
four small objects.

A background thread writes from immutable `SharedList` snapshots, so the UI never
waits on disk. Unsaved songs use `~/.vibe/versions/<uuid>/`, with a compact UUID v4
retained in workspace recovery. The first local save moves that history beside
the song. Save As copies it. Cloud saves keep a local history only.

**Limits.** Vibe rejects history objects and recordings over 256 MiB, and songs
beyond the limits of a `.vibe` file. It ignores unknown members on checkpoints,
projects, tracks, clips, lanes and cues, and drops them from the next checkpoint
it records.

**Log.** **Export log** writes an MVC log. It contains no music, recordings,
summaries, chat or credentials. Version and tag names are copied verbatim, so
review them before sharing.

**Conformance.** With the `mvc` repository checked out beside this one, or
`MVC_DIR` set to its path, run
`cargo test mvc_conformance -- --ignored`. Build the Rust CLI in the MVC checkout
with `cargo build --release`. Put `mvc` on PATH or set `MVC_BIN` to the executable.
The test checks the shared fixtures and asks the independent reader to verify
a store and log written by Vibe.

### Worker API

`Timeline::repo` returns a cloneable worker handle. Use `checkout` to read a
`Project` without moving HEAD and `commit` to advance a named version. `log`
accepts a limit and an optional starting reference. `show` returns metadata,
parents, version names and tags. References support HEAD, names, tags, unique
reachable hash prefixes and first-parent suffixes such as `HEAD~2`. Calls wait for
earlier work on the background queue, so keep them off UI and audio threads.

A diff returns slash-separated keys. Track, clip, lane, cue and insert components
are hex IDs. Note components include pitch and start, with an occurrence suffix
for duplicates.

### Song compatibility and identity

Song versions 2 and 3 keep their existing selection rules. The track, clip, cue
and automation lane carry an optional `id`. The document's optional `insert_ids`
is an array of arrays of IDs indexed by track and then slot. Include empty arrays
for tracks without inserts when emitting this field. Older readers reject extra
fields in slots, so the document keeps those IDs outside the rack. Older builds may
discard IDs when re-saving. Copying a track also renews its children's IDs.

For missing, zero or repeated IDs, visit tracks in order, each followed by its
clips, automation lanes and inserts in order, then visit project cues. Use
zero-based decimal indices. The paths are `track/i`, `track/i/clip/j`,
`track/i/lane/j`, `track/i/insert/j` and `cue/i`. Hash the 32 raw bytes of SHA-256
of the original file concatenated with UTF-8 `path/nonce`. Take the first eight
bytes of that SHA-256 digest in big-endian order. Start the decimal nonce at 0 and
increment on zero or collision. Version 1 uses these paths after conversion. For
cloud input without original bytes, Vibe uses the compact JSON encoding of the
received value. Opening the same old file twice therefore yields the same IDs, so
two people who branch from it can still combine.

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

A conflicting clip is muted on an adjacent track whose name ends in
“ · alternates”. Its group is the original clip ID. If a combination would violate
song limits or routing constraints, Vibe keeps the current song and reports the
error. Both inputs remain in history.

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

- **History** (Ctrl+H, or Cmd+Shift+H on Mac) lists checkpoints with their graph,
  author, time and version names. Automatic saves and restore points are dimmed so
  musical edits stand out. Search covers summaries, authors, times and names. Double-click a row to
  restore it, or select it for the other commands.
- **Version** switches, creates, renames, combines, deletes and recovers versions.
- **Compare** outlines additions in green, removals as hollow ghosts and moves as a
  faint trail in the arrangement and piano roll. A strip above the transport
  lists changed tracks and switches playback between both versions.
- **Alternates** have a badge. Click it to cycle, right-click to keep one.

## Non-goals

- Line-based text merging of `.vibe` files. Git can store a song and its history,
  but use Combine to merge songs.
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
