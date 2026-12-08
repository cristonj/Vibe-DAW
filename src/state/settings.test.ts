import { describe, expect, it } from 'vitest';
import { clampThinking, parseBridgePairing, sanitizeSettings } from './settings';

describe('models and thinking', () => {
  it('moves retired models to where Google routes them and defaults to Gemini 4 Hydrogen', () => {
    expect(sanitizeSettings({ model: 'gemini-4-argon' }).model).toBe('gemini-4-carbon');
    expect(sanitizeSettings({ model: 'nope' }).model).toBe('gemini-4-hydrogen');
    expect(sanitizeSettings({ model: 'gemini-4-neon' }).model).toBe('gemini-4-neon');
  });

  it('picks the nearest level a model accepts, preferring the lower one', () => {
    expect(clampThinking('MINIMAL', ['LOW', 'MEDIUM', 'HIGH'])).toBe('LOW');
    expect(clampThinking('XHIGH', ['LOW', 'MEDIUM', 'HIGH'])).toBe('HIGH');
    expect(clampThinking('MEDIUM', ['LOW', 'MEDIUM', 'HIGH', 'XHIGH'])).toBe('MEDIUM');
    expect(clampThinking('HIGH', [])).toBeUndefined();
  });

  it('keeps Antigravity choices and drops malformed pairings', () => {
    const s = sanitizeSettings({ connection: 'antigravity', agyModel: 'gemini-4-carbon', bridge: 'nope' });
    expect(s.connection).toBe('antigravity');
    expect(s.agyModel).toBe('gemini-4-carbon');
    expect(s.bridge).toBe('');
    expect(sanitizeSettings({ agyModel: '<script>' }).agyModel).toBe('gemini-4-neon');
  });
});

describe('bridge pairing', () => {
  const token = 'wJmo3QuFvrXEKT2quLMJxzNXHLLx9lsE';
  it('accepts the bare token line or the printed studio link', () => {
    expect(parseBridgePairing(`7457:${token}`)).toBe(`7457:${token}`);
    expect(parseBridgePairing(`https://vibedaw.org/studio#bridge=7457%3A${token}`)).toBe(`7457:${token}`);
    expect(parseBridgePairing(`  7457:${token}\n`)).toBe(`7457:${token}`);
  });
  it('rejects anything else', () => {
    expect(parseBridgePairing('7457:short')).toBeNull();
    expect(parseBridgePairing(`http://evil:${token}`)).toBeNull();
  });
});
