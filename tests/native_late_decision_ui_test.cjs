'use strict';
/** Unit tests for `web/native-late-decision.js` (`SWARM-APEX-HAMADA-R1` Admin card).
 *
 * Uses a minimal fake DOM inside a Node `vm` context that throws if `innerHTML`
 * is ever assigned, ensuring strict text-only rendering. Verifies:
 * - Metadata-only superseded refusal listing and row selection
 * - Controlled read & non-closure handoff rendering + refusal/shape checks
 * - Relay scope & R4 revocation inspection (initial vs duplicate acks, conflicts)
 * - A4 common-window metrics (`relay_initialized: false`, `stale_ratio: null` ->
 *   `Indéfini` / `Undefined` via real `locales/en.json`, never `0%`)
 * - Full FR->EN catalog coverage of every translated label in `locales/en.json`
 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const scriptPath = path.join(__dirname, '../web/native-late-decision.js');
const source = fs.readFileSync(scriptPath, 'utf8');
const enCatalogue = JSON.parse(
  fs.readFileSync(path.join(__dirname, '../locales/en.json'), 'utf8')
);

function makeNode(tag) {
  const listeners = new Map();
  const node = {
    tagName: tag.toUpperCase(),
    children: [],
    dataset: {},
    attributes: {},
    className: '',
    value: '',
    disabled: false,
    open: false,
    _text: '',
    get textContent() {
      if (this.children.length === 0) return this._text;
      return this._text + this.children.map((c) => c.textContent).join(' ');
    },
    set textContent(v) {
      this._text = String(v);
      this.children = [];
    },
    set innerHTML(_v) {
      throw new Error('innerHTML is forbidden in native-late-decision.js');
    },
    setAttribute(k, v) {
      this.attributes[k] = String(v);
    },
    append(...items) {
      for (const item of items) {
        if (item && item.tagName === '#FRAGMENT') {
          this.children.push(...item.children);
        } else if (item) {
          this.children.push(item);
        }
      }
    },
    replaceChildren(...items) {
      this.children = [];
      this._text = '';
      this.append(...items);
    },
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, []);
      listeners.get(type).push(fn);
    },
    dispatch(type, event = { preventDefault() {} }) {
      for (const fn of listeners.get(type) || []) fn(event);
    },
    find(pred) {
      if (pred(this)) return this;
      for (const c of this.children) {
        const hit = c.find(pred);
        if (hit) return hit;
      }
      return null;
    },
    findAll(pred, out = []) {
      if (pred(this)) out.push(this);
      for (const c of this.children) c.findAll(pred, out);
      return out;
    },
  };
  return node;
}

function makeDocument() {
  return {
    createElement: (tag) => makeNode(tag),
    createDocumentFragment: () => makeNode('#FRAGMENT'),
    createTextNode: (text) => {
      const n = makeNode('#TEXT');
      n._text = String(text);
      return n;
    },
  };
}

function mountPanel(transport, translate) {
  const document = makeDocument();
  const context = vm.createContext({ document, console, Number, Error, JSON, Array, Object, String });
  vm.runInContext(source, context);
  assert.equal(typeof context.SwarmLateDecisionAdmin?.mount, 'function');
  const host = makeNode('section');
  const api = context.SwarmLateDecisionAdmin.mount(host, transport, { translate });
  return { host, api };
}

(async () => {
  assert.equal(/\binnerHTML\b/.test(source), false, 'source must never reference innerHTML');

  const translatedKeys = new Set();
  const missingEnKeys = [];
  const trackingEn = (s) => {
    translatedKeys.add(s);
    if (!Object.hasOwn(enCatalogue, s)) {
      missingEnKeys.push(s);
      return s;
    }
    return enCatalogue[s];
  };

  // 1. French mount: full workflow + undefined ratio + duplicate/conflict revocation + error retention
  const calls = [];
  const transport = {
    async listSuperseded(work) {
      calls.push(['list', work]);
      return {
        schema_version: 1,
        work_id: work || null,
        authority: 'native-planning-fence',
        items: [
          {
            claim_id: 'claim-late-1',
            work_id: 'work-1',
            scope_id: 'root',
            superseded_holder: 'old-planner',
            superseded_generation: 1,
            superseded_scope_revision: 1,
            observed_current_holder: 'deputy-planner',
            observed_current_generation: 2,
            reason_code: 'stale_lease',
            original_receipt_sha256: 'a'.repeat(64),
            artifact_name: 'planning-superseded-refusal-x.json',
            artifact_sha256: 'b'.repeat(64),
            evidence_sha3_512: 'c'.repeat(128),
            recorded_at: '2026-12-27T10:00:00Z',
          },
        ],
      };
    },
    async readSuperseded(body) {
      calls.push(['read', body]);
      if (body.holder === 'old-planner') {
        const e = new Error('stale');
        e.code = 'stale_lease';
        throw e;
      }
      return {
        schema_version: 1,
        authority: 'native-planning-fence',
        record: { evidence_sha3_512: 'c'.repeat(128) },
        artifact: { path: '.swarm/planning-superseded-refusal-x.json', sha256: 'b'.repeat(64) },
        evidence: { claim_id: 'claim-late-1', reason_code: 'stale_lease' },
      };
    },
    async handoffSuperseded(body) {
      calls.push(['handoff', body]);
      if (body.event_id === 'bad-closure-shape') {
        return { schema_version: 1, closure_applied: true, work_id: 'work-1', work_revision: 3, event_id: body.event_id };
      }
      return {
        schema_version: 1,
        authority: 'native-planning-fence',
        closure_applied: false,
        work_id: 'work-1',
        work_revision: 3,
        claim_id: body.claim_id,
        event_id: body.event_id,
      };
    },
    async listDirectSuperseded(work) {
      calls.push(['direct-list', work || null]);
      return {
        schema_version: 1,
        work_id: work || null,
        authority: 'native-planning-fence',
        items: [
          {
            event_id: 'ev-direct-late-1',
            work_id: 'work-1',
            scope_id: 'root',
            superseded_holder: 'old-planner',
            superseded_generation: 1,
            superseded_scope_revision: 1,
            observed_current_holder: 'deputy-planner',
            observed_current_generation: 2,
            observed_current_scope_revision: 1,
            observed_current_scope_state: 'running',
            observed_work_revision: 4,
            reason_code: 'stale_lease',
            request_sha3_512: 'c'.repeat(128),
            artifact_name: 'planning-direct-refusal-' + 'd'.repeat(128) + '.json',
            artifact_sha256: 'e'.repeat(64),
            artifact_sha3_512: 'd'.repeat(128),
            recorded_at: '2026-12-28T10:02:10Z',
            replay_count: 1,
            conflict_count: 1,
            last_observed_at: '2026-12-28T10:02:30Z',
          },
        ],
      };
    },
    async listDirectSupersededEvents(q) {
      calls.push(['direct-events', q]);
      return {
        schema_version: 1,
        event_id: q.event_id,
        authority: 'native-planning-fence',
        events: [
          { seq: 1, event_id: q.event_id, work_id: 'work-1', disposition: 'recorded', reason_code: 'stale_lease', request_sha3_512: 'c'.repeat(128), observed_current_holder: 'deputy-planner', observed_current_generation: 2, observed_current_scope_revision: 1, observed_at: '2026-12-28T10:02:10Z' },
          { seq: 2, event_id: q.event_id, work_id: 'work-1', disposition: 'replay_refused', reason_code: 'stale_lease', request_sha3_512: 'c'.repeat(128), observed_current_holder: 'deputy-planner', observed_current_generation: 2, observed_current_scope_revision: 1, observed_at: '2026-12-28T10:02:20Z' },
          { seq: 3, event_id: q.event_id, work_id: 'work-1', disposition: 'payload_conflict', reason_code: 'stale_lease', request_sha3_512: 'f'.repeat(128), observed_current_holder: 'deputy-planner', observed_current_generation: 2, observed_current_scope_revision: 1, observed_at: '2026-12-28T10:02:30Z' },
        ],
      };
    },
    async readDirectSuperseded(body) {
      calls.push(['direct-read', body]);
      if (body.holder === 'old-planner') {
        const e = new Error('stale_lease');
        e.code = 'stale_lease';
        throw e;
      }
      return {
        schema_version: 1,
        authority: 'native-planning-fence',
        record: {
          event_id: body.event_id,
          reason_code: 'stale_lease',
          artifact_sha3_512: 'd'.repeat(128),
          replay_count: 1,
          conflict_count: 1,
        },
        artifact: { path: '.swarm/planning-direct-refusal-' + 'd'.repeat(128) + '.json', sha256: 'e'.repeat(64) },
        evidence: { schema_version: 1, event_id: body.event_id, reason_code: 'stale_lease' },
      };
    },
    async handoffDirectSuperseded(body) {
      calls.push(['direct-handoff', body]);
      return {
        schema_version: 1,
        authority: 'native-planning-fence',
        closure_applied: false,
        work_id: 'work-1',
        work_revision: 5,
        refusal_event_id: body.refusal_event_id,
        handoff_event_id: body.handoff_event_id,
      };
    },
    async showScope(q) {
      calls.push(['scope', q]);
      if (q.work === 'uninit') {
        return { schema_version: 1, relay_initialized: false, work_id: q.work, scope_id: q.scope, mandate: null, revocation_authorities: [], evidence_pieces: [] };
      }
      return {
        schema_version: 1,
        relay_initialized: true,
        work_id: q.work,
        scope_id: q.scope,
        mandate: {
          holder_principal_id: 'deputy-planner',
          generation: 2,
          scope_revision: 2,
          state: 'open',
          can_close: true,
          transferred_at: '2026-12-27T09:50:00Z',
        },
        revocation_authorities: ['rev-auth'],
        evidence_pieces: [{ piece_id: 'piece-1' }],
      };
    },
    async showRevocation(q) {
      calls.push(['revocation', q]);
      return {
        schema_version: 1,
        relay_initialized: true,
        order_id: q.order_id,
        order: {
          decision_id: 'revdec-123',
          policy_version: 'policy-v1',
          authority_principal_id: 'rev-auth',
          previous_holder_id: 'old-planner',
          previous_generation: 1,
          deputy_principal_id: 'deputy-planner',
          resulting_generation: 2,
          applied_at: '2026-12-27T09:50:00Z',
        },
        acknowledgements: [
          { delivery_seq: 1, is_duplicate: false, ack_id: 'revack-1', decision_id: 'revdec-123', acknowledged_at: '2026-12-27T09:50:00Z' },
          { delivery_seq: 2, is_duplicate: true, ack_id: 'revack-2', decision_id: 'revdec-123', acknowledged_at: '2026-12-27T09:51:00Z' },
        ],
        conflicts: [
          { conflict_kind: 'policy_version_conflict', recorded_policy_version: 'policy-v1', incoming_policy_version: 'policy-v2', authority_principal_id: 'rev-auth', observed_at: '2026-12-27T09:52:00Z' },
          { conflict_kind: 'payload_conflict', recorded_policy_version: 'policy-v1', incoming_policy_version: 'policy-v1', authority_principal_id: 'rev-auth', observed_at: '2026-12-27T09:53:00Z' },
        ],
      };
    },
    async showMetrics(q) {
      calls.push(['metrics', q]);
      if (q.window_start === '2026-12-20T00:00:00Z') {
        return { schema_version: 1, relay_initialized: false, metrics: null };
      }
      if (q.window_start === '2026-12-21T00:00:00Z') {
        return {
          schema_version: 1,
          relay_initialized: true,
          metrics: {
            stale_proposals: {
              distinct_evaluated: 0,
              distinct_stale: 0,
              stale_ratio: null,
              received_without_verdict: 1,
              duplicate_replays: 0,
              conflicts: 0,
            },
            relay_receipts: {
              verified_handovers: [],
              unreceipted_handovers: [{ piece_id: 'piece-u1' }],
              clock_anomalies: [],
              min_delay_ms: null,
              mean_delay_ms: null,
              max_delay_ms: null,
            },
          },
        };
      }
      return {
        schema_version: 1,
        relay_initialized: true,
        metrics: {
          stale_proposals: {
            distinct_evaluated: 2,
            distinct_stale: 1,
            stale_ratio: 0.5,
            received_without_verdict: 0,
            duplicate_replays: 1,
            conflicts: 1,
          },
          relay_receipts: {
            verified_handovers: [{ piece_id: 'piece-1', delay_ms: 420 }],
            unreceipted_handovers: [],
            clock_anomalies: [{ piece_id: 'piece-c', raw_delta_ms: -5 }],
            min_delay_ms: 420,
            mean_delay_ms: 420,
            max_delay_ms: 420,
          },
        },
      };
    },
  };

  const fr = mountPanel(transport, (s) => s);
  await fr.api.loadList();
  const listOut = fr.host.find((n) => 'ldListOutput' in n.dataset);
  assert.ok(listOut.textContent.includes('claim-late-1'));
  assert.ok(listOut.textContent.includes('stale_lease'));

  // Clicking Select populates read/handoff/scope inputs
  const selectBtn = listOut.find((n) => n.tagName === 'BUTTON');
  selectBtn.dispatch('click');
  const readForm = fr.host.find((n) => 'ldReadForm' in n.dataset);
  readForm.find((n) => n.name === 'scope_revision').value = '2';
  readForm.find((n) => n.name === 'at').value = '2026-12-27T10:05:00Z';
  await fr.api.submitRead();
  const readOut = fr.host.find((n) => 'ldReadOutput' in n.dataset);
  assert.ok(readOut.textContent.includes('planning-superseded-refusal-x.json'));

  // Stale holder refusal preserves safe code AND keeps previous verified read visible
  readForm.find((n) => n.name === 'holder').value = 'old-planner';
  await fr.api.submitRead();
  const readStatus = fr.host.find((n) => 'ldReadStatus' in n.dataset);
  assert.ok(readStatus.textContent.includes('(stale_lease)'));
  assert.ok(readOut.textContent.includes('planning-superseded-refusal-x.json'));

  // Handoff valid + closure_applied:true shape guard
  const handoffForm = fr.host.find((n) => 'ldHandoffForm' in n.dataset);
  handoffForm.find((n) => n.name === 'event_id').value = 'handoff-1';
  handoffForm.find((n) => n.name === 'expected_revision').value = '2';
  handoffForm.find((n) => n.name === 'scope_revision').value = '2';
  handoffForm.find((n) => n.name === 'at').value = '2026-12-27T10:06:00Z';
  await fr.api.submitHandoff();
  const handoffOut = fr.host.find((n) => 'ldHandoffOutput' in n.dataset);
  assert.ok(handoffOut.textContent.includes('handoff-1'));
  assert.ok(handoffOut.textContent.includes('Non'));

  handoffForm.find((n) => n.name === 'event_id').value = 'bad-closure-shape';
  await fr.api.submitHandoff();
  const handoffStatus = fr.host.find((n) => 'ldHandoffStatus' in n.dataset);
  assert.ok(handoffStatus.textContent.includes('(late-decision-view-invalid)'));

  // Scope uninitialized vs initialized
  const scopeForm = fr.host.find((n) => 'ldScopeForm' in n.dataset);
  scopeForm.find((n) => n.name === 'work').value = 'uninit';
  await fr.api.submitScope();
  const scopeOut = fr.host.find((n) => 'ldScopeOutput' in n.dataset);
  assert.ok(scopeOut.textContent.includes('non initialisé'));

  scopeForm.find((n) => n.name === 'work').value = 'work-1';
  await fr.api.submitScope();
  assert.ok(scopeOut.textContent.includes('deputy-planner'));
  assert.ok(scopeOut.textContent.includes('rev-auth'));

  // Revocation order: initial vs duplicate acks + policy_version_conflict + payload_conflict
  const revForm = fr.host.find((n) => 'ldRevocationForm' in n.dataset);
  revForm.find((n) => n.name === 'order_id').value = 'rev-order-1';
  await fr.api.submitRevocation();
  const revOut = fr.host.find((n) => 'ldRevocationOutput' in n.dataset);
  assert.ok(revOut.textContent.includes('Livraison initiale'));
  assert.ok(revOut.textContent.includes('Doublon'));
  assert.ok(revOut.textContent.includes('Conflit de version de politique'));
  assert.ok(revOut.textContent.includes('Conflit de contenu'));
  assert.ok(revOut.textContent.includes('policy-v1 vs policy-v2'));

  // Metrics A4: uninitialized, stale_ratio === null -> Indéfini (NEVER 0%), and evaluated ratio
  const metricsForm = fr.host.find((n) => 'ldMetricsForm' in n.dataset);
  const metricsOut = fr.host.find((n) => 'ldMetricsOutput' in n.dataset);
  metricsForm.find((n) => n.name === 'window_start').value = '2026-12-20T00:00:00Z';
  metricsForm.find((n) => n.name === 'window_end').value = '2026-12-21T00:00:00Z';
  await fr.api.submitMetrics();
  assert.ok(metricsOut.textContent.includes('non initialisé'));
  assert.equal(metricsOut.textContent.includes('0 %'), false);

  metricsForm.find((n) => n.name === 'window_start').value = '2026-12-21T00:00:00Z';
  metricsForm.find((n) => n.name === 'window_end').value = '2026-12-22T00:00:00Z';
  await fr.api.submitMetrics();
  assert.ok(metricsOut.textContent.includes('Indéfini'), 'null stale_ratio must render Indéfini');
  assert.equal(metricsOut.textContent.includes('0.0 %'), false, 'null stale_ratio must never render 0.0 %');

  metricsForm.find((n) => n.name === 'window_start').value = '2026-12-27T00:00:00Z';
  metricsForm.find((n) => n.name === 'window_end').value = '2026-12-28T00:00:00Z';
  await fr.api.submitMetrics();
  assert.ok(metricsOut.textContent.includes('50.0 % (1 / 2)'));
  assert.ok(metricsOut.textContent.includes('420 / 420.0 / 420'));

  // 2. English translation verification using the real locales/en.json across ALL actions
  const enTransport = {
    ...transport,
    async showScope(q) {
      if (q.work === 'empty-auth') {
        return {
          schema_version: 1,
          relay_initialized: true,
          work_id: q.work,
          scope_id: q.scope,
          mandate: {
            holder_principal_id: 'deputy-planner',
            generation: 2,
            scope_revision: 2,
            state: 'open',
            can_close: false,
            transferred_at: null,
          },
          revocation_authorities: [],
          evidence_pieces: [],
        };
      }
      return transport.showScope(q);
    },
  };
  const en = mountPanel(enTransport, trackingEn);

  await en.api.loadList();
  const enListStatus = en.host.find((n) => 'ldListStatus' in n.dataset);
  const enListOut = en.host.find((n) => 'ldListOutput' in n.dataset);
  assert.equal(enListStatus.className, 'notice success', enListStatus.textContent);
  assert.ok(enListOut.textContent.includes('Timestamp'), 'Horodatage must translate to Timestamp');
  assert.ok(enListOut.textContent.includes('claim-late-1'));
  const tableWrap = enListOut.find((n) => n.tagName === 'DIV' && n.className === 'engine-settings-table-wrap');
  assert.ok(tableWrap, 'superseded metadata table must be wrapped in .engine-settings-table-wrap for mobile 390px');
  assert.ok(tableWrap.find((n) => n.tagName === 'TABLE'), '.engine-settings-table-wrap must wrap the metadata table');

  const enReadForm = en.host.find((n) => 'ldReadForm' in n.dataset);
  enReadForm.find((n) => n.name === 'claim_id').value = 'claim-late-1';
  enReadForm.find((n) => n.name === 'holder').value = 'deputy-planner';
  enReadForm.find((n) => n.name === 'generation').value = '2';
  enReadForm.find((n) => n.name === 'scope_revision').value = '2';
  enReadForm.find((n) => n.name === 'at').value = '2026-12-27T10:05:00Z';
  await en.api.submitRead();
  assert.equal(en.host.find((n) => 'ldReadStatus' in n.dataset).className, 'notice success');

  const enHandoffForm = en.host.find((n) => 'ldHandoffForm' in n.dataset);
  enHandoffForm.find((n) => n.name === 'claim_id').value = 'claim-late-1';
  enHandoffForm.find((n) => n.name === 'event_id').value = 'handoff-en-1';
  enHandoffForm.find((n) => n.name === 'expected_revision').value = '2';
  enHandoffForm.find((n) => n.name === 'holder').value = 'deputy-planner';
  enHandoffForm.find((n) => n.name === 'generation').value = '2';
  enHandoffForm.find((n) => n.name === 'scope_revision').value = '2';
  enHandoffForm.find((n) => n.name === 'at').value = '2026-12-27T10:06:00Z';
  await en.api.submitHandoff();
  assert.equal(en.host.find((n) => 'ldHandoffStatus' in n.dataset).className, 'notice success');

  const enScopeForm = en.host.find((n) => 'ldScopeForm' in n.dataset);
  enScopeForm.find((n) => n.name === 'work').value = 'empty-auth';
  enScopeForm.find((n) => n.name === 'scope').value = 'root';
  await en.api.submitScope();
  const enScopeStatus = en.host.find((n) => 'ldScopeStatus' in n.dataset);
  const enScopeOut = en.host.find((n) => 'ldScopeOutput' in n.dataset);
  assert.equal(enScopeStatus.className, 'notice success', enScopeStatus.textContent);
  assert.ok(enScopeOut.textContent.includes('None'), 'Aucune must translate to None');
  assert.ok(enScopeOut.textContent.includes('Not transferred'));

  const enMetricsForm = en.host.find((n) => 'ldMetricsForm' in n.dataset);
  const enMetricsOut = en.host.find((n) => 'ldMetricsOutput' in n.dataset);
  enMetricsForm.find((n) => n.name === 'window_start').value = '2026-12-21T00:00:00Z';
  enMetricsForm.find((n) => n.name === 'window_end').value = '2026-12-22T00:00:00Z';
  await en.api.submitMetrics();
  assert.equal(en.host.find((n) => 'ldMetricsStatus' in n.dataset).className, 'notice success');
  assert.ok(enMetricsOut.textContent.includes('Undefined'));

  const enRevForm = en.host.find((n) => 'ldRevocationForm' in n.dataset);
  enRevForm.find((n) => n.name === 'order_id').value = 'rev-order-1';
  await en.api.submitRevocation();
  assert.equal(en.host.find((n) => 'ldRevocationStatus' in n.dataset).className, 'notice success');
  const enRevOut = en.host.find((n) => 'ldRevocationOutput' in n.dataset);
  assert.ok(enRevOut.textContent.includes('Initial delivery'));
  assert.ok(enRevOut.textContent.includes('Duplicate'));
  assert.ok(enRevOut.textContent.includes('Policy version conflict'));

  // Direct planning.decide post-relay refusal UI flows (list, events, read, handoff) in EN.
  const enDirectListForm = en.host.find((n) => 'ldDirectListForm' in n.dataset);
  enDirectListForm.find((n) => n.name === 'work').value = 'work-1';
  await en.api.loadDirectList();
  assert.equal(en.host.find((n) => 'ldDirectListStatus' in n.dataset).className, 'notice success');
  assert.ok(en.host.find((n) => 'ldDirectListOutput' in n.dataset).textContent.includes('ev-direct-late-1'));

  const enDirectEventsForm = en.host.find((n) => 'ldDirectEventsForm' in n.dataset);
  enDirectEventsForm.find((n) => n.name === 'event_id').value = 'ev-direct-late-1';
  await en.api.loadDirectEvents();
  assert.equal(en.host.find((n) => 'ldDirectEventsStatus' in n.dataset).className, 'notice success');
  const enDirectEventsOut = en.host.find((n) => 'ldDirectEventsOutput' in n.dataset);
  assert.ok(enDirectEventsOut.textContent.includes('replay_refused'));
  assert.ok(enDirectEventsOut.textContent.includes('payload_conflict'));

  const enDirectReadForm = en.host.find((n) => 'ldDirectReadForm' in n.dataset);
  enDirectReadForm.find((n) => n.name === 'event_id').value = 'ev-direct-late-1';
  enDirectReadForm.find((n) => n.name === 'holder').value = 'deputy-planner';
  enDirectReadForm.find((n) => n.name === 'generation').value = '2';
  enDirectReadForm.find((n) => n.name === 'scope_revision').value = '1';
  enDirectReadForm.find((n) => n.name === 'at').value = '2026-12-28T10:03:00Z';
  await en.api.submitDirectRead();
  assert.equal(en.host.find((n) => 'ldDirectReadStatus' in n.dataset).className, 'notice success');

  const enDirectHandoffForm = en.host.find((n) => 'ldDirectHandoffForm' in n.dataset);
  enDirectHandoffForm.find((n) => n.name === 'refusal_event_id').value = 'ev-direct-late-1';
  enDirectHandoffForm.find((n) => n.name === 'handoff_event_id').value = 'ev-direct-ho-1';
  enDirectHandoffForm.find((n) => n.name === 'expected_revision').value = '4';
  enDirectHandoffForm.find((n) => n.name === 'holder').value = 'deputy-planner';
  enDirectHandoffForm.find((n) => n.name === 'generation').value = '2';
  enDirectHandoffForm.find((n) => n.name === 'scope_revision').value = '1';
  enDirectHandoffForm.find((n) => n.name === 'at').value = '2026-12-28T10:03:05Z';
  await en.api.submitDirectHandoff();
  assert.equal(en.host.find((n) => 'ldDirectHandoffStatus' in n.dataset).className, 'notice success');

  assert.deepEqual(
    missingEnKeys,
    [],
    `Missing EN translations in locales/en.json: ${JSON.stringify(missingEnKeys)}`
  );
  assert.ok(translatedKeys.size >= 55, `expected broad EN catalog exercise, got ${translatedKeys.size}`);
  console.log(`PASS native_late_decision_ui_test (${calls.length} transport calls, ${translatedKeys.size} EN keys verified)`);
})();
