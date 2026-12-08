import { create } from 'zustand';
import { del, get as idbGet, set as idbSet } from 'idb-keyval';
import type { Content } from './llm';
import type { ChatItem } from './agent';

// Past Producer chats, saved per project on this device. A saved chat keeps its
// visible transcript and the model history, so reopening one continues it.
// Checkpoints (full project snapshots) and voice clips are not kept: they would make
// every save megabytes, and the project's own undo history covers restores.

export interface ThreadMeta {
  id: string;
  projectId: string;
  title: string;
  createdAt: number;
  updatedAt: number;
  /** User messages in the chat. */
  turns: number;
}

export interface ThreadRecord {
  meta: ThreadMeta;
  items: StoredItem[];
  history: Content[];
  tokens: { input: number; output: number };
}

/** A chat item as saved: no project snapshots, no blob URLs. */
export type StoredItem = ChatItem extends infer T ? T extends { checkpoint: unknown } ? Omit<T, 'checkpoint'> : T : never;

const MAX_THREADS = 60;
const MAX_BYTES = 4_000_000;
const indexKey = (projectId: string) => `vibe:threads:${projectId}`;
const threadKey = (id: string) => `vibe:thread:${id}`;

export const useThreads = create<{ projectId: string; list: ThreadMeta[] }>(() => ({ projectId: '', list: [] }));

let wanted = '';
export async function loadThreads(projectId: string) {
  wanted = projectId;
  if (useThreads.getState().projectId !== projectId) useThreads.setState({ projectId, list: [] });
  const list = (await idbGet<ThreadMeta[]>(indexKey(projectId)).catch(() => undefined)) ?? [];
  // A later project switch wins over a slow read.
  if (wanted === projectId) useThreads.setState({ projectId, list: [...list].sort((a, b) => b.updatedAt - a.updatedAt) });
}

export function threadTitle(items: Pick<ChatItem, 'kind'>[]): string {
  const first = items.find((i): i is Extract<ChatItem, { kind: 'user' }> => i.kind === 'user');
  const text = (first?.text ?? 'New chat').replace(/<[^>]+>[\s\S]*?<\/[^>]+>/g, ' ').replace(/\s+/g, ' ').trim();
  return text.length > 72 ? `${text.slice(0, 70)}…` : text || 'Voice message';
}

export function storeItems(items: ChatItem[]): StoredItem[] {
  return items.map((item) => {
    // eslint-disable-next-line @typescript-eslint/no-unused-vars
    const { checkpoint, ...rest } = item as ChatItem & { checkpoint?: unknown };
    if (rest.kind === 'user') {
      const user = { ...rest } as Extract<StoredItem, { kind: 'user' }>;
      delete user.voice;
      if (user.steering === 'queued') delete user.steering;
      return user;
    }
    if (rest.kind === 'assistant') return { ...rest, streaming: false };
    if (rest.kind === 'tool' && rest.status === 'running') return { ...rest, status: 'error' as const, summary: rest.summary || 'Stopped' };
    // Reverting needs the snapshot, so a reopened change list is read-only.
    if (rest.kind === 'changes' && rest.state === 'pending') return { ...rest, state: 'kept' as const };
    return rest as StoredItem;
  });
}

let writes = Promise.resolve();
/** Save a chat. Writes run one at a time so the index never loses an entry. */
export function saveThread(record: ThreadRecord): Promise<void> {
  writes = writes.then(async () => {
    let next = record;
    if (JSON.stringify(next).length > MAX_BYTES) next = { ...next, items: next.items.slice(-200), history: next.history.slice(-40) };
    await idbSet(threadKey(next.meta.id), next);
    const list = ((await idbGet<ThreadMeta[]>(indexKey(next.meta.projectId))) ?? []).filter((t) => t.id !== next.meta.id);
    list.unshift(next.meta);
    list.sort((a, b) => b.updatedAt - a.updatedAt);
    for (const old of list.splice(MAX_THREADS)) await del(threadKey(old.id));
    await idbSet(indexKey(next.meta.projectId), list);
    if (useThreads.getState().projectId === next.meta.projectId) useThreads.setState({ list });
  }).catch((e) => console.warn('Could not save the chat', e));
  return writes;
}

export async function readThread(id: string): Promise<ThreadRecord | undefined> {
  await writes;
  return idbGet<ThreadRecord>(threadKey(id)).catch(() => undefined);
}

export function deleteThread(projectId: string, id: string): Promise<void> {
  writes = writes.then(async () => {
    await del(threadKey(id));
    const list = ((await idbGet<ThreadMeta[]>(indexKey(projectId))) ?? []).filter((t) => t.id !== id);
    await idbSet(indexKey(projectId), list);
    if (useThreads.getState().projectId === projectId) useThreads.setState({ list });
  }).catch((e) => console.warn('Could not delete the chat', e));
  return writes;
}

/** Remove every saved chat of a deleted project. */
export function deleteProjectThreads(projectId: string): Promise<void> {
  writes = writes.then(async () => {
    const list = (await idbGet<ThreadMeta[]>(indexKey(projectId))) ?? [];
    for (const t of list) await del(threadKey(t.id));
    await del(indexKey(projectId));
  }).catch(() => undefined);
  return writes;
}
