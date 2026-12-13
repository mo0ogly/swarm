'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');

const modulePromise = fs.readFile(
  path.join(__dirname, '../web/field-proposals.js'), 'utf8'
).then(source =>
  import('data:text/javascript;base64,' + Buffer.from(source).toString('base64'))
);

function fixture() {
  return {
    fields: [
      {
        name: 'title', kind: 'description',
        labels: {fr: 'Titre', en: 'Title'}, choices: [], maxLength: 80
      },
      {
        name: 'note', kind: 'description',
        labels: {fr: 'Note', en: 'Note'}, choices: [], maxLength: null
      },
      {
        name: 'stage', kind: 'descriptive-choice',
        labels: {fr: 'Rubrique', en: 'Section'},
        choices: ['draft', 'ready'], maxLength: null
      }
    ],
    state: {
      entity: 'draft-A', revision: '9007199254740993',
      generation: 1, request: 'request-A',
      values: {title: '', note: '', stage: ''}
    },
    response: {
      proposals: [
        {field: 'title', value: 'Outline'},
        {field: 'stage', value: 'draft'}
      ],
      missing: [{field: 'note', reason: 'missing-context'}]
    }
  };
}

/** Valid same-fixture control precedes each deliberately invalid variant. */
function control(api, f) {
  const session = api.createFieldProposalSession(f.fields, f.state);
  const preview = session.preview(f.response, f.state);
  const applied = preview.apply(['title', 'stage'], f.state);
  assert.equal(applied.values.title, 'Outline');
  assert.equal(applied.values.stage, 'draft');
  assert.equal(f.state.values.title, '');
  return {session, preview};
}

/** Refusal must expose only its fixed code, without private input in the message. */
function rejected(operation, code) {
  assert.throws(operation, error =>
    error.name === 'FieldProposalError' &&
    error.code === code &&
    error.message === code
  );
}

test('overview and selected application are immutable local drafts', async () => {
  const api = await modulePromise;
  const f = fixture();
  const original = JSON.stringify(f);
  const {preview} = control(api, f);
  assert.equal(preview.rows.length, 2);
  assert.equal(preview.rows[0].labels.fr, 'Titre');
  assert.equal(preview.rows[0].initial, '');
  assert.equal(preview.rows[0].eligible, true);
  assert.deepEqual(preview.missing, [
    {field: 'note', reason: 'missing-context'}
  ]);
  const result = preview.apply(['title'], f.state);
  assert.deepEqual(result.values, {title: 'Outline', note: '', stage: ''});
  assert.deepEqual(result.changed, ['title']);
  assert.ok(Object.isFrozen(preview.rows[0]));
  assert.ok(Object.isFrozen(result.values));
  assert.equal(JSON.stringify(f), original);

  for (const code of [
    'invalid', 'forbidden', 'duplicate', 'empty',
    'stale', 'cancelled', 'selection', 'occupied'
  ]) {
    for (const lang of ['fr', 'en']) {
      assert.ok(api.fieldProposalMessage('field-proposal-' + code, lang));
    }
  }
  assert.equal(
    api.fieldProposalMessage('__proto__', 'fr'),
    api.fieldProposalMessage('field-proposal-invalid', 'fr')
  );
});

test('occupied field stays visible and cannot cause partial application', async () => {
  const api = await modulePromise;
  const f = fixture();
  f.state.values.note = 'User text';
  f.response.missing = [];
  f.response.proposals.push({field: 'note', value: 'Replacement'});
  const {preview} = control(api, f);
  assert.equal(preview.rows.find(row => row.field === 'note').eligible, false);
  assert.equal(preview.apply(['title'], f.state).values.note, 'User text');
  rejected(
    () => preview.apply(['title', 'note'], f.state),
    'field-proposal-occupied'
  );
  assert.deepEqual(f.state.values, {
    title: '', note: 'User text', stage: ''
  });
});

test('missing-only response is visible and permits no application', async () => {
  const api = await modulePromise;
  const f = fixture();
  const {session} = control(api, f);
  const preview = session.preview({
    proposals: [],
    missing: [{field: 'title', reason: 'unavailable-value'}]
  }, f.state);
  assert.deepEqual(preview.rows, []);
  assert.equal(preview.missing[0].reason, 'unavailable-value');
  rejected(() => preview.apply(['title'], f.state), 'field-proposal-selection');
});

test('cancellation fences late preview/application; fresh snapshot recovers', async () => {
  const api = await modulePromise;
  const f = fixture();
  const {session, preview} = control(api, f);
  const cancelled = api.cancelFieldProposals(f.fields, f.state);
  assert.equal(cancelled.request, null);
  assert.equal(f.state.request, 'request-A');
  rejected(
    () => session.preview(f.response, cancelled),
    'field-proposal-cancelled'
  );
  control(api, f);
  rejected(
    () => preview.apply(['title'], cancelled),
    'field-proposal-cancelled'
  );

  const next = {
    ...cancelled, generation: 2, request: 'request-B',
    values: {...cancelled.values}
  };
  const recovered = api.createFieldProposalSession(f.fields, next);
  assert.equal(
    recovered.preview(f.response, next).apply(['title'], next).values.title,
    'Outline'
  );
});

test('accessor response is refused without evaluating private content', async () => {
  const api = await modulePromise;
  const f = fixture();
  const {session} = control(api, f);
  let evaluated = false;
  const response = {missing: []};
  Object.defineProperty(response, 'proposals', {
    enumerable: true,
    get() {
      evaluated = true;
      throw new Error('PRIVATE CONTENT MUST NOT ESCAPE');
    }
  });
  rejected(() => session.preview(response, f.state), 'field-proposal-invalid');
  assert.equal(evaluated, false);
});

const badResponses = [
  ['empty', () => ({proposals: [], missing: []}), 'field-proposal-empty'],
  ['extra root key', f => ({...f.response, private: 'secret'}), 'field-proposal-invalid'],
  ['unknown field', () => ({
    proposals: [{field: 'unknown', value: 'x'}], missing: []
  }), 'field-proposal-invalid'],
  ['reserved field', () => ({
    proposals: [{field: '__proto__', value: 'x'}], missing: []
  }), 'field-proposal-forbidden'],
  ['duplicate proposal', () => ({
    proposals: [
      {field: 'title', value: 'one'}, {field: 'title', value: 'two'}
    ], missing: []
  }), 'field-proposal-duplicate'],
  ['duplicate across lists', () => ({
    proposals: [{field: 'title', value: 'one'}],
    missing: [{field: 'title', reason: 'missing-context'}]
  }), 'field-proposal-duplicate'],
  ['wrong type', () => ({
    proposals: [{field: 'title', value: 7}], missing: []
  }), 'field-proposal-invalid'],
  ['unattested choice', () => ({
    proposals: [{field: 'stage', value: 'invented'}], missing: []
  }), 'field-proposal-invalid'],
  ['custom prototype', f => Object.assign(
    Object.create({inherited: true}), f.response
  ), 'field-proposal-invalid']
];

for (const [name, make, code] of badResponses) {
  test('response refusal: ' + name, async () => {
    const api = await modulePromise;
    const f = fixture();
    const {session} = control(api, f);
    rejected(() => session.preview(make(f), f.state), code);
    assert.equal(f.state.values.title, '');
  });
}

const badSelections = [
  ['empty', []],
  ['duplicate', ['title', 'title']],
  ['unknown', ['unknown']],
  ['known but not proposed', ['note']]
];

for (const [name, selection] of badSelections) {
  test('selection refusal: ' + name, async () => {
    const api = await modulePromise;
    const f = fixture();
    const {preview} = control(api, f);
    rejected(
      () => preview.apply(selection, f.state),
      'field-proposal-selection'
    );
    assert.equal(f.state.values.title, '');
  });
}

const badSchemas = [
  ['duplicate field', fields => fields.push({...fields[0]}), 'field-proposal-duplicate'],
  ['reserved field', fields => {fields[0].name = 'constructor';}, 'field-proposal-forbidden'],
  ['unsupported kind', fields => {fields[0].kind = 'budget';}, 'field-proposal-invalid'],
  ['choices on free description', fields => {fields[0].choices = ['x'];}, 'field-proposal-invalid']
];

for (const [name, change, code] of badSchemas) {
  test('schema refusal: ' + name, async () => {
    const api = await modulePromise;
    const f = fixture();
    control(api, f);
    const fields = structuredClone(f.fields);
    change(fields);
    rejected(() => api.createFieldProposalSession(fields, f.state), code);
  });
}

const changedStates = [
  ['entity', state => {state.entity = 'draft-B';}],
  ['revision', state => {state.revision = '9007199254740994';}],
  ['generation detects edit then return to old value', state => {
    state.values.title = 'temporary';
    state.values.title = '';
    state.generation++;
  }],
  ['request', state => {state.request = 'request-B';}],
  ['selected value', state => {state.values.title = 'New typing';}],
  ['unselected value', state => {state.values.note = 'New typing';}]
];

for (const [name, change] of changedStates) {
  test('whole-snapshot refusal: ' + name, async () => {
    const api = await modulePromise;
    const f = fixture();
    const {session, preview} = control(api, f);
    const current = structuredClone(f.state);
    change(current);
    rejected(
      () => session.preview(f.response, current),
      'field-proposal-stale'
    );
    control(api, f);
    rejected(
      () => preview.apply(['title'], current),
      'field-proposal-stale'
    );
    assert.equal(f.state.values.title, '');
  });
}
