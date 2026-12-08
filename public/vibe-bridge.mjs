#!/usr/bin/env node
// Vibe Bridge: lets the Vibe studio in your browser use your Google AI Pro / Ultra
// subscription through Google's Antigravity CLI (`agy`), the same way desktop coding
// apps do. Zero dependencies; Node 20+.
//
//   node vibe-bridge.mjs            # start, then open the studio link it prints
//   node vibe-bridge.mjs --login    # sign in to Google through agy first
//
// How it works: the bridge starts `agy acp` (Agent Client Protocol over stdio) and
// serves a small HTTP API on 127.0.0.1 for the studio. For each chat it opens an
// Antigravity session whose only tools are Vibe's DAW tools, published to agy as an
// MCP server by this bridge. When the model calls a tool, the bridge hands the call to
// the studio, which edits your project and replies. Audio the model should hear is
// written to a private working folder and read by agy's file viewer.
//
// Safety: it listens on loopback only, requires a pairing token, accepts requests only
// from the Vibe studio origins, and denies every Antigravity tool except Vibe's own and
// reading files in its private working folder.
//
// Housekeeping: agy keeps every session it serves. The bridge gives agy its own data
// folder (~/.gemini/vibe-bridge) so studio sessions never show up in your Antigravity
// history, and deletes each session's files once the session closes.

import { spawn, spawnSync } from 'node:child_process';
import { randomBytes, randomUUID } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

const VERSION = '1.1.0';
const argv = process.argv.slice(2);
const flag = (name) => argv.includes(`--${name}`);
const option = (name, fallback) => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 && argv[i + 1] ? argv[i + 1] : fallback;
};

if (flag('help') || flag('h')) {
  console.log(`Vibe Bridge ${VERSION}

  --port <n>       HTTP port (default 7457)
  --agy <path>     Antigravity CLI binary (default: auto-detect)
  --origin <url>   Also allow this studio origin (repeatable via commas)
  --studio <url>   Studio URL to print for pairing (default https://vibedaw.org/studio)
  --login          Sign in to Google through Antigravity, then start
  --new-token      Forget the saved pairing token and make a new one
  --verbose        Show Antigravity's own log output`);
  process.exit(0);
}

const PORT = Number(option('port', process.env.VIBE_BRIDGE_PORT ?? 7457));
const STUDIO = option('studio', 'https://vibedaw.org/studio');
const HOME = path.join(os.homedir(), '.vibe-bridge');
const WORK = path.join(HOME, 'work');
fs.mkdirSync(WORK, { recursive: true });

// agy's data folder for the bridge, beside the CLI's own (~/.gemini/antigravity-cli).
// The Google sign-in is shared; conversations, logs and caches are not.
const APP_DIR = 'vibe-bridge';
const DATA = path.join(os.homedir(), '.gemini', APP_DIR);
const AGY_ENV = { ...process.env, AGY_CLI_DISABLE_AUTO_UPDATE: 'true' };

const ORIGINS = new Set(['https://vibedaw.org', 'https://www.vibedaw.org', ...option('origin', '').split(',').filter(Boolean)]);
const originAllowed = (origin) => !!origin && (ORIGINS.has(origin) || /^https?:\/\/(localhost|127\.0\.0\.1)(:\d+)?$/.test(origin) || /^https:\/\/[a-z0-9-]+--vibedaw\.netlify\.app$/.test(origin));

// ---------------------------------------------------------------- pairing token

const TOKEN_FILE = path.join(HOME, 'token');
function loadToken() {
  if (!flag('new-token')) {
    try { const saved = fs.readFileSync(TOKEN_FILE, 'utf8').trim(); if (/^[A-Za-z0-9_-]{32,}$/.test(saved)) return saved; } catch { /* first run */ }
  }
  const fresh = randomBytes(24).toString('base64url');
  fs.writeFileSync(TOKEN_FILE, fresh, { mode: 0o600 });
  return fresh;
}
const TOKEN = loadToken();
const MCP_SECRET = randomBytes(18).toString('base64url');

// ---------------------------------------------------------------- find agy

function findAgy() {
  const explicit = option('agy', process.env.VIBE_AGY);
  if (explicit) return explicit;
  const exe = process.platform === 'win32' ? 'agy.exe' : 'agy';
  const onPath = spawnSync(process.platform === 'win32' ? 'where' : 'which', ['agy'], { encoding: 'utf8' });
  if (onPath.status === 0 && onPath.stdout.trim()) return onPath.stdout.trim().split(/\r?\n/)[0];
  const candidates = [];
  // A copy managed by a desktop app such as T3 Code.
  const managed = path.join(os.homedir(), '.t3', 'tools', 'antigravity-acp', `${process.platform}-${process.arch}`);
  try {
    const { releaseId } = JSON.parse(fs.readFileSync(path.join(managed, 'active.json'), 'utf8'));
    candidates.push(path.join(managed, 'versions', releaseId, exe));
  } catch { /* not installed that way */ }
  if (process.env.LOCALAPPDATA) candidates.push(path.join(process.env.LOCALAPPDATA, 'agy', 'bin', exe));
  candidates.push(path.join(os.homedir(), '.local', 'bin', exe), '/usr/local/bin/agy', '/opt/homebrew/bin/agy');
  return candidates.find((c) => fs.existsSync(c)) ?? null;
}

const AGY = findAgy();
if (!AGY) {
  console.error('Could not find the Antigravity CLI (agy).\nInstall it from https://antigravity.google/ and sign in, or pass --agy <path>.');
  process.exit(1);
}

if (flag('login')) {
  console.log('Opening Google sign-in through Antigravity…');
  const result = spawnSync(AGY, ['acp', '--login', '--app-data-dir', APP_DIR], { stdio: 'inherit', env: AGY_ENV });
  if (result.status !== 0) process.exit(result.status ?? 1);
}

const atLeast = (version, [a, b, c]) => {
  const m = /(\d+)\.(\d+)\.(\d+)/.exec(version ?? '');
  if (!m) return false;
  const v = [Number(m[1]), Number(m[2]), Number(m[3])];
  return v[0] !== a ? v[0] > a : v[1] !== b ? v[1] > b : v[2] >= c;
};

// ---------------------------------------------------------------- ACP client

// agy prints this (not JSON) when it has no Google sign-in.
const AUTH_PREFIX = 'Open the following link to authenticate the ACP server: ';
const SIGN_IN = 'Antigravity is not signed in. Stop the bridge and run it again with --login.';

class Acp {
  constructor() {
    this.id = 0;
    this.pending = new Map();
    this.listeners = new Map(); // ACP sessionId -> update handler
    this.ready = null;
    this.proc = null;
    this.info = null;
    this.version = null; // kept across idle restarts for status
  }

  start() {
    const proc = spawn(AGY, ['acp', '--app-data-dir', APP_DIR], { cwd: WORK, env: AGY_ENV, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
    this.proc = proc;
    let buf = '';
    proc.stdout.setEncoding('utf8');
    proc.stdout.on('data', (chunk) => {
      buf += chunk;
      let nl;
      while ((nl = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, nl).trim();
        buf = buf.slice(nl + 1);
        if (!line) continue;
        if (line.startsWith(AUTH_PREFIX)) {
          this.signInUrl = line.slice(AUTH_PREFIX.length).trim();
          console.log(`\n${SIGN_IN}\nOr open this link to sign in:\n  ${this.signInUrl}\n`);
          continue;
        }
        let msg;
        try { msg = JSON.parse(line); } catch { continue; }
        this.dispatch(msg);
      }
    });
    proc.stderr.on('data', (d) => { if (flag('verbose')) process.stderr.write(d); });
    proc.on('error', (e) => console.error(`Could not start Antigravity: ${e.message}`));
    proc.on('exit', (code) => {
      if (this.proc !== proc) return;
      for (const { reject } of this.pending.values()) reject(new Error(code === null ? 'Antigravity was stopped.' : `Antigravity exited (${code}).`));
      this.pending.clear();
      for (const fn of this.listeners.values()) fn({ sessionUpdate: '_exit' });
      this.listeners.clear();
      this.proc = null;
      this.info = null;
      // Restart lazily on the next request. Its file locks are gone, so tidy up now.
      this.ready = null;
      sweepClosed();
    });
    return this.request('initialize', {
      protocolVersion: 1,
      clientCapabilities: { fs: { readTextFile: false, writeTextFile: false }, terminal: false },
      clientInfo: { name: 'vibe-bridge', title: 'Vibe', version: VERSION },
    }).then((info) => { this.info = info; this.version = info?.agentInfo?.version ?? this.version; return info; });
  }

  ensure() {
    this.ready ??= this.start().catch((e) => { this.ready = null; throw e; });
    return this.ready;
  }

  /** agy 1.5+ folds a prompt sent during a running turn into that turn. */
  get steers() { return atLeast(this.version, [1, 5, 0]); }
  get appendsSystem() { return this.info?.agentCapabilities?._meta?.antigravity?.systemPrompt?.append === true; }
  get closes() { return !!this.info?.agentCapabilities?.sessionCapabilities?.close; }

  send(msg) { this.proc?.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...msg }) + '\n'); }

  request(method, params) {
    return new Promise((resolve, reject) => {
      if (!this.proc) { reject(new Error('Antigravity is not running.')); return; }
      const id = ++this.id;
      this.pending.set(id, { resolve, reject });
      this.send({ id, method, params });
    });
  }

  /** Stop agy when nothing is open, so its session files can be deleted. */
  recycle() {
    if (!this.proc || sessions.size || this.pending.size) return;
    this.proc.kill();
  }

  dispatch(msg) {
    if (msg.id !== undefined && !msg.method) {
      const p = this.pending.get(msg.id);
      if (!p) return;
      this.pending.delete(msg.id);
      if (msg.error) p.reject(Object.assign(new Error(msg.error.message ?? 'Antigravity error'), { code: msg.error.code, data: msg.error.data }));
      else p.resolve(msg.result);
      return;
    }
    if (msg.method === 'session/update') {
      this.listeners.get(msg.params?.sessionId)?.(msg.params.update);
      return;
    }
    if (msg.method === 'session/request_permission') {
      this.send({ id: msg.id, result: { outcome: permit(msg.params) } });
      return;
    }
    // Client-side fs/terminal requests are never granted.
    if (msg.id !== undefined && msg.method) this.send({ id: msg.id, error: { code: -32601, message: 'Not supported by Vibe Bridge' } });
  }
}

/** Vibe's own MCP tools and reads inside the bridge's working folder; nothing else. */
function permit({ toolCall, options }) {
  const raw = toolCall?.rawInput ?? toolCall?.args ?? {};
  const pick = (kind) => options.find((o) => o.kind === kind)?.optionId;
  // agy renames same-named servers per session (vibe_1a2b3c4d) when several are open.
  const ownTool = toolCall?.name === 'call_mcp_tool' && /^vibe(_[0-9a-f]+)?$/.test(String(raw.ServerName ?? '')) && typeof raw.CommandLine !== 'string';
  const file = raw.Path ?? raw.path ?? raw.AbsolutePath ?? toolCall?.locations?.[0]?.path;
  const inWork = typeof file === 'string' && path.resolve(file).toLowerCase().startsWith(WORK.toLowerCase() + path.sep);
  const readOnly = toolCall?.kind === 'read';
  const allowed = ownTool || (readOnly && inWork);
  const optionId = allowed ? (pick('allow_once') ?? pick('allow_always')) : (pick('reject_once') ?? pick('reject_always'));
  return optionId ? { outcome: 'selected', optionId } : { outcome: 'cancelled' };
}

const acp = new Acp();

// ---------------------------------------------------------------- session files

const closed = new Set(); // agy session ids whose files are waiting to be deleted
const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Delete one agy session's files. False while agy still holds them open (Windows). */
function removeSessionFiles(id) {
  if (!SESSION_ID.test(id)) return true;
  let done = true;
  const rm = (target, opts = {}) => { try { fs.rmSync(target, { force: true, ...opts }); } catch { done = false; } };
  for (const suffix of ['.db', '.db-wal', '.db-shm', '.db-journal', '.meta']) rm(path.join(DATA, 'conversations', id + suffix));
  rm(path.join(DATA, 'brain', id), { recursive: true });
  rm(path.join(DATA, 'annotations', `${id}.pbtxt`));
  return done;
}

function sweepClosed() {
  for (const id of closed) if (removeSessionFiles(id)) closed.delete(id);
}

/** No session outlives the bridge, so anything left from an earlier run is stale. */
function sweepAll() {
  const ids = new Set();
  for (const sub of ['conversations', 'brain', 'annotations']) {
    try { for (const name of fs.readdirSync(path.join(DATA, sub))) { const id = name.split('.')[0]; if (SESSION_ID.test(id)) ids.add(id); } } catch { /* nothing there yet */ }
  }
  for (const id of ids) removeSessionFiles(id);
  for (const name of fs.readdirSync(WORK)) fs.rmSync(path.join(WORK, name), { recursive: true, force: true });
}

// ---------------------------------------------------------------- models

function modelsFrom(session) {
  const byBase = new Map();
  for (const m of session?.models?.availableModels ?? []) {
    const match = /^(.*)-(minimal|low|medium|high|xhigh)$/.exec(m.modelId);
    const base = match ? match[1] : m.modelId;
    const name = m.name.replace(/\s*\((Low|Medium|High|XHigh|Minimal)\)$/i, '');
    const entry = byBase.get(base) ?? { id: base, name, levels: [] };
    if (match) entry.levels.push(match[2]);
    byBase.set(base, entry);
  }
  return [...byBase.values()].map((m) => ({ ...m, levels: m.levels.sort((a, b) => LEVELS.indexOf(a) - LEVELS.indexOf(b)) }));
}

const LEVELS = ['minimal', 'low', 'medium', 'high', 'xhigh'];
let catalog = null; // { models, tier, defaultModel }

/** The nearest level a model offers, preferring the lower one. */
function nearestLevel(want, offered) {
  if (offered.includes(want)) return want;
  const i = LEVELS.indexOf(want);
  const lower = offered.filter((l) => LEVELS.indexOf(l) < i).sort((a, b) => LEVELS.indexOf(b) - LEVELS.indexOf(a))[0];
  return lower ?? offered.find((l) => LEVELS.indexOf(l) > i);
}

// ---------------------------------------------------------------- sessions

/** Studio chats. Each owns one ACP session whose tools are this chat's Vibe tools. */
const sessions = new Map();
const SESSION_IDLE_MS = 45 * 60_000;

function mcpTools(tools) {
  return tools.map((t) => ({ name: t.name, description: t.description, inputSchema: t.parameters ?? { type: 'object', properties: {} } }));
}

async function openAcpSession({ system, tools }) {
  await acp.ensure();
  const local = randomUUID();
  const cwd = path.join(WORK, local);
  fs.mkdirSync(cwd, { recursive: true });
  const params = {
    cwd,
    mcpServers: tools?.length ? [{ type: 'http', name: 'vibe', url: `http://127.0.0.1:${PORT}/mcp/${MCP_SECRET}/${local}`, headers: [] }] : [],
    ...(system && acp.appendsSystem ? { _meta: { antigravity: { systemPrompt: { append: system } } } } : {}),
  };
  // Older agy builds cannot extend the system prompt; send it ahead of the first message instead.
  const s = { local, cwd, tools: tools ?? [], stream: null, turn: null, calls: new Map(), preamble: system && !acp.appendsSystem ? system : '', used: Date.now() };
  sessions.set(local, s);
  try {
    const created = await acp.request('session/new', params);
    s.acpId = created.sessionId;
    s.config = created.configOptions ?? [];
    s.model = s.config.find((o) => o.id === 'model')?.currentValue;
    catalog = { models: modelsFrom(created), tier: created._meta?.antigravity?.tier?.name ?? null, defaultModel: s.model ?? null };
    return s;
  } catch (e) {
    await closeSession(s);
    throw e;
  }
}

async function closeSession(s) {
  if (!sessions.delete(s.local)) return;
  for (const resolve of s.calls.values()) resolve({ error: 'The session closed.' });
  s.calls.clear();
  fs.rm(s.cwd, { recursive: true, force: true }, () => {});
  if (!s.acpId) return;
  if (acp.proc && acp.closes) await acp.request('session/close', { sessionId: s.acpId }).catch(() => {});
  closed.add(s.acpId);
  sweepClosed();
}

const thoughtOption = (s) => s.config?.find((o) => o.category === 'thought_level' || o.id === 'thought_level');

async function setOption(s, configId, value) {
  const res = await acp.request('session/set_config_option', { sessionId: s.acpId, configId, value });
  if (res?.configOptions) s.config = res.configOptions;
}

async function configure(s, { model, thought }) {
  if (model && model !== s.model) {
    try { await setOption(s, 'model', model); }
    catch (e) { throw Object.assign(new Error(`${model} is not available on this Google account. Pick another model.`), { status: 400, cause: e }); }
    s.model = model;
  }
  const option = thoughtOption(s);
  if (!thought || option?.type !== 'select') return;
  // Each model offers its own levels; use the closest one it has.
  const level = nearestLevel(thought, option.options.map((o) => o.value));
  if (level && level !== option.currentValue) await setOption(s, option.id, level).catch(() => {});
}

/** Save attached audio where agy's file viewer can open it, and describe it in the prompt. */
function stageAudio(s, audio) {
  if (!audio?.length) return '';
  const dir = path.join(s.cwd, 'audio');
  fs.mkdirSync(dir, { recursive: true });
  return audio.map((a, i) => {
    const file = path.join(dir, `${Date.now().toString(36)}-${i}.${a.mimeType === 'audio/mpeg' ? 'mp3' : 'wav'}`);
    fs.writeFileSync(file, Buffer.from(a.data, 'base64'));
    return `<audio_file label="${String(a.label ?? 'audio').replace(/"/g, '')}" path="${file.replace(/\\/g, '/')}">Open this file with your file viewer (read_file) to hear it before answering. It is audio, not text.</audio_file>`;
  }).join('\n');
}

function promptBlocks(s, { text, audio, images }) {
  const preamble = s.preamble ? `<instructions>\n${s.preamble}\n</instructions>` : '';
  s.preamble = '';
  const blocks = [{ type: 'text', text: [preamble, stageAudio(s, audio), text].filter(Boolean).join('\n\n') }];
  for (const img of images ?? []) blocks.push({ type: 'image', mimeType: img.mimeType, data: img.data });
  return blocks;
}

/** Run one prompt, streaming ACP updates to `emit`. Resolves with the stop reason and usage. */
async function runPrompt(s, input, emit) {
  const listener = (u) => {
    switch (u.sessionUpdate) {
      case 'agent_message_chunk': if (u.content?.type === 'text') emit({ t: 'text', d: u.content.text }); break;
      case 'agent_thought_chunk': if (u.content?.type === 'text') emit({ t: 'thought', d: u.content.text }); break;
      case 'tool_call':
        // Vibe's own tools are surfaced through the MCP call itself; show the rest as activity.
        // (agy also reads each MCP tool's schema file first; that is bookkeeping, not activity.)
        if (u.name !== 'call_mcp_tool' && !/[\\/]mcp[\\/]vibe(_[0-9a-f]+)?[\\/]/.test(JSON.stringify([u.title, u.rawInput, u.locations]))) emit({ t: 'activity', d: u.title ?? u.name });
        break;
      case 'usage_update': emit({ t: 'context', used: u.used, size: u.size }); break;
      case '_exit': emit({ t: 'error', error: 'Antigravity stopped unexpectedly. Try again.' }); break;
      default: break;
    }
  };
  acp.listeners.set(s.acpId, listener);
  s.used = Date.now();
  try {
    s.turn = acp.request('session/prompt', { sessionId: s.acpId, prompt: promptBlocks(s, input) });
    // A steering prompt takes over the running turn: the earlier request returns at once
    // and the newest one carries the rest of the turn.
    for (;;) {
      const turn = s.turn;
      let result;
      try { result = await turn; } catch (e) { if (s.turn === turn) throw e; continue; }
      if (s.turn === turn) return { stopReason: result?.stopReason, usage: result?.usage };
    }
  } finally {
    s.turn = null;
    s.used = Date.now();
    if (acp.listeners.get(s.acpId) === listener) acp.listeners.delete(s.acpId);
  }
}

// ---------------------------------------------------------------- plan limits

let usageCache = null; // { at, promise }

/** The plan's 5-hour and weekly limits from `agy usage --json` (agy 1.5.22+). */
function readUsage() {
  if (usageCache && Date.now() - usageCache.at < 60_000) return usageCache.promise;
  const promise = new Promise((resolve) => {
    const child = spawn(AGY, ['usage', '--json'], { cwd: WORK, env: AGY_ENV, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
    let out = '';
    let err = '';
    const timer = setTimeout(() => child.kill(), 30_000);
    child.stdout.on('data', (d) => { if (out.length < 256 * 1024) out += d; });
    child.stderr.on('data', (d) => { if (err.length < 16 * 1024) err += d; });
    child.on('error', () => resolve({ limits: [], note: 'Could not read your plan limits.' }));
    child.on('close', (code) => {
      clearTimeout(timer);
      if (code !== 0) {
        resolve({ limits: [], note: /please sign in/i.test(err) ? 'Sign in to see your plan limits.' : /unexpected argument "usage"/.test(err) ? 'Update Antigravity to see your plan limits.' : 'Could not read your plan limits.' });
        return;
      }
      try {
        const parsed = JSON.parse(out.trim());
        const limits = [];
        for (const group of parsed?.command?.data?.groups ?? []) {
          for (const b of group.buckets ?? []) {
            if (!Number.isFinite(b.remaining_fraction)) continue;
            const reset = Date.parse(b.reset_time ?? '');
            // An untouched window reports the Unix epoch: it has not started yet.
            limits.push({ group: group.name ?? 'Antigravity', window: b.window ?? b.id, remaining: Math.max(0, Math.min(1, b.remaining_fraction)), resetsAt: reset > 0 ? new Date(reset).toISOString() : null, ...(b.disabled ? { disabled: true } : {}) });
          }
        }
        resolve({ limits });
      } catch {
        resolve({ limits: [], note: 'Could not read your plan limits.' });
      }
    });
  });
  usageCache = { at: Date.now(), promise };
  return promise;
}

/** Explain a used-up quota with when it comes back. */
async function quotaMessage() {
  usageCache = null;
  const { limits } = await readUsage();
  const out = limits.filter((l) => /gemini/i.test(l.group) && !l.disabled && l.remaining <= 0.001 && l.resetsAt).sort((a, b) => Date.parse(b.resetsAt) - Date.parse(a.resetsAt))[0];
  const when = out ? ` It resets ${new Date(out.resetsAt).toLocaleString([], { weekday: 'short', hour: 'numeric', minute: '2-digit' })}.` : '';
  return `You have reached your Antigravity limit for now.${when} Lighter models (Hydrogen) and lower thinking use less.`;
}

// ---------------------------------------------------------------- MCP endpoint (agy -> bridge)

async function handleMcp(s, msg) {
  if (msg.method === 'initialize') return { protocolVersion: msg.params?.protocolVersion ?? '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'vibe', version: VERSION } };
  if (msg.method === 'tools/list') return { tools: mcpTools(s.tools) };
  if (msg.method === 'ping') return {};
  if (msg.method !== 'tools/call') throw Object.assign(new Error(`Unsupported method ${msg.method}`), { code: -32601 });
  const { name, arguments: args } = msg.params ?? {};
  if (!s.stream) return { isError: true, content: [{ type: 'text', text: 'The Vibe studio is not connected to this session.' }] };
  const id = randomUUID();
  const result = await new Promise((resolve) => {
    s.calls.set(id, resolve);
    s.stream({ t: 'tool', id, name, args: args ?? {} });
  });
  const isError = !!result && typeof result === 'object' && 'error' in result;
  return { isError, content: [{ type: 'text', text: JSON.stringify(result) }] };
}

// ---------------------------------------------------------------- HTTP

function cors(req, res) {
  const origin = req.headers.origin;
  if (originAllowed(origin)) {
    res.setHeader('Access-Control-Allow-Origin', origin);
    res.setHeader('Vary', 'Origin');
    res.setHeader('Access-Control-Allow-Headers', 'authorization, content-type');
    res.setHeader('Access-Control-Allow-Methods', 'GET, POST, DELETE, OPTIONS');
    // Chrome's Private Network Access preflight for public sites calling loopback.
    if (req.headers['access-control-request-private-network']) res.setHeader('Access-Control-Allow-Private-Network', 'true');
  }
}

async function body(req, limit = 64 * 1024 * 1024) {
  let size = 0;
  const chunks = [];
  for await (const c of req) {
    size += c.length;
    if (size > limit) throw Object.assign(new Error('Request too large'), { status: 413 });
    chunks.push(c);
  }
  return chunks.length ? JSON.parse(Buffer.concat(chunks).toString('utf8')) : {};
}

const json = (res, status, data) => { res.writeHead(status, { 'content-type': 'application/json' }); res.end(JSON.stringify(data)); };

function explain(e) {
  const msg = String(e?.message ?? e);
  // -32000 is ACP's "authentication required"; agy 1.5 says "No browser is available here" when it cannot sign in.
  if (e?.code === -32000 || /No browser is available here|unauthenticated|authentication required|not (signed|logged) in|please sign in/i.test(msg)) return { status: 401, error: SIGN_IN };
  if (/SUBSCRIPTION_REQUIRED/i.test(msg)) return { status: 402, error: 'This Google account has no Antigravity plan. Check your Google AI subscription.' };
  if (/VALIDATION_REQUIRED/i.test(msg)) return { status: 403, error: 'Google wants you to verify your account. Open Antigravity, follow its prompt, then try again.' };
  if (/QUOTA_EXHAUSTED|RESOURCE_EXHAUSTED|\b429\b/i.test(msg)) return { status: 429, error: 'Your Antigravity limit is used up for now. Try a lighter model or wait for it to reset.' };
  return { status: e?.status ?? 500, error: msg.slice(0, 500) };
}

/** A finished prompt as a stream event; a refusal is how agy reports a used-up quota. */
async function finished(done) {
  if (done.stopReason === 'refusal') return { t: 'error', status: 429, error: await quotaMessage() };
  return { t: 'done', ...done };
}

async function route(req, res) {
  const url = new URL(req.url, `http://127.0.0.1:${PORT}`);
  const parts = url.pathname.split('/').filter(Boolean);

  // agy -> bridge MCP traffic; no browser origin, authenticated by an unguessable path.
  if (parts[0] === 'mcp') {
    if (parts[1] !== MCP_SECRET) return json(res, 404, {});
    const s = sessions.get(parts[2]);
    if (req.method !== 'POST' || !s) return json(res, 405, {});
    const msg = await body(req);
    if (msg.id === undefined) { res.writeHead(202).end(); return; }
    try { return json(res, 200, { jsonrpc: '2.0', id: msg.id, result: await handleMcp(s, msg) }); }
    catch (e) { return json(res, 200, { jsonrpc: '2.0', id: msg.id, error: { code: e.code ?? -32603, message: String(e.message) } }); }
  }

  cors(req, res);
  if (req.method === 'OPTIONS') { res.writeHead(originAllowed(req.headers.origin) ? 204 : 403).end(); return; }
  if (req.headers.origin && !originAllowed(req.headers.origin)) return json(res, 403, { error: 'This site is not allowed to use Vibe Bridge.' });
  if (req.headers.authorization !== `Bearer ${TOKEN}`) return json(res, 401, { error: 'Pair the studio with this bridge: paste the token it printed into Settings → AI.' });

  if (parts[0] !== 'v1') return json(res, 404, { error: 'Not found' });
  const [, resource, id, action] = parts;

  if (resource === 'status' && req.method === 'GET') {
    // A throwaway session reveals the account tier and model list.
    if (!catalog) await closeSession(await openAcpSession({}));
    return json(res, 200, { bridge: VERSION, agy: acp.version, tier: catalog.tier, models: catalog.models, defaultModel: catalog.defaultModel, steer: acp.steers });
  }

  if (resource === 'usage' && req.method === 'GET') return json(res, 200, await readUsage());

  if (resource === 'sessions' && !id && req.method === 'POST') {
    const { system, tools, model, thought } = await body(req);
    const s = await openAcpSession({ system, tools: tools ?? [] });
    try { await configure(s, { model, thought }); } catch (e) { await closeSession(s); throw e; }
    return json(res, 200, { session: s.local });
  }

  const s = id ? sessions.get(id) : null;
  if (resource === 'sessions' && id && !s) return json(res, 404, { error: 'Session expired. Start the request again.' });

  if (resource === 'sessions' && action === 'prompt' && req.method === 'POST') {
    const { text, audio, images, model, thought } = await body(req);
    if (s.stream) return json(res, 409, { error: 'This chat is already running.' });
    await configure(s, { model, thought });
    res.writeHead(200, { 'content-type': 'application/x-ndjson', 'cache-control': 'no-store' });
    const emit = (event) => { if (!res.writableEnded) res.write(JSON.stringify(event) + '\n'); };
    s.stream = emit;
    // If the studio goes away mid-run, stop the model instead of letting it act blind.
    res.on('close', () => {
      if (s.stream !== emit) return;
      s.stream = null;
      for (const resolve of s.calls.values()) resolve({ error: 'The studio disconnected.' });
      s.calls.clear();
      acp.send({ method: 'session/cancel', params: { sessionId: s.acpId } });
    });
    try {
      emit(await finished(await runPrompt(s, { text, audio, images }, emit)));
    } catch (e) {
      emit({ t: 'error', ...explain(e) });
    } finally {
      if (s.stream === emit) s.stream = null;
      res.end();
    }
    return;
  }

  // Steer the running turn without waiting for it to finish.
  if (resource === 'sessions' && action === 'steer' && req.method === 'POST') {
    const { text, audio } = await body(req);
    if (!s.turn || !acp.steers) return json(res, 409, { error: 'Nothing to steer; send it as the next message.' });
    s.turn = acp.request('session/prompt', { sessionId: s.acpId, prompt: promptBlocks(s, { text, audio }) });
    s.turn.catch(() => {});
    return json(res, 200, { ok: true });
  }

  if (resource === 'sessions' && action === 'tool-result' && req.method === 'POST') {
    const { call, result } = await body(req);
    const resolve = s.calls.get(call);
    if (!resolve) return json(res, 404, { error: 'No pending tool call with that id.' });
    s.calls.delete(call);
    resolve(result ?? {});
    return json(res, 200, { ok: true });
  }

  if (resource === 'sessions' && action === 'cancel' && req.method === 'POST') {
    acp.send({ method: 'session/cancel', params: { sessionId: s.acpId } });
    for (const resolve of s.calls.values()) resolve({ error: 'Stopped by the user.' });
    s.calls.clear();
    return json(res, 200, { ok: true });
  }

  if (resource === 'sessions' && id && !action && req.method === 'DELETE') {
    await closeSession(s);
    return json(res, 200, { ok: true });
  }

  // One-shot generation (listening, auditions, suggestions): a fresh session without Vibe tools.
  if (resource === 'generate' && req.method === 'POST') {
    const { system, text, audio, model, thought } = await body(req);
    const one = await openAcpSession({ system });
    let out = '';
    const timer = setTimeout(() => acp.send({ method: 'session/cancel', params: { sessionId: one.acpId } }), 180_000);
    try {
      await configure(one, { model, thought });
      const done = await runPrompt(one, { text, audio }, (e) => { if (e.t === 'text' && out.length < 128_000) out += e.d; });
      if (done.stopReason === 'refusal') throw Object.assign(new Error(await quotaMessage()), { status: 429 });
      if (done.stopReason === 'cancelled') throw Object.assign(new Error('Antigravity took too long to answer.'), { status: 504 });
      return json(res, 200, { text: out.trim(), usage: done.usage, stopReason: done.stopReason });
    } finally {
      clearTimeout(timer);
      await closeSession(one);
    }
  }

  return json(res, 404, { error: 'Not found' });
}

const server = http.createServer((req, res) => {
  route(req, res).catch((e) => {
    const { status, error } = e?.status === 429 || e?.status === 504 || e?.status === 400 ? { status: e.status, error: e.message } : explain(e);
    if (!res.headersSent) json(res, status, { error });
    else res.end();
  });
});
server.requestTimeout = 0;
server.headersTimeout = 60_000;

// Close chats the studio abandoned (closed tab, crash), then let agy go when idle.
setInterval(() => {
  const now = Date.now();
  for (const s of sessions.values()) if (!s.stream && !s.turn && now - s.used > SESSION_IDLE_MS) void closeSession(s);
  if (closed.size) acp.recycle();
}, 60_000).unref();

server.listen(PORT, '127.0.0.1', async () => {
  sweepAll();
  console.log(`Vibe Bridge ${VERSION} on http://127.0.0.1:${PORT}`);
  console.log(`Antigravity: ${AGY}`);
  try {
    await closeSession(await openAcpSession({}));
    console.log(`Signed in${catalog.tier ? ` · ${catalog.tier}` : ''} · ${catalog.models.length} models · Antigravity ${acp.version ?? ''}`.trim());
  } catch (e) {
    console.log(`Antigravity is not ready: ${explain(e).error}`);
  }
  const pair = `${STUDIO}#bridge=${encodeURIComponent(`${PORT}:${TOKEN}`)}`;
  console.log(`\nPair the studio by opening:\n  ${pair}\n\nor paste this token into Settings → AI → Google AI Pro:\n  ${PORT}:${TOKEN}\n\nKeep this window open while you use the Producer. Ctrl+C to stop.`);
});

server.on('error', (e) => {
  console.error(e.code === 'EADDRINUSE' ? `Port ${PORT} is in use. Is the bridge already running? Use --port to pick another.` : e.message);
  process.exit(1);
});

const shutdown = () => {
  try { acp.proc?.kill(); } catch { /* already gone */ }
  process.exit(0);
};
process.on('SIGINT', shutdown);
process.on('SIGTERM', shutdown);
