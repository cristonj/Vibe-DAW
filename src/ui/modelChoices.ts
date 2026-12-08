import { useEffect } from 'react';
import { useBridge, refreshBridge } from '../agent/bridge';
import { AGY_FALLBACK_MODELS, MODELS, clampThinking, useSettings, type ModelInfo, type Thinking } from '../state/settings';

/** The models and thinking levels for the active connection, and setters that keep them valid. */
export function useModelChoices() {
  const connection = useSettings((s) => s.connection);
  const model = useSettings((s) => s.model);
  const agyModel = useSettings((s) => s.agyModel);
  const thinking = useSettings((s) => s.thinking);
  const bridgeModels = useBridge((s) => s.models);
  const agy = connection === 'antigravity';

  useEffect(() => { if (agy) void refreshBridge(); }, [agy]);

  const models: readonly ModelInfo[] = agy ? (bridgeModels.length ? bridgeModels : AGY_FALLBACK_MODELS) : MODELS;
  const currentId = agy ? agyModel : model;
  const current = models.find((m) => m.id === currentId) ?? models[0];
  const levels = current?.levels ?? [];
  const effective = clampThinking(thinking, levels);

  const setModel = (id: string) => {
    const next = models.find((m) => m.id === id);
    const patch = agy ? { agyModel: id } : { model: id as (typeof MODELS)[number]['id'] };
    // Keep the chosen level when the new model has it; otherwise move to the nearest one.
    const level = next ? clampThinking(thinking, next.levels) : undefined;
    useSettings.getState().set(level ? { ...patch, thinking: level } : patch);
  };
  const setThinking = (level: Thinking) => useSettings.getState().set({ thinking: level });

  return { agy, models, current, levels, thinking: effective, setModel, setThinking };
}
