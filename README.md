<h1 align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="public/brand/wordmark-animated.svg"><img src="public/brand/wordmark-animated-light.svg" alt="Vibe" height="120"></picture></h1>

<p align="center"><b>The open source, agent-native DAW.</b><br>Built to enhance human creativity, not replace it.<br><a href="https://vibedaw.org/">vibedaw.org</a></p>

<p align="center"><img src="public/screenshots/studio.webp" alt="The Vibe studio: tracks on the timeline, the Producer panel, and the mixer" width="860"></p>

Vibe is a full DAW (arrangement, piano roll, step sequencer, mixer, effects) with a producer agent built in. Ask for *"a dusty boom bap loop in F minor"* and it plans the track, picks and **listens to** sounds, writes the parts, arranges and mixes them, then bounces the song and listens back to fix what it hears. Everything it makes is ordinary DAW state: edit any of it by hand, and one undo takes back a whole run.

## Why it's different

- **It has ears.** The agent auditions samples and critiques real bounces of your song, paired with measured loudness, spectrum and stereo data.
- **No generated audio.** Every sound is a real instrument, your own sample or synthesized from parameters. The agent composes and produces; it never prints audio from a text prompt.
- **Review it like code.** New clips are outlined until you **Keep** them. Each run ends with a change summary and **Undo all**, and every message is a checkpoint.
- **Session players.** For bigger builds the Producer briefs a drummer, bassist, keys or topline player who work in parallel, or asks a critic for a second opinion.
- **Ctrl+K inline edits.** Select notes or a region, say *"add hi-hat rolls"*, and only that phrase changes.
- **Reference tracks, voice notes, lyrics.** Attach a song to match its feel, hum a melody, or plan lyrics on the timeline.

## Quick start

```bash
npm ci
npm run dev        # landing: http://localhost:5173 · studio: /studio
```

Then open **Settings → AI** and pick how the Producer thinks:

| Connection | What you need |
| --- | --- |
| **Your Gemini key** | A key from [AI Studio](https://aistudio.google.com/apikey). Free tier on Gemini 4 Hydrogen. |
| **Google AI Pro / Ultra** | Your plan's Antigravity limits through **Vibe Bridge**, a tiny local helper (below). |
| **Vibe cloud** | Self-hosters only: set `VITE_HOSTED_AI=true` to bill Gemini to your Firebase project. |

Choose the model (Gemini 4 Neon, Carbon, Hydrogen…) and thinking level from the composer.

### Use your Google AI Pro plan (Vibe Bridge)

Install [Google Antigravity](https://antigravity.google/) and sign in, then on the same computer:

```bash
curl -O https://vibedaw.org/vibe-bridge.mjs && node vibe-bridge.mjs
```

On Windows (cmd or PowerShell), run the two lines separately:

```bat
curl.exe -O https://vibedaw.org/vibe-bridge.mjs
node vibe-bridge.mjs
```

Open the studio link it prints. The bridge runs `agy acp` (the [Agent Client Protocol](https://agentclientprotocol.com)) and hands it Vibe's tools as an MCP server, so the Producer, its ears and its session players all run on your plan. Settings shows the plan's 5-hour and weekly limits, messages you send mid-run steer the turn in place, and studio sessions stay out of your Antigravity history. It listens only on `127.0.0.1`, needs a pairing token, and blocks every Antigravity tool except Vibe's own. Source: [`public/vibe-bridge.mjs`](public/vibe-bridge.mjs).

## Develop

```bash
npm test           # unit tests
npm run typecheck
npm run build
npm run screenshots && npm run promo   # refresh landing images from the live studio (dev server running)
npm run brand      # re-export logos, icons and the animated wordmark from src/brand/glyphs.ts
```

```
src/
  model/    project document, music theory, instrument/effect catalog, pure editing ops
  engine/   Tone.js graph for playback and offline bounces; instruments, effects, encoders
  agent/    model clients, agent loop, tools, prompts & skills, ears, session players, bridge client
  state/    stores: project + undo, transport, settings, persistence
  samples/  synthesized kit, sample library, audio analysis
  cloud/    Firebase auth and sync
  ui/       React studio
```

Deploying your own copy (Firebase + Netlify), donations config and rules: [docs/deployment.md](docs/deployment.md). Workflows and known gaps: [docs/studio-workflows.md](docs/studio-workflows.md).

## Credits

[Tone.js](https://tonejs.github.io) (MIT) · [Salamander Grand Piano](https://archive.org/details/SalamanderGrandPianoV3) by Alexander Holm (CC-BY 3.0) · [tonejs-instruments](https://github.com/nbrosowsky/tonejs-instruments) by Nicholaus Brosowsky (CC-BY 3.0). Drums, 808s, effects and textures are synthesized in the browser and royalty-free.

Vibe is free. If it helps you make something, a star, a pull request or a [donation](https://vibedaw.org/#support) helps back. MIT licensed.
