# Vibe Connect protocol

Vibe Connect links a phone or another computer to a desktop running Vibe that
**hosts** a library. This document is the contract between the desktop host
(`src/studio/link/pc.rs`), the phone core (`mobile/core`) and the phone app
(`mobile/app`).

## Transport

- [iroh](https://docs.iroh.computer) endpoints, ALPN `vibe/connect/1`, with
  `presets::N0` discovery and relays. `VIBE_RELAY_URL` sets a custom relay.
- Each request uses one bidirectional stream. After a `list` response with `"multiplex":true`, the phone can reuse the paired connection for concurrent requests. Older hosts use a fresh connection per request. The client
  writes one JSON object, finishes the send side and reads one JSON object
  until the stream ends.
- Unpaired peers may send at most 512 bytes. Paired peers may send up to
  256 MiB + 64 KiB. Responses are capped at the same size.
- A failed request returns `{"type":"error","message":"…"}`. `message` is
  written for people and can be shown as is.
- Successful responses have `"type":"result"`.

## Pairing

The host shows `vibe1-<base64url(32-byte host key ‖ 16-byte nonce)>` as text
and as a QR code. The code expires after five minutes and works only once.

The client creates its own 32-byte secret key, connects to the host key and
sends:

```json
{"type":"pair","ticket":"<base64url(nonce)>"}
```

After that the host trusts the client's endpoint key. No other secret is stored.
The phone keeps `{key, host}` in a file in its Application Support folder, with complete file protection and no backup.

## Library

| Request | Response |
| --- | --- |
| `{"type":"list"}` | `{"items":[Item],"multiplex":true}`, up to 1,000 projects on the host, newest first. Identify songs by ID even when names match. The flag is optional. |
| `{"type":"open","id","revision"}` | `{"file": <.vibe JSON>}`: the full file, audio included |
| `{"type":"save","id"\|null,"revision","file"}` | `{"item":Item}` |

`Item` is `{"id","revision","name","bpm","legacy":false,"updatedAt"}`. `id` is
32 hex characters. `revision` is the SHA-256 of the file. A stale `revision`
returns an error.

### Song summary (phone)

`{"type":"song","id"}` returns a compact view for phones. Audio is
excluded. Start and end times are in **seconds**, already converted through the tempo
map:

```jsonc
{"type":"result","song":{
  "id":"…","revision":"…","name":"Last Light","bpm":96,"key":"A minor",
  "meter":[4,4],"duration":182.4,
  "sections":[{"start":0,"text":"Intro"}],
  "lyrics":[{"start":12.5,"end":16.0,"text":"…","singer":"",
             "words":[{"text":"hold","start":12.5,"end":13.1,"say":"","joined":false,"stress":false}]}],
  "tracks":[{"name":"Bass","kind":"midi"|"audio"|"bus","color":"#rrggbb","muted":false,
             "clips":[{"name":"…","start":0,"end":8.0}]}]
}}
```

### Phone editing

Paired clients can send `{"type":"song.new","name":"Demo","bpm":120}` to
create an empty song (30-300 BPM). Send one edit per request with
`{"type":"song.edit","id":"...","revision":"...","edit":{...}}`. Both return
`{"type":"result","song":{...}}` with the updated summary. Use its revision
for the next edit. On conflict, reload the song and reconcile changes.
Unsaved desktop changes block edits. Open songs support desktop undo, and
hosts with `undo.1` let the phone undo as well.

- `{"kind":"mix","track":0,"volumeDb":-3,"pan":0,"muted":false,"solo":true}`
  sets the four mixer values. Gain is -60 to +12 dB and pan is -1 to +1.
- `{"kind":"midi","track":null,"clip":null,"name":"Part","sound":"keys","startBeat":4,"beats":4,"notes":[{"pitch":60,"start":0,"duration":1,"velocity":0.8}]}`
  creates a track and clip. Indices are zero-based. A null clip adds a clip.
  Sound selects the new track voice (keys, bass, drums or strings for plucked
  strings). Existing tracks retain their instrument. Replace the full note
  list, passing each existing note's original `index` to retain expression.
  Summary clips expose `startBeat` and `beats`. Summary notes expose `index`,
  clip-relative `beat` (send as `start`) and `duration` in quarter notes.
  Velocity ranges from 0 to 1. Avoid replacing clips with incomplete note
  lists when the summary reports `truncated:true` (2,000-note limit).
- `{"kind":"lyrics","lines":[{"text":"Hey","start":1,"end":2}]}` replaces
  all lyrics, keeping section markers. Echo each existing line's opaque `cueId` to retain its identity. Lines accept optional `singer` and
  `words` as in the summary. Word times are absolute seconds like line times.
  Include optional `say`, `joined`, `stress` and MIDI `pitch` to retain them.

The summary includes tempo points (`beat`, `second`, `bpm`, optional `ramp`) and `meters` (one-based bar, start beat, numerator, denominator). An audio clip includes 64 to 600 evenly spaced waveform peaks, about twelve per second. A clip's optional `color` overrides the track color.

### Optional phone tools

The optional `capabilities` array in `list` advertises independently versioned features. Missing or unknown entries enable nothing. Each call uses an ordinary paired stream. Song writes use the same revision, desktop dirty-state and Undo checks as other edits. The worker prepares the file before the studio checks the disk stamp and commits it.

- `voice.1` accepts an optional `recording` in an idle `producer.send`. Use standard base64 of a mono, 24 kHz, 16-bit PCM WAV up to 30 seconds. This is a Producer attachment. For private dictation, send a separate `speech.start` with only `recording` in the same format, up to 90 seconds. Only the paired computer transcribes it.
- `lyrics.1` accepts `speech.start` with `id`, `revision` and zero-based audio `track` instead. The computer renders the dry recording, up to ten minutes. Once done, send a `song.edit` with `{"kind":"heard","job":"…"}` against the same revision. The desktop lyric writer skips occupied bars and rejects a result with no room.
- Both speech paths return an opaque `job`. Poll `speech.status` with that job for `stage` (`preparing`, `downloading`, `listening`, `done`), optional `progress` from 0 to 1 and dictation `text` on completion. Release the job with `speech.cancel` on cancellation or after using the result. One phone job runs at a time on a computer. Only the initiating device can read or cancel it. A minute without polling expires the job.
- `chords.1` accepts `chords:true` on `score`. The optional response array `chords` holds ordered entries with one-based `bar`, `name` and optional `shape`. A shape carries `base`, `rows`, open MIDI pitches in `open`, and `strings` from highest to lowest. Each string is null for mute or `[fret,finger]`, with fret zero for open. A `barre` is null or `[fret,firstString,lastString]` using zero-based indices. Repeated fingerings use the desktop eight-bar rule. Limits are 2,048 bars and 4,096 entries.
- `inserts.1` adds optional per-track `effects`. A numeric `amount` means an editable wet level from 0 to 1. Use `{"kind":"insert","track":0,"slot":1,"amount":0.25}` in `song.edit`. Slots are zero-based. Zero bypasses the effect. Read-only entries include plug-in names and optional `bypass`.
- `rack.1` accepts `rack` with `id`, `revision` and one-based `bar`. It returns the last bar as `last` and `rows` with `track`, `pitch`, `name` and boolean sixteenth-note `hits`. A `song.edit` such as `{"kind":"rack","bar":1,"track":0,"pitch":36,"steps":[0,4]}` toggles distinct zero-based steps on one available row.
- `usage.1` accepts `usage` without a song ID. Each entry in `spans` has `days` (7, 30 or 0 for all time) and `rows` grouped by provider with `turns`, `input`, `cached`, `output` and `seconds`. Cached tokens are included in input. The response excludes account identities and model names.
- `master.1` adds `masterDb` to the summary and the edit `{"kind":"master","volumeDb":-3}`, from -60 to +12 dB.
- `together.1` accepts `{"kind":"all","edits":[...]}` with 1 to 512 of the other edits. They apply in order, save once and undo as one change. If one fails, none apply. These cannot be nested.
- `undo.1` adds optional `undo` and `redo` to the summary, each the name of the change it would step over, such as `Mix Bass`. Send `{"kind":"undo"}` or `{"kind":"redo"}` in `song.edit`. The host remembers up to 30 steps for each of the last four songs, for an hour. Level moves on one control within four seconds undo together. If the computer saved something after the phone's last change, that shows up as a step of its own.
- `takes.1` accepts a recording as `{"kind":"take","name":"Take 3","audio":"...","startBeat":16,"track":null}`. The audio is base64 of the file the phone recorded, and the whole request may be up to 41 MB. `startBeat` is where the first recorded sample belongs. Sound before bar 1 is trimmed. A null track makes a new one. A given track must be an audio track with room there. The host removes the silence an AAC encoder adds in front.
- `songs.1` accepts the edit `{"kind":"rename","name":"..."}` and two requests. `song.copy` takes `id` and a new `name` and returns the summary of the copy. `song.delete` takes `id` and `revision` and moves the file into a **Deleted songs** folder beside it, so nothing is erased. The host refuses while the song is playing or has unsaved changes on the computer.
- `queue.1` accepts `producer.queue` with `id`, `thread`, `was` and `now`. `was` lists the waiting messages the phone showed. `now` lists what should remain, in order, as `{"from":0,"text":"..."}` where `from` is a position in `was`. The host refuses if Producer has already started one of them.

### Mix preview (phone)

`{"type":"preview","id","revision"}` renders the song on the host with its
own instruments and plug-ins:

```json
{"type":"result","revision":"…","format":"wav","rate":48000,"channels":2,"audio":"<base64 16-bit PCM WAV>"}
```

While the mix loads, Play can request a 20-second mix snippet from the playhead. The phone switches to the same position in the full mix once it loads.

The phone sends `"accept":["flac","wav"]` for `preview` and `snippet`. A host can reply with `"format":"flac"` and base64 FLAC. Without negotiation the default is WAV. The phone core writes
`audio` to a file and replaces it with `"path"` before passing the response
to the app. The extension follows `format`. Local `core.progress` requests use the preview’s numeric `transfer` token and report received response bytes, including JSON and base64 overhead. There is no total length until the stream ends.

The phone caches the latest summary per pairing and song ID, and reuses previews by ID and revision. `core.cachedSong` reads the saved summary while `song` checks the current revision. When `knownRevision` matches, the core can return `unchanged:true` to JavaScript. Unlinking clears that pairing’s cache. The `core.*` operations stay on the device.

## Producer

Producer still runs on the host, with the host's provider connection
and history. The phone works on the selected project. The host opens
that song in a tab when needed, without switching the visible tab if it can.

`thread` is the 16-hex-digit thread id. All requests carry the song `id`.

| Request | Response |
| --- | --- |
| `{"type":"producer.threads","id"}` | `{"connected":bool,"provider":"Codex · gpt-…"\|"","threads":[ThreadRow]}` |
| `{"type":"producer.options","id","thread":null}` | Current provider, model and effort, `models` with IDs, names and effort options, track mentions and skill tokens. Optional `providers` lists every connected provider with its own `models`. Pass a thread ID for its settings. |
| `{"type":"producer.thread","id","thread"}` | `{"thread":Thread}` |
| `{"type":"producer.send","id","thread"\|null,"text"}` | `{"thread":"<id>"}`. A null thread starts a new one. Optional `choice` contains a connected `provider`, a listed `model` and a supported `effort` or null. Model changes require an idle thread. Sending includes recent history. Phones send `"history":"share"` for older hosts. Hosts still accept `"skip"` from older phones. |
| `{"type":"producer.answer","id","thread","text"}` | `{}`. Answer the active question with a choice or free text. |
| `{"type":"producer.stop","id","thread"}` | `{}` |

```jsonc
ThreadRow = {"thread":"…","title":"…","updatedAt":ms,"busy":bool,"pending":bool,"unread":bool,"preview":"last answer, ≤160 chars"}
Thread = {
  "thread":"…","title":"…","mode":"edit","busy":bool,"startedAt":ms|null,
  "error":null|"…","permission":"auto",
  "queue":["queued follow-up"],
  "sharing":null,
  "question":null|{"question":"Which mood?","options":["Warm","Dark"]},
  "plan":null|[{"step":"Check the verse","status":"todo"|"doing"|"done"}],
  "live":{"steps":["Measured the vocal"],"text":"partial answer"}|null,
  "pending":null,
  "turns":[{"question":"…","answer":"markdown","mode":"edit","workedSecs":12,
            "steps":["…"],"checks":["…"],"summary":"…"|null}]
}
```

`producer.threads` accepts optional `includeArchived:true` and `query` for title and message search. `search:true` in the response identifies hosts supporting this filter. Otherwise the phone searches titles and previews. Rows can include `pinned` and `archived`. A row’s `pending` flag means Producer needs an answer. Thread `question` and `plan` and turn `origin` (model and effort) are optional.

Edits land in the song while Producer works. Thread `pending` and `permission`
are fixed values that hosts through 0.8 used for edits awaiting a decision.

Phones poll `producer.thread` about once a second while `busy`, and every few
seconds otherwise. A send to a busy thread queues the message,
as the desktop composer does. The phone sends no mode. Producer decides
whether to answer, plan or edit.
Errors such as "Reconnect before sending." come back as `error` responses.

## Sheet music (phone)

`{"type":"score","id","tracks":[index,…]|null}` returns the song as MusicXML,
written by the same exporter as the desktop Sheet music view:

```jsonc
{"type":"result","revision":"…","musicxml":"<?xml …><score-partwise …>…",
 "tracks":[{"index":0,"name":"Velvet keys"},{"index":4,"name":"Vocal","audio":true}],
 "shown":[0]}
```

- `index` is the track's position in the project. `null` selects every MIDI
  track. In a song without MIDI it selects the first recording with clear
  notes. Buses and empty tracks have no sheet music.
- `tracks` in the response always lists **every** track that can be read,
  whatever was requested, so the phone can show its track picker. `audio` marks
  a track with recordings and no MIDI. `shown` lists the tracks on the page.
- The computer writes a recording's notes down when its track is requested and
  remembers them while Vibe runs. A recording without clear notes returns an
  error.
- By default the score covers the whole song at concert pitch on a 1/16 grid with
  triplets and section markers. Guitars and basses include a tab staff, and
  piano parts have two staves. Muted clips are left out.
- An empty list, an index without notes or recordings, or a song with neither
  returns an error.

A host advertising `reading.1` accepts an optional `reading` object in a score request. Send an empty object to get defaults. Fields include the inclusive one-based bar range `first` and `last`, `grid`, `thirds`, `concert`, `names`, `fingers`, `markers`, `muted` and an array of `parts`. Part overrides use a zero-based track `index` and optional `instrument`, `clef`, `shift`, `view` and `tuning`. The host returns the effective settings, available choices, final bar `end` and absolute `starts` in seconds for the displayed bars. The phone uses these times to seek through ramps and meter changes. With an older host, omit `reading` and hide unavailable controls.

The score viewer and inline chat use the same offline OpenSheetMusicDisplay
page in `mobile/app/src/score/osmdHtml.ts`. Its VexFlow renderer uses glyphs
from the desktop VibeScore font. The renderer keeps its own spacing, beams
and line breaks for the phone viewport.

After updating OpenSheetMusicDisplay or `src/studio/score/notation.ttf`,
run `node scripts/build-score-html.mjs` in `mobile/app` with the app dependencies
installed. Regeneration requires Python 3 with `fonttools`. The script checks
every desktop glyph against the VexFlow mapping and embeds the font license.
Commit the generated page so regular app builds need no Python packages.

### Limits

- Phones can start at most three Producer turns at a time per song and create
  at most 64 threads per song. Sends to a busy thread queue up to eight
  messages.
- The host re-checks that the device is still paired just before the studio
  acts. While a newly opened song restores its threads, the host retries for up
  to 10 seconds.
- Previews stop at 15 minutes. The host keeps up to 384 MB of recent renders.

### Rich parts

While Producer is working, `live.question` and `live.attachments` carry the pending question and names of files. Completed turns retain `attachments` as names only. Group track, notes and audio previews for each `edit` behind the changes disclosure. Keep charts and independent mentions visible.

Each turn in `producer.thread` has a `parts` array, possibly empty. Keep displaying the existing text fields.
Indices are zero-based in the relevant project. All times are absolute
seconds through its tempo map. Note pitch is a MIDI number and velocity
is normalized. Ignore unknown part kinds.

```jsonc
{"kind":"track","track":0,"name":"Bass","color":"#54bcac","clips":[{"start":0,"end":8,"name":"Intro"}]}
{"kind":"edit","track":0,"from":0,"to":8,"summary":"Adjusted bass"}
{"kind":"chart","style":"bars"|"line","title":"Peaks","unit":"dB","labels":["A","B"],"values":[-6,-4],"before":[-7,-5]|null}
{"kind":"notes","track":0,"from":0,"to":8,"bpm":120,"notes":[{"pitch":48,"start":0,"end":0.5,"velocity":0.8}]}
{"kind":"audio","track":0|null,"from":0,"to":8}
```

Track cards include mentions and changed tracks. Each edit spans the changed
clips on that track, or the song for channel settings. Notes show up to 512
overlapping notes per region and the tempo at its start. Audio references
cover the first 60 seconds at most. Applied turns use the current arrangement
and saved edit ranges. Older history without ranges still shows mentions and
validated desktop charts.

- `{"type":"snippet","id","revision","track":0|null,"from":0,"to":8,"version":"current"}`
  returns the same negotiated audio response as `preview`. Use null for
  the mix or a track index to solo. Supply the song revision, a
  nonnegative start and a later end at most 60 seconds away. The audio
  comes from the host file. Only the most recent snippet is cached. Pairing is
  required.
- `score` accepts optional `from` and `to` seconds (default start and end of
  song). It includes whole bars intersecting that half-open interval.
- Each `song.tracks[]` also has numeric `volumeDb` and `pan`, boolean `solo`
  and `bus`, and a `notes` array on each MIDI clip using the note format above.
  At most 2,000 notes are returned in track and clip order. `song.truncated`
  is true when any notes were omitted.
