# Vibe Connect protocol

Vibe Connect links a phone or another computer to a desktop running Vibe that
**hosts** a library. This document is the contract between the desktop host
(`src/studio/link/pc.rs`), the phone core (`mobile/core`) and the phone app
(`mobile/app`).

## Transport

- [iroh](https://docs.iroh.computer) endpoints, ALPN `vibe/connect/1`, with
  `presets::N0` discovery and relays. `VIBE_RELAY_URL` sets a custom relay.
- Each request opens a new connection and one bidirectional stream. The client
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
| `{"type":"list"}` | `{"items":[Item]}`, newest first |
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
create an empty shared song (30-300 BPM). Send one edit per request with
`{"type":"song.edit","id":"...","revision":"...","edit":{...}}`. Both return
`{"type":"result","song":{...}}` with the updated summary. Use its revision
for the next edit. On conflict, reload the song and reconcile changes.
Unsaved desktop changes block edits. Open songs support desktop undo.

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

### Mix preview (phone)

`{"type":"preview","id","revision"}` renders the song on the host with its
own instruments and plug-ins:

```json
{"type":"result","revision":"…","format":"wav","rate":48000,"channels":2,"audio":"<base64 16-bit PCM WAV>"}
```

The host caches the newest render for each song revision. The phone core writes
`audio` to a file and replaces it with `"path"` before passing the response
to the app.

## Producer

Producer still runs on the host, with the host's provider connection
and history. The phone works on the **shared song**. The host opens
that song in a tab when needed, without switching the visible tab if it can.

`thread` is the 16-hex-digit thread id. All requests carry the song `id`.

| Request | Response |
| --- | --- |
| `{"type":"producer.threads","id"}` | `{"connected":bool,"provider":"Codex · gpt-…"\|"","threads":[ThreadRow]}` |
| `{"type":"producer.options","id","thread":null}` | Current provider, model and effort, `models` with IDs, names and effort options, track mentions and skill tokens. Pass a thread ID for its own settings. |
| `{"type":"producer.thread","id","thread"}` | `{"thread":Thread}` |
| `{"type":"producer.send","id","thread"\|null,"text"}` | `{"thread":"<id>"}`. A null thread starts a new one. Optional `choice` contains the current `provider`, a listed `model` and a supported `effort` or null. Model changes require an idle thread. Optional `history` answers `Thread.sharing`: `"share"` or `"skip"`. |
| `{"type":"producer.stop","id","thread"}` | `{}` |

```jsonc
ThreadRow = {"thread":"…","title":"…","updatedAt":ms,"busy":bool,"pending":bool,"unread":bool,"preview":"last answer, ≤160 chars"}
Thread = {
  "thread":"…","title":"…","mode":"edit","busy":bool,"startedAt":ms|null,
  "error":null|"…","permission":"auto",
  "queue":["queued follow-up"],
  "sharing":null|{"from":"Google"|null,"to":"OpenAI"},
  "live":{"steps":["Measured the vocal"],"text":"partial answer"}|null,
  "pending":null,
  "turns":[{"question":"…","answer":"markdown","mode":"edit","workedSecs":12,
            "steps":["…"],"checks":["…"],"summary":"…"|null}]
}
```

Edits land in the shared song while Producer works. `pending` and `permission`
are fixed values that hosts through 0.8 used for edits awaiting a decision.

Phones poll `producer.thread` about once a second while `busy`, and every few
seconds otherwise. A send to a busy thread queues the message,
as the desktop composer does. The phone sends no mode. Producer decides
whether to answer, plan or edit.
When `sharing` is set, recent chat has not been approved for the provider in `to`.
Ask, then send with `history`. `from` names another provider that wrote part of
it, or is null after an import or a new sign-in. A thread reopened from this
computer with the same provider needs no answer. `"skip"` starts a conversation
without the earlier chat.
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
- The score covers the whole song at concert pitch on a 1/16 grid with
  triplets and section markers. Guitars and basses include a tab staff, and
  piano parts have two staves. Muted clips are left out.
- An empty list, an index without notes or recordings, or a song with neither
  returns an error.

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
  returns the same base64 stereo WAV response as `preview`. Use null for
  the mix or a track index to solo. Supply the shared song revision, a
  nonnegative start and a later end at most 60 seconds away. The audio
  comes from the shared file. Only the most recent snippet is cached. Pairing is
  required.
- `score` accepts optional `from` and `to` seconds (default start and end of
  song). It includes whole bars intersecting that half-open interval.
- Each `song.tracks[]` also has numeric `volumeDb` and `pan`, boolean `solo`
  and `bus`, and a `notes` array on each MIDI clip using the note format above.
  At most 2,000 notes are returned in track and clip order. `song.truncated`
  is true when any notes were omitted.
