# Listening cards

A listening card is a short passage in a Producer reply that the musician can hear
before and after the change, then rate. It never edits the song.

## Using a card

Producer adds up to four cards when a change is worth judging by ear. You can also ask:
"let me compare the chorus before and after".

- **Play** loops the passage. The first press renders both versions, shown as a
  percentage, and then starts.
- **The two waveforms** are the two versions. Click one to hear it. While the passage
  plays, the other version takes over at the same beat.
- **Match volume** turns the louder version down, by up to 18 dB, so it does not win by
  being louder. Turn it off to hear the levels in the song.
- **Go there** selects the bars in the arrangement.
- **Better** takes your choice: either version, or **No difference**. **Why?** is optional.
- **Send ratings** sends every new rating in that reply as one message. It uses your
  provider plan like any other message. What you were typing stays in the composer.

**Stop**, or Space, returns the playhead to where it was. You can keep editing while a
card plays. It keeps playing its two saved versions.

## What a card compares

By default a card compares the song before the reply with the song after it. That includes
any edits you made yourself while Producer was working. For an alternative, it compares
the alternative with the song it grew from. Producer can also name two versions.

A card points to two checkpoints in the song's [history](versions.md) and holds no audio.
Names become checkpoint hashes as soon as history has them, so later work on a version does
not change an old card. If a checkpoint is gone, or the chat was imported into another
song, the card says so and can still be rated.

The passage starts at the same bar in both versions. If the tempo differs, the card says
so and each version keeps its own tempo.

Cards and ratings are saved with the thread and in exported chats. The phone app does not
show them yet.

## The action

Producer calls `act` after its edits:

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
| `src/panel/listen.rs` | Cards, rendering, ratings and drawing |
| `src/studio/playback.rs` | `Section` loops a card like a selected clip. `compare_by_ear` handles its buttons |
| `src/versions.rs` | `find` and `turn_pair` look up checkpoints |

Rendering runs on a worker thread and starts three seconds early, so echoes and reverbs
already ring. Each version becomes one audio clip over the original beats. Both clips share
one identity, so the player treats a switch as an edit during playback and crossfades. A
thread keeps its last four rendered comparisons in memory. Leaving the thread cancels a
render in progress.
