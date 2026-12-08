import { useEffect, useMemo, useRef, useState } from 'react';
import { create } from 'zustand';
import { MessageSquarePlus, Plus, Pencil, Play, Check, Download, Trash, ChevronDown, ChevronUp, X } from '../icons';
import { useDaw, useTransport } from '../../state/store';
import type { Annotation, Project, Track } from '../../model/types';
import { beatToBar, beatsPerBar, mintId } from '../../model/project';
import { annotationTrackIds, countAnnotations, exportAnnotations, exportLyrics, packAnnotations, sortedAnnotations } from '../../model/annotations';
import { seek } from '../../engine/api';
import { downloadBlob } from '../../engine/exportFormats';
import { attachChatReference } from '../chatReferences';
import { uiZoom } from '../hooks';

const MAX_CUES = 5000;
const ROW_H = 24;
const COLLAPSED_ROWS = 3;

interface Request { projectId: string; cue?: Annotation; kind: Annotation['kind']; start: number; length: number; trackIds: string[] }
const dialog = create<{ request: Request | null }>(() => ({ request: null }));
/** Timeline lane expansion and the panel's filters survive panel switches. */
const view = create<{ expanded: boolean; query: string; status: Status; kind: KindFilter; track: string; author: AuthorFilter; group: Group; selected: string[] }>(() => ({
  expanded: false, query: '', status: 'all', kind: 'all', track: '', author: 'all', group: 'time', selected: [],
}));
type Status = 'all' | 'open' | 'resolved';
type KindFilter = 'all' | 'note' | 'lyric';
type AuthorFilter = 'all' | 'user' | 'producer';
type Group = 'time' | 'track' | 'section';

/** Tracks a new cue should apply to: the tracks of a partial range selection, or the selected track. */
function defaultTracks(p: Project): string[] {
  const { selection } = useDaw.getState();
  const range = selection.range?.trackIds ?? [];
  if (range.length && range.length < p.tracks.length) return range;
  return selection.trackId && p.tracks.some((t) => t.id === selection.trackId) ? [selection.trackId] : [];
}

export function openAnnotation(kind: Annotation['kind'] = 'note', cue?: Annotation, at?: number, trackIds?: string[]) {
  const { project, selection } = useDaw.getState();
  const start = at ?? selection.range?.start ?? useTransport.getState().position;
  dialog.setState({ request: {
    projectId: project.id, cue, kind: cue?.kind ?? kind, start: cue?.start ?? start,
    length: cue?.length ?? (selection.range && at === undefined ? selection.range.end - selection.range.start : beatsPerBar(project)),
    trackIds: cue ? annotationTrackIds(cue) : trackIds ?? (kind === 'lyric' ? [] : defaultTracks(project)),
  } });
}

const trackName = (p: Project, id: string) => p.tracks.find((t) => t.id === id)?.name ?? 'Removed track';
const trackOf = (p: Project, id: string): Track | undefined => p.tracks.find((t) => t.id === id);
const bars = (p: Project, a: Annotation) => {
  const from = +beatToBar(p, a.start).toFixed(2), to = +beatToBar(p, a.start + a.length).toFixed(2);
  return to - from > 1.001 ? `Bars ${from}–${to}` : `Bar ${from}`;
};

function TrackPicker({ project, value, onChange }: { project: Project; value: string[]; onChange: (ids: string[]) => void }) {
  const toggle = (id: string) => onChange(value.includes(id) ? value.filter((x) => x !== id) : [...value, id]);
  return <div className="note-tracks" role="group" aria-label="Tracks this cue applies to">
    <button type="button" className={`note-chip ${value.length ? '' : 'on'}`} aria-pressed={!value.length} onClick={() => onChange([])}>Whole song</button>
    {project.tracks.map((t) => <button type="button" key={t.id} className={`note-chip ${value.includes(t.id) ? 'on' : ''}`} aria-pressed={value.includes(t.id)} onClick={() => toggle(t.id)} style={{ '--chip': t.color } as React.CSSProperties}><i />{t.name}</button>)}
  </div>;
}

export function AnnotationDialog() {
  const request = dialog((s) => s.request), project = useDaw((s) => s.project);
  const [text, setText] = useState(''), [kind, setKind] = useState<Annotation['kind']>('note');
  const [start, setStart] = useState(1), [length, setLength] = useState(1), [trackIds, setTrackIds] = useState<string[]>([]), [resolved, setResolved] = useState(false);
  const close = () => dialog.setState({ request: null });
  useEffect(() => {
    if (!request) return;
    setText(request.cue?.text ?? ''); setKind(request.kind);
    setStart(beatToBar(project, request.start)); setLength(request.length / beatsPerBar(project));
    setTrackIds(request.trackIds); setResolved(request.cue?.resolved ?? false);
  }, [request]); // Draft remains stable while playback or Producer state changes.
  useEffect(() => { if (request && request.projectId !== project.id) close(); }, [project.id, request]);
  if (!request || request.projectId !== project.id) return null;
  const cueExists = !request.cue || !!project.annotations?.some((a) => a.id === request.cue!.id);
  const hasRoom = !!request.cue || (project.annotations?.length ?? 0) < MAX_CUES;
  const valid = cueExists && hasRoom && text.trim().length > 0 && text.length <= 4000 && Number.isFinite(start) && start >= 1 && Number.isFinite(length) && length > 0 && (start - 1 + length) * beatsPerBar(project) <= 1e7;
  const save = () => {
    if (!valid) return;
    const tracks = trackIds.filter((id) => project.tracks.some((t) => t.id === id));
    useDaw.getState().update(request.cue ? 'Edit annotation' : 'Add annotation', (d) => {
      const value = { kind, text: text.trim(), start: (start - 1) * beatsPerBar(d), length: length * beatsPerBar(d), resolved: kind === 'note' && resolved, author: 'user' as const };
      const old = request.cue && d.annotations?.find((a) => a.id === request.cue!.id);
      const cue = old ?? ((d.annotations?.length ?? 0) < MAX_CUES ? (d.annotations ??= [])[d.annotations.push({ ...value, id: mintId(d, 'a') }) - 1] : undefined);
      if (!cue) return;
      Object.assign(cue, value); delete cue.aiPending; delete cue.trackId;
      if (tracks.length) cue.trackIds = tracks; else delete cue.trackIds;
    });
    close();
  };
  return <div className="overlay" onPointerDown={(e) => { if (e.currentTarget === e.target) close(); }}>
    <form className="modal note-modal" role="dialog" aria-modal="true" aria-label="Timed note or lyrics" onSubmit={(e) => { e.preventDefault(); save(); }} onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); close(); } if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); } }}>
      <h2>{request.cue ? 'Edit' : 'Add'} {kind === 'lyric' ? 'lyrics' : 'note'}</h2>
      <div className="seg" role="radiogroup" aria-label="Annotation kind">
        <button type="button" role="radio" aria-checked={kind === 'note'} className={kind === 'note' ? 'on' : ''} onClick={() => setKind('note')}>Production note</button>
        <button type="button" role="radio" aria-checked={kind === 'lyric'} className={kind === 'lyric' ? 'on' : ''} onClick={() => setKind('lyric')}>Lyrics</button>
      </div>
      <label className="field"><span>{kind === 'lyric' ? 'Lyrics' : 'Note'}</span><textarea autoFocus rows={5} maxLength={4000} value={text} onChange={(e) => setText(e.target.value)} aria-label="Annotation text" required /><small>{text.length}/4000 · Ctrl+Enter saves{kind === 'lyric' ? ' · One cue per lyric timing' : ''}</small></label>
      <div className="annotation-timing"><label className="field"><span>Start bar</span><input type="number" aria-label="Annotation start bar" min={1} step="any" value={start} onChange={(e) => setStart(e.target.valueAsNumber)} required /></label><label className="field"><span>Length in bars</span><input type="number" aria-label="Annotation length bars" min={0.001} step="any" value={length} onChange={(e) => setLength(e.target.valueAsNumber)} required /></label></div>
      <div className="field"><span>Applies to</span><TrackPicker project={project} value={trackIds} onChange={setTrackIds} /></div>
      {kind === 'note' && <label className="toggle"><input type="checkbox" checked={resolved} onChange={(e) => setResolved(e.target.checked)} /> Resolved</label>}
      {!cueExists && <p className="err" role="alert">This cue was removed. Close the editor and add a new cue.</p>}
      {!hasRoom && <p className="err" role="alert">This project has reached its {MAX_CUES} cue limit.</p>}
      <div className="modal-actions">{request.cue && <button type="button" className="btn danger" onClick={() => { deleteCues([request.cue!.id]); close(); }}>Delete</button>}<div className="spacer" /><button type="button" className="btn" onClick={close}>Cancel</button><button className="btn primary" disabled={!valid}>Save</button></div>
    </form>
  </div>;
}

function deleteCues(ids: string[]) {
  const gone = new Set(ids);
  useDaw.getState().update(ids.length > 1 ? `Delete ${ids.length} notes` : 'Delete annotation', (d) => { d.annotations = d.annotations?.filter((a) => !gone.has(a.id)); });
  view.setState((s) => ({ selected: s.selected.filter((id) => !gone.has(id)) }));
}

function setResolved(ids: string[], resolved: boolean) {
  const set = new Set(ids);
  useDaw.getState().update(resolved ? 'Resolve notes' : 'Reopen notes', (d) => {
    for (const a of d.annotations ?? []) if (set.has(a.id) && a.kind === 'note') { a.resolved = resolved; delete a.aiPending; }
  });
}

/** Play from a cue and select its span on its tracks so the next edit lands there. */
function jumpTo(p: Project, a: Annotation) {
  seek(a.start);
  const tracks = annotationTrackIds(a).filter((id) => p.tracks.some((t) => t.id === id));
  useDaw.getState().select({ clipIds: [], range: { start: a.start, end: a.start + a.length, trackIds: tracks.length ? tracks : p.tracks.map((t) => t.id) } });
}

function snapBeat(p: Project, beat: number) {
  const snap = useDaw.getState().snap;
  const grid = snap === 0 ? beatsPerBar(p) : snap > 0 ? snap : 0.25;
  return Math.max(0, Math.round(beat / grid) * grid);
}

/** A timeline cue: click to edit, drag sideways to move it along the song. */
function Cue({ project, a, zoom, top }: { project: Project; a: Annotation; zoom: number; top: number }) {
  const [dx, setDx] = useState(0);
  const drag = useRef<{ x: number; moved: boolean } | null>(null);
  const tracks = annotationTrackIds(a);
  const colors = tracks.map((id) => trackOf(project, id)?.color).filter(Boolean).slice(0, 4) as string[];
  return <button
    data-chat-ref={`annotation:${a.id}`}
    className={`annotation-cue ${a.kind} ${a.aiPending ? 'pending' : ''} ${a.resolved ? 'resolved' : ''} ${dx ? 'dragging' : ''}`}
    style={{ left: a.start * zoom + dx, width: Math.max(22, a.length * zoom - 2), top }}
    onPointerDown={(e) => { if (e.button !== 0) return; drag.current = { x: e.clientX, moved: false }; e.currentTarget.setPointerCapture(e.pointerId); }}
    onPointerMove={(e) => { const d = drag.current; if (!d) return; const off = e.clientX - d.x; if (Math.abs(off) > 4) d.moved = true; if (d.moved) setDx(off); }}
    onPointerUp={(e) => {
      const d = drag.current; drag.current = null; setDx(0);
      if (!d?.moved) { openAnnotation(a.kind, a); return; }
      const start = snapBeat(project, a.start + (e.clientX - d.x) / uiZoom() / zoom);
      if (start !== a.start) useDaw.getState().update('Move annotation', (p) => { const n = p.annotations?.find((x) => x.id === a.id); if (n) n.start = start; });
    }}
    onPointerCancel={() => { drag.current = null; setDx(0); }}
    onKeyDown={(e) => { if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); deleteCues([a.id]); } }}
    title={`${a.kind === 'lyric' ? 'Lyrics' : 'Note'} · ${bars(project, a)}${tracks.length ? ` · ${tracks.map((id) => trackName(project, id)).join(', ')}` : ''}\n${a.text}\n\nClick to edit · drag to move`}
    aria-label={`Edit ${a.kind}: ${a.text.slice(0, 80)}`}
  >
    {colors.length > 0 && <span className="cue-tracks" aria-hidden="true">{colors.map((c, i) => <i key={i} style={{ background: c }} />)}</span>}
    {a.kind === 'lyric' ? '♫ ' : a.resolved ? '✓ ' : '✎ '}{a.text}
  </button>;
}

export function AnnotationLane({ project, zoom, width }: { project: Project; zoom: number; width: number }) {
  const expanded = view((s) => s.expanded);
  const { notes, lyrics, noteRows, lyricRows, counts } = useMemo(() => {
    const all = sortedAnnotations(project);
    const minBeats = 60 / Math.max(zoom, 1); // keep labels from colliding when zoomed out
    const notes = packAnnotations(all.filter((a) => a.kind === 'note'), minBeats);
    const lyrics = packAnnotations(all.filter((a) => a.kind === 'lyric'), minBeats);
    return { notes: all.filter((a) => a.kind === 'note'), lyrics: all.filter((a) => a.kind === 'lyric'), noteRows: notes, lyricRows: lyrics, counts: countAnnotations(all) };
  }, [project.annotations, zoom]);
  const limit = expanded ? Infinity : COLLAPSED_ROWS;
  const shownNoteRows = Math.min(noteRows.rows, limit), shownLyricRows = Math.min(lyricRows.rows, limit);
  const rows = Math.max(1, shownNoteRows) + (lyricRows.rows ? shownLyricRows : 0);
  const hidden = [...notes.filter((a) => noteRows.row.get(a.id)! >= limit), ...lyrics.filter((a) => lyricRows.row.get(a.id)! >= limit)].length;
  const canExpand = noteRows.rows > COLLAPSED_ROWS || lyricRows.rows > COLLAPSED_ROWS;
  const lyricTop = Math.max(1, shownNoteRows) * ROW_H;
  return <div className="annotation-row" style={{ height: Math.max(59, rows * ROW_H + 10) }}>
    <div className="annotation-head">
      <button onClick={() => useDaw.getState().setBottom('notes')} title="Open all production notes and lyrics">Notes &amp; lyrics{counts.open ? <span className="note-count" title={`${counts.open} open notes`}>{counts.open}</span> : null}</button>
      <div>
        <button className="btn icon" onClick={() => openAnnotation()} aria-label="Add production note" title="Add a note at the playhead or selection"><Plus size={13} /></button>
        <button className="btn" onClick={() => openAnnotation('lyric')} aria-label="Add lyrics" title="Add lyrics">Aa</button>
        {canExpand && <button className={`btn ${hidden ? '' : 'icon'}`} onClick={() => view.setState({ expanded: !expanded })} aria-label={expanded ? 'Collapse notes lane' : 'Show every notes row'} title={expanded ? 'Collapse' : `Show all rows${hidden ? ` (${hidden} hidden)` : ''}`}>{expanded ? <ChevronUp size={13} /> : <><ChevronDown size={13} />{hidden ? ` +${hidden}` : ''}</>}</button>}
      </div>
    </div>
    <div className="annotation-lane" style={{ width }} onDoubleClick={(e) => {
      if (e.target !== e.currentTarget) return;
      const rect = e.currentTarget.getBoundingClientRect();
      const lyric = lyricRows.rows > 0 && (e.clientY - rect.top) / uiZoom() >= lyricTop;
      openAnnotation(lyric ? 'lyric' : 'note', undefined, snapBeat(project, (e.clientX - rect.left) / uiZoom() / zoom));
    }}>
      {notes.map((a) => { const r = noteRows.row.get(a.id)!; return r < limit && <Cue key={a.id} project={project} a={a} zoom={zoom} top={4 + r * ROW_H} />; })}
      {lyrics.map((a) => { const r = lyricRows.row.get(a.id)!; return r < limit && <Cue key={a.id} project={project} a={a} zoom={zoom} top={4 + lyricTop + r * ROW_H} />; })}
    </div>
  </div>;
}

/** Flags at the top of a track lane for notes that name this track. */
export function TrackNoteMarkers({ project, track, zoom }: { project: Project; track: Track; zoom: number }) {
  const notes = useMemo(() => sortedAnnotations(project).filter((a) => a.kind === 'note' && annotationTrackIds(a).includes(track.id)), [project.annotations, track.id]);
  if (!notes.length) return null;
  return <>{notes.map((a) => <button
    key={a.id}
    className={`track-note ${a.resolved ? 'resolved' : ''} ${a.aiPending ? 'pending' : ''}`}
    style={{ left: a.start * zoom, width: Math.max(14, a.length * zoom - 2) }}
    onPointerDown={(e) => e.stopPropagation()}
    onClick={(e) => { e.stopPropagation(); openAnnotation('note', a); }}
    title={`Note · ${bars(project, a)}\n${a.text}`}
    aria-label={`Note on ${track.name}: ${a.text.slice(0, 80)}`}
  ><span>{a.resolved ? '✓' : '✎'} {a.text}</span></button>)}</>;
}

function QuickAdd({ project }: { project: Project }) {
  const [text, setText] = useState(''), [kind, setKind] = useState<Annotation['kind']>('note'), [tracks, setTracks] = useState<string[] | null>(null);
  const position = useTransport((s) => Math.floor(s.position)); // whole beats: enough to label, cheap to render
  const selection = useDaw((s) => s.selection);
  const target = tracks ?? (kind === 'lyric' ? [] : defaultTracks(project));
  const at = selection.range?.start ?? position;
  const length = selection.range ? selection.range.end - selection.range.start : beatsPerBar(project);
  const add = () => {
    const value = text.trim();
    if (!value || value.length > 4000 || (project.annotations?.length ?? 0) >= MAX_CUES) return;
    useDaw.getState().update(kind === 'lyric' ? 'Add lyrics' : 'Add annotation', (d) => {
      const cue: Annotation = { id: mintId(d, 'a'), kind, text: value, start: at, length, author: 'user' };
      const valid = target.filter((id) => d.tracks.some((t) => t.id === id));
      if (valid.length) cue.trackIds = valid;
      (d.annotations ??= []).push(cue);
    });
    setText('');
  };
  return <form className="note-quick" onSubmit={(e) => { e.preventDefault(); add(); }}>
    <div className="seg small" role="radiogroup" aria-label="New cue kind">
      <button type="button" role="radio" aria-checked={kind === 'note'} className={kind === 'note' ? 'on' : ''} onClick={() => setKind('note')}>Note</button>
      <button type="button" role="radio" aria-checked={kind === 'lyric'} className={kind === 'lyric' ? 'on' : ''} onClick={() => setKind('lyric')}>Lyric</button>
    </div>
    <input value={text} onChange={(e) => setText(e.target.value)} maxLength={4000} aria-label="New note text" placeholder={`${kind === 'lyric' ? 'Lyric line' : 'Note'} at bar ${+beatToBar(project, at).toFixed(2)}${target.length ? ` on ${target.map((id) => trackName(project, id)).join(', ')}` : ' (whole song)'} — Enter to add`} />
    <select aria-label="New cue tracks" value={tracks === null ? '__auto' : tracks.length ? tracks[0] : ''} onChange={(e) => setTracks(e.target.value === '__auto' ? null : e.target.value ? [e.target.value] : [])}>
      <option value="__auto">Selected tracks</option><option value="">Whole song</option>
      {project.tracks.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
    </select>
    <button className="btn primary" disabled={!text.trim()}><Plus size={13} /> Add</button>
    <button type="button" className="btn" onClick={() => openAnnotation(kind, undefined, undefined, target)} title="Open the full editor: length and several tracks">More…</button>
  </form>;
}

const GROUP_LIMIT = 200;

export function AnnotationsPanel() {
  const project = useDaw((s) => s.project);
  const { query, status, kind, track, author, group, selected } = view();
  const set = (patch: Partial<ReturnType<typeof view.getState>>) => view.setState(patch);
  const all = useMemo(() => sortedAnnotations(project), [project.annotations]);
  const counts = useMemo(() => countAnnotations(all), [all]);
  const q = query.trim().toLowerCase();
  const list = all.filter((a) =>
    (kind === 'all' || a.kind === kind)
    && (status === 'all' || (a.kind === 'note' && (status === 'open' ? !a.resolved : !!a.resolved)))
    && (author === 'all' || a.author === author)
    && (!track || (track === '__song' ? !annotationTrackIds(a).length : annotationTrackIds(a).includes(track)))
    && (!q || a.text.toLowerCase().includes(q) || annotationTrackIds(a).some((id) => trackName(project, id).toLowerCase().includes(q))));
  const groups = useMemo(() => {
    if (group === 'time') return [{ key: 'all', title: '', items: list }];
    const map = new Map<string, { key: string; title: string; color?: string; items: Annotation[] }>();
    const add = (key: string, title: string, a: Annotation, color?: string) => { const g = map.get(key) ?? { key, title, color, items: [] }; g.items.push(a); map.set(key, g); };
    for (const a of list) {
      if (group === 'track') {
        const ids = annotationTrackIds(a);
        if (!ids.length) add('__song', 'Whole song', a);
        for (const id of ids) add(id, trackName(project, id), a, trackOf(project, id)?.color);
      } else {
        const s = project.sections.find((x) => a.start >= x.start && a.start < x.start + x.length);
        add(s?.id ?? '__none', s ? `${s.name} · bar ${+beatToBar(project, s.start).toFixed(0)}` : 'Outside sections', a);
      }
    }
    const order = group === 'track' ? ['__song', ...project.tracks.map((t) => t.id)] : [...project.sections.map((s) => s.id), '__none'];
    return [...map.values()].sort((x, y) => (order.indexOf(x.key) + 1 || 1e9) - (order.indexOf(y.key) + 1 || 1e9));
  }, [list, group, project.tracks, project.sections]);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const picked = new Set(selected);
  const visibleIds = list.map((a) => a.id);
  const allPicked = visibleIds.length > 0 && visibleIds.every((id) => picked.has(id));
  const toggle = (id: string) => set({ selected: picked.has(id) ? selected.filter((x) => x !== id) : [...selected, id] });
  const pickedNotes = all.filter((a) => picked.has(a.id));
  const download = (lyrics: boolean) => downloadBlob(new Blob([lyrics ? exportLyrics(project) : exportAnnotations(project)], { type: 'text/plain;charset=utf-8' }), `${project.name.replace(/[^\w -]/g, '') || 'song'}${lyrics ? '.lrc' : '-notes.txt'}`);
  const filtered = !!(q || status !== 'all' || kind !== 'all' || track || author !== 'all');

  return <div className="annotations-panel">
    <QuickAdd project={project} />
    <div className="annotation-tools">
      <input type="search" aria-label="Search annotations" placeholder="Search text or track" value={query} onChange={(e) => set({ query: e.target.value })} />
      <select aria-label="Note status" value={status} onChange={(e) => set({ status: e.target.value as Status })}><option value="all">Any status</option><option value="open">Open ({counts.open})</option><option value="resolved">Resolved ({counts.resolved})</option></select>
      <select aria-label="Cue kind" value={kind} onChange={(e) => set({ kind: e.target.value as KindFilter })}><option value="all">Notes &amp; lyrics</option><option value="note">Notes ({counts.notes})</option><option value="lyric">Lyrics ({counts.lyrics})</option></select>
      <select aria-label="Track filter" value={track} onChange={(e) => set({ track: e.target.value })}><option value="">Any track</option><option value="__song">Whole song only</option>{project.tracks.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}</select>
      <select aria-label="Author filter" value={author} onChange={(e) => set({ author: e.target.value as AuthorFilter })}><option value="all">Anyone</option><option value="user">You</option><option value="producer">Producer ({counts.producer})</option></select>
      <select aria-label="Group notes" value={group} onChange={(e) => set({ group: e.target.value as Group })}><option value="time">In song order</option><option value="track">By track</option><option value="section">By section</option></select>
      {filtered && <button className="btn" onClick={() => set({ query: '', status: 'all', kind: 'all', track: '', author: 'all' })}><X size={12} /> Clear filters</button>}
      <div className="spacer" />
      <button className="btn" onClick={() => download(true)} disabled={!counts.lyrics} title="Download timed lyrics"><Download size={12} /> .lrc</button>
      <button className="btn" onClick={() => download(false)} disabled={!all.length} title="Download every note as text"><Download size={12} /> .txt</button>
    </div>
    <div className="note-summary">
      <label className="toggle"><input type="checkbox" checked={allPicked} disabled={!visibleIds.length} onChange={() => set({ selected: allPicked ? selected.filter((id) => !visibleIds.includes(id)) : [...new Set([...selected, ...visibleIds])] })} aria-label="Select every shown cue" /></label>
      {selected.length ? <>
        <b>{selected.length} selected</b>
        <button className="btn" onClick={() => setResolved(selected, true)} disabled={!pickedNotes.some((a) => a.kind === 'note' && !a.resolved)}><Check size={12} /> Resolve</button>
        <button className="btn" onClick={() => setResolved(selected, false)} disabled={!pickedNotes.some((a) => a.resolved)}>Reopen</button>
        <button className="btn" onClick={() => { for (const id of selected.slice(0, 12)) attachChatReference(`annotation:${id}`); }} title="Attach up to 12 cues to the Producer chat"><MessageSquarePlus size={13} /> Add to chat</button>
        <button className="btn danger" onClick={() => deleteCues(selected)}><Trash size={12} /> Delete</button>
        <button className="btn" onClick={() => set({ selected: [] })}>Done</button>
      </> : <span>{list.length === all.length ? `${all.length} cues` : `${list.length} of ${all.length} cues`} · {counts.open} open · {counts.resolved} resolved · {counts.lyrics} lyrics</span>}
    </div>
    <div className="annotation-list">
      {groups.map((g) => {
        const shut = collapsed.has(g.key);
        return <section key={g.key} className="note-group">
          {g.title && <button className="note-group-head" aria-expanded={!shut} onClick={() => setCollapsed((c) => { const n = new Set(c); if (n.has(g.key)) n.delete(g.key); else n.add(g.key); return n; })}>
            {shut ? <ChevronDown size={12} /> : <ChevronUp size={12} />}{g.color && <i style={{ background: g.color }} />}<b>{g.title}</b><span>{g.items.length}</span>
          </button>}
          {!shut && g.items.slice(0, GROUP_LIMIT).map((a) => <NoteItem key={`${g.key}:${a.id}`} project={project} a={a} picked={picked.has(a.id)} onPick={() => toggle(a.id)} />)}
          {!shut && g.items.length > GROUP_LIMIT && <p className="sub">{g.items.length - GROUP_LIMIT} more — narrow the search or filters to see them.</p>}
        </section>;
      })}
      {!list.length && <p className="sub">{all.length ? 'No cues match these filters.' : 'Add mix feedback, arrangement reminders or timed lyrics. Select a range or a track first to place a cue there, or type above and press Enter.'}</p>}
    </div>
  </div>;
}

function NoteItem({ project, a, picked, onPick }: { project: Project; a: Annotation; picked: boolean; onPick: () => void }) {
  const tracks = annotationTrackIds(a);
  return <article className={`annotation-item ${a.kind} ${a.resolved ? 'resolved' : ''} ${picked ? 'picked' : ''}`} data-chat-ref={`annotation:${a.id}`}>
    <input type="checkbox" checked={picked} onChange={onPick} aria-label={`Select ${a.kind}: ${a.text.slice(0, 40)}`} />
    <div className="note-body">
      <div className="annotation-meta">
        <button className="btn" onClick={() => jumpTo(project, a)} title="Play from here and select this span"><Play size={11} /> {bars(project, a)}</button>
        <span className={`note-kind ${a.kind}`}>{a.kind === 'lyric' ? 'Lyrics' : a.resolved ? 'Resolved' : 'Open'}</span>
        <span>{a.author === 'producer' ? 'Producer' : 'You'}</span>
        {tracks.length ? tracks.map((id) => <span key={id} className="note-chip on static" style={{ '--chip': trackOf(project, id)?.color ?? 'var(--faint)' } as React.CSSProperties}><i />{trackName(project, id)}</span>) : <span className="note-chip static">Whole song</span>}
      </div>
      <button className="annotation-text" onClick={() => openAnnotation(a.kind, a)} title="Edit">{a.text}</button>
    </div>
    <div className="annotation-actions">
      {a.kind === 'note' && <button className="btn icon" onClick={() => setResolved([a.id], !a.resolved)} title={a.resolved ? 'Reopen' : 'Resolve'} aria-label={a.resolved ? 'Reopen note' : 'Resolve note'}><Check size={13} /></button>}
      <button className="btn icon" onClick={() => attachChatReference(`annotation:${a.id}`)} title="Add to chat" aria-label="Add to chat"><MessageSquarePlus size={13} /></button>
      <button className="btn icon" onClick={() => openAnnotation(a.kind, a)} title="Edit" aria-label="Edit cue"><Pencil size={12} /></button>
      <button className="btn icon" onClick={() => deleteCues([a.id])} title="Delete" aria-label="Delete cue"><Trash size={12} /></button>
    </div>
  </article>;
}
