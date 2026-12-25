# Listening cards

A listening card lets you compare passages before and after Cue's edit, then keep or discard the edit.

## Using a card

Cue adds up to four passages when a change is worth judging by ear. You can also ask:
"let me compare the chorus before and after".

- **The two waveforms** are the two versions. Click one to loop it. Click the other to
  switch at the same beat. Click the one that plays, or press Space, to stop.
- **Keep** leaves the edit in the song.
- **Discard** takes back everything that reply changed, in one step. Edits made since then
  stay, and so do the ones you made while Cue was working. Undo returns the edit.

One Keep or Discard covers the whole reply, however many passages it shows. To match playback levels,
Vibe turns the louder version down by up to 18 dB. Click the title of a passage to select its bars in the arrangement.

Stopping returns the playhead to where it was. You can keep editing while a card plays. It
keeps playing its two saved versions.

Vibe prepares the waveforms of the newest undecided reply while nothing plays or records.
Older cards are prepared when you click them.

## When there is no choice

| The card says | Meaning |
| --- | --- |
| Later changes overlap this edit | Something Cue changed was changed again since. Nothing was discarded. Use Undo or [History](versions.md) |
| The song changed or was busy | It changed during the check. Nothing was discarded. Try again |
| This edit is no longer in the song | It was already taken back some other way, so there is nothing to keep |
| This edit belongs to another version | Switch to that version in History first |
| This edit is not in this song's history | The chat was imported into another song, or the checkpoint is gone |
| Only a comparison of versions | The passages show alternatives or named versions, not an edit in your song |

Undoing the reply itself also marks it **Discarded**, and redoing it asks again. Restoring a
checkpoint in History does not change the decision on a card.

## What a card compares

By default a card compares the song before the reply with the song after it. That includes
any edits you made yourself while Cue was working. Discard leaves those in place. For an
alternative, a card compares the alternative with the song it grew from. Cue can also name
two versions.

A card points to two checkpoints in the song's [history](versions.md) and holds no audio.
Names become checkpoint hashes as soon as history has them, so later work on a version does
not change an old card. If a checkpoint is gone, the card says so when you play it.

The passage starts at the same bar in both versions. If the tempo differs, the card says
so and each version keeps its own tempo.

Cards and decisions are saved with the thread and in exported chats. Older cards had ratings
instead. Those stay in the saved thread but are not shown, and do not count as a decision.
Cue is not told what you chose. The phone app does not show cards yet.

## The action

Cue calls `act` after its edits:

```json
{"action":"listen","spots":[
  {"name":"Chorus lift","from":16,"to":32,"note":"Listen for the bass pocket"}
]}
```

| Field | Meaning |
| --- | --- |
| `name` | Short title, up to 80 characters |
| `from`, `to` | Beats in the later version. At least one beat, at most 16 bars and 30 seconds |
| `note` | Optional, up to 180 characters |
| `before`, `after` | Optional version, tag, `HEAD`, checkpoint hash or summary. `~1` after it means the one before |

If the song has not changed, at least one of `before` and `after` is required.

## In the code

| File | Part |
| --- | --- |
| `src/producer/actions.rs` | The action and its limits |
| `src/producer/workspace.rs` | Checks that depend on the whole reply |
| `src/panel/listen.rs` | Cards, rendering, decisions and drawing |
| `src/studio/playback.rs` | `Section` loops a card like a selected clip. `compare_by_ear` handles its clicks |
| `src/versions.rs` | `find` and `turn_pair` look up checkpoints. `turn_parts` lists what a reply wrote itself |
| `src/versions/repo.rs` | `Store::settle` checks an answer and builds the song without the reply |
| `src/model/history.rs` | Undo steps know their reply, so undo and redo update its card |

Discard reverts each checkpoint of the reply, newest first, with the same three-way merge as
**Revert checkpoint**. Any conflict stops it before the song is touched. It runs on the
history thread. The result is dropped if the song changed meanwhile, and otherwise becomes
one undo step and one checkpoint.

Rendering runs on a worker thread and starts three seconds early, so echoes and reverbs
already ring. Each version becomes one audio clip over the original beats. Both clips share
one identity, so the player treats a switch as an edit during playback and crossfades. A
thread keeps its last four rendered comparisons in memory. Leaving the thread cancels a
render in progress.
