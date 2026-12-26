# Developing Vibe

Vibe is one Rust crate built with eframe/egui. The [user guide](guide.md) covers the app itself.

## Build and verify

For local UI work, run `cargo run --locked`. When checking optimized audio or a large song during development, use `cargo run --locked --profile quick`. This profile uses incremental compilation and skips link-time optimization. Reuse the same profile across edits to keep its build cache warm. The first dev build optimizes dependencies, so allow extra time after a clean checkout. Use the release profile for distribution. It keeps ThinLTO and splits compilation across 16 codegen units.

Run `cargo test --locked --profile quick` when a test processes a lot of audio. It shares its optimized dependencies with quick runs of the app. `.cargo/config.toml` links with the bundled `rust-lld` on Windows. Linux x64 uses it by default and macOS keeps Apple's linker. Changing a profile, the linker or `RUSTFLAGS` can rebuild every dependency, so leave them alone between edits.

Use stable Rust. Windows needs MSVC build tools. macOS needs the Xcode command line tools. Linux needs a C toolchain, pkg-config and ALSA development headers. The desktop workflow lists the packages for the Ubuntu runners. Windows packaging uses Python 3.11 or newer.

```powershell
cargo run --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python -B scripts/test_package.py
```

Normal tests use scripted provider subprocesses. The ignored diagnostics in `src/provider_smoke.rs` use real signed-in clients. Only `saved_provider_sessions` sends no prompts. The others send synthetic requests and can use plan credits. Run them individually with permission. Avoid an unfiltered `--ignored` run.

To compare changes to Cue’s instructions or tools, run `cargo test --locked --profile quick live_tasks -- --ignored --nocapture` before and after. It has a real model do one everyday task and writes a report with every tool call, its time, its answer and the tokens spent, next to the finished song. `VIBE_TASK` picks the task (`new`, `samples`, `extend`, `lyrics`, `balance`, `stutter`, `remix`, `nudge`, `show` or `hear`), `VIBE_TASK_OUT` is an existing folder for the results and `VIBE_SMOKE_EXE` is a built Vibe. `VIBE_SMOKE_PROVIDER`, `VIBE_SMOKE_MODEL` and `VIBE_SMOKE_EFFORT` choose the model. Set `VIBE_TASK_DEAF=1` to stop it listening to the song. Repeat each task, because the same model can take twice as long on another try.

Everything Cue is told lives in `src/producer/cue.md`, one page sent once per conversation. It lists the form of every edit, and a failed edit answers with that same line. Keep it short: say what a tool does and what it needs, then trust the model. A test caps the page at 10,500 bytes.

To check sample downloads, run `cargo test --locked live_sample_retrieval -- --ignored --nocapture`. It fetches one catalog recording. The default test suite uses the embedded guitar and fixtures. See [sample sources and credits](samples.md).

Audio goes through WASAPI, Core Audio or ALSA. To try an ASIO driver on Windows, install the Steinberg ASIO SDK and LLVM, set `CPAL_ASIO_DIR` to the SDK folder and build with `cargo run --locked --features asio`. The downloads leave it out because the SDK has its own license.

## Repository map

| Path | Contents |
| --- | --- |
| `src/studio.rs`, `src/studio/` | App shell, toolbar, file jobs and taskbar pinning |
| `src/editor.rs`, `src/editor/` | Arrangement, piano roll, drum grid and cues |
| `src/mixer.rs`, `src/skin.rs`, `src/skin/` | Mixer, shared controls and the animated logo |
| `src/audio.rs`, `src/audio/` | Renderer, live playback and stress tests |
| `src/model.rs`, `src/files.rs`, `src/midi.rs` | Project model, `.vibe` files, audio import, WAV export and MIDI |
| `src/panel.rs`, `src/panel/`, `src/producer.rs`, `src/producer/` | Cue panel, live edits, instructions and skills |
| `src/providers.rs`, `src/providers/` | Codex App Server, Antigravity ACP and Claude Code clients, plan limits and the usage ledger |
| `src/studio/settings.rs`, `src/studio/settings/` | Settings window, one file per larger page |
| `site/` | Portal source. Netlify publishes only the allowlisted files in `dist-portal/` |
| `scripts/` | Installer definition, packaging and brand tools |
| `legal/` | Historical web policies, kept as records. They are not desktop policies |

CPAL handles audio output, Symphonia decodes imports, hound writes WAV and midly reads and writes MIDI. Playback, offline export and mix excerpts share one renderer.

## Project tabs and Cue threads

The foreground session supplies the editor and the only output device. Switching tabs moves project state, history, selection, local or cloud destination and the Cue panel into place. `src/studio/thread_browser/sidebar.rs` draws the one thread list that the panel and the column share. `src/studio/closed_threads.rs` summarizes the archives of recent projects that are not open. Every connected provider is available to every thread: accounts are checked once per window in `src/panel/settings.rs` and handed to each thread. Inactive projects keep their request channels and undo stacks. They skip editor layout and audio rendering.

Each thread owns its request and draft queues. The provider worker publishes its draft after each batch of edits, and the UI thread lands at most one batch per song per update. `src/panel/threads.rs` lands a batch as its difference from the thread’s previous draft. When the musician or another thread changed the song in between, a three-way merge combines both. All batches of one turn share an undo step and a checkpoint. `src/studio/glow.rs` lights what changed. A queued follow-up reads the updated song and checks its sharing scope again. Closing the app never authorizes a future send.

The provider worker allows 480 seconds for startup and request delivery. Once the writer flushes a Codex `turn/start` or Antigravity `session/prompt`, the request can run until it completes, fails or the user stops it. A lock on `.vibe-live` keeps cleanup from removing an active mix. The activity feed retains up to eight recent milestones and thirty two-second signal counts in memory. Repeated signals update the meter even when the current stage stays the same. The reply worker stamps completion before delivering its result so a minimized window cannot extend the duration. A turn stores optional `worked_secs` timing and up to 200 work rows (256 KiB). Old turns omit the duration. It uses provider events and recognized edits without displaying raw protocol messages or private reasoning. The deterministic `long_turns_outlive_setup_but_still_cancel_and_release_the_mix` test exercises the deadline and cleanup paths without sending a request.

The lead runs up to 40 inspection rounds on one ephemeral Codex thread or Antigravity session. Each answer is limited to 512 KiB. Each follow-up contains only new measurements, current ID bounds and optional draft audio. Malformed JSON and rejected batches get five consecutive retries. The workspace retains earlier validated batches and discards the whole failed batch. An automatic mix and timing check can add one correction turn. Specialists use a single read-only request. Run `cargo test providers::tests` and `cargo test producer::inspect` for offline coverage.

Studio settings govern draft audio and Codex web research. Search runs through the provider. Vibe denies client permission requests, omits plug-in UIDs and paths, and never accepts a model-supplied export destination. The work log consumes recognized streamed operations, assistant messages and public summary events. Hidden reasoning deltas never enter the log.

The workspace worker in `src/studio/workspace/recovery.rs` takes snapshots every two seconds, defers during recording or a drag and flushes on close. It saves changed local songs, writes recovery files and atomically replaces the manifest in `~/.vibe/workspace/`. One window owns the writer lock. File stamps protect external edits. The window and egui panel layout use `~/.vibe/ui.ron`. Test restoration and concurrent changes with `cargo test --locked workspace::recovery`.

Cloud projects keep their owner, song ID and revision through restarts. The browser proves a remembered pairing to the loopback listener using fresh challenges. The desktop stores its pairing at `~/.vibe/browser.link` with Windows DPAPI or owner-only Unix permissions. Firebase credentials remain in the browser. Test with `cargo test --locked pairing` and `npm run test:sync`.

The history writer serializes saves, loads and removals outside the UI thread in `~/.vibe/threads/`. A normalized local path or the pair of cloud user and song IDs identifies each archive. A record contains the identity so that a mismatched file is rejected. The archive limit is 16 MiB per project. The app flushes pending writes on shutdown.

Run `cargo test --locked thread` for out-of-order replies, independent cancellation, branching, live edits, queueing, restore and stale edits. The scripted channels exercise the real application logic without calling a provider. Use `cargo test --locked studio::interaction` for keyboard input and control alignment at desktop scales.

`src/producer/board.rs` holds the checklist and the question a reply can show while it works. Both are ordinary MCP tools, `plan` and `ask`. A question waits up to nine minutes, because clients give a tool ten.

Never call a `Response`, `Ui` or `Context` method inside a `ctx.input`, `data` or `memory` closure. egui holds its lock there, and asking again freezes the window. Debug builds panic after 30 seconds. Release builds wait forever.

## Package locally

```powershell
cargo build --release --locked
python scripts/package.py
```

On Windows the script writes the per-user MSI, portable executable and `SHA256SUMS.txt` to `target/dist/windows`, outside the site. The first run downloads the portable WiX tools from their official release and checks the zip against a pinned SHA-256 before extraction.

The setup window lives in `scripts/installer`, a small library the MSI carries in its `MsiEmbeddedUI` table. The same window serves installs, passive updates and uninstalls, while Windows Installer does the work. Silent installs with `/qn` never open it. Run its tests with `cargo test --manifest-path scripts/installer/Cargo.toml --target-dir target/packaging/setup`. Try changes on a copy of `Vibe.wxs` with its own name, upgrade code, component IDs, folder and registry key, so they never touch an installed Vibe.

## Example song

`examples/last-light/` contains the editable project, MIDI export and two MP3 mixes. Rebuild with `python scripts/last_light.py` using Python 3.11 or later with NumPy, SciPy and FFmpeg with libmp3lame. The helper uses Vibe’s Rust file reader, audio renderer and MIDI writer in a separate build directory. The example is distributed through the repository and excluded from the portal.

## Portal and brand

The landing page loads HTML, CSS and small scripts for the wordmark and download selection. Its content security policy blocks inline styles and scripts. The build uses Node 22 or newer and Python 3.11 or newer. Install the locked portal dependencies with `npm ci`.

Project connections use the separate Firebase browser bundle. Set the original `VITE_FIREBASE_*` web configuration and `VITE_RECAPTCHA_SITE_KEY` for production. Run `npm run test:sync` to verify transfers, conflict protection and account deletion with synthetic data. `sync/account.mjs` deletes an account in the order that the deployed Firestore and Storage rules expect: a marker in `account_deletions` first, the sign-in last.

The footer comes from the same [Project Footer](https://github.com/cristonj/project-footer) package as MusicTheory.Work, ChatRPE and Lacuna. The release tarball is pinned in `vendor/`. After upgrading it or editing the Vibe links in `scripts/footer.mjs`, run `npm run footer`. It renders the React component to static markup in `site/index.html` and copies its stylesheet to `site/project-footer.css`. Portal builds compare both files to the installed package. The browser needs no React runtime.

The hero wordmark is assembled from five SVG components in `site/brand`, one for each letter and one for the dot of the i. After editing a component, rebuild the block in `site/index.html`.

```powershell
python scripts/brand.py
```

The portal build fails if that block is out of date or a required portal asset is missing. The app's own logo is a separate texture at `src/skin/wordmark.png`. It animates on launch, on hover and with the beat during playback, and stays still if Windows animation effects are off when the app starts.

The individual logo and glow share an alpha mask on the portal. A translated color strip runs beneath each fixed mask. The dot uses separate opacity and transform animations. Run `python -B scripts/test_brand.py` after editing motion. Regenerate the native atlas and ICO using `node scripts/native-brand.mjs`.

The native control icons come from the `vibe-line` set in [Shared Icons](https://github.com/cristonj/shared-icons/tree/9b17ddae0930755e153e39b9e1205c6bcd86b15c), plus `mtw/Guitar`. Check that repository out next to this one or set `SHARED_ICONS_DIR` to its absolute path, then run `node scripts/native-icons.mjs`. It needs only Node. Look at the result at 18, 22, 27 and 36 pixels, the sizes used at 100%, 125%, 150% and 200% scaling. The generator produces both the desktop alpha sheets and the phone's vector paths in `mobile/app/src/glyphs.ts`. Run `node scripts/native-icons.mjs --check` to verify both against the drawings. Ordinary Cargo builds have no Node dependency.

After installing, use `python scripts/screenshots.py` with Pillow. It draws at 125% scaling on any display and runs the installed executable in capture mode with a fresh profile, so your own window layout never moves a crop. It uses only the demo song, a sample conversation and a fictitious project library, with provider connections disabled. The README and the guide show these pictures. The guide has the multi-song thread browser, sample activity, Settings, project library and recording controls. For manual checks set `VIBE_SCREENSHOT` to a temporary PNG path and `VIBE_CAPTURE_SCALE` to 1, 1.25, 1.5 or 2 before starting Vibe. To check the minimum window, also set `VIBE_NARROW=1`. At 125% this captures an 800 × 620 point window at 1000 × 775 pixels. Use `VIBE_MENU=file` to inspect the full menu at that size. These overrides only affect captures. Capture mode uses a fictitious input and never opens the microphone. The crops keep native pixels, are saved as WebP at quality 90, and the script checks the dimensions before writing. Then run `python scripts/social.py` for the social preview. `site/og.png` stays PNG because some link scrapers still reject WebP. Inspect them after layout changes.

The landing page shows parts of whole windows instead. `python scripts/tour.py` with NumPy and Pillow writes their demo songs, draws every window at 2.25 times its size and cuts out what each figure shows. Name one or more figures to redo only those, or pass `--exe` to use a build you have not installed. Each figure in `site/index.html` has a class in `site/style.css` that sets the part of the window to frame, in points: `--x`, `--y`, `--w` and `--h`, with another set for phones. The script publishes each part in two sizes and updates the `<img>` and `<picture>` tags, so run it after changing a frame. Look at every stop on a wide screen and on a phone after a layout change.

For a mixed-DPI check on Windows, start on a 125% display, drag the toolbar across a shared edge to a 100% display and return. Test both a wide window and the smallest one. Check that the interactive minimum changes from 1000 × 775 pixels to 800 × 620 and back. Moving a window with `SetWindowPos` alone can miss a stale minimum. Also check resizing by hand, or inspect `WM_GETMINMAXINFO` on each display.

## Audio engine

- **Device callback.** It consumes preallocated stereo blocks over a lock-free ring.
- **Worker.** It prepares the latest edit, recompiles affected tracks and reclaims old scores and samples.
- **Render thread.** It swaps changes between blocks. Windows requests Pro Audio scheduling. macOS requests a latency-critical activity during playback. On every platform the renderer adapts its lead to timer delays and clusters of device requests. An ordinary callback leaves the original latency target unchanged.
- **Background jobs.** File decoding, project saves and WAV renders run independently of the editor.
- **Input.** The CPAL callback routes selected input channels through a bounded ring. A worker encodes a 24-bit WAV. The input and output device timestamps anchor an overdub to its playhead. Check levels opens the stream without keeping a take. The capture tests feed synthetic samples into that same path.
- **Musical time.** Positions are measured in quarter notes. Bar numbers are one-based and meter markers carry both the bar number and its quarter-note position. Changing the grid leaves audio and notes in place. MIDI imports use the file’s grid only for an empty project.
- **Tempo.** The project clock integrates the tempo map for clip and note boundaries, loop points, recording offsets and exports. A live clock edit moves the playhead to the same beat and carries forward the source age of active recordings.
- **Voices.** The compiler prepares treated recordings, sampler layers and integrated pitch tables. Waveform drawing requests cached audio asynchronously. Frozen tracks read a stereo recording from beat zero and retain mixer gain, pan and routing.
- **Automation.** Mixer curves ramp between knots at intervals of up to 32 samples. Channel effects use the same curves and plug-in parameters update once per processing quantum. Bypassed lanes use manual controls.
- **Signal path.** Inserts feed phase, high-pass, EQ, gate and stereo compression before cutoff, drive, delay and ambience. Width and limiting precede the track fader. Floating-point track renders tap that signal before gain and pan. Range renders include routing and optionally the master stage. Both use 48 kHz.
- **Plug-ins.** A filesystem scan lists paths without loading code. Choosing a bundle loads its VST 3 classes in-process for inspection. Vibe stores approved module paths locally in `~/.vibe/vst3.json`. Only class IDs, names, routing, bypass flags, normalized parameter edits and the hash of a preset are saved with a song. Preset state stays in `~/.vibe/plug-in-sounds`. A plug-in's window belongs to a silent second instance on its own thread (the main thread on macOS), so painting never blocks audio. The compiler prepares racks, then the renderer processes 128-frame quanta before built-in channel effects. Missing or failed inserts silence that track in playback and stop an affected export. Select or bypass the insert to recover.
- **Compatibility.** A plain desktop project stays at format 2. Mixed meters, non-default signatures, plug-ins or automation require format 3. Both the local file reader and cloud bridge accept formats 2 and 3. Legacy web imports still use format 1.

### Plug-in integration tests

Set `VIBE_TEST_SYNTH` to a VST 3 synth and run `cargo test --locked real_synth_slides -- --ignored --nocapture` to print the pitch it plays through a slide and load its programs. `a_real_window` opens its window for a few seconds, drags its controls and checks that the moves reach the song.

Build the `gain` cdylib example from the Rust `vst3` crate and give it the standard VST 3 extension or bundle structure for the test platform. Set `VIBE_TEST_GAIN` to its absolute path, then run `cargo test --release --locked real_vst3_gain -- --ignored --nocapture`. This checks a real controller, live parameter changes, saved settings and WAV output. The optional `gate_fixture` test accepts a zero-latency instrument at `VIBE_TEST_GATE` that sends 0.5 on both channels while a note is held and silence otherwise. It verifies note timing and the release and chase of held notes on seek. Only use trusted local test modules.

### Playback scheduling

Playback starts with at least two blocks ready unless the song ends sooner. The renderer budgets 25 ms of scheduling slack plus the largest observed output request, rounded up to whole blocks and bounded by the ring capacity. At 48 kHz a 480-frame device request sets a target of seven blocks (37.3 ms). The renderer temporarily adds headroom under pressure and sheds the extra blocks as timing stabilizes. The preallocated ring can hold a quarter-second catch-up burst if a device stops calling. Ordinary adaptive lead is capped at about 125 ms unless a single device request requires more. The lead adds latency to live edits. The footer reports missed frames during playback.

Live level, pan, mute and solo changes ramp over 4 ms, and held notes blend into replacements over the same time. Changing tempo preserves the source position of recordings that are still playing. Tracks that stay audible keep their effect tails. Muted tracks skip synthesis after fading out and resume held notes at the playhead when reactivated. Dragging a ruler moves only the preview position. Releasing it makes one short crossfaded jump.

Very dense sessions can still exceed a device's real-time budget.

### Performance checks

Run each command separately on an otherwise idle machine.

```powershell
cargo test --release --locked studio_performance -- --ignored --nocapture
cargo test --release --locked live_edit_stress -- --ignored --nocapture
cargo test --release --locked silent_device_edits -- --ignored --nocapture
cargo test --release --locked listening_performance -- --ignored --nocapture
cargo test --release --locked hears_every_instrument -- --ignored --nocapture
```

| Test | What it measures |
| --- | --- |
| `studio_performance` | A demo, playback and Solo switching on 48 channels with 98,304 notes and effects, and a single 100,000-note piano roll |
| `live_edit_stress` | A 48-track score with changing notes, mix and swing, drained on a clock with variable callback sizes |
| `silent_device_edits` | Tempo changes and seeks on the default output device, with rendered samples replaced by silence |
| `listening_performance` | Writing down a five-minute recording as a line and as chords, how soon it stops when cancelled, and the interface cost while and after it listens |
| `hears_every_instrument` | The share of notes heard correctly from each built-in instrument and a synthetic voice |

### Embedded models

| Model | Trainable parameters | Used for |
| --- | ---: | --- |
| General note listener | 191,747 | Pitched recordings in the score |
| Guitar listener | 191,747 | Guitar parts, including tablature |
| Drum listener | 99,369 | Classifying attacks into nine drum sounds |
| Tab suggestions | 45,895 | Harmony, melody and groove suggestions |

The drum count excludes 788 normalization values and nine decision thresholds. The Tab file holds three networks. These small models ship with the Rust code that reads their weights. Parakeet and BS-RoFormer are external models.

`src/dsp/transcribe.bin` holds the listener's 191,747 weights as little-endian 16-bit floats. `src/dsp/transcribe/ear.rs` measures the sound in four spectra at thirds of a semitone and `src/dsp/transcribe/net.rs` runs the network. Any change to what `ear.rs` measures needs a new training run. It learned only from rendered audio whose notes are known exactly: single notes from [NSynth](https://magenta.tensorflow.org/datasets/nsynth) (CC BY 4.0) arranged into lines and chords, plus drawn sung and bowed lines, played through random rooms, amplifiers and effects. Recordings labelled by people are used only for testing. `BAR` sets how sure Vibe must be to write a note and favors leaving one out over inventing one.

Guitar parts use a second set of 191,747 weights in `src/dsp/guitar.bin`. It starts from the general listener and adds repeated strums, bends, clean EGFxSet electric guitar recordings and Groove drum backing. Guitar uses an onset threshold of 2.0. The score cache distinguishes guitar, other pitched parts and drums.

Use `scripts/export_listener.py CHECKPOINT OUTPUT` to export a new file. Exporting the original c-40k checkpoint must reproduce transcribe.bin byte for byte. For the research check, run `python scripts/real_notes.py score ROOT WORKSPACE c-40k.pt a-partial.pt --every=7 --held-out` with the local listening workspace and preprocessed GuitarSet and Vocadito recordings. The Python scorer checks pitch and onset within 50 ms. It does not measure note lengths, fingerings or page layout.

On 308 held-out GuitarSet takes (53,303 notes), the general checkpoint at 1.5 missed 13,494 notes and added 3,577. The guitar checkpoint at 2.0 missed 12,086 and added 2,937. Most of the gain came from accompaniment. Solo misses rose from 1,790 to 2,006. Keep the general listener for voice and bass.

The original general listener results count a note as right when its pitch is exact and its start is within 50 ms:

| Test, none of it used in training | Notes found | Written notes that are right |
| --- | --- | --- |
| Rendered instruments with effects | 79% | 97% |
| Real guitar solos (GuitarSet) | 87% | 87% |
| Real strummed guitar (GuitarSet) | 74% | 89% |
| Real solo singers (Vocadito) | 45% | 72% |

Two people writing down the same singers agree with each other at an F of 0.70, so part of the singing gap is in the labels.

Frame times include CPU layout and tessellation. Device latency, GPU presentation and OS scheduling require hardware testing. Each Mac runner must pass three consecutive live-edit runs. The two live tests fail if the application runs short of audio after playback starts. They cannot detect downstream driver faults or evaluate sound quality.

### Stem model

The BS-RoFormer archive is on the [`stems-1` release](https://github.com/cristonj/VibeDAW/releases/tag/stems-1), pinned by size and SHA-256 in `src/stems.rs`. Vibe downloads it and the platform engine to `~/.vibe/stems/` in the background after it opens, about 175 MB once. A split that starts sooner takes over the same download and shows its progress. An archive already in that folder is used instead. Keep `stems-1` a prerelease so that the updater never treats it as the latest Vibe. Give a new model a new tag, and never replace this asset, because installed copies check its digest.

Run `cargo test --locked hosted_model_installs -- --ignored` to check the published files. For a smoke test, build Vibe, set `VIBE_TEST_STEMS` to a folder of aligned drums.wav, bass.wav, vocals.wav and other.wav, then run `cargo test --locked a_real_mix_comes_apart -- --ignored --nocapture`. Use `VIBE_TEST_BACKEND=missing,cpu` to exercise fallback.

## Release

Complete these steps for every update before tagging. Include refreshed files in the release PR and record which build you checked.

1. Update the README, guide, installation and upgrade instructions, feature names and release notes. Check the examples against the release build.
2. Refresh the images with the commands below, using the same executable for both captures. Run them from the repository root with Pillow, NumPy and Chrome available.

   ```sh
   python scripts/screenshots.py --exe <path-to-vibe>
   python scripts/tour.py --exe <path-to-vibe>
   python scripts/social.py
   ```

3. Inspect the README and guide screenshots, every desktop and phone tour crop and the social preview. Check for clipped controls, outdated labels and private data. Adjust frames in `site/style.css` or `scripts/screenshots.py` and regenerate as needed.
4. Update titles, descriptions, image alt text, Open Graph and Twitter metadata, and any affected store listings. Check version and platform names. Run `python scripts/test_brand.py` and `python scripts/test_portal.py` after installing the portal dependencies. Keep public download links on the current release until the new assets are available.
5. After publishing, check the live site, guide links and anonymous downloads against the new version and checksums.


The [desktop workflow](../.github/workflows/desktop.yml) builds with the locked Rust dependencies on Windows x64, Apple silicon, Intel Mac, Ubuntu x64 and Ubuntu ARM64. Apple silicon tests run on macOS 26. Intel Macs running macOS 15 build and test the Intel slice and package the universal DMG by default. Each runner runs the ordinary tests and exercises the live audio path. Linux and Mac runners launch the demo and capture the interface. The Windows packaging tool extracts the installer payload with WiX and verifies its executable against the portable copy. The Mac packaging job combines both slices with lipo, ad hoc signs the app, verifies the signature and launches the app from the mounted disk image. This build has no Apple notarization. The Linux job builds a DEB and portable archive, compares their executables and launches the extracted package under Xvfb.

If packaging stalls after both Mac builds succeed, run `gh workflow run desktop.yml --ref <branch> -f mac_run=<source-run-id>` with the original desktop push run. The recovery job checks the source revision, combines the saved slices and tests the mounted image. It does not publish a release.

Run `python3 scripts/desktop.py linux` after a release build on Linux. For macOS, set `MACOSX_DEPLOYMENT_TARGET=12.0` before compiling each slice. Run `python3 scripts/desktop.py test-mac` on each Mac and `python3 scripts/desktop.py macos --arm <arm64-binary> --intel <x86_64-binary>` on the packaging Mac. Output packages go in `target/dist`.

Match the package version, tag, public guide and links in `site/index.html` and `scripts/portal.py`. Download the Windows, universal Mac and two Linux artifacts into a single folder, one subdirectory per artifact. Run `python scripts/release.py <artifact-directory> <empty-output-directory>` with Python 3.11 or later to verify the packages and generate one SHA-256 manifest. Publish the MSI, portable EXE, universal DMG, four Linux files and manifest on the GitHub release tagged at the tested source. Verify every asset anonymously before pushing the portal to main.

Netlify runs `python3 scripts/portal.py` and publishes the allowlisted files in `dist-portal`. All installer links go to versioned GitHub Releases URLs. Run `python -B scripts/test_portal.py` to check that boundary.
