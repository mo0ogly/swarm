'use strict';
/** Browser test oracle for the expected operator-correction preview refusal.
 *
 * The cockpit legitimately refuses its action preview with HTTP 409 and
 * failure.code "task-review-submission-required". Chrome surfaces that as a
 * synthetic network console message: over CDP it arrives through
 * Log.entryAdded (source "network") carrying an optional networkRequestId,
 * not through Runtime.consoleAPICalled. The previous page.on('console')
 * oracle conflated it with application console.error calls and failed the
 * run on a legitimate refusal. This oracle separates the two sources and
 * verifies the refusal structurally against the real traffic:
 *
 *   - Runtime.consoleAPICalled type "error": application console errors and
 *     the blank-page witness, recorded content-free as {label,phase,kind}.
 *     Application errors in the normal phase remain failures.
 *   - Log.entryAdded source "network": correlated over the Network domain by
 *     networkRequestId to the actual request, which must be exactly
 *     GET <same-origin>/api/v1/action with exactly one "work", one "task"
 *     and one "revision" query key and no others, the expected work and task
 *     values, a canonical safe numeric revision, actual status 409, and a
 *     JSON body decoding to failure.code === "task-review-submission-required".
 *
 * Fail-closed: wrong method/path/origin/status/code, foreign work or task,
 * duplicate/unknown/missing query keys, malformed revisions, missing
 * networkRequestId, failed loads, body-read failures, contradictory events
 * and entries that never correlate are all published as failures with a
 * known reason. Nothing is ignored by phase, no exception text is matched,
 * and there is no timeout, retry or cap anywhere.
 *
 * Published records carry only kind/label/phase/known-reason. Raw URLs,
 * query strings, bodies and console text exist only in local variables used
 * for strict matching and are never copied into any record or artifact.
 * Credentials are never read by this module.
 *
 * CDP uncertainties, stated explicitly:
 *   - Correlation assumes LogEntry.networkRequestId is the same identifier
 *     the Network domain uses for the request. If a platform build disagrees,
 *     entries never correlate and finish() reports them as reason "unknown"
 *     (a failure); they can never become a silent pass.
 *   - Ordering of Log.entryAdded, the Network events and body availability
 *     is not guaranteed; finish() re-correlates, drains all pending reads
 *     and sweeps anything still unsettled to "unknown".
 *   - Network.getResponseBody can fail for evicted or preloaded bodies; that
 *     is published as reason "body-read-failed".
 *   - If a platform ever duplicated the synthetic network message through
 *     Runtime.consoleAPICalled, it would be classified as an application
 *     console error and fail; the real Chromium qualification must check this.
 */

const EXPECTED_CODE = 'task-review-submission-required';
const ACTION_PATH = '/api/v1/action';

/** Every reason that may be published; anything else collapses to 'unknown'. */
const SAFE_REASONS = new Set([
  'expected-preview-refusal',
  'wrong-method', 'wrong-path', 'cross-origin', 'unparsable-url',
  'unknown-param', 'duplicate-param', 'missing-param',
  'foreign-work', 'foreign-task', 'malformed-revision',
  'wrong-status', 'wrong-code', 'malformed-body', 'body-read-failed',
  'missing-request-id', 'duplicate-network-error', 'observer-event-failed', 'unknown',
]);

/** Canonical safe numeric revision: unsigned, no leading zeros, no exponent
 * or separators, decimal digits only, value within Number.MAX_SAFE_INTEGER. */
function canonicalRevision(value) {
  return typeof value === 'string'
    && /^(?:0|[1-9][0-9]*)$/.test(value)
    && Number(value) <= Number.MAX_SAFE_INTEGER;
}

/** Pure matcher: does {method,url} equal the expected preview request? */
function classifyActionRequest(candidate, expected) {
  if (!candidate || candidate.method !== 'GET') return { ok: false, reason: 'wrong-method' };
  let url;
  try {
    url = new URL(candidate.url, expected.origin);
  } catch {
    return { ok: false, reason: 'unparsable-url' };
  }
  if (url.origin !== expected.origin) return { ok: false, reason: 'cross-origin' };
  if (url.pathname !== ACTION_PATH) return { ok: false, reason: 'wrong-path' };
  const counts = Object.create(null);
  for (const key of url.searchParams.keys()) counts[key] = (counts[key] ?? 0) + 1;
  for (const key of Object.keys(counts)) {
    if (key !== 'work' && key !== 'task' && key !== 'revision') {
      return { ok: false, reason: 'unknown-param' };
    }
  }
  for (const key of ['work', 'task', 'revision']) {
    if (!counts[key]) return { ok: false, reason: 'missing-param' };
    if (counts[key] > 1) return { ok: false, reason: 'duplicate-param' };
  }
  if (url.searchParams.get('work') !== expected.work) return { ok: false, reason: 'foreign-work' };
  if (url.searchParams.get('task') !== expected.task) return { ok: false, reason: 'foreign-task' };
  if (!canonicalRevision(url.searchParams.get('revision'))) return { ok: false, reason: 'malformed-revision' };
  return { ok: true };
}

/** Pure matcher: does {status,bodyText} decode to the expected refusal? */
function classifyActionResponse(candidate) {
  if (!candidate || candidate.bodyError || typeof candidate.bodyText !== 'string') {
    return { ok: false, reason: 'body-read-failed' };
  }
  if (candidate.status !== 409) return { ok: false, reason: 'wrong-status' };
  let parsed;
  try {
    parsed = JSON.parse(candidate.bodyText);
  } catch {
    return { ok: false, reason: 'malformed-body' };
  }
  if (!parsed || typeof parsed !== 'object'
    || !parsed.failure || typeof parsed.failure !== 'object'
    || parsed.failure.code !== EXPECTED_CODE) {
    return { ok: false, reason: 'wrong-code' };
  }
  return { ok: true };
}

/** Pure matcher: can this Log.entryAdded be correlated at all? */
function classifyLogEntry(entry) {
  if (!entry || entry.source !== 'network') return { ok: false, reason: 'unknown' };
  if (typeof entry.networkRequestId !== 'string' || entry.networkRequestId === '') {
    return { ok: false, reason: 'missing-request-id' };
  }
  return { ok: true };
}

/** Predicates over published records (used by the final integration checks). */
function isWitnessConsoleRecord(record) {
  return Boolean(record) && record.kind === 'console-error' && record.phase === 'witness';
}
function isExpectedRefusalRecord(record) {
  return Boolean(record) && record.kind === 'expected-preview-refusal';
}

/** Attach the oracle to one page. cfg needs address, work and task; the
 * optional arrays cfg.consoleErrors, cfg.refusals and cfg.networkErrors
 * receive the published (content-free) records live. Returns
 * { witness, finish, records, summary }. witness() must run on a blank page
 * before any product request; finish() must run before context.close(). */
async function attach(page, label, cfg) {
  if (!cfg || !cfg.address || !cfg.work || !cfg.task) {
    throw new TypeError('observer attach requires cfg.address, cfg.work and cfg.task');
  }
  if (!page || typeof page.createCDPSession !== 'function') {
    throw new TypeError('observer attach requires a puppeteer Page');
  }
  const expected = { origin: new URL('http://' + cfg.address).origin, work: cfg.work, task: cfg.task };
  const client = await page.createCDPSession();

  // Ephemeral, strictly-matching state. None of it is ever published.
  const entries = new Map();   // networkRequestId -> true (Log entries to settle)
  const requests = new Map();  // Network requestId -> {method,url}
  const statuses = new Map();  // Network requestId -> response status
  const loaded = new Set();    // loadingFinished seen
  const broken = new Set();    // loadingFailed seen
  const ambiguous = new Set(); // contradictory events for one requestId
  const decided = new Set();   // requestIds already classified
  const invalidated = new Set(); // late contradictions already published
  const inflight = [];         // pending body reads; drained by finish, no cap
  const consoleWaiters = [];
  const records = { console: [], refusals: [], network: [] };
  const sinkConsole = Array.isArray(cfg.consoleErrors) ? cfg.consoleErrors : null;
  const sinkRefusals = Array.isArray(cfg.refusals) ? cfg.refusals : null;
  const sinkNetwork = Array.isArray(cfg.networkErrors) ? cfg.networkErrors : null;
  let phase = 'normal';
  let finishPromise, eventSequence = 0;
  const causes = [];

  function publish(kind, extra) {
    const record = Object.freeze({ label, phase, kind, ...extra });
    if (kind === 'console-error') {
      records.console.push(record);
      if (sinkConsole) sinkConsole.push(record);
    } else if (kind === 'expected-preview-refusal') {
      records.refusals.push(record);
      if (sinkRefusals) sinkRefusals.push(record);
    } else {
      records.network.push(record);
      if (sinkNetwork) sinkNetwork.push(record);
    }
  }

  function fail(reason) {
    publish('network-error', { reason: SAFE_REASONS.has(reason) ? reason : 'unknown' });
  }

  /** A decision cannot hide a later contradiction, including during a body read.
   * Keep earlier observations as history; publish a failing record once for
   * this request. No raw CDP payload or identifier reaches the diagnostic. */
  function invalidate(requestId, reason) {
    ambiguous.add(requestId);
    if (entries.has(requestId) && !invalidated.has(requestId)) {
      invalidated.add(requestId);
      fail(reason);
    }
  }

  function waitForConsoleRecord(after) {
    return new Promise(resolve => {
      if (records.console.length > after) resolve();
      else consoleWaiters.push(resolve);
    });
  }

  async function readBody(requestId, status) {
    let bodyText;
    try {
      const body = await client.send('Network.getResponseBody', { requestId });
      bodyText = body && body.base64Encoded
        ? Buffer.from(body.body, 'base64').toString('utf8')
        : body && body.body;
    } catch (cause) {
      causes.push(new Error('observer-body-read-failed', { cause }));
      fail('body-read-failed');
      return;
    }
    if (ambiguous.has(requestId) || broken.has(requestId)) return;
    const verdict = classifyActionResponse({ status, bodyText });
    if (verdict.ok) publish('expected-preview-refusal', {});
    else fail(verdict.reason);
  }

  function correlate(requestId) {
    if (decided.has(requestId) || !entries.has(requestId)) return;
    if (ambiguous.has(requestId)) { decided.add(requestId); fail('unknown'); return; }
    const request = requests.get(requestId);
    if (!request) return;                       // requestWillBeSent not seen yet
    const status = statuses.get(requestId);
    if (status === undefined) return;           // responseReceived not seen yet
    if (broken.has(requestId)) { decided.add(requestId); fail('body-read-failed'); return; }
    if (!loaded.has(requestId)) return;         // body availability not confirmed
    decided.add(requestId);
    const verdict = classifyActionRequest(request, expected);
    if (!verdict.ok) { fail(verdict.reason); return; }
    if (status !== 409) { fail('wrong-status'); return; }
    inflight.push(readBody(requestId, status)); // drained by finish(), no cap
  }

  const handlers = {
    'Runtime.consoleAPICalled': event => {
      if (!event || event.type !== 'error') return;
      publish('console-error', {});
      for (const resolve of consoleWaiters.splice(0)) resolve();
    },
    'Log.entryAdded': event => {
      if (event?.entry && ['verbose', 'info', 'warning'].includes(event.entry.level)) return;
      if (event?.entry?.level !== 'error') { fail('unknown'); return; }
      const verdict = classifyLogEntry(event && event.entry);
      if (!verdict.ok) { fail(verdict.reason); return; }
      if (entries.has(event.entry.networkRequestId)) { fail('duplicate-network-error'); return; }
      entries.set(event.entry.networkRequestId, true);
      correlate(event.entry.networkRequestId);
    },
    'Network.requestWillBeSent': event => {
      if (!event || !event.requestId || !event.request) return;
      const previous = requests.get(event.requestId);
      if (previous && (previous.method !== event.request.method
        || previous.url !== event.request.url)) {
        invalidate(event.requestId, 'unknown'); // redirect/reuse, even after a verdict
        return;
      }
      if (!previous) requests.set(event.requestId, { method: event.request.method, url: event.request.url });
      correlate(event.requestId);
    },
    'Network.responseReceived': event => {
      if (!event || !event.requestId) return;
      const status = event.response && event.response.status;
      if (typeof status !== 'number') return;
      const previous = statuses.get(event.requestId);
      if (previous !== undefined && previous !== status) { invalidate(event.requestId, 'wrong-status'); return; }
      statuses.set(event.requestId, status);
      correlate(event.requestId);
    },
    'Network.loadingFinished': event => {
      if (!event || !event.requestId) return;
      if (broken.has(event.requestId)) invalidate(event.requestId, 'body-read-failed');
      loaded.add(event.requestId);
      correlate(event.requestId);
    },
    'Network.loadingFailed': event => {
      if (!event || !event.requestId) return;
      broken.add(event.requestId);
      if (loaded.has(event.requestId) || decided.has(event.requestId)) {
        invalidate(event.requestId, 'body-read-failed');
      }
      correlate(event.requestId);
    },
  };

  // Bind before enabling. Keep callback causes; an observer failure is never
  // an empty successful observation. No raw event is published.
  const bound = Object.entries(handlers).map(([event, handler]) => [event, value => {
    eventSequence++;
    try { handler(value); }
    catch (cause) {
      causes.push(new Error('observer-event-failed', { cause }));
      fail('observer-event-failed');
    }
  }]);
  for (const [event, handler] of bound) client.on(event, handler);
  try {
    await client.send('Network.enable');
    await client.send('Log.enable');
    await client.send('Runtime.enable');
  } catch (primary) {
    for (const [event, handler] of bound) client.off(event, handler);
    try { await client.detach(); }
    catch (cleanup) { throw new AggregateError([primary, cleanup], 'observer attach and cleanup failed'); }
    throw primary;
  }

  /** Blank-page witness: exactly one console.error must arrive as a Runtime
   * error event while the phase is 'witness'. No timeout: it resolves on the
   * event itself. */
  async function witness() {
    const before = records.console.length;
    phase = 'witness';
    try {
      await page.evaluate(() => console.error('operator-correction-console-witness'));
      await waitForConsoleRecord(before);
    } finally {
      phase = 'normal';
    }
    const record = records.console[records.console.length - 1];
    return {
      ok: records.console.length === before + 1 && isWitnessConsoleRecord(record),
      before,
      after: records.console.length,
    };
  }

  /** Drain to an observed CDP fence, then detach. Uncorrelated entries fail;
   * IO/cleanup causes propagate. Repeated finish observes the same promise,
   * including its failure, without retrying any operation. The fence does not
   * promise the absence of future traffic: callers finish before closing the
   * otherwise idle fixture page. No watchdog or fixed pass count is used. */
  async function finishOnce() {
    phase = 'drain';
    try {
      let before;
      do {
        before = eventSequence;
        for (const requestId of entries.keys()) correlate(requestId);
        while (inflight.length) await Promise.all(inflight.splice(0));
        await client.send('Runtime.evaluate', { expression: '0', returnByValue: true });
      } while (eventSequence !== before || inflight.length);
      for (const requestId of entries.keys()) {
        if (!decided.has(requestId)) { decided.add(requestId); fail('unknown'); }
      }
    } catch (cause) { causes.push(new Error('observer-drain-failed', { cause })); }
    finally {
      for (const [event, handler] of bound) client.off(event, handler);
      try { await client.detach(); }
      catch (cause) { causes.push(new Error('observer-detach-failed', { cause })); }
      phase = 'detached';
    }
    if (causes.length === 1) throw causes[0];
    if (causes.length) throw new AggregateError(causes, 'observer causes retained');
  }
  function finish() { return finishPromise ??= finishOnce(); }

  return {
    witness,
    finish,
    records,
    summary() {
      return {
        console_errors: records.console.length,
        console_witnesses: records.console.filter(isWitnessConsoleRecord).length,
        unexpected_console_errors: records.console.filter(r => !isWitnessConsoleRecord(r)).length,
        expected_preview_refusals: records.refusals.length,
        unexpected_network_errors: records.network.length,
      };
    },
  };
}

module.exports = {
  attach,
  classifyActionRequest,
  classifyActionResponse,
  classifyLogEntry,
  isWitnessConsoleRecord,
  isExpectedRefusalRecord,
  canonicalRevision,
  EXPECTED_CODE,
  ACTION_PATH,
  SAFE_REASONS,
};
