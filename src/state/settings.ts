import { create } from 'zustand';
import { hostedAiEnabled } from '../cloud/config';
import { hasAiConsent } from '../legal/acceptance';

// User preferences, persisted to localStorage. When signed in, they also sync to the
// user's own Firestore tree (see cloud/prefs.ts); the API key is otherwise only sent
// to Google's Gemini endpoint. The bridge pairing stays on this device.

export type Thinking = 'MINIMAL' | 'LOW' | 'MEDIUM' | 'HIGH' | 'XHIGH';
export const THINKING_LABELS: Record<Thinking, string> = { MINIMAL: 'Minimal', LOW: 'Low', MEDIUM: 'Medium', HIGH: 'High', XHIGH: 'Extra' };
const THINKING: Thinking[] = ['MINIMAL', 'LOW', 'MEDIUM', 'HIGH', 'XHIGH'];

export interface ModelInfo {
  id: string;
  name: string;
  blurb: string;
  /** Thinking levels the model accepts, lowest first. Empty: the model picks. */
  levels: readonly Thinking[];
}

/** Gemini API models (your key or Vibe cloud). */
export const MODELS = [
  { id: 'gemini-4-hydrogen', name: 'Gemini 4 Hydrogen', blurb: 'Fast and capable. Free tier. Default.', levels: ['LOW', 'MEDIUM', 'HIGH', 'XHIGH'] },
  { id: 'gemini-4-neon', name: 'Gemini 4 Neon', blurb: 'Frontier quality, quicker than Carbon. Paid key.', levels: ['LOW', 'MEDIUM', 'HIGH', 'XHIGH'] },
  { id: 'gemini-4-carbon', name: 'Gemini 4 Carbon', blurb: 'Deepest reasoning and musical judgment. Paid key.', levels: ['LOW', 'MEDIUM', 'HIGH'] },
  { id: 'gemini-3.8-flash', name: 'Gemini 3.8 Flash', blurb: 'Previous generation. Free tier.', levels: ['MINIMAL', 'LOW', 'MEDIUM', 'HIGH'] },
  { id: 'gemini-3.5-flash-lite', name: 'Gemini 3.5 Flash-Lite', blurb: 'Cheapest and quickest. Small edits.', levels: ['MINIMAL', 'LOW', 'MEDIUM', 'HIGH'] },
] as const satisfies readonly ModelInfo[];

export type ModelId = (typeof MODELS)[number]['id'];
export const DEFAULT_MODEL: ModelId = 'gemini-4-hydrogen';
/** Retired ids and where Google now routes them. */
const RENAMED: Record<string, ModelId> = { 'gemini-4-argon': 'gemini-4-carbon', 'gemini-2.5-pro': 'gemini-3.8-flash', 'gemini-2.5-flash': 'gemini-3.5-flash-lite' };

/** Antigravity models before the bridge reports the account's own list. */
export const AGY_FALLBACK_MODELS: readonly ModelInfo[] = [
  { id: 'gemini-4-neon', name: 'Gemini 4 Neon', blurb: 'Default in Antigravity.', levels: ['LOW', 'MEDIUM', 'HIGH', 'XHIGH'] },
  { id: 'gemini-4-carbon', name: 'Gemini 4 Carbon', blurb: 'Deepest reasoning.', levels: ['LOW', 'MEDIUM', 'HIGH'] },
  { id: 'gemini-4-hydrogen', name: 'Gemini 4 Hydrogen', blurb: 'Fastest, lightest on limits.', levels: ['LOW', 'MEDIUM', 'HIGH', 'XHIGH'] },
];

/**
 * - firebase: Gemini through Firebase AI Logic on the host's project.
 * - apikey: Gemini API straight from the browser with the user's key.
 * - antigravity: the user's Google AI Pro/Ultra plan through the local Vibe Bridge.
 */
export type Connection = 'firebase' | 'apikey' | 'antigravity';
export type ListeningQuality = 'full' | 'balanced' | 'compact';
export type ListeningChannels = 'stereo' | 'mono';

interface SettingsState {
  model: ModelId;
  connection: Connection;
  apiKey: string;
  thinking: Thinking;
  /** Model id within Antigravity (from the bridge's list). */
  agyModel: string;
  /** Vibe Bridge pairing, "port:token". Never synced. */
  bridge: string;
  /** Let the agent bounce and listen to its own work without asking. */
  autoListen: boolean;
  /** Producer preferences applied to Agent, Ask, and inline chats. */
  customInstructions: string;
  /** Live output buffer: 'stable' (bigger, no crackles) or 'low' (snappier). */
  latency: 'stable' | 'low';
  listeningQuality: ListeningQuality;
  listeningChannels: ListeningChannels;
  /** Browser noise suppression on voice messages. Off keeps humming and sung notes intact. */
  micNoiseSuppression: boolean;
  set: (patch: Partial<Omit<SettingsState, 'set'>>) => void;
}

const KEY = 'vibe:settings';

function load(): Partial<SettingsState> {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? '{}');
  } catch {
    return {};
  }
}

const envKey = (import.meta.env.VITE_GEMINI_API_KEY as string | undefined) ?? '';

export const MAX_CUSTOM_INSTRUCTIONS = 4000;
const BRIDGE_PAIR = /^\d{2,5}:[A-Za-z0-9_-]{32,}$/;

export type SettingsValues = Omit<SettingsState, 'set'>;

function sanitizeConnection(value: unknown): Connection {
  if (value === 'antigravity') return 'antigravity';
  if (hostedAiEnabled) return value === 'apikey' ? 'apikey' : 'firebase';
  return 'apikey';
}

/** Fill defaults and drop invalid values, for localStorage and for settings synced from another device. */
export function sanitizeSettings(saved: Partial<Record<keyof SettingsValues, unknown>>): SettingsValues {
  const model = typeof saved.model === 'string' ? RENAMED[saved.model] ?? saved.model : '';
  return {
    model: MODELS.some((m) => m.id === model) ? (model as ModelId) : DEFAULT_MODEL,
    connection: sanitizeConnection(saved.connection),
    apiKey: typeof saved.apiKey === 'string' ? saved.apiKey : '',
    thinking: THINKING.includes(saved.thinking as Thinking) ? (saved.thinking as Thinking) : 'MEDIUM',
    agyModel: typeof saved.agyModel === 'string' && /^[a-z0-9.-]{1,80}$/.test(saved.agyModel) ? saved.agyModel : 'gemini-4-neon',
    bridge: typeof saved.bridge === 'string' && BRIDGE_PAIR.test(saved.bridge) ? saved.bridge : '',
    autoListen: typeof saved.autoListen === 'boolean' ? saved.autoListen : true,
    customInstructions: typeof saved.customInstructions === 'string' ? saved.customInstructions.slice(0, MAX_CUSTOM_INSTRUCTIONS) : '',
    latency: saved.latency === 'low' ? 'low' : 'stable',
    listeningQuality: saved.listeningQuality === 'balanced' || saved.listeningQuality === 'compact' ? saved.listeningQuality : 'full',
    listeningChannels: saved.listeningChannels === 'mono' ? 'mono' : 'stereo',
    micNoiseSuppression: typeof saved.micNoiseSuppression === 'boolean' ? saved.micNoiseSuppression : true,
  };
}

export const useSettings = create<SettingsState>((set, get) => ({
  ...sanitizeSettings(load()),
  set: (patch) => {
    set(sanitizeSettings({ ...get(), ...patch }));
    const { set: _s, ...rest } = { ...get() };
    void _s;
    try {
      localStorage.setItem(KEY, JSON.stringify(rest));
    } catch { /* storage full or disabled */ }
  },
}));

/** The key to use for direct Gemini calls: user-provided first, then the dev build key. */
export function effectiveApiKey(): string {
  return useSettings.getState().apiKey.trim() || envKey.trim();
}

/** Parse a pasted pairing ("7457:token", or a studio link with #bridge=…). */
export function parseBridgePairing(input: string): string | null {
  const raw = decodeURIComponent(input.trim().replace(/^.*#bridge=/, ''));
  return BRIDGE_PAIR.test(raw) ? raw : null;
}

/** Nearest level the model accepts, preferring the closest lower one. */
export function clampThinking(level: Thinking, levels: readonly Thinking[]): Thinking | undefined {
  if (!levels.length) return undefined;
  if (levels.includes(level)) return level;
  const want = THINKING.indexOf(level);
  const lower = [...levels].reverse().find((l) => THINKING.indexOf(l) < want);
  return lower ?? levels[0];
}

export function modelInfo(id: string): ModelInfo | undefined {
  return MODELS.find((m) => m.id === id);
}

export function aiAvailable(): { ok: boolean; reason?: string } {
  if (!hasAiConsent()) return { ok: false, reason: 'Review the AI terms and data notice in Settings before using the agent.' };
  const s = useSettings.getState();
  if (s.connection === 'antigravity') {
    return s.bridge ? { ok: true } : { ok: false, reason: 'Start Vibe Bridge and pair it in Settings → AI to use your Google AI plan.' };
  }
  if (s.connection === 'firebase') {
    return hostedAiEnabled ? { ok: true } : { ok: false, reason: 'Add your Gemini API key in Settings to use the agent.' };
  }
  return effectiveApiKey() ? { ok: true } : { ok: false, reason: 'Add a Gemini API key in Settings to use the agent.' };
}
