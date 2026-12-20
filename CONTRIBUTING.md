# Contributing to Vibe

Thanks for helping make Vibe better. Bug reports, musical ideas, docs fixes and code are all welcome.

## Reporting a bug

Open an [issue](https://github.com/cristonj/Vibe-DAW/issues/new/choose) with your operating system, the Vibe version from the title bar, what you did, what you expected and what happened. A small `.vibe` file that shows the problem helps a lot. Leave out provider credentials, emails and private recordings.

## Suggesting a feature

Describe the musical problem first, then the change you have in mind. "I can't hear the bass against the kick in the chorus" leads to better designs than "add an EQ".

## Making a change

1. Read the [development guide](docs/development.md) for prerequisites and the repository map.
2. Create a branch and keep the change focused on one thing.
3. Before opening a pull request, run:

   ```sh
   cargo fmt --check
   cargo clippy --locked --all-targets -- -D warnings
   cargo test --locked
   ```

4. Add tests next to the code you changed. Interface behaviour is tested with the `Harness` in `src/studio/interaction.rs`, which drives real egui frames.
5. Describe what changed and how you checked it. Include a screenshot for visible changes.

The tests in `src/provider_smoke.rs` are ignored by default because they use a real signed-in AI plan. Run them only on purpose.

## Design principles

- **The musician decides.** Producer proposes; nothing changes the song without review unless the musician chose Auto edit.
- **Local first.** Everything except Producer requests and opt-in sync works offline.
- **Never block the audio thread or the UI.** Disk, network and providers run on background threads.
- **Files stay readable.** Add new project fields with `#[serde(default)]` so older files keep loading.
- **Color belongs to the music.** The interface accent is neutral; tracks, meters and states carry color.

## Producer prompts and skills

Producer's instructions live in `src/producer/*.md` and its skill library in `src/producer/skills.rs`. Skills describe when they help, and Producer chooses which to use, so write each one as advice a good producer would give, not a recipe. Append new skills and styles to the end of their lists: saved preferences refer to them by position. Use `live_prompt_eval` to compare behaviour before and after a change.

## License

By contributing you agree that your contributions are licensed under the [MIT License](LICENSE).
