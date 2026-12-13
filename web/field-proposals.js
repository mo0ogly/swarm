/**
 * Pure descriptive-field proposals. New API, not an existing engine operation.
 *
 * Inputs are decoded JSON data plus a consumer-authored field allowlist.
 * No DOM, network, storage, logging, submission or engine mutation.
 * Returned values are private local drafts, never authorization or evidence.
 */
const FORBIDDEN = new Set(['__proto__', 'prototype', 'constructor']);

const MESSAGES = Object.freeze({
  'field-proposal-invalid': Object.freeze({
    fr: 'La proposition ou son contrat est invalide.',
    en: 'The proposal or its contract is invalid.'
  }),
  'field-proposal-forbidden': Object.freeze({
    fr: 'Un champ interdit a été refusé.',
    en: 'A forbidden field was refused.'
  }),
  'field-proposal-duplicate': Object.freeze({
    fr: 'Un champ apparaît plusieurs fois.',
    en: 'A field appears more than once.'
  }),
  'field-proposal-empty': Object.freeze({
    fr: 'Aucune proposition ni information manquante.',
    en: 'No proposal or missing information was supplied.'
  }),
  'field-proposal-stale': Object.freeze({
    fr: 'Le formulaire a changé. Demandez une nouvelle proposition.',
    en: 'The form changed. Request a new proposal.'
  }),
  'field-proposal-cancelled': Object.freeze({
    fr: 'Cette proposition a été annulée.',
    en: 'This proposal was cancelled.'
  }),
  'field-proposal-selection': Object.freeze({
    fr: 'Sélectionnez explicitement des champs proposés, sans doublon.',
    en: 'Explicitly select proposed fields without duplicates.'
  }),
  'field-proposal-occupied': Object.freeze({
    fr: 'Une valeur déjà saisie est protégée contre le remplacement.',
    en: 'An existing value is protected against replacement.'
  })
});

/** Static safe diagnostics only; never retain supplied values or native causes. */
class ProposalError extends Error {
  constructor(code) {
    super(code);
    this.name = 'FieldProposalError';
    this.code = code;
  }
}

/** Throw a fixed public category without private input or provider text. */
function refuse(code = 'field-proposal-invalid') {
  throw new ProposalError(code);
}

/** Convert unexpected validation failures to a fixed diagnostic without logging. */
function guarded(operation) {
  try {
    return operation();
  } catch (error) {
    if (error instanceof ProposalError) throw error;
    refuse();
  }
}

/**
 * Require an exact plain data record. Accessors, symbols, unexpected keys and
 * custom prototypes refuse before values are read. This is not a JS sandbox:
 * hostile Proxy objects and modified platform intrinsics are outside the contract.
 */
function record(value, keys) {
  if (value === null || typeof value !== 'object') refuse();
  const prototype = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) refuse();

  const own = Reflect.ownKeys(value);
  if (own.length !== keys.length) refuse();

  for (const key of own) {
    if (typeof key !== 'string') refuse();
    if (FORBIDDEN.has(key)) refuse('field-proposal-forbidden');
    if (!keys.includes(key)) refuse();
    const descriptor = Object.getOwnPropertyDescriptor(value, key);
    if (!descriptor || !descriptor.enumerable ||
        !Object.hasOwn(descriptor, 'value')) refuse();
  }
  return value;
}

/** Require a dense ordinary data array, with no extra properties or accessors. */
function list(value) {
  if (!Array.isArray(value) ||
      Object.getPrototypeOf(value) !== Array.prototype) refuse();

  const length = Object.getOwnPropertyDescriptor(value, 'length');
  if (!length || !Object.hasOwn(length, 'value')) refuse();
  if (Reflect.ownKeys(value).length !== length.value + 1) refuse();

  for (let index = 0; index < length.value; index++) {
    const descriptor = Object.getOwnPropertyDescriptor(value, String(index));
    if (!descriptor || !descriptor.enumerable ||
        !Object.hasOwn(descriptor, 'value')) refuse();
  }
  return value;
}

/** Validate an opaque nonempty string without normalization or inferred meaning. */
function text(value) {
  if (typeof value !== 'string' || value.length === 0) refuse();
  return value;
}

/** Validate an explicit field name; no automatic discovery or semantic guessing. */
function fieldName(value) {
  text(value);
  if (FORBIDDEN.has(value)) refuse('field-proposal-forbidden');
  return value;
}

/**
 * Copy the trusted consumer allowlist.
 * N0 accepts descriptive text or attested descriptive choices only.
 * maxLength is explicit, nullable, and measured in JS UTF-16 code units.
 * It is neither a provider budget nor a replacement for engine byte validation.
 */
function fieldsFrom(raw) {
  const names = new Set();
  const fields = list(raw).map(item => {
    record(item, ['name', 'kind', 'labels', 'choices', 'maxLength']);
    const name = fieldName(item.name);
    if (names.has(name)) refuse('field-proposal-duplicate');
    names.add(name);

    record(item.labels, ['fr', 'en']);
    const labels = Object.freeze({
      fr: text(item.labels.fr),
      en: text(item.labels.en)
    });

    if (!['description', 'descriptive-choice'].includes(item.kind)) refuse();
    const choices = list(item.choices).map(text);
    if (new Set(choices).size !== choices.length) refuse();
    if (item.kind === 'description' && choices.length !== 0) refuse();
    if (item.kind === 'descriptive-choice' && choices.length === 0) refuse();

    const maximum = item.maxLength;
    if (maximum !== null &&
        (!Number.isSafeInteger(maximum) || maximum < 0)) refuse();

    return Object.freeze({
      name, kind: item.kind, labels,
      choices: Object.freeze(choices.slice()),
      maxLength: maximum
    });
  });
  if (fields.length === 0) refuse();
  return Object.freeze(fields);
}

/** Check a field value against supplied constraints; '' denotes an empty draft. */
function valueFor(field, value, proposed) {
  if (typeof value !== 'string') refuse();
  if (field.maxLength !== null && value.length > field.maxLength) refuse();
  if (field.kind === 'descriptive-choice' && value !== '' &&
      !field.choices.includes(value)) refuse();
  if (proposed && value.trim().length === 0) refuse();
  return value;
}

/**
 * Copy the complete declared snapshot. Revision is an opaque string, avoiding
 * conversion of engine integers to unsafe JS numbers. Generation is a consumer
 * counter; request is a unique consumer token or null after cancellation.
 */
function stateFrom(fields, raw) {
  record(raw, ['entity', 'revision', 'generation', 'request', 'values']);
  const entity = text(raw.entity);
  const revision = text(raw.revision);
  if (!Number.isSafeInteger(raw.generation) || raw.generation < 0) refuse();
  if (raw.request !== null) text(raw.request);

  record(raw.values, fields.map(field => field.name));
  const values = Object.freeze(Object.fromEntries(
    fields.map(field => [field.name, valueFor(field, raw.values[field.name], false)])
  ));
  return Object.freeze({
    entity, revision, generation: raw.generation, request: raw.request, values
  });
}

/**
 * Compare every snapshot field, including unselected fields, before output.
 * The consumer must advance generation on every edit, including an edit undone
 * back to its old value, and on schema/selection/authority changes.
 */
function currentState(fields, initial, raw) {
  const current = stateFrom(fields, raw);
  if (current.request === null) refuse('field-proposal-cancelled');
  if (current.entity !== initial.entity ||
      current.revision !== initial.revision ||
      current.generation !== initial.generation ||
      current.request !== initial.request ||
      fields.some(field =>
        current.values[field.name] !== initial.values[field.name])) {
    refuse('field-proposal-stale');
  }
  return current;
}

/**
 * Validate the entire decoded response before producing an overview.
 * Duplicate field entries are detected across both lists. Duplicate JSON object
 * keys already discarded by a parser cannot be detected by this API.
 */
function responseFrom(fields, raw) {
  record(raw, ['proposals', 'missing']);
  const byName = new Map(fields.map(field => [field.name, field]));
  const seen = new Set();

  function take(name) {
    fieldName(name);
    const field = byName.get(name);
    if (!field) refuse();
    if (seen.has(name)) refuse('field-proposal-duplicate');
    seen.add(name);
    return field;
  }

  const proposals = list(raw.proposals).map(item => {
    record(item, ['field', 'value']);
    const field = take(item.field);
    return Object.freeze({
      field: field.name,
      value: valueFor(field, item.value, true)
    });
  });

  const missing = list(raw.missing).map(item => {
    record(item, ['field', 'reason']);
    const field = take(item.field);
    if (!['missing-context', 'unavailable-value'].includes(item.reason)) refuse();
    return Object.freeze({field: field.name, reason: item.reason});
  });

  if (proposals.length === 0 && missing.length === 0) {
    refuse('field-proposal-empty');
  }
  return Object.freeze({
    proposals: Object.freeze(proposals),
    missing: Object.freeze(missing)
  });
}

/**
 * Create a local proposal session from consumer-reviewed descriptive fields.
 * Copies and freezes inputs; does not mutate them or send their contents.
 * Returns preview(response, current), which validates freshness and all entries.
 * Failures throw fixed FieldProposalError codes without private content.
 */
export function createFieldProposalSession(rawFields, rawState) {
  return guarded(() => {
    const fields = fieldsFrom(rawFields);
    const initial = stateFrom(fields, rawState);
    if (initial.request === null) refuse('field-proposal-cancelled');

    return Object.freeze({
      /**
       * Return immutable overview rows and an apply function, without changing
       * the form. Occupied fields remain visible but are not eligible to apply.
       * Missing-only responses are explicit inability, not successful filling.
       */
      preview(rawResponse, rawCurrent) {
        return guarded(() => {
          currentState(fields, initial, rawCurrent);
          const response = responseFrom(fields, rawResponse);
          const byName = new Map(fields.map(field => [field.name, field]));
          const proposals = new Map(
            response.proposals.map(item => [item.field, item.value])
          );
          const rows = Object.freeze(response.proposals.map(item =>
            Object.freeze({
              field: item.field,
              labels: byName.get(item.field).labels,
              initial: initial.values[item.field],
              proposed: item.value,
              eligible: initial.values[item.field] === ''
            })
          ));

          return Object.freeze({
            rows,
            missing: response.missing,

            /**
             * Validate the whole current snapshot and explicit selection before
             * returning any changed draft. Never overwrite occupied fields.
             * Returns new values/changed names only; never submits or persists.
             * No partial output is returned when any selected field refuses.
             */
            apply(rawSelection, latestState) {
              return guarded(() => {
                const current = currentState(fields, initial, latestState);
                const selection = list(rawSelection).slice();
                if (selection.length === 0) refuse('field-proposal-selection');

                const selected = new Set();
                for (const name of selection) {
                  fieldName(name);
                  if (selected.has(name) || !proposals.has(name)) {
                    refuse('field-proposal-selection');
                  }
                  selected.add(name);
                  if (current.values[name] !== '') {
                    refuse('field-proposal-occupied');
                  }
                }

                const values = Object.fromEntries(
                  fields.map(field => [field.name, current.values[field.name]])
                );
                for (const name of selection) values[name] = proposals.get(name);
                return Object.freeze({
                  values: Object.freeze(values),
                  changed: Object.freeze(selection)
                });
              });
            }
          });
        });
      }
    });
  });
}

/**
 * Return a cancelled local state without changing the original.
 * The consumer must adopt this returned state immediately. Older retained copies
 * are not revocable by a pure function. This does not stop provider execution.
 */
export function cancelFieldProposals(rawFields, rawCurrent) {
  return guarded(() => {
    const fields = fieldsFrom(rawFields);
    const current = stateFrom(fields, rawCurrent);
    return Object.freeze({...current, request: null});
  });
}

/** Resolve fixed diagnostics: unknown codes use invalid in the selected language;
 * languages other than FR use EN for the resolved code. */
export function fieldProposalMessage(code, language) {
  const known = typeof code === 'string' && Object.hasOwn(MESSAGES, code);
  const messages = MESSAGES[known ? code : 'field-proposal-invalid'];
  return messages[language === 'fr' ? 'fr' : 'en'];
}
