import type { MixEdit, Song, SongEdit, Track } from "./state";

export type MixPatch = Partial<
  Pick<Track, "volumeDb" | "pan" | "muted" | "solo">
>;
/** Mixer moves the computer has not confirmed, by track. The name guards
 * against another device reordering the tracks in the meantime. */
export type Pending = ReadonlyMap<number, { name: string; patch: MixPatch }>;

/** The master's place in the queue, next to the track numbers. */
export const MASTER = -1;

export function add(
  pending: Pending,
  track: number,
  name: string,
  patch: MixPatch,
): Pending {
  const old = pending.get(track);
  return new Map(pending).set(track, {
    name,
    patch: { ...(old?.name === name ? old.patch : {}), ...patch },
  });
}
/** The song as it should look now. Untouched tracks keep their identity. */
export function overlay(song: Song, pending: Pending): Song {
  if (!pending.size) return song;
  return {
    ...song,
    masterDb: pending.get(MASTER)?.patch.volumeDb ?? song.masterDb,
    tracks: song.tracks.map((t, i) => {
      const move = pending.get(i);
      return move?.name === t.name ? { ...t, ...move.patch } : t;
    }),
  };
}
/** Forget what was sent, and keep anything the person changed since. */
export function settle(
  pending: Pending,
  track: number,
  sent: MixPatch,
): Pending {
  const now = pending.get(track);
  if (!now) return pending;
  const patch = Object.fromEntries(
    Object.entries(now.patch).filter(
      ([field, value]) => sent[field as keyof MixPatch] !== value,
    ),
  ) as MixPatch;
  const next = new Map(pending);
  if (Object.keys(patch).length) next.set(track, { ...now, patch });
  else next.delete(track);
  return next;
}
/** The host sets all four values, so build them from the latest song. */
export function record(
  song: Song,
  track: number,
  move: { name: string; patch: MixPatch },
): MixEdit | { kind: "master"; volumeDb: number } | undefined {
  if (track === MASTER) {
    const volumeDb = move.patch.volumeDb ?? song.masterDb;
    return volumeDb === undefined ? undefined : { kind: "master", volumeDb };
  }
  const t = song.tracks[track];
  if (t?.name !== move.name) return;
  const { volumeDb, pan, muted, solo } = t;
  return { kind: "mix", track, volumeDb, pan, muted, solo, ...move.patch };
}

export class SongChanged extends Error {}

/** One line for every change to a song. Mixer moves gather per track, other
 * edits wait their turn, and each is built on the last confirmed revision. */
export function editQueue(host: {
  /** Throws SongChanged when the revision is no longer current. */
  send: (revision: string, edit: SongEdit) => Promise<Song>;
  open: () => Promise<Song>;
  confirmed: (song: Song) => void;
  moved: (pending: Pending) => void;
  failed: (error: unknown) => void;
  delay?: number;
}) {
  let song: Song | undefined;
  let pending: Pending = new Map();
  let line: Promise<unknown> = Promise.resolve();
  let timer: ReturnType<typeof setTimeout> | undefined;
  // Counts songs that came from somewhere else.
  let outside = 0;
  const show = (next: Pending) => host.moved((pending = next));
  function turn<T>(job: () => Promise<T>): Promise<T> {
    const result = line.then(job);
    line = result.catch(() => {});
    return result;
  }
  function accept(next: Song) {
    if (song && song.revision !== next.revision) outside++;
    song = next;
  }
  async function sendMix() {
    const before = song;
    try {
      for (const track of [...pending.keys()]) {
        for (let again = false; ; again = true) {
          const move = pending.get(track);
          if (!song || !move) break;
          const edit = record(song, track, move);
          try {
            if (!edit)
              throw new SongChanged(
                move.name +
                  " moved or was removed. Its last change was dropped.",
              );
            song = await host.send(song.revision, edit);
            show(settle(pending, track, move.patch));
            break;
          } catch (error) {
            if (edit && !again && error instanceof SongChanged) {
              accept(await host.open());
              continue;
            }
            if (!(error instanceof SongChanged)) throw error;
            show(settle(pending, track, move.patch));
            host.failed(error);
            break;
          }
        }
      }
    } catch (error) {
      // The computer can't be reached, so go back to what it last confirmed.
      show(new Map());
      host.failed(error);
    }
    // One new revision for the whole batch. Each one renders a new mix.
    if (song && song !== before) host.confirmed(song);
  }
  function flush() {
    clearTimeout(timer);
    timer = undefined;
    return pending.size ? turn(sendMix) : Promise.resolve();
  }
  return {
    turn,
    accept,
    flush,
    mix(track: number, patch: MixPatch) {
      const name = track === MASTER ? "Master" : song?.tracks[track]?.name;
      if (name === undefined) return;
      show(add(pending, track, name, patch));
      timer ??= setTimeout(() => void flush(), host.delay ?? 300);
    },
    /** Send one edit after everything before it. */
    run(edit: SongEdit): Promise<void> {
      const seen = outside;
      void flush();
      return turn(async () => {
        if (!song || seen !== outside)
          throw new SongChanged("The song changed.");
        song = await host.send(song.revision, edit);
        host.confirmed(song);
      });
    },
  };
}
