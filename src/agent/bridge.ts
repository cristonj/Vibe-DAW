import { create } from 'zustand';
import { useSettings, type ModelInfo, type Thinking } from '../state/settings';
import type { ToolDeclaration } from './llm';

// Client for Vibe Bridge (public/vibe-bridge.mjs): a small local program that runs
// Google's Antigravity CLI so the Producer can use the person's Google AI Pro/Ultra plan.
// The bridge owns the model loop; Vibe's tools are called back over a streamed response.

export interface BridgeAudio { mimeType: string; data: string; label?: string }
export interface BridgeUsage { inputTokens?: number; outputTokens?: number; thoughtTokens?: number; cachedReadTokens?: number }

type BridgeEvent =
  | { t: 'text' | 'thought' | 'activity'; d: string }
  | { t: 'tool'; id: string; name: string; args: Record<string, unknown> }
  | { t: 'context'; used: number; size: number }
  | { t: 'done'; stopReason?: string; usage?: BridgeUsage }
  | { t: 'error'; error?: string; message?: string };

// PowerShell aliases `curl` to Invoke-WebRequest, so Windows names curl.exe (built in since Windows 10).
// Two lines because cmd.exe has no `;` and Windows PowerShell 5.1 has no `&&`; pasted, both run in turn.
const windows = typeof navigator !== 'undefined' && /Windows/i.test(navigator.userAgent);
export const BRIDGE_COMMAND = windows
  ? 'curl.exe -O https://vibedaw.org/vibe-bridge.mjs\nnode vibe-bridge.mjs'
  : 'curl -O https://vibedaw.org/vibe-bridge.mjs && node vibe-bridge.mjs';

function pairing(): { base: string; token: string } {
  const [port, token] = useSettings.getState().bridge.split(':');
  if (!port || !token) throw new Error('Vibe Bridge is not paired. Open Settings → AI.');
  return { base: `http://127.0.0.1:${port}`, token };
}

async function call<T>(path: string, init: RequestInit = {}): Promise<T> {
  const { base, token } = pairing();
  let res: Response;
  try {
    res = await fetch(base + path, { ...init, headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json', ...init.headers } });
  } catch (e) {
    if ((e as Error).name === 'AbortError') throw e;
    throw new Error('Vibe Bridge is not running. Start it on this computer, then try again.');
  }
  if (!res.ok) {
    const body = await res.json().catch(() => ({})) as { error?: string };
    throw Object.assign(new Error(body.error ?? `Vibe Bridge error ${res.status}`), { status: res.status });
  }
  return res.json() as Promise<T>;
}

const level = (t?: Thinking) => t?.toLowerCase();
const fromLevel = (l: string) => l.toUpperCase() as Thinking;

// ---------------------------------------------------------------- status

/** One of the plan's rolling limits, as `agy usage` reports it. */
export interface PlanLimit { group: string; window: string; remaining: number; resetsAt: string | null; disabled?: boolean }

interface BridgeState {
  state: 'unpaired' | 'checking' | 'ready' | 'offline' | 'error';
  tier: string | null;
  models: ModelInfo[];
  /** The bridge can fold a message into a running turn (Antigravity 1.5+). */
  steer: boolean;
  limits: PlanLimit[];
  limitsNote: string;
  error: string;
}

export const useBridge = create<BridgeState>(() => ({ state: 'unpaired', tier: null, models: [], steer: false, limits: [], limitsNote: '', error: '' }));

/** Read the plan's limits; failures only leave a note. */
export async function refreshLimits(): Promise<void> {
  try {
    const u = await call<{ limits?: PlanLimit[]; note?: string }>('/v1/usage');
    useBridge.setState({ limits: u.limits ?? [], limitsNote: u.note ?? '' });
  } catch {
    // Bridges before 1.1 have no usage route.
    useBridge.setState({ limits: [], limitsNote: '' });
  }
}

let checking: Promise<void> | null = null;
export function refreshBridge(): Promise<void> {
  if (!useSettings.getState().bridge) { useBridge.setState({ state: 'unpaired', error: '' }); return Promise.resolve(); }
  checking ??= (async () => {
    useBridge.setState({ state: 'checking', error: '' });
    try {
      const s = await call<{ tier: string | null; steer?: boolean; models: Array<{ id: string; name: string; levels: string[] }> }>('/v1/status');
      useBridge.setState({
        state: 'ready',
        tier: s.tier,
        steer: !!s.steer,
        models: s.models.map((m) => ({ id: m.id, name: m.name, blurb: m.id.includes('orchestrator') ? 'Antigravity orchestrator' : '', levels: m.levels.map(fromLevel) })),
      });
      void refreshLimits();
    } catch (e) {
      const offline = /not running/.test((e as Error).message);
      useBridge.setState({ state: offline ? 'offline' : 'error', error: (e as Error).message });
    } finally {
      checking = null;
    }
  })();
  return checking;
}

// ---------------------------------------------------------------- sessions

export async function openBridgeSession(opts: { system: string; tools: ToolDeclaration[]; model: string; thinking?: Thinking }): Promise<string> {
  const { session } = await call<{ session: string }>('/v1/sessions', { method: 'POST', body: JSON.stringify({ system: opts.system, tools: opts.tools, model: opts.model, thought: level(opts.thinking) }) });
  return session;
}

export function closeBridgeSession(id: string) {
  void call(`/v1/sessions/${id}`, { method: 'DELETE' }).catch(() => {});
}

export function cancelBridgeSession(id: string) {
  void call(`/v1/sessions/${id}/cancel`, { method: 'POST' }).catch(() => {});
}

/** Fold a message into the running turn. False when it must wait for the next turn. */
export async function steerBridgeSession(id: string, req: { text: string; audio?: BridgeAudio[] }): Promise<boolean> {
  if (!useBridge.getState().steer) return false;
  try {
    await call(`/v1/sessions/${id}/steer`, { method: 'POST', body: JSON.stringify(req) });
    return true;
  } catch {
    return false;
  }
}

export interface BridgeHandlers {
  onText?: (d: string) => void;
  onThought?: (d: string) => void;
  onActivity?: (d: string) => void;
  onContext?: (used: number, size: number) => void;
  /** Run a Vibe tool; the returned object goes back to the model. */
  onTool: (name: string, args: Record<string, unknown>) => Promise<Record<string, unknown>>;
}

/** Send one prompt to a session and stream it until the model finishes its turn. */
export async function promptBridge(session: string, req: { text: string; audio?: BridgeAudio[]; model: string; thinking?: Thinking; signal?: AbortSignal }, h: BridgeHandlers): Promise<{ stopReason?: string; usage?: BridgeUsage }> {
  const { base, token } = pairing();
  let res: Response;
  try {
    res = await fetch(`${base}/v1/sessions/${session}/prompt`, {
      method: 'POST',
      headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
      body: JSON.stringify({ text: req.text, audio: req.audio, model: req.model, thought: level(req.thinking) }),
      signal: req.signal,
    });
  } catch (e) {
    if ((e as Error).name === 'AbortError') throw e;
    throw new Error('Vibe Bridge is not running. Start it on this computer, then try again.');
  }
  if (!res.ok || !res.body) {
    const body = await res.json().catch(() => ({})) as { error?: string };
    throw Object.assign(new Error(body.error ?? `Vibe Bridge error ${res.status}`), { status: res.status });
  }
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
  let buf = '';
  let finished: { stopReason?: string; usage?: BridgeUsage } | null = null;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buf += value;
    let nl: number;
    while ((nl = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, nl);
      buf = buf.slice(nl + 1);
      if (!line.trim()) continue;
      const ev = JSON.parse(line) as BridgeEvent;
      switch (ev.t) {
        case 'text': h.onText?.(ev.d); break;
        case 'thought': h.onThought?.(ev.d); break;
        case 'activity': h.onActivity?.(ev.d); break;
        case 'context': h.onContext?.(ev.used, ev.size); break;
        case 'tool': {
          // Tools run in order; the bridge holds the model until each result arrives.
          let result: Record<string, unknown>;
          try { result = await h.onTool(ev.name, ev.args); }
          catch (e) { if ((e as Error).name === 'AbortError') throw e; result = { error: (e as Error).message }; }
          await call(`/v1/sessions/${session}/tool-result`, { method: 'POST', body: JSON.stringify({ call: ev.id, result }) });
          break;
        }
        case 'done': finished = { stopReason: ev.stopReason, usage: ev.usage }; break;
        case 'error': throw new Error(ev.error ?? ev.message ?? 'Antigravity failed');
      }
    }
  }
  if (!finished) throw new Error('Vibe Bridge closed the connection early.');
  return finished;
}

/** One-shot text generation (ears, auditions, suggestions). */
export async function bridgeGenerate(req: { system?: string; text: string; audio?: BridgeAudio[]; model: string; thinking?: Thinking; signal?: AbortSignal }): Promise<{ text: string; usage?: BridgeUsage }> {
  return call('/v1/generate', { method: 'POST', body: JSON.stringify({ system: req.system, text: req.text, audio: req.audio, model: req.model, thought: level(req.thinking) }), signal: req.signal });
}
