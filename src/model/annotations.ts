import type { Annotation, Project } from './types';
import { beatToBar, beatsToSeconds } from './project';
import type { EditSelection } from './selection';
import { selectionClips } from './selection';

/** Tracks a cue applies to (empty = whole arrangement), including the legacy single `trackId`. */
export function annotationTrackIds(a: Annotation): string[] {
  return a.trackIds?.length ? a.trackIds : a.trackId ? [a.trackId] : [];
}

/** Whether a cue applies to a track: global cues apply everywhere. */
export function annotationOnTrack(a: Annotation, trackId: string): boolean {
  const ids = annotationTrackIds(a);
  return !ids.length || ids.includes(trackId);
}

/** Cues that name this track explicitly (global cues excluded). */
export function trackAnnotations(p: Project, trackId: string): Annotation[] {
  return sortedAnnotations(p).filter((a) => annotationTrackIds(a).includes(trackId));
}

/**
 * Pack cues into rows so overlapping cues never cover each other: each cue takes the
 * first row whose previous cue has ended (allowing a minimum on-screen width in beats).
 */
export function packAnnotations(list: Annotation[], minBeats = 0): { rows: number; row: Map<string, number> } {
  const ends: number[] = [];
  const row = new Map<string, number>();
  for (const a of [...list].sort((x, y) => x.start - y.start || x.id.localeCompare(y.id))) {
    const end = a.start + Math.max(a.length, minBeats);
    let r = ends.findIndex((e) => e <= a.start);
    if (r < 0) { r = ends.length; ends.push(end); } else ends[r] = end;
    row.set(a.id, r);
  }
  return { rows: ends.length, row };
}

export interface AnnotationCounts { notes: number; open: number; resolved: number; lyrics: number; producer: number }
export function countAnnotations(list: Annotation[]): AnnotationCounts {
  const c = { notes: 0, open: 0, resolved: 0, lyrics: 0, producer: 0 };
  for (const a of list) {
    if (a.kind === 'lyric') c.lyrics++; else { c.notes++; if (a.resolved) c.resolved++; else c.open++; }
    if (a.author === 'producer') c.producer++;
  }
  return c;
}

export function sortedAnnotations(p: Project): Annotation[] {
  return [...(p.annotations ?? [])].sort((a, b) => a.start - b.start || a.id.localeCompare(b.id));
}

export function annotationText(p: Project, a: Annotation, max = 4000): string {
  return `${a.id} ${a.kind} bars ${+beatToBar(p, a.start).toFixed(2)}–${+beatToBar(p, a.start + a.length).toFixed(2)}${annotationTrackIds(a).length ? ` on ${annotationTrackIds(a).join(', ')}` : ''}${a.resolved ? ' (resolved)' : ''} [${a.author}]: ${JSON.stringify(a.text.slice(0, max))}`;
}

export function selectionAnnotations(p: Project, selection: EditSelection): Annotation[] {
  const ids = new Set(selectionClips(p, selection));
  const clips = p.tracks.flatMap((t) => t.clips.filter((c) => ids.has(c.id)).map((c) => ({ start: c.start, end: c.start + c.length, trackIds: [t.id] })));
  const ranges = selection.range ? [selection.range] : clips;
  return sortedAnnotations(p).filter((a) => ranges.some((r) => a.start < r.end && a.start + a.length > r.start && (!annotationTrackIds(a).length || annotationTrackIds(a).some((id) => r.trackIds.includes(id)))));
}

/** LRC uses wall-clock timestamps derived from the project's fixed tempo. */
export function exportLyrics(p: Project): string {
  return sortedAnnotations(p).filter((a) => a.kind === 'lyric').flatMap((a) => {
    const cs = Math.round(beatsToSeconds(p, a.start) * 100);
    const stamp = `[${String(Math.floor(cs / 6000)).padStart(2, '0')}:${String(Math.floor(cs / 100) % 60).padStart(2, '0')}.${String(cs % 100).padStart(2, '0')}]`;
    return a.text.split(/\r?\n/).filter(Boolean).map((line) => stamp + line);
  }).join('\n') + '\n';
}

export function exportAnnotations(p: Project): string {
  return `${p.name} · ${p.bpm} BPM\n\n${sortedAnnotations(p).map((a) => annotationText(p, a)).join('\n\n')}\n`;
}
