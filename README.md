# Vibe

[Vibe](https://vibedaw.org/) is a desktop music studio for Windows. Arrange MIDI and audio, write lyrics and mix locally. The native app is in private preview. Public builds will appear on [Releases](https://github.com/cristonj/Vibe-DAW/releases) when available.

![The Afterglow demo in Vibe with a sample Producer conversation](site/studio.png)

## First session

If you have a Windows preview, open Vibe and press Space to play the demo. Choose **File → New project** for a blank song. Drag in a WAV or MIDI file, edit notes in the piano roll and save your project as a `.vibe` file.

Use **File → Control sounds…** to set click volume, turn dial ticks and switch clicks off or enable them during playback. They stay out of exports and audio sent to Producer.

### Edit the music

Drag a note to change its pitch or timing. Drag the right edge to change its length. Move a ruler while the song plays to preview the destination, then release to seek.

![Chord progression and timing controls](site/piano.png)

Select a drum clip to open the step grid. Click a cell to add or remove a hit.

![Step grid with kick, snare and hi-hat patterns](site/drums.png)

Click **Notes & lyrics** to pin a line to a bar and beat. Select its time to jump back to that section.

![Timed lyrics in the notes panel](site/lyrics.png)

## Projects and sync

Press **Ctrl+Shift+O** or choose **File → Projects**. **Recent** keeps shortcuts to the last 12 local files. **Forget** removes a shortcut and leaves the file alone.

![A demo account with newer Windows songs and original web projects](site/projects.png)

1. Choose **Vibe cloud → Sign in with browser**. Match the code in Vibe with the one on `vibedaw.org`. Continue with your Google or Apple account. If the browser asks, allow the connection to Vibe on this PC. Keep the tab open while you sync.
2. Select a song to open it, or choose **Save to cloud** to upload the current song and its audio. This selects the cloud copy as your save destination. The original local file stays where it was.
3. Use **Ctrl+S** to sync edits. On a second PC, connect the same account and choose **Refresh** to see the latest saves. If someone edited that copy first, save a separate copy or use **Save as** before reopening the newer version.
4. **File → Save as** writes a local file and makes it the new save destination. Closing the browser tab stops the connection. For a shared PC, choose **Sign out** in Projects before leaving.

Vibe waits up to 10 minutes for the browser to confirm a transfer. If your browser stops responding, choose **File → Projects → Stop waiting** or use **Save as** to save locally. An upload already sent may still finish. Check the cloud copy before retrying.

Cloud saves are explicit. Keep local backups. There is no live co-editing or automatic merge. The cloud limit is about 900 KB of project metadata, with larger recordings stored separately. Older or interrupted uploads may leave audio in the account.

## Moving from the web edition

Use the same sign-in method and browser profile you used for the web studio. Keep that profile and its site data until you have verified your backups.

- **Vibe cloud** lists projects saved to your original account.
- **Old browser projects** reads the local database in the browser that opened the connection. Choose **Recover browser projects only** for songs without an account. Sign in to see songs associated with your account.
- **File → Open…** imports a portable `.vibe` file you already exported.

Older songs open as unsaved copies. Save them under a new name or choose **Save to cloud** to create a separate desktop version. The original web project stays intact. Check the instruments, timing and effects. Look in **Notes & lyrics** for missing or unreadable recordings.

For recovery help, account deletion or data requests, [contact support](mailto:jacksoncris44@gmail.com?subject=Vibe%20web%20account). Never email passwords or sign-in codes.

## Privacy and provider terms

**Project sync is optional.** When you connect, Vibe’s browser page signs you in with Firebase and shares the account label and requested project data with the Windows app over a temporary connection on this PC. Sign-in credentials stay with the browser. Vibe only uploads a song when you select cloud saving. Cloud saves include notes, lyrics and audio. They exclude Producer chats, preferences and sign-ins. Recent file paths are stored locally in `~/.vibe/recent.json`. See the [cloud terms](https://vibedaw.org/connect/terms.html) and [privacy policy](https://vibedaw.org/connect/privacy.html).

Editing, playback and rendering work offline. Producer is optional and uses the local [Codex](https://developers.openai.com/codex/cli/) or [Antigravity](https://antigravity.google/docs/cli/) client. Each client manages sign-in. Check which provider and plan you are using. Requests may use plan credits and are subject to [OpenAI's](https://openai.com/policies/terms-of-use/) or [Google's](https://antigravity.google/terms/) terms.

A request shares project details including note data, lyrics, mixer settings and recent conversation with the selected provider. Enabling specialists shares context with each chosen specialist and sends their advice to the lead. Attach mix is optional and shares up to 12 seconds of audio. Clients and providers may retain sessions. Stop cannot recall data already sent.

### Local sessions

Vibe remembers provider and model choices in `~/.vibe/producer.json`. Sign-in stays with the official clients. **Disconnect** stops reconnection for that provider. Signing out through the client can also affect other apps on that machine. Google does not report the signed-in email through ACP.

Antigravity keeps Vibe sessions under `~/.gemini/vibe-desktop`. To clear these local sessions, close Vibe, back up anything you want to keep and remove only that directory. This leaves provider-side history intact. Exported `.vibechat` files are separate, readable JSON files.

## Website

Install the portal dependencies with `npm ci` using Node 22 or newer. Run `npm run footer` after changing the pinned [Project Footer](https://github.com/cristonj/project-footer) package or the links in `scripts/footer.mjs`. Both the markup and stylesheet are checked against the shared package on every build. The published page ships no React runtime.

Run `python scripts/brand.py` after editing the logo components. Run `python -B scripts/test_portal.py` and `python -B scripts/portal.py` to stage the site in `dist-portal/`. This public build excludes local installers and source code for the native preview.

The separate project connection page uses the Firebase web client. Set the original VITE_FIREBASE_* web configuration and VITE_RECAPTCHA_SITE_KEY for the production build. Run `npm run test:sync` to check file handling, transfer and conflict protection on synthetic data.

## Credits

[Shared Icons](https://github.com/cristonj/shared-icons) · [Project Footer](https://github.com/cristonj/project-footer) · [License](LICENSE)
