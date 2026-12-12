'use strict';
/** Unit tests for the operator-correction preview-refusal oracle (node:test
 * builtins only). The pure matchers are exercised over their contract; the
 * CDP binding is exercised through a scripted fake session, asserting the
 * observable published records and listener binding — never helper
 * internals. No browser, no network, no credentials, no timeouts. */

const { test } = require('node:test');
const assert = require('node:assert/strict');
const {
  attach,
  classifyActionRequest,
  classifyActionResponse,
  classifyLogEntry,
  isWitnessConsoleRecord,
  isExpectedRefusalRecord,
  canonicalRevision,
  EXPECTED_CODE,
} = require('./operator_correction_observer.cjs');

const ORIGIN = 'http://127.0.0.1:8443';
const EXPECTED = { origin: ORIGIN, work: 'fixture-work', task: 'task' };
const VALID_QUERY = 'work=fixture-work&task=task&revision=2';
const VALID_BODY = JSON.stringify({ failure: { code: EXPECTED_CODE, detail: 'unused' } });
const settle = () => new Promise(resolve => setImmediate(resolve));

/** Construct only the declared synthetic preview URL; no request is sent. */
function previewURL(query = VALID_QUERY) {
  return `${ORIGIN}/api/v1/action?${query}`;
}

/** Script CDP events and body-read outcomes; missing bodies reject, not empty success. */
function fakeClient() {
  const listeners = new Map();
  const bodies = [];
  return {
    bodies,
    on(event, handler) {
      if (!listeners.has(event)) listeners.set(event, []);
      listeners.get(event).push(handler);
    },
    off(event, handler) {
      const list = listeners.get(event) || [];
      const at = list.indexOf(handler);
      if (at >= 0) list.splice(at, 1);
    },
    listenerCount(event) {
      return (listeners.get(event) || []).length;
    },
    emit(event, params) {
      for (const handler of [...(listeners.get(event) || [])]) handler(params);
    },
    send(method) {
      if (method === 'Network.getResponseBody') {
        const body = bodies.shift();
        return body ? Promise.resolve(body) : Promise.reject(new Error('fixture: no buffered body'));
      }
      return Promise.resolve({});
    },
    detach() {
      return Promise.resolve({});
    },
  };
}

/** Supply the exact session/evaluate interface without opening a browser. */
function fakePage(client) {
  return { createCDPSession: async () => client, evaluate: async () => {} };
}

const CFG = { address: '127.0.0.1:8443', work: 'fixture-work', task: 'task' };

/** Queue a body before synchronous events; explicit undefined models read failure. */
function emitExpectedRefusal(client, requestId = 'n-1', status = 409, bodyText) {
  if (arguments.length < 4) bodyText = VALID_BODY;
  if (bodyText !== undefined) client.bodies.push({ body: bodyText, base64Encoded: false });
  client.emit('Network.requestWillBeSent', {
    requestId,
    request: { method: 'GET', url: previewURL() },
  });
  client.emit('Network.responseReceived', { requestId, response: { status } });
  client.emit('Network.loadingFinished', { requestId });
  client.emit('Log.entryAdded', {
    entry: { source: 'network', level: 'error', networkRequestId: requestId },
  });
}

test('the exact expected refusal request and response classify as expected', () => {
  assert.deepEqual(classifyActionRequest({ method: 'GET', url: previewURL() }, EXPECTED), { ok: true });
  assert.deepEqual(classifyActionResponse({ status: 409, bodyText: VALID_BODY }), { ok: true });
});

test('request deviations fail closed with a known reason', () => {
  const cases = [
    ['wrong-method', { method: 'POST', url: previewURL() }],
    ['wrong-method', { url: previewURL() }],
    ['wrong-path', { method: 'GET', url: `${ORIGIN}/api/v1/task-corrections?${VALID_QUERY}` }],
    ['cross-origin', { method: 'GET', url: `http://other-host.example:9/api/v1/action?${VALID_QUERY}` }],
    ['foreign-work', { method: 'GET', url: previewURL('work=other-work&task=task&revision=2') }],
    ['foreign-task', { method: 'GET', url: previewURL('work=fixture-work&task=other-task&revision=2') }],
    ['duplicate-param', { method: 'GET', url: previewURL('work=fixture-work&work=fixture-work&task=task&revision=2') }],
    ['duplicate-param', { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=2&revision=3') }],
    ['unknown-param', { method: 'GET', url: previewURL(`${VALID_QUERY}&lang=en`) }],
    ['unknown-param', { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=2&foo=1') }],
    ['missing-param', { method: 'GET', url: previewURL('work=fixture-work&task=task') }],
    ['missing-param', { method: 'GET', url: `${ORIGIN}/api/v1/action` }],
    ['malformed-revision', { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=02') }],
    ['malformed-revision', { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=+2') }],
    ['malformed-revision', { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=2e3') }],
    ['malformed-revision', { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=2.0') }],
    ['malformed-revision', { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=-1') }],
    ['malformed-revision', { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=') }],
  ];
  for (const [reason, candidate] of cases) {
    assert.deepEqual(classifyActionRequest(candidate, EXPECTED), { ok: false, reason }, reason);
  }
});

test('canonical revisions are accepted only within the safe integer range', () => {
  for (const good of ['0', '2', '9007199254740991']) assert.equal(canonicalRevision(good), true, good);
  for (const bad of ['', '02', '+2', '-1', '2.0', '2e3', ' 2', '0x2', '9007199254740992', 'ten', null, undefined, 2]) {
    assert.equal(canonicalRevision(bad), false, String(bad));
  }
});

test('response deviations and body-read failures fail closed', () => {
  assert.deepEqual(classifyActionResponse({ status: 200, bodyText: VALID_BODY }), { ok: false, reason: 'wrong-status' });
  assert.deepEqual(classifyActionResponse({ status: 409, bodyText: '{"failure":{"code":"unexpected-code"}}' }), { ok: false, reason: 'wrong-code' });
  assert.deepEqual(classifyActionResponse({ status: 409, bodyText: '{"failure":' }), { ok: false, reason: 'malformed-body' });
  assert.deepEqual(classifyActionResponse({ status: 409, bodyText: '[]' }), { ok: false, reason: 'wrong-code' });
  assert.deepEqual(classifyActionResponse({ status: 409 }), { ok: false, reason: 'body-read-failed' });
  assert.deepEqual(classifyActionResponse({ status: 409, bodyText: VALID_BODY, bodyError: new Error('fixture') }), { ok: false, reason: 'body-read-failed' });
});

test('log entries without a correlatable network request id fail closed', () => {
  assert.deepEqual(classifyLogEntry({ source: 'network', networkRequestId: 'n-1' }), { ok: true });
  assert.deepEqual(classifyLogEntry({ source: 'network' }), { ok: false, reason: 'missing-request-id' });
  assert.deepEqual(classifyLogEntry({ source: 'network', networkRequestId: '' }), { ok: false, reason: 'missing-request-id' });
  assert.deepEqual(classifyLogEntry({ source: 'security', networkRequestId: 'n-1' }), { ok: false, reason: 'unknown' });
  assert.deepEqual(classifyLogEntry(undefined), { ok: false, reason: 'unknown' });
});

test('published-record predicates separate witnesses, refusals and failures', () => {
  assert.equal(isWitnessConsoleRecord({ kind: 'console-error', phase: 'witness' }), true);
  assert.equal(isWitnessConsoleRecord({ kind: 'console-error', phase: 'normal' }), false);
  assert.equal(isWitnessConsoleRecord({ kind: 'console-error', phase: 'drain' }), false);
  assert.equal(isWitnessConsoleRecord({ kind: 'network-error', phase: 'witness' }), false);
  assert.equal(isExpectedRefusalRecord({ kind: 'expected-preview-refusal' }), true);
  assert.equal(isExpectedRefusalRecord({ kind: 'network-error', reason: 'expected-preview-refusal' }), false);
});

test('binding: expected refusal yields exactly one safe record, then detaches', async () => {
  const client = fakeClient();
  const consoleErrors = [], refusals = [], networkErrors = [];
  const observer = await attach(fakePage(client), 'case', { ...CFG, consoleErrors, refusals, networkErrors });
  emitExpectedRefusal(client);
  await settle();
  assert.deepEqual(refusals, [{ label: 'case', phase: 'normal', kind: 'expected-preview-refusal' }]);
  assert.deepEqual(networkErrors, []);
  assert.deepEqual(consoleErrors, []);
  await observer.finish();
  assert.equal(client.listenerCount('Network.requestWillBeSent'), 0);
  assert.equal(client.listenerCount('Log.entryAdded'), 0);
  assert.equal(client.listenerCount('Runtime.consoleAPICalled'), 0);
  assert.equal(observer.summary().expected_preview_refusals, 1);
  assert.equal(observer.summary().unexpected_network_errors, 0);
});

test('binding: base64-encoded bodies are decoded only for strict matching', async () => {
  const client = fakeClient();
  const refusals = [], networkErrors = [];
  const observer = await attach(fakePage(client), 'case', { ...CFG, refusals, networkErrors });
  client.bodies.push({ body: Buffer.from(VALID_BODY).toString('base64'), base64Encoded: true });
  emitExpectedRefusal(client, 'n-1', 409, undefined);
  await settle();
  assert.deepEqual(refusals, [{ label: 'case', phase: 'normal', kind: 'expected-preview-refusal' }]);
  assert.deepEqual(networkErrors, []);
  await observer.finish();
});

test('binding: wrong status, wrong code and failed body reads stay failures', async () => {
  const cases = [
    [200, VALID_BODY, 'wrong-status'],
    [409, '{"failure":{"code":"unexpected-code"}}', 'wrong-code'],
    [409, undefined, 'body-read-failed'],
  ];
  for (const [status, bodyText, reason] of cases) {
    const client = fakeClient();
    const networkErrors = [];
    const observer = await attach(fakePage(client), 'case', { ...CFG, networkErrors });
    emitExpectedRefusal(client, 'n-1', status, bodyText);
    await settle();
    assert.deepEqual(networkErrors, [
      { label: 'case', phase: 'normal', kind: 'network-error', reason },
    ]);
    if (reason === 'body-read-failed') {
      await assert.rejects(observer.finish(), error => error.message === 'observer-body-read-failed'
        && error.cause.message === 'fixture: no buffered body');
    } else await observer.finish();
  }
});

test('binding: query deviations surface as failures from real event traffic', async () => {
  const client = fakeClient();
  const networkErrors = [];
  const observer = await attach(fakePage(client), 'case', { ...CFG, networkErrors });
  client.emit('Network.requestWillBeSent', {
    requestId: 'n-1',
    request: { method: 'GET', url: previewURL('work=other-work&task=task&revision=2') },
  });
  client.emit('Network.responseReceived', { requestId: 'n-1', response: { status: 409 } });
  client.emit('Network.loadingFinished', { requestId: 'n-1' });
  client.emit('Log.entryAdded', { entry: { source: 'network', level: 'error', networkRequestId: 'n-1' } });
  client.bodies.push({ body: VALID_BODY, base64Encoded: false });
  await settle();
  assert.deepEqual(networkErrors, [
    { label: 'case', phase: 'normal', kind: 'network-error', reason: 'foreign-work' },
  ]);
  await observer.finish();
});

test('binding: missing id, non-network source, unlinked and broken loads fail closed', async () => {
  const client = fakeClient();
  const networkErrors = [];
  const observer = await attach(fakePage(client), 'case', { ...CFG, networkErrors });
  client.emit('Log.entryAdded', { entry: { source: 'network', level: 'error' } });
  client.emit('Log.entryAdded', { entry: { source: 'security', level: 'error', networkRequestId: 'n-2' } });
  client.emit('Log.entryAdded', { entry: { source: 'network', level: 'error', networkRequestId: 'n-3' } });
  client.emit('Log.entryAdded', { entry: { source: 'network', level: 'error', networkRequestId: 'n-4' } });
  client.emit('Network.requestWillBeSent', { requestId: 'n-4', request: { method: 'GET', url: previewURL() } });
  client.emit('Network.responseReceived', { requestId: 'n-4', response: { status: 409 } });
  client.emit('Network.loadingFailed', { requestId: 'n-4' });
  await observer.finish();
  assert.deepEqual([...networkErrors.map(r => r.reason)].sort(),
    ['body-read-failed', 'missing-request-id', 'unknown', 'unknown']);
  assert.ok(networkErrors.every(r => r.label === 'case' && r.kind === 'network-error'));
});

test('binding: contradictory traffic for one requestId fails closed as unknown', async () => {
  const client = fakeClient();
  const networkErrors = [];
  const observer = await attach(fakePage(client), 'case', { ...CFG, networkErrors });
  client.emit('Network.requestWillBeSent', { requestId: 'n-1', request: { method: 'GET', url: previewURL() } });
  client.emit('Network.requestWillBeSent', {
    requestId: 'n-1',
    request: { method: 'GET', url: previewURL('work=fixture-work&task=task&revision=3') },
  });
  client.emit('Network.responseReceived', { requestId: 'n-1', response: { status: 409 } });
  client.emit('Network.loadingFinished', { requestId: 'n-1' });
  client.emit('Log.entryAdded', { entry: { source: 'network', level: 'error', networkRequestId: 'n-1' } });
  await observer.finish();
  assert.deepEqual(networkErrors, [
    { label: 'case', phase: 'normal', kind: 'network-error', reason: 'unknown' },
  ]);
});

test('binding: application console errors stay failures; other types are ignored', async () => {
  const client = fakeClient();
  const consoleErrors = [];
  const observer = await attach(fakePage(client), 'app', { ...CFG, consoleErrors });
  client.emit('Runtime.consoleAPICalled', { type: 'log', args: [] });
  client.emit('Runtime.consoleAPICalled', { type: 'warning', args: [] });
  client.emit('Runtime.consoleAPICalled', { type: 'error', args: [{ type: 'string', value: 'secret-console-text' }] });
  assert.deepEqual(consoleErrors, [{ label: 'app', phase: 'normal', kind: 'console-error' }]);
  assert.ok(!JSON.stringify(consoleErrors).includes('secret-console-text'));
  assert.equal(observer.summary().unexpected_console_errors, 1);
  await observer.finish();
});

test('binding: blank-page console.error witness is positive exactly once', async () => {
  const client = fakeClient();
  const consoleErrors = [];
  const observer = await attach(fakePage(client), 'wit', { ...CFG, consoleErrors });
  const pending = observer.witness();
  client.emit('Runtime.consoleAPICalled', { type: 'error', args: [] });
  const result = await pending;
  assert.equal(result.ok, true);
  assert.deepEqual(consoleErrors, [{ label: 'wit', phase: 'witness', kind: 'console-error' }]);
  assert.equal(observer.summary().console_witnesses, 1);
  await observer.finish();
});

test('binding: a second error inside the witness window fails the witness', async () => {
  const client = fakeClient();
  const observer = await attach(fakePage(client), 'wit', { ...CFG });
  const pending = observer.witness();
  client.emit('Runtime.consoleAPICalled', { type: 'error', args: [] });
  client.emit('Runtime.consoleAPICalled', { type: 'error', args: [] });
  const result = await pending;
  assert.equal(result.ok, false);
  await observer.finish();
});

test('binding: published records never retain URLs, queries, bodies or console text', async () => {
  const client = fakeClient();
  const consoleErrors = [], refusals = [], networkErrors = [];
  const observer = await attach(fakePage(client), 'case', { ...CFG, consoleErrors, refusals, networkErrors });
  emitExpectedRefusal(client);
  client.emit('Log.entryAdded', { entry: { source: 'network', level: 'error' } });
  client.emit('Runtime.consoleAPICalled', { type: 'error', args: [{ type: 'string', value: 'leak-me' }] });
  await settle();
  await observer.finish();
  assert.equal(refusals.length, 1);
  assert.equal(networkErrors.length, 1);
  assert.equal(consoleErrors.length, 1);
  const published = JSON.stringify({ consoleErrors, refusals, networkErrors });
  for (const secret of [VALID_QUERY, 'work=', 'revision', '/api/v1', VALID_BODY, EXPECTED_CODE, '409', 'GET', 'leak-me']) {
    assert.ok(!published.includes(secret), `published record leaked "${secret}"`);
  }
});

test('attach fails closed on missing cfg fields or a non-page object', async () => {
  await assert.rejects(attach(fakePage(fakeClient()), 'x', { address: CFG.address, work: 'w' }), TypeError);
  await assert.rejects(attach(fakePage(fakeClient()), 'x', { address: CFG.address, task: 'task' }), TypeError);
  await assert.rejects(attach({ createCDPSession: 1 }, 'x', { ...CFG }), TypeError);
});

test('binding: detach failures propagate and finish never retries', async () => {
  const client = fakeClient();
  const original = new Error('fixture: detach refused'); let detaches = 0;
  client.detach = () => { detaches++; return Promise.reject(original); };
  const observer = await attach(fakePage(client), 'case', { ...CFG });
  const first = await observer.finish().catch(error => error);
  assert.equal(first.cause, original);
  const again = await observer.finish().catch(error => error);
  assert.equal(again, first); // same failure, never an empty success or a retry
  assert.equal(detaches, 1);
});

test('prototype names are unknown query fields, not invisible keys', () => {
  for (const key of ['__proto__', 'constructor', 'toString']) {
    assert.deepEqual(classifyActionRequest({method:'GET',url:previewURL(VALID_QUERY+'&'+key+'=x')},EXPECTED),
      {ok:false,reason:'unknown-param'});
  }
});

test('non-error browser logs stay outside the error oracle', async () => {
  const client=fakeClient(), observer=await attach(fakePage(client),'logs',CFG);
  for (const level of ['verbose','info','warning']) client.emit('Log.entryAdded',{entry:{source:'network',level}});
  await observer.finish();
  assert.equal(observer.summary().unexpected_network_errors,0);
});

test('one verified refusal never absorbs a duplicate network error', async () => {
  const client=fakeClient(), observer=await attach(fakePage(client),'duplicate',CFG);
  emitExpectedRefusal(client);
  client.emit('Log.entryAdded',{entry:{source:'network',level:'error',networkRequestId:'n-1'}});
  await observer.finish();
  assert.equal(observer.summary().expected_preview_refusals,1);
  assert.deepEqual(observer.records.network.map(r=>r.reason),['duplicate-network-error']);
});

test('a queued application error at the CDP fence remains visible', async () => {
  const client=fakeClient(), original=client.send; let injected=false;
  client.send=function(method,...args){
    if(method==='Runtime.evaluate'&&!injected){injected=true;client.emit('Runtime.consoleAPICalled',{type:'error'});}
    return original.call(this,method,...args);
  };
  const observer=await attach(fakePage(client),'fence',CFG);
  await observer.finish();
  assert.equal(observer.summary().unexpected_console_errors,1);
});

test('partial attachment failure keeps the primary and detach cause', async () => {
  const client=fakeClient(), original=client.send;
  const primary=new Error('fixture enable failed'), cleanup=new Error('fixture detach failed');
  client.send=function(method,...args){return method==='Log.enable'?Promise.reject(primary):original.call(this,method,...args);};
  client.detach=()=>Promise.reject(cleanup);
  await assert.rejects(attach(fakePage(client),'attach',CFG),error=>error instanceof AggregateError
    &&error.errors[0]===primary&&error.errors[1]===cleanup);
  assert.equal(client.listenerCount('Network.requestWillBeSent'),0);
  assert.equal(client.listenerCount('Log.entryAdded'),0);
});

for (const timing of ['after-body', 'while-body-pending']) {
  for (const late of ['changed-status', 'foreign-request', 'failed-load']) {
    test(`a ${late} contradiction ${timing} never retains a clean verdict`, async () => {
      const client = fakeClient();
      let release;
      if (timing === 'while-body-pending') {
        const send = client.send;
        client.send = function (method, ...args) {
          return method === 'Network.getResponseBody'
            ? new Promise(resolve => { release = resolve; })
            : send.call(this, method, ...args);
        };
      }
      const observer = await attach(fakePage(client), late, CFG);
      emitExpectedRefusal(client);
      if (timing === 'after-body') await settle();
      if (late === 'changed-status') client.emit('Network.responseReceived', { requestId: 'n-1', response: { status: 500 } });
      if (late === 'foreign-request') client.emit('Network.requestWillBeSent', {
        requestId: 'n-1', request: { method: 'GET', url: previewURL('work=foreign&task=task&revision=2') },
      });
      if (late === 'failed-load') client.emit('Network.loadingFailed', { requestId: 'n-1' });
      if (release) release({ body: VALID_BODY, base64Encoded: false });
      await observer.finish();
      assert.ok(observer.summary().unexpected_network_errors > 0);
    });
  }
}
