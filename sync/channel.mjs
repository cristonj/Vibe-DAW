// Only a local process can own the ephemeral IPv4 loopback listener.
// The URL fragment is erased before loading authentication or third-party code.
export function parseLink(fragment) {
  const match = /^#([1-9]\d{3,4})\.([0-9a-f]{64})$/.exec(fragment);
  if (!match || Number(match[1]) < 1024 || Number(match[1]) > 65535) return null;
  const [, port, token] = match;
  return { endpoint: 'http://127.0.0.1:' + port + '/exchange', token, code: token.slice(0, 6).toUpperCase() };
}

export async function exchange(link, message, signal) {
  const response = await fetch(link.endpoint, {
    method: 'POST', mode: 'cors', credentials: 'omit', redirect: 'error', cache: 'no-store',
    headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + link.token },
    body: JSON.stringify(message), signal, keepalive: message.type === 'sleep' || message.type === 'bye',
  });
  if (!response.ok) throw new Error('Connection closed');
  if (link.token === 'VibeResume1') {
    const length = Number(response.headers.get('Content-Length'));
    if (!(length > 0 && length <= 512) || response.headers.has('Content-Encoding')) {
      throw new Error('Invalid pairing response');
    }
  }
  return response.json();
}

export async function execute(cmd, store, browser, uid) {
  switch (cmd.type) {
    case 'local':
      return { items: await browser.listLocal(uid) };
    case 'list':
      if (store) return { items: await store.list() };
      break;
    case 'open':
      if (cmd.local) return { file: await browser.openLocal(uid, cmd.id, cmd.revision) };
      if (store) return { file: await store.open(cmd.id, cmd.revision) };
      break;
    case 'save':
      if (store) return { item: await store.save(cmd) };
      break;
  }
  throw new Error('Connect a Vibe account to use cloud projects.');
}
