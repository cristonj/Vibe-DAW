import { useEffect, useState } from 'react';
import { History, Trash } from '../icons';
import { useAgent } from '../../agent/agent';
import { deleteThread, loadThreads, useThreads, type ThreadMeta } from '../../agent/threads';
import { useDaw } from '../../state/store';
import { Dropdown } from './Dropdown';
import { toast } from '../toast';

function when(t: number): string {
  const mins = Math.round((Date.now() - t) / 60000);
  if (mins < 1) return 'just now';
  if (mins < 60) return `${mins} min ago`;
  const hours = Math.round(mins / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.round(hours / 24);
  if (days < 7) return `${days} d ago`;
  return new Date(t).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
}

/** Past Producer chats for this project: reopen one to continue it. */
export function ChatHistory({ onOpened }: { onOpened?: () => void }) {
  const projectId = useDaw((s) => s.project.id);
  const list = useThreads((s) => (s.projectId === projectId ? s.list : []));
  const running = useAgent((s) => s.running), current = useAgent((s) => s.thread?.id);
  useEffect(() => { void loadThreads(projectId); }, [projectId]);
  return <Dropdown label="Chat history" className="icon chat-history-trigger" content={(close) => <ChatList list={list} current={current} running={running} close={close} projectId={projectId} onOpened={onOpened} />}>
    <History size={15} />
  </Dropdown>;
}

function ChatList({ list, current, running, close, projectId, onOpened }: { list: ThreadMeta[]; current?: string; running: boolean; close: () => void; projectId: string; onOpened?: () => void }) {
  const [query, setQuery] = useState('');
  const q = query.trim().toLowerCase();
  const shown = list.filter((t) => !q || t.title.toLowerCase().includes(q));
  const open = async (t: ThreadMeta) => {
    if (t.id === current) { close(); return; }
    close();
    if (!(await useAgent.getState().openThread(t.id))) toast('Could not open that chat. Stop the Producer first, or it may have been removed.');
    else onOpened?.();
  };
  return <div className="chat-history">
    <div className="chat-history-head"><b>Chats in this project</b><span>{list.length}</span></div>
    {list.length > 6 && <input type="search" className="chat-history-search" placeholder="Search chats" aria-label="Search chats" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => e.stopPropagation()} />}
    {shown.map((t) => <div key={t.id} className={`chat-history-row ${t.id === current ? 'current' : ''}`}>
      <button className="menu-item" role="menuitem" disabled={running && t.id !== current} onClick={() => void open(t)} title={running ? 'Stop the Producer to switch chats' : t.title}>
        <b>{t.title}</b>
        <span>{t.id === current ? 'Open now · ' : ''}{t.turns} message{t.turns === 1 ? '' : 's'} · {when(t.updatedAt)}</span>
      </button>
      <button className="btn icon" aria-label={`Delete chat: ${t.title}`} title="Delete this chat" disabled={t.id === current && running} onClick={() => {
        void deleteThread(projectId, t.id);
        if (t.id === current) useAgent.setState({ thread: null });
      }}><Trash size={12} /></button>
    </div>)}
    {!list.length && <p className="sub chat-history-empty">Chats you have with the Producer in this project appear here, so you can pick one up again later.</p>}
    {list.length > 0 && !shown.length && <p className="sub chat-history-empty">No chats match.</p>}
    <p className="chat-history-note">Saved on this device. Reopened chats keep the conversation; use undo to roll back old edits.</p>
  </div>;
}
