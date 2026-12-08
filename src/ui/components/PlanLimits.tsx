import { useBridge, type PlanLimit } from '../../agent/bridge';

const GROUPS: Array<[RegExp, string]> = [[/gemini/i, 'Gemini'], [/claude|gpt/i, 'Claude & GPT']];
const groupName = (g: string) => GROUPS.find(([re]) => re.test(g))?.[1] ?? g;
const windowName = (w: string) => (w === '5h' ? '5-hour' : w === 'weekly' ? 'Weekly' : w);

function resets(at: string | null): string {
  if (!at) return '';
  const when = new Date(at);
  const soon = when.getTime() - Date.now() < 20 * 3600_000;
  return `resets ${when.toLocaleString([], soon ? { hour: 'numeric', minute: '2-digit' } : { weekday: 'short', hour: 'numeric' })}`;
}

/** The Google plan's rolling limits as reported by Antigravity, read through Vibe Bridge. */
export function PlanLimits({ compact = false }: { compact?: boolean }) {
  const { limits, limitsNote } = useBridge();
  const shown = limits.filter((l: PlanLimit) => !l.disabled && (!compact || /gemini/i.test(l.group)));
  if (!shown.length) return limitsNote && !compact ? <small className="plan-note">{limitsNote}</small> : null;
  return <ul className={`plan-limits${compact ? ' compact' : ''}`} aria-label="Plan limits">
    {shown.map((l) => {
      const left = Math.round(l.remaining * 100);
      return <li key={`${l.group}:${l.window}`} data-low={left <= 15 || undefined}>
        <span>{compact ? windowName(l.window) : `${groupName(l.group)} · ${windowName(l.window)}`}</span>
        <meter min={0} max={100} low={16} optimum={100} value={left} aria-label={`${left}% left`} />
        <span>{left}% left{left < 100 && l.resetsAt ? ` · ${resets(l.resetsAt)}` : ''}</span>
      </li>;
    })}
  </ul>;
}
