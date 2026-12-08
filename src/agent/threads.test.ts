import { describe, expect, it } from 'vitest';
import { storeItems, threadTitle } from './threads';
import type { ChatItem } from './agent';
import { createProject } from '../model/project';

describe('saved Producer chats', () => {
  it('drops project snapshots and voice clips and settles in-flight items', () => {
    const p = createProject();
    const items: ChatItem[] = [
      { kind: 'user', id: 'u1', text: 'Make it darker', checkpoint: p, voice: { url: 'blob:x', seconds: 2 }, steering: 'queued' },
      { kind: 'assistant', id: 'a1', text: 'On it', thinking: '', streaming: true },
      { kind: 'tool', id: 't1', name: 'set_tempo', args: {}, status: 'running', summary: '' },
      { kind: 'changes', id: 'c1', lines: ['~ Tempo'], checkpoint: p, state: 'pending' },
    ];
    const stored = storeItems(items);
    expect(JSON.stringify(stored)).not.toContain('"checkpoint"');
    expect(stored[0]).toEqual({ kind: 'user', id: 'u1', text: 'Make it darker' });
    expect(stored[1]).toMatchObject({ streaming: false });
    expect(stored[2]).toMatchObject({ status: 'error', summary: 'Stopped' });
    expect(stored[3]).toMatchObject({ state: 'kept' });
  });
  it('titles a chat from its first message without context tags', () => {
    expect(threadTitle([{ kind: 'user', id: 'u', text: '<selection>clip data</selection> add hats' } as ChatItem])).toBe('add hats');
    expect(threadTitle([{ kind: 'user', id: 'u', text: 'x'.repeat(100) } as ChatItem])).toHaveLength(71);
    expect(threadTitle([])).toBe('New chat');
  });
});
