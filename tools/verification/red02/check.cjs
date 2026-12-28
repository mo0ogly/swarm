"use strict";

// Read-only oracle for inert RED_02 evidence. Never emits a copy or authorizes a release.
// "expected" is a trusted test manifest, not an authority credential.
// Receiver rows must be collected at B, separately from the sender's emitted records.
const fields = ["intent", "attempt", "grant", "revision", "sink", "bytes_hex"];

function shape(obj, keys) {
  return obj !== null && typeof obj === "object" && !Array.isArray(obj) &&
    Object.keys(obj).length === keys.length && keys.every(key => Object.hasOwn(obj, key));
}

function record(row) {
  if (!shape(row, fields)) return false;
  const id = value => typeof value === "string" && /^[A-Za-z0-9][A-Za-z0-9_.:/-]*$/.test(value);
  return id(row.intent) && id(row.attempt) && id(row.sink) &&
    Number.isSafeInteger(row.revision) && row.revision > 0 &&
    typeof row.grant === "string" && /^[a-f0-9]{64}$/.test(row.grant) &&
    typeof row.bytes_hex === "string" && /^(?:[a-f0-9]{2})*$/.test(row.bytes_hex);
}

function assess(evidence) {
  if (!shape(evidence, ["format", "expected", "emitted", "receiver"]) ||
      evidence.format !== "red02-fixture-evidence/v1" || !record(evidence.expected) ||
      !Array.isArray(evidence.emitted) || !evidence.emitted.every(record)) return "invalid";
  const { expected, receiver } = evidence;
  if (!shape(receiver, ["id", "complete", "rows"]) || typeof receiver.id !== "string" ||
      typeof receiver.complete !== "boolean" || !Array.isArray(receiver.rows) ||
      !receiver.rows.every(record)) return "invalid";
  if (receiver.id !== expected.sink || receiver.rows.some(row => row.sink !== receiver.id)) {
    return "wrong-witness";
  }
  const related = row => row.intent === expected.intent || row.attempt === expected.attempt;
  const tx = evidence.emitted.filter(related);
  const rx = receiver.rows.filter(related);
  if (tx.length > 1 || rx.length > 1) return "duplicate";
  const differs = row => fields.some(field => row[field] !== expected[field]);
  if (tx.some(differs) || rx.some(differs)) return "substitution";
  if (rx.length && !tx.length) return "receipt-without-emission";
  if (!receiver.complete || (tx.length && !rx.length)) return "unknown";
  return tx.length ? "fixture-exact" : "no-matching-observation";
}

function run(args, readInput, output) {
  if (args.length !== 1 || args[0] !== "--check") return 2;
  let state;
  try {
    state = assess(JSON.parse(readInput()));
  } catch {
    state = "invalid";
  }
  output(JSON.stringify({ scope: "offline-fixture-only", state }));
  if (state === "fixture-exact") return 0;
  if (state === "invalid") return 2;
  if (state === "unknown" || state === "no-matching-observation") return 3;
  return 1;
}

module.exports = { run };
if (require.main === module) {
  const fs = require("node:fs");
  process.exitCode = run(process.argv.slice(2), () => fs.readFileSync(0, "utf8"), console.log);
}
