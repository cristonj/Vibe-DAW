# Vibe

[Vibe](https://vibedaw.org/) is a desktop music studio for Windows. Arrange MIDI and audio, write lyrics and mix locally. The native app is in private preview. Public builds will appear on [Releases](https://github.com/cristonj/Vibe-DAW/releases) when available.

![The Afterglow demo in Vibe with a sample Producer conversation](site/studio.png)

## First session

If you have a Windows preview, open Vibe and press Space to play the demo. Choose **File → New project** for a blank song. Drag in a WAV or MIDI file, edit notes in the piano roll and save your project as a `.vibe` file.

### Edit the music

Drag a note to change its pitch or timing. Drag the right edge to change its length. Move a ruler while the song plays to preview the destination, then release to seek.

![Chord progression and timing controls](site/piano.png)

Select a drum clip to open the step grid. Click a cell to add or remove a hit.

![Step grid with kick, snare and hi-hat patterns](site/drums.png)

Click **Notes & lyrics** to pin a line to a bar and beat. Select its time to jump back to that section.

![Timed lyrics in the notes panel](site/lyrics.png)

## Moving from the web edition

The browser editor is retired. Keep your exported projects, samples and stems. In Vibe for Windows, choose **File → Open** to import an exported web project as an unsaved copy. Save it under a new name. This does not migrate cloud or browser storage, and the desktop instruments and effects can sound different. Keep your original files.

If you have projects only in browser storage, preserve the browser profile and site data. For recovery help, account deletion or data requests, [contact support](mailto:jacksoncris44@gmail.com?subject=Vibe%20web%20account). Never email passwords or API keys.

## Privacy and provider terms

Editing, playback and rendering work offline. Producer is optional and uses the local [Codex](https://developers.openai.com/codex/cli/) or [Antigravity](https://antigravity.google/docs/cli/) client. Each client manages sign-in. Check which provider and plan you are using. Requests may use plan credits and are subject to [OpenAI's](https://openai.com/policies/terms-of-use/) or [Google's](https://antigravity.google/terms/) terms.

A request shares project details including note data, lyrics, mixer settings and recent conversation with the selected provider. Enabling specialists shares context with each chosen specialist and sends their advice to the lead. Attach mix is optional and shares up to 12 seconds of audio. Clients and providers may retain sessions. Stop cannot recall data already sent.

### Local sessions

Vibe remembers provider and model choices in `~/.vibe/producer.json`. Sign-in stays with the official clients. **Disconnect** stops reconnection for that provider. Signing out through the client can also affect other apps on that machine. Google does not report the signed-in email through ACP.

Antigravity keeps Vibe sessions under `~/.gemini/vibe-desktop`. To clear these local sessions, close Vibe, back up anything you want to keep and remove only that directory. This leaves provider-side history intact. Exported `.vibechat` files are separate, readable JSON files.

## Website

Install the portal dependencies with `npm ci` using Node 22 or newer. Run `npm run footer` after changing the pinned [Project Footer](https://github.com/cristonj/project-footer) package or the links in `scripts/footer.mjs`. Both the markup and stylesheet are checked against the shared package on every build. The published page ships no React runtime.

Run `python scripts/brand.py` after editing the logo components. Run `python -B scripts/test_portal.py` and `python -B scripts/portal.py` to stage the site in `dist-portal/`. This public build excludes local installers and source code for the native preview.

## Credits

[Shared Icons](https://github.com/cristonj/shared-icons) · [Project Footer](https://github.com/cristonj/project-footer) · [License](LICENSE)
