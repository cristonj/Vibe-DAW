# Sharing a .vibe song across versions

Save normally. Vibe chooses the oldest supported format that can represent the song. Opening a song leaves the original file alone. When sending a song to someone on an older release, keep the original and use **Save As** for any simplified copy. An audio export works when the other person only needs to listen.

| File version | When Vibe uses it |
| --- | --- |
| 1 | Import a web project as a copy. Vibe never writes this version. |
| 2 | Basic desktop projects with the default meter |
| 3 | Meter changes, plug-in inserts or automation |
| 4 | Extended editing features such as tempo maps, timed lyrics, sample instruments or audio stretching |
| 5 | Controller bindings, stored patterns, sends beyond the first two, plug-in presets, custom bend modes, note colors, custom slide timing, changed built-in instrument sounds (`tone`), named sampler recordings, automation on the master or extension metadata |
| 6 | More than 48 tracks (up to 128), more than 8 plug-in inserts per track (up to 16), more than 10 minutes of audio (up to 30 minutes at 48 kHz), or gapped frozen tracks |

Automation on the master and changed instrument sounds need Vibe 0.11.1. Older releases refuse those songs and leave the file alone. Names of sampler recordings are kept under `extensions`. Vibe 0.10.0 and newer open those songs.

Vibe 0.12.0 stores whole-rack patterns in `project.extensions` under `org.vibedaw.rack-patterns`. Each pattern has an ID, a name, a length in beats and a list of track and phrase IDs. The music stays in ordinary linked clips. Older readers that support the song's file version can play those clips, but editing a clip there may break its association with the rest of the rack.

Stem separation writes ordinary audio tracks. Opening or playing an existing split does not require the separator model.

The highest requirement wins. Removing the last feature that needs a newer reader can lower the version on the next save. Existing releases may refuse version 5 or 6. Updating the reader keeps these features intact.

## Rules for readers and writers

The file is UTF-8 JSON. The root holds `format` equal to `vibe-project`, a numeric `version`, the `project` object, optional `insert_ids` and a final `samples` array. Sample entries contain base64 audio. The on-disk writer streams that array separately to avoid copying a large song on each autosave. Versions 2–4 keep their original compact encoding. Version 5 indents project data and keeps the audio together at the end.

* Starting with version 5, include `min_reader`. This is a file reader version, independent of the application release. A future writer can specify `"version": 6, "min_reader": 5` if reader 5 can edit the core song without losing information. When new behavior affects playback, routing, edits or required data, raise the minimum. A missing or incompatible minimum on a future document stops the load.
* Use `project.extensions` for optional, opaque JSON data. Use a unique key such as `org.example.engraving` for each extension. Unknown core fields in a version 5 or compatible future document cause a load error when the reader would discard them. An extension must be safe to retain unchanged after the song is edited. The reader never executes it. Keep secrets and machine paths out of shared songs.
* Save references as stable object IDs, encoded as 16 hexadecimal digits. Array positions can change during editing and sample cleanup. Use strings for integers outside JavaScript's safe range. Preserve the distinction between omitted fields and explicit values. Require a new reader when an older default would change the sound.
* Keep `insert_ids` aligned with tracks and their insert chains. Cloud storage retains these IDs when replacing large audio entries with chunk references. The cloud transport has its own schema and a smaller metadata limit. Deploy the matching sync client before saving version 5 to the cloud.

For example, a compatible future editor can put this field inside `project`.

```json
{
  "extensions": {
    "org.example.engraving": {
      "paper": "ivory",
      "showPageNumbers": true
    }
  }
}
```

When saving a compatible newer song, Vibe recalculates the version from the data it actually writes. Extension values survive. Whitespace and the writer version can change. An old file without stable IDs gets deterministic replacements. Keep the original file bytes available during migration.

## Regression checks

Run `cargo test --locked files::` and `node --test sync/store.test.mjs`. Check exact bytes for older documents, upgrades and downgrades, edits to a future compatible song, refusal of unsupported fields, sample bytes, save digests, insert IDs, and both inline and chunked cloud audio.
