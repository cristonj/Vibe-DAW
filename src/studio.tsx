import { useEffect, useState } from 'react';
import './styles/global.css';
import { App } from './ui/App';
import { initLibrary } from './samples/library';
import { loadEngineOnFirstGesture } from './engine/api';
import { useDaw } from './state/store';
import { loadInitialProject, startAutosave, startCloudSync } from './state/persistence';
import { initCloud } from './cloud/cloud';
import { switchPresetAccount } from './state/presetLibrary';
import { startPresetSync } from './cloud/presetSync';
import { applyTheme } from './state/theme';
import { parseBridgePairing, useSettings } from './state/settings';

/** Pair with Vibe Bridge from the link it prints (…/studio#bridge=7457:token), then drop the token from the URL. */
function pairFromLink() {
  const match = /[#&]bridge=([^&]+)/.exec(location.hash);
  if (!match) return;
  const pairing = parseBridgePairing(match[1]);
  history.replaceState(null, '', location.pathname + location.search);
  if (!pairing) return;
  useSettings.getState().set({ bridge: pairing, connection: 'antigravity' });
  // Show the connection status once the studio is up.
  try { sessionStorage.setItem('vibe:show-settings', '1'); } catch { /* storage off */ }
}

let bootPromise: Promise<void> | null = null;
function boot() { return bootPromise ??= initialize(); }

async function initialize() {
  applyTheme();
  pairFromLink();
  await initLibrary();
  await switchPresetAccount(null);
  const project = await loadInitialProject();
  useDaw.getState().replaceProject(project);
  loadEngineOnFirstGesture();
  startAutosave();
  void initCloud().then(() => { startCloudSync(); startPresetSync(); });
  if (import.meta.env.DEV) {
    // Dev-only handle for automated smoke tests: drive tools and renders without the LLM.
    // Audio modules (render/engine) go through the lazy facade so dev also stays gesture-clean.
    const [tools, api, analysis, agent, library, llm, settings] = await Promise.all([
      import('./agent/tools'), import('./engine/api'), import('./samples/analysis'), import('./agent/agent'), import('./samples/library'), import('./agent/llm'), import('./state/settings'),
    ]);
    Object.assign(window, { __vibe: { useDaw, tools, render: api, engine: api, analysis, agent, library, llm, settings, liveContext: async () => (await api.loadEngine(), (await import('tone')).getContext()) } });
  }
}

export default function Studio() {
  const [ready, setReady] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    boot().then(() => setReady(true)).catch((e) => setError(String(e?.message ?? e)));
  }, []);
  if (error) return <div className="boot">Vibe couldn't start: {error}</div>;
  if (!ready) return <div className="boot">Tuning the 808s…</div>;
  return <App />;
}
