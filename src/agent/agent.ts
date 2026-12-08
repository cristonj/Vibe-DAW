import { create } from 'zustand';
import { haptic } from '../native/native-haptics';
import { produce } from 'immer';
import type { Project } from '../model/types';
import { beatToBar, findClip } from '../model/project';
import { getProject, useDaw } from '../state/store';
import { useSettings, aiAvailable } from '../state/settings';
import { readThread, saveThread, storeItems, threadTitle } from './threads';
import { streamGenerate, explainError, type Content, type Part } from './llm';
import { describeProject, describeClipNotes, describeSelection } from './context';
import type { EditSelection } from '../model/selection';
import { systemPrompt, AGENT_HARNESS } from './prompts';
import { runTool, toolDeclarations, type AgentMode, type PlanStep, type ToolOutcome } from './tools';
import { diffProjects } from './diff';
import { compactHistory, CONTEXT_BUDGET, historySize, summarizeHistory, withProjectState, withTurnContext } from './history';
import { arrayBufferToBase64 } from '../engine/wav';
import { ProductionReview } from './productionReview';
import { productionSkills } from './skills';
import * as bridge from './bridge';

// The agent loop: stream a turn, run whatever tools the model calls, feed results
// back, repeat until it answers in plain text. All edits land in one undo step and
// get a reviewable change summary - Cursor's accept/reject, for music.
//
// Two drivers share one harness (Run): Gemini (API key or Vibe cloud), where Vibe owns
// the loop and history, and Vibe Bridge (Google AI plan via Antigravity), where the
// bridge owns the loop and calls Vibe's tools back.

const MAX_TURNS = 48;

export type ChatItem =
  /** Saved chats reopened from history have no checkpoint (no project snapshot). */
  | { kind: 'user'; id: string; text: string; checkpoint?: Project; focus?: string; steering?: 'queued' | 'applied' | 'cancelled'; voice?: { url: string; seconds: number } }
  | { kind: 'assistant'; id: string; text: string; thinking: string; streaming: boolean }
  | { kind: 'tool'; id: string; name: string; args: Record<string, unknown>; status: 'running' | 'done' | 'error'; summary: string; heard?: string; sampleIds?: string[]; clipIds?: string[]; parent?: string; role?: string }
  | { kind: 'plan'; id: string; steps: PlanStep[] }
  | { kind: 'changes'; id: string; lines: string[]; checkpoint?: Project; state: 'pending' | 'kept' | 'reverted' }
  | { kind: 'error'; id: string; text: string }
  /** Something the user should know that is not a failure. */
  | { kind: 'notice'; id: string; text: string };

interface AgentState {
  items: ChatItem[];
  history: Content[];
  running: boolean;
  mode: AgentMode;
  status: string;
  abort: AbortController | null;
  tokens: { input: number; output: number };
  steering: Array<{ id: string; text: string; opts: RunOptions; voiceTag?: string }>;
  context: { chars: number; compactions: number; used?: number; size?: number };
  /** The bridge conversation for this chat, keyed by its tool set. */
  bridge: { session: string; key: string } | null;
  /** The saved chat this conversation continues, once it has been saved. */
  thread: { id: string; createdAt: number } | null;
  setMode: (m: AgentMode) => void;
  clear: () => void;
  /** Reopen a saved chat of this project (the current one is saved first). */
  openThread: (id: string) => Promise<boolean>;
}

export const useAgent = create<AgentState>((set, get) => ({
  items: [],
  history: [],
  running: false,
  mode: 'agent',
  status: '',
  abort: null,
  tokens: { input: 0, output: 0 },
  steering: [],
  context: { chars: 0, compactions: 0 },
  bridge: null,
  thread: null,
  setMode: (mode) => set({ mode }),
  clear: () => {
    persistChat();
    get().abort?.abort();
    const chat = get().bridge;
    if (chat) bridge.closeBridgeSession(chat.session);
    useDaw.getState().endTransaction();
    set({ items: [], history: [], tokens: { input: 0, output: 0 }, steering: [], context: { chars: 0, compactions: 0 }, running: false, abort: null, status: '', bridge: null, thread: null });
  },
  openThread: async (id) => {
    if (get().running) return false;
    const record = await readThread(id);
    if (!record || record.meta.projectId !== getProject().id || get().running) return false;
    get().clear();
    // A fresh bridge session is primed from these items by chatRecap().
    set({ items: record.items as ChatItem[], history: record.history, tokens: record.tokens, thread: { id: record.meta.id, createdAt: record.meta.createdAt } });
    return true;
  },
}));

// ---------------------------------------------------------------- saved chats

let saveTimer: ReturnType<typeof setTimeout> | undefined;
/** Save the current chat to this project's history (immediately; see the debounce below). */
function persistChat() {
  clearTimeout(saveTimer);
  const s = useAgent.getState();
  const turns = s.items.filter((i) => i.kind === 'user').length;
  if (!turns) return;
  const now = Date.now();
  const thread = s.thread ?? { id: `t${now.toString(36)}${Math.random().toString(36).slice(2, 7)}`, createdAt: now };
  if (!s.thread) useAgent.setState({ thread });
  void saveThread({
    meta: { id: thread.id, projectId: getProject().id, title: threadTitle(s.items), createdAt: thread.createdAt, updatedAt: now, turns },
    items: storeItems(s.items),
    history: s.history,
    tokens: s.tokens,
  });
}
// Save shortly after the transcript settles: when a run ends, or after Keep / Undo all.
useAgent.subscribe((s, prev) => {
  if (s.running || (s.items === prev.items && s.history === prev.history && s.running === prev.running)) return;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(persistChat, 800);
});

let seq = 0;
const nid = () => `i${Date.now().toString(36)}${(seq++).toString(36)}`;

function push(item: ChatItem) {
  useAgent.setState((s) => ({ items: [...s.items, item] }));
}

function patch(id: string, fn: (it: ChatItem) => ChatItem) {
  useAgent.setState((s) => ({ items: s.items.map((it) => (it.id === id ? fn(it) : it)) }));
}

const remove = (id: string) => useAgent.setState((s) => ({ items: s.items.filter((x) => x.id !== id) }));
const setStatus = (status: string) => useAgent.setState({ status });

export interface RunOptions {
  /** Restrict attention to these clips (inline Ctrl+K edits). */
  focusClipIds?: string[];
  focusSelection?: EditSelection;
  /** Extra context, e.g. a reference-track breakdown. */
  attachments?: string[];
  mode?: AgentMode;
  /** A spoken message (16 kHz mono WAV) the model hears directly. */
  voice?: { wav: ArrayBuffer; seconds: number; url: string };
}

// Voice messages ride beside the history instead of inside it: history is size-budgeted
// and strips audio when compacted. Each request of the run re-attaches the clip to the
// message that carries its tag; when the run ends the tag becomes a short note.
const runVoices = new Map<string, Part>();
const VOICE_TAG = /<voice_message id="([^"]+)">[\s\S]*?<\/voice_message>/g;

function registerVoice(voice: NonNullable<RunOptions['voice']>): string {
  const id = `v${nid()}`;
  runVoices.set(id, { inlineData: { mimeType: 'audio/wav', data: arrayBufferToBase64(voice.wav) } });
  return `<voice_message id="${id}">The user spoke this message (${Math.round(voice.seconds)} s recording attached). Listen to it: it is their request, in their own words and tone. The recording is already here; it is not a sample or track, so do not search for it or audition it with tools. If they hum or sing a tune, treat it as the melody or rhythm they want.</voice_message>`;
}

// The tag id is bookkeeping only: the model never sees it, or it mistakes it for a sample
// or track id and goes looking for it with tools.
const hideVoiceIds = (p: Part): Part => (p.text && !p.thoughtSignature && p.text.includes('<voice_message id=') ? { ...p, text: p.text.replace(/<voice_message id="[^"]+">/g, '<voice_message>') } : p);

function withVoices(history: Content[]): Content[] {
  return history.map((c) => {
    const audio = c.parts.flatMap((p) => [...(p.text?.matchAll(VOICE_TAG) ?? [])].map((m) => runVoices.get(m[1])).filter((a): a is Part => !!a));
    const parts = c.parts.map(hideVoiceIds);
    return { ...c, parts: audio.length ? [...audio, ...parts] : parts };
  });
}

/** Voice clips referenced by a text, for transports that take audio beside the prompt. */
function voicesIn(text: string) {
  return [...text.matchAll(VOICE_TAG)].map((m) => runVoices.get(m[1])?.inlineData).filter((a): a is NonNullable<Part['inlineData']> => !!a).map((a) => ({ ...a, label: 'voice message' }));
}

function retireVoices(history: Content[]): Content[] {
  runVoices.clear();
  return history.map((c) => ({ ...c, parts: c.parts.map((p) => (p.text && !p.thoughtSignature && p.text.includes('<voice_message') ? { ...p, text: p.text.replace(VOICE_TAG, '<voice_message>(Earlier voice message from the user; the audio is no longer attached. Your replies above reflect what they asked.)</voice_message>') } : p)) }));
}

function focusContext(p: Project, clipIds: string[]): { text: string; label: string } {
  const parts: string[] = [];
  const names: string[] = [];
  for (const id of clipIds) {
    const f = findClip(p, id);
    if (!f) continue;
    names.push(`“${f.clip.name}” on ${f.track.name}`);
    if (f.clip.type === 'midi') parts.push(describeClipNotes(p, f.track, f.clip));
    else parts.push(`${f.clip.id} audio clip "${f.clip.name}" on ${f.track.id} "${f.track.name}", bars ${beatToBar(p, f.clip.start)}–${beatToBar(p, f.clip.start + f.clip.length)}`);
  }
  return {
    text: `<selection>\nThe user selected these clips. Apply the request to them (edit in place; keep their position unless asked) and leave the rest of the song alone unless the request clearly needs it.\n${parts.join('\n\n')}\n</selection>`,
    label: names.join(', '),
  };
}

const focusFor = (p: Project, opts: RunOptions) => opts.focusSelection ? describeSelection(p, opts.focusSelection) : opts.focusClipIds?.length ? focusContext(p, opts.focusClipIds) : null;

/** Follow-ups stay in this run and its undo transaction. */
export function steerAgent(text: string, opts: RunOptions = {}): boolean {
  const s = useAgent.getState();
  if (!s.running || s.abort?.signal.aborted || (!text.trim() && !opts.voice)) return false;
  const id = nid();
  const p = getProject();
  const focus = focusFor(p, opts);
  const voiceTag = opts.voice ? registerVoice(opts.voice) : undefined;
  const voice = opts.voice ? { url: opts.voice.url, seconds: opts.voice.seconds } : undefined;
  useAgent.setState((state) => ({
    items: [...state.items, { kind: 'user', id, text: text.trim(), checkpoint: p, focus: focus?.label, steering: 'queued', voice }],
    steering: [...state.steering, { id, text: text.trim(), opts, voiceTag }],
  }));
  return true;
}

// ---------------------------------------------------------------- the run harness

const NO_LISTENING = /\b(don'?t|do not|no|skip|without)\s+(listen(ing)?|audio (review|check)|mix review)\b/i;

/** State and services shared by both drivers for one user request. */
class Run {
  readonly abort = new AbortController();
  readonly checkpoint = getProject();
  readonly review = new ProductionReview(this.checkpoint);
  readonly tools;
  readonly canListen: boolean;
  plan: PlanStep[] = [];
  private planId: string | null = null;
  private readonly baseGoal: string;
  goal: string;
  selection?: EditSelection;
  requestedSummary?: string;
  completed = false;
  /** The user asked for no listening; never push a review on them. */
  private noListening: boolean;

  constructor(readonly mode: AgentMode, text: string, opts: RunOptions) {
    this.tools = toolDeclarations(mode);
    this.canListen = this.tools.some((tool) => tool.name === 'listen');
    this.baseGoal = text.trim() ? text : 'The user asked by voice (see the voice message in the conversation).';
    this.goal = this.baseGoal;
    this.selection = opts.focusSelection;
    this.noListening = NO_LISTENING.test(text);
  }

  active = () => useAgent.getState().abort === this.abort && getProject().id === this.checkpoint.id;
  checkActive = () => { if (!this.active() || this.abort.signal.aborted) throw new DOMException('Aborted', 'AbortError'); };
  hasSteering = () => useAgent.getState().steering.length > 0;

  /** Collect queued steering as prompt text and mark it applied. */
  takeSteering(): string[] {
    const queued = useAgent.getState().steering;
    if (!queued.length) return [];
    const texts = queued.map((q) => [
      q.text ? `Latest steering from the user: ${q.text}` : 'Latest steering from the user, by voice:',
      q.voiceTag ?? '',
      ...(q.opts.attachments ?? []),
      focusFor(getProject(), q.opts)?.text ?? '',
    ].filter(Boolean).join('\n'));
    this.goal = `${this.baseGoal}\nSteering:\n${(this.goal.slice(this.baseGoal.length) + '\n' + queued.map((q) => q.text || '(voice message)').join('\n')).slice(-8000)}`;
    for (const q of queued) if (q.opts.focusSelection) this.selection = q.opts.focusSelection;
    const ids = new Set(queued.map((q) => q.id));
    useAgent.setState((s) => ({ steering: [], items: s.items.map((i) => i.kind === 'user' && ids.has(i.id) ? { ...i, steering: 'applied' } : i) }));
    return texts;
  }

  /** Context that changes every turn. Kept out of the system prompt so the prefix caches. */
  turnContext(): string {
    const project = getProject();
    return [
      this.selection ? describeSelection(project, this.selection).text : '',
      productionSkills(this.goal, !!this.selection),
      `<checklist_state>\n${this.plan.length ? this.plan.map((s, i) => `${i + 1}. [${s.status}] ${s.title}`).join('\n') : 'No checklist yet for this run.'}\n</checklist_state>`,
      this.review.context(project, this.canListen),
    ].filter(Boolean).join('\n\n');
  }

  /** Run one tool call with its chat row, plan card and listening bookkeeping. */
  async execute(name: string, args: Record<string, unknown>, contextChars = 0): Promise<ToolOutcome> {
    this.checkActive();
    const tid = nid();
    push({ kind: 'tool', id: tid, name, args, status: 'running', summary: '' });
    setStatus(statusFor(name));
    const before = getProject();
    const out = await runTool(name, args, {
      signal: this.abort.signal, goal: this.goal, plan: this.plan, selection: this.selection, mode: this.mode, onUsage: addTokens,
      context: { chars: contextChars, budget: CONTEXT_BUDGET },
      // Delegated sub-runs show their own tool rows under this one.
      report: (child) => {
        if (!this.active()) return;
        if (child.status === 'running') push({ kind: 'tool', id: child.id, name: child.name, args: {}, status: 'running', summary: '', parent: tid, role: child.role });
        else patch(child.id, (it) => (it.kind === 'tool' ? { ...it, status: child.status, summary: child.summary, heard: child.heard, clipIds: child.clipIds } : it));
        if (child.status === 'running') setStatus(`${child.role}: ${statusFor(child.name).replace('…', '')}…`);
      },
    }, this.mode);
    this.checkActive();
    if (out.contextSummary !== undefined) this.requestedSummary = out.contextSummary;
    const failed = 'error' in out.result;
    if (name === 'listen' && !failed) this.review.record(before, args, out.result);
    patch(tid, (it) => (it.kind === 'tool' ? { ...it, status: failed ? 'error' : 'done', summary: out.summary, heard: out.heard, sampleIds: out.sampleIds, clipIds: out.clipIds } : it));
    if (out.plan && !failed) {
      this.plan = out.plan;
      if (this.planId) patch(this.planId, (it) => (it.kind === 'plan' ? { ...it, steps: out.plan! } : it));
      else { this.planId = nid(); push({ kind: 'plan', id: this.planId, steps: out.plan }); }
      // The plan card replaces the tool row.
      remove(tid);
    }
    return out;
  }

  /** Once per run: ask for a full-mix check before finishing with unreviewed audio edits. */
  completionReminder(): string | null {
    if (this.noListening || NO_LISTENING.test(this.goal)) return null;
    return this.mode === 'agent' ? this.review.completionReminder(getProject(), this.canListen) : null;
  }

  noteUnreviewed() {
    if (this.mode === 'agent' && this.canListen && this.review.needsReview(getProject())) push({ kind: 'notice', id: nid(), text: 'The last edits were not checked by ear in the full mix. Ask the Producer to listen if you want a review.' });
  }
}

/** A streaming assistant bubble; empty bubbles (tool-only turns) are dropped. */
function bubble(run: Run) {
  const id = nid();
  let pushed = false;
  const ensure = () => { if (!pushed) { pushed = true; push({ kind: 'assistant', id, text: '', thinking: '', streaming: true }); } };
  return {
    id,
    text: (d: string) => { if (!run.active()) return; ensure(); patch(id, (it) => (it.kind === 'assistant' ? { ...it, text: it.text + d } : it)); },
    thought: (d: string) => { if (!run.active()) return; ensure(); patch(id, (it) => (it.kind === 'assistant' ? { ...it, thinking: it.thinking + d } : it)); },
    close: () => {
      if (!pushed) return;
      const item = useAgent.getState().items.find((x) => x.id === id);
      if (item?.kind === 'assistant' && !item.text.trim() && !item.thinking.trim()) remove(id);
      else patch(id, (it) => (it.kind === 'assistant' ? { ...it, streaming: false } : it));
    },
    drop: () => { if (pushed) remove(id); },
  };
}

const addTokens = (input = 0, output = 0) => useAgent.setState((s) => ({ tokens: { input: s.tokens.input + input, output: s.tokens.output + output } }));

// ---------------------------------------------------------------- Gemini driver

async function geminiLoop(run: Run, userText: string) {
  let history: Content[] = [...useAgent.getState().history, { role: 'user', parts: [{ text: userText }] }];
  const system = systemPrompt(run.mode) + AGENT_HARNESS;
  const settings = useSettings.getState();
  let malformedRetried = false;
  const appendUser = (parts: Part[]) => {
    const last = history[history.length - 1];
    history = last?.role === 'user' ? [...history.slice(0, -1), { ...last, parts: [...last.parts, ...parts] }] : [...history, { role: 'user', parts }];
  };
  try {
    for (let turn = 0; turn < MAX_TURNS; turn++) {
      run.checkActive();
      const steering = run.takeSteering();
      if (steering.length) appendUser(steering.map((text) => ({ text })));
      const compacted = compactHistory(withProjectState(history, describeProject(getProject())), { force: run.requestedSummary !== undefined, summary: run.requestedSummary });
      run.requestedSummary = undefined;
      history = compacted.history;
      useAgent.setState((s) => ({ context: { chars: compacted.chars, compactions: s.context.compactions + Number(compacted.compacted) } }));
      setStatus(turn === 0 ? 'Thinking…' : 'Working…');
      const b = bubble(run);
      const res = await streamGenerate(
        { system, contents: withTurnContext(withVoices(history), run.turnContext()), tools: run.tools, thinking: settings.thinking, signal: run.abort.signal },
        { onText: b.text, onThought: b.thought },
      );
      run.checkActive();
      b.close();
      addTokens(res.usage?.input, res.usage?.output);
      if (!res.content.parts.length) {
        if (run.hasSteering()) continue;
        if (res.finishReason === 'MALFORMED_FUNCTION_CALL' && !malformedRetried) {
          // Nudge once instead of failing the whole run.
          malformedRetried = true;
          appendUser([{ text: 'Your last tool call was malformed. Call the tool again with valid JSON arguments that match its schema.' }]);
          continue;
        }
        if (res.finishReason && res.finishReason !== 'STOP') throw new Error(`The model stopped early (${res.finishReason}).`);
        break;
      }
      if (res.finishReason && res.finishReason !== 'STOP') throw new Error(`The model stopped early (${res.finishReason}). Continue to finish the work; the partial response was not treated as completion.`);
      history = [...history, res.content];
      const calls = res.content.parts.filter((p) => p.functionCall).map((p) => p.functionCall!);
      if (!calls.length) {
        if (run.hasSteering()) continue;
        const reminder = run.completionReminder();
        if (reminder) {
          // Do not leave a premature "Done" bubble above the actual review.
          b.drop();
          history = [...history, { role: 'user', parts: [{ text: reminder }] }];
          continue;
        }
        run.noteUnreviewed();
        run.completed = true;
        break;
      }

      const responses: Part[] = [];
      for (const call of calls) {
        run.checkActive();
        const respond = (response: Record<string, unknown>) => responses.push({ functionResponse: { name: call.name, response, ...(call.id ? { id: call.id } : {}) } });
        if (run.hasSteering()) { respond({ error: 'Skipped because the user supplied new steering. Re-plan before making more changes.' }); continue; }
        const out = await run.execute(call.name, call.args ?? {}, historySize(history));
        respond(out.result);
      }
      history = [...history, { role: 'user', parts: responses }];
      if (turn === MAX_TURNS - 1) push({ kind: 'error', id: nid(), text: 'Stopped after many steps. Say “continue” to keep going.' });
    }
  } catch (e) {
    // Close any dangling function calls so the next turn is valid.
    const last = history[history.length - 1];
    if (last?.role === 'model' && last.parts.some((p) => p.functionCall)) {
      const aborted = run.abort.signal.aborted;
      history = [...history, { role: 'user', parts: last.parts.filter((p) => p.functionCall).map((p) => ({ functionResponse: { name: p.functionCall!.name, response: { error: aborted ? 'Stopped by user' : 'Failed' }, ...(p.functionCall!.id ? { id: p.functionCall!.id } : {}) } })) }];
    }
    throw e;
  } finally {
    if (run.active()) {
      // Bound persisted conversation memory when this run finishes or stops.
      history = retireVoices(history);
      try { history = compactHistory(history).history; } catch { history = [{ role: 'user', parts: [{ text: `<context_summary>\n${summarizeHistory(history)}\n</context_summary>` }] }]; }
      useAgent.setState({ history });
    }
  }
}

// ---------------------------------------------------------------- Vibe Bridge driver

/** A short recap so a fresh bridge session keeps the thread of this chat. */
function chatRecap(): string {
  const lines = useAgent.getState().items.flatMap((i) => i.kind === 'user' ? [`User: ${i.text}`] : i.kind === 'assistant' && i.text ? [`You: ${i.text}`] : []);
  const text = lines.slice(-12).join('\n').slice(-4000);
  return text ? `<earlier_conversation>\n${text}\n</earlier_conversation>` : '';
}

/** Voice ids are Vibe-internal; the bridge gets the audio itself alongside the text. */
const forBridge = (text: string) => ({ text: text.replace(/<voice_message id="[^"]+">/g, '<voice_message>'), audio: voicesIn(text) });

async function bridgeLoop(run: Run, userText: string) {
  const settings = useSettings.getState();
  // agy manages its own context window, so Vibe's memory tool does not apply.
  const tools = run.tools.filter((t) => t.name !== 'manage_context');
  const key = `${run.mode}:${tools.map((t) => t.name).join(',')}`;
  let recap = '';
  /** This chat's Antigravity session, reopened when the mode changes or the bridge restarted. */
  const sessionFor = async (fresh: boolean) => {
    const current = useAgent.getState().bridge;
    if (current?.key === key && !fresh) return current.session;
    if (current) bridge.closeBridgeSession(current.session);
    recap = chatRecap();
    setStatus('Connecting to Antigravity…');
    const next = { session: await bridge.openBridgeSession({ system: systemPrompt(run.mode), tools, model: settings.agyModel, thinking: settings.thinking }), key };
    useAgent.setState({ bridge: next });
    return next.session;
  };
  let session = await sessionFor(false);
  const onAbort = () => bridge.cancelBridgeSession(session);
  run.abort.signal.addEventListener('abort', onAbort);

  // Messages sent while the model works join its turn at once (Antigravity 1.5+);
  // whatever the bridge cannot fold in waits for the next turn.
  const late: string[] = [];
  let turnOpen = false;
  let delivering = false;
  const deliver = async () => {
    if (delivering || !turnOpen || !run.hasSteering() || !bridge.useBridge.getState().steer) return;
    delivering = true;
    try {
      const texts = run.takeSteering();
      if (!(await bridge.steerBridgeSession(session, forBridge(texts.join('\n\n'))))) late.push(...texts);
    } finally {
      delivering = false;
    }
    if (run.hasSteering()) void deliver();
  };
  const unsubscribe = useAgent.subscribe((s, prev) => { if (s.steering !== prev.steering && s.steering.length) void deliver(); });

  let prompt = userText;
  let reopened = false;
  try {
    for (let turn = 0; turn < 8; turn++) {
      run.checkActive();
      setStatus('Thinking…');
      let b = bubble(run);
      const body = [recap, prompt].filter(Boolean).join('\n\n');
      const { text, audio } = forBridge(`${body}\n\n${run.turnContext()}\n\n<project_state>\n${describeProject(getProject())}\n</project_state>`);
      let done: Awaited<ReturnType<typeof bridge.promptBridge>>;
      turnOpen = true;
      try {
        done = await bridge.promptBridge(session, { text, audio, model: settings.agyModel, thinking: settings.thinking, signal: run.abort.signal }, {
          // Through the current bubble: a tool call starts a new one below its row.
          onText: (d) => b.text(d),
          onThought: (d) => b.thought(d),
          onActivity: (d) => setStatus(`${d}…`),
          onContext: (used, size) => useAgent.setState((s) => ({ context: { ...s.context, used, size } })),
          onTool: async (name, args) => {
            b.close();
            b = bubble(run);
            if (run.hasSteering() && !bridge.useBridge.getState().steer) return { error: 'Skipped because the user supplied new steering. Finish your turn now; the steering arrives next.' };
            return (await run.execute(name, args)).result;
          },
        });
      } catch (e) {
        // The bridge restarted or closed an idle chat: reopen once with a recap and retry.
        if ((e as { status?: number }).status !== 404 || reopened) throw e;
        reopened = true;
        b.drop();
        session = await sessionFor(true);
        turn--;
        continue;
      } finally {
        turnOpen = false;
      }
      recap = '';
      run.checkActive();
      b.close();
      addTokens(done.usage?.inputTokens, done.usage?.outputTokens);
      if (done.stopReason === 'cancelled') throw new DOMException('Aborted', 'AbortError');
      if (done.stopReason && !['end_turn', 'stop'].includes(done.stopReason)) throw new Error(`The model stopped early (${done.stopReason}).`);
      const steering = [...late.splice(0), ...run.takeSteering()];
      if (steering.length) { prompt = steering.join('\n\n'); continue; }
      const reminder = run.completionReminder();
      if (reminder) { prompt = reminder; continue; }
      run.noteUnreviewed();
      run.completed = true;
      break;
    }
  } finally {
    unsubscribe();
    run.abort.signal.removeEventListener('abort', onAbort);
    void bridge.refreshLimits();
  }
}

// ---------------------------------------------------------------- entry points

export async function runAgent(text: string, opts: RunOptions = {}) {
  const st = useAgent.getState();
  if (!text.trim() && !opts.voice) return;
  if (st.running) { steerAgent(text, opts); return; }
  const avail = aiAvailable();
  if (!avail.ok) {
    push({ kind: 'error', id: nid(), text: avail.reason! });
    window.dispatchEvent(new Event('vibe:open-settings'));
    return;
  }
  const run = new Run(opts.mode ?? st.mode, text, opts);
  const focus = focusFor(run.checkpoint, opts);
  push({ kind: 'user', id: nid(), text: text.trim(), checkpoint: run.checkpoint, focus: focus?.label, voice: opts.voice ? { url: opts.voice.url, seconds: opts.voice.seconds } : undefined });
  useAgent.setState({ running: true, abort: run.abort, status: opts.voice ? 'Listening…' : 'Thinking…' });
  if (run.mode === 'agent') useDaw.getState().beginTransaction(`Agent: ${(text.trim() || 'voice message').slice(0, 48)}`);
  runVoices.clear();
  const userText = [
    text.trim(),
    opts.voice ? registerVoice(opts.voice) : '',
    ...(opts.attachments ?? []),
    focus?.text ?? '',
  ].filter(Boolean).join('\n\n');

  try {
    if (useSettings.getState().connection === 'antigravity') await bridgeLoop(run, userText);
    else await geminiLoop(run, userText);
  } catch (e) {
    if (run.active()) {
      const aborted = run.abort.signal.aborted || (e as Error)?.name === 'AbortError';
      push({ kind: 'error', id: nid(), text: aborted ? 'Stopped.' : explainError(e) });
    }
  } finally {
    if (run.active()) finish(run);
  }
}

function finish(run: Run) {
  if (run.completed && !run.abort.signal.aborted) haptic('message-complete');
  runVoices.clear();
  useAgent.setState((s) => ({
    running: false,
    abort: null,
    status: '',
    steering: [],
    items: s.items.map((it) => (it.kind === 'user' && it.steering === 'queued' ? { ...it, steering: 'cancelled' } : it.kind === 'tool' && it.status === 'running' ? { ...it, status: 'error', summary: it.summary || 'Interrupted' } : it.kind === 'assistant' && it.streaming ? { ...it, streaming: false } : it)),
  }));
  if (run.mode === 'agent') {
    useDaw.getState().endTransaction();
    const diff = diffProjects(run.checkpoint, getProject());
    if (diff.lines.length) push({ kind: 'changes', id: nid(), lines: diff.lines, checkpoint: run.checkpoint, state: 'pending' });
  }
}

export function statusFor(tool: string): string {
  switch (tool) {
    case 'listen': return 'Listening to the mix…';
    case 'audition_samples': return 'Auditioning samples…';
    case 'design_sound': return 'Designing a sound…';
    case 'bounce_to_sample': return 'Bouncing audio…';
    case 'write_drums': return 'Programming drums…';
    case 'write_notes': return 'Writing notes…';
    case 'search_samples': return 'Digging through samples…';
    case 'delegate': return 'Briefing session players…';
    default: return 'Working…';
  }
}

export function stopAgent() {
  useAgent.getState().abort?.abort();
}

/** Accept: clear the "unreviewed" highlight on AI-made clips. */
export function keepChanges(itemId: string) {
  useDaw.setState((s) => {
    const next = produce(s.project, (d) => { for (const t of d.tracks) for (const c of t.clips) if (c.aiPending) delete c.aiPending; for (const a of d.annotations ?? []) delete a.aiPending; });
    // A new version, so other signed-in devices pick up the acceptance too.
    return { project: next === s.project ? next : { ...next, updatedAt: Date.now() } };
  });
  patch(itemId, (it) => (it.kind === 'changes' ? { ...it, state: 'kept' } : it));
}

/** Reject: restore the project to how it was before that agent run (undoable). */
export function revertTo(checkpoint: Project, itemId?: string) {
  stopAgent();
  // Restamp: the restored checkpoint must win over copies of the rejected run on other devices.
  useDaw.getState().replaceProject({ ...checkpoint, updatedAt: Date.now() }, { keepHistory: true, label: 'Revert agent changes' });
  if (itemId) patch(itemId, (it) => (it.kind === 'changes' ? { ...it, state: 'reverted' } : it));
}

export function keepAllPending() {
  const items = useAgent.getState().items.filter((i) => i.kind === 'changes' && i.state === 'pending');
  for (const i of items) keepChanges(i.id);
}
