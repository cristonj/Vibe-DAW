import test from 'node:test';
import assert from 'node:assert/strict';
import { parseLink, execute, exchange } from './channel.mjs';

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
