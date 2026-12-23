import test from 'node:test';
import assert from 'node:assert/strict';
import { parseLink, execute, exchange } from './channel.mjs';
import { persistenceFor, resumeLink } from './pairing.mjs';

test('a sign-in outlives the tab only when the computer is remembered', () => {
  const kinds = { local: 'local', session: 'session' };
  assert.equal(persistenceFor(true, kinds), 'local');
  assert.equal(persistenceFor(false, kinds), 'session');
});

test('browser verifies the desktop before sending an account or accepting a session', async t => {
  const key = await crypto.subtle.importKey('raw', new Uint8Array(32).fill(1),
    { name: 'HMAC', hash: 'SHA-256' }, false, ['sign', 'verify']);
  const device = { uid: 'user', version: 'test', key, port: 40819 };
  t.mock.method(crypto, 'getRandomValues', data => data.fill(2));
  let calls = 0;
  let proof = 'PpX+UgHTR9bdMmj1OuyXxB14zmxyXD4SONVuFlzsGlk=';
  t.mock.method(globalThis, 'fetch', async (url, opts) => {
    ++calls;
    assert.equal(url, 'http://127.0.0.1:40819/exchange');
    assert.equal(opts.headers.Authorization, 'Bearer VibeResume1');
    assert.deepEqual(JSON.parse(opts.body), {
      nonce: Buffer.alloc(32, 2).toString('base64'), proof: 'HnubjXVpi4BpoGqdokZaCTm0fkzLEiu+WHZ9iN1KVE0=',
    });
    const body = JSON.stringify({ type: 'resume', proof, nonce: Buffer.alloc(32, 3).toString('base64') });
    return new Response(body, { headers: { 'Content-Length': String(body.length) } });
  });
  await assert.rejects(resumeLink(device, 'other', 'test'));
  await assert.rejects(resumeLink(device, 'user', 'outdated'));
  await assert.rejects(resumeLink({ ...device, port: 80 }, 'user', 'test'));
  assert.equal(calls, 0);
  const resumed = await resumeLink(device, 'user', 'test');
  assert.equal(resumed.token, '5oFp1ovRZluF9/Ew2AIk20Dm83akiETdTIQy0Of3SV8=');
  proof = Buffer.alloc(32).toString('base64');
  await assert.rejects(resumeLink(device, 'user', 'test'), /Unknown desktop/);
});

test('pair links only target the local listener with an exact capability', () => {
  const token = 'ab'.repeat(32);
  assert.deepEqual(parseLink('#54783.' + token), {endpoint: 'http://127.0.0.1:54783/exchange',token,code:'ABABAB'});
  for (const port of ['443','1023','65536','evil','1234@evil','8000/path','01234']) {
    assert.equal(parseLink('#' + port + '.' + token), null);
  }
  assert.equal(parseLink('#4143.' + token + 'f'), null);
  assert.equal(parseLink('#4143.' + token.slice(2)), null);
});

test('session never follows redirects or attaches browser cookies', async t => {
  const link=parseLink('#54783.' + '45'.repeat(32));
  t.mock.method(globalThis,'fetch',async (url,opts)=>{
    assert.equal(url,link.endpoint);
    assert.equal(opts.redirect,'error');
    assert.equal(opts.credentials,'omit');
    assert.equal(opts.headers.Authorization, 'Bearer ' + link.token);
    return Response.json({type:'ready'});
  });
  assert.deepEqual(await exchange(link,{type:'hello'}),{type:'ready'});
});

test('browser recovery has no cloud operations or arbitrary commands', async () => {
  const local={listLocal:async uid=>{assert.equal(uid,null);return []}};
  assert.deepEqual(await execute({type:'local'},null,local,null), {items:[]});
  for (const type of ['open','save','list','del','prefs','token','account']) {
    await assert.rejects(execute({type},null,local,null));
  }
});
