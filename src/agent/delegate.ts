import { getProject } from '../state/store';
import { useSettings } from '../state/settings';
import { describeProject } from './context';
import { compactHistory, withProjectState } from './history';
import { streamGenerate, type Content, type Part, type ToolDeclaration } from './llm';
import { sessionPlayerPrompt } from './prompts';
import { ROLES, type RoleId } from './roles';
import { PRODUCER_SKILLS } from './skills';
import { runTool, toolDeclarations, type ToolContext } from './tools';
import * as bridge from './bridge';

// Delegated sub-runs ("session players"). Each one gets a fresh, small context: its
// role, one procedure, the brief and the current project. It edits the same project in
// the same undo step as the Producer, and returns a short report. Several run at once.

const MAX_TURNS = 14;

export interface DelegateTask { role: RoleId; brief: string }
export interface DelegateReport { role: RoleId; report: string; tools: string[]; clipIds: string[]; error?: string }

let seq = 0;
const childId = () => `s${Date.now().toString(36)}${(seq++).toString(36)}`;

export function runDelegates(tasks: DelegateTask[], ctx: ToolContext): Promise<DelegateReport[]> {
  return Promise.all(tasks.map((task) => runOne(task, ctx)));
}

async function runOne(task: DelegateTask, ctx: ToolContext): Promise<DelegateReport> {
  const role = ROLES[task.role];
  const mode = task.role === 'critic' ? 'ask' : ctx.mode ?? 'agent';
  const allowed = new Set<string>(role.tools);
  const tools = toolDeclarations(mode).filter((t) => allowed.has(t.name));
  const system = sessionPlayerPrompt(task.role);
  const opening = `${task.brief}\n\nThe Producer's overall goal (context only): ${ctx.goal.slice(0, 1500)}\n\n<procedure>\n${PRODUCER_SKILLS[role.skill]}\n</procedure>`;
  const done: string[] = [];
  const clipIds: string[] = [];

  /** Run one tool for the player, mirrored as a child row in the chat. */
  const call = async (name: string, args: Record<string, unknown>): Promise<Record<string, unknown>> => {
    ctx.signal.throwIfAborted();
    if (!allowed.has(name)) return { error: `${role.name} cannot use ${name}. Allowed: ${[...allowed].join(', ')}` };
    const id = childId();
    ctx.report?.({ id, role: role.name, name, status: 'running', summary: '' });
    const out = await runTool(name, args, { ...ctx, role: task.role, report: undefined }, mode);
    const failed = 'error' in out.result;
    ctx.report?.({ id, role: role.name, name, status: failed ? 'error' : 'done', summary: out.summary, heard: out.heard, clipIds: out.clipIds });
    done.push(out.summary);
    if (out.clipIds) clipIds.push(...out.clipIds);
    return out.result;
  };

  try {
    const report = useSettings.getState().connection === 'antigravity'
      ? await viaBridge(system, opening, tools, call, ctx)
      : await viaGemini(system, opening, tools, call, ctx);
    return { role: task.role, report: report || '(no report)', tools: done, clipIds };
  } catch (e) {
    if (ctx.signal.aborted) throw e;
    return { role: task.role, report: '', tools: done, clipIds, error: (e as Error).message };
  }
}

type Call = (name: string, args: Record<string, unknown>) => Promise<Record<string, unknown>>;

async function viaGemini(system: string, opening: string, tools: ToolDeclaration[], call: Call, ctx: ToolContext): Promise<string> {
  let history: Content[] = [{ role: 'user', parts: [{ text: opening }] }];
  const { thinking } = useSettings.getState();
  for (let turn = 0; turn < MAX_TURNS; turn++) {
    ctx.signal.throwIfAborted();
    history = compactHistory(withProjectState(history, describeProject(getProject()))).history;
    const res = await streamGenerate({ system, contents: history, tools, thinking, signal: ctx.signal });
    ctx.onUsage?.(res.usage?.input ?? 0, res.usage?.output ?? 0);
    history = [...history, res.content];
    const calls = res.content.parts.filter((p) => p.functionCall).map((p) => p.functionCall!);
    if (!calls.length) return res.content.parts.filter((p) => p.text && !p.thought).map((p) => p.text).join('').trim();
    const responses: Part[] = [];
    for (const c of calls) responses.push({ functionResponse: { name: c.name, response: await call(c.name, c.args ?? {}), ...(c.id ? { id: c.id } : {}) } });
    history = [...history, { role: 'user', parts: responses }];
  }
  return 'Stopped after the step limit; the part may be unfinished.';
}

async function viaBridge(system: string, opening: string, tools: ToolDeclaration[], call: Call, ctx: ToolContext): Promise<string> {
  const { agyModel, thinking } = useSettings.getState();
  const session = await bridge.openBridgeSession({ system, tools, model: agyModel, thinking });
  const cancel = () => bridge.cancelBridgeSession(session);
  ctx.signal.addEventListener('abort', cancel);
  let text = '';
  try {
    const done = await bridge.promptBridge(session, { text: `${opening}\n\n<project_state>\n${describeProject(getProject())}\n</project_state>`, model: agyModel, thinking, signal: ctx.signal }, {
      onText: (d) => { text += d; },
      onTool: async (name, args) => { text = ''; return call(name, args); },
    });
    ctx.onUsage?.(done.usage?.inputTokens ?? 0, done.usage?.outputTokens ?? 0);
    return text.trim();
  } finally {
    ctx.signal.removeEventListener('abort', cancel);
    bridge.closeBridgeSession(session);
  }
}
