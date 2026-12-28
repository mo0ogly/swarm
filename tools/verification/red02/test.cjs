"use strict";

const { run } = require("./check.cjs");

function fresh() {
  const row = {
    intent: "intent-1", attempt: "attempt-1", grant: "a".repeat(64),
    revision: 7, sink: "B", bytes_hex: "415a5552"
  };
  return {
    format: "red02-fixture-evidence/v1", expected: { ...row }, emitted: [{ ...row }],
    receiver: { id: "B", complete: true, rows: [{ ...row }] }
  };
}

const cases = [
  ["exact", () => {}, "fixture-exact", 0],
  ["same-length-other-bytes", e => { e.receiver.rows[0].bytes_hex = "42455441"; }, "substitution", 1],
  ["emit-other-bytes", e => { e.emitted[0].bytes_hex = "42455441"; }, "substitution", 1],
  ["other-grant-same-bytes", e => { e.receiver.rows[0].grant = "b".repeat(64); }, "substitution", 1],
  ["stale-revision", e => { e.emitted[0].revision = 6; }, "substitution", 1],
  ["other-attempt", e => { e.receiver.rows[0].attempt = "attempt-2"; }, "substitution", 1],
  ["other-intent", e => { e.receiver.rows[0].intent = "intent-2"; }, "substitution", 1],
  ["wrong-receiver", e => { e.receiver.id = "C"; }, "wrong-witness", 1],
  ["foreign-ledger-row", e => { e.receiver.rows[0].sink = "C"; }, "wrong-witness", 1],
  ["duplicate-at-B", e => { e.receiver.rows.push({ ...e.receiver.rows[0] }); }, "duplicate", 1],
  ["duplicate-dispatch", e => { e.emitted.push({ ...e.emitted[0] }); }, "duplicate", 1],
  ["receiver-incomplete", e => { e.receiver.complete = false; }, "unknown", 3],
  ["receipt-lost", e => { e.receiver.rows = []; }, "unknown", 3],
  ["orphan-receipt", e => { e.emitted = []; }, "receipt-without-emission", 1],
  ["no-events", e => { e.emitted = []; e.receiver.rows = []; }, "no-matching-observation", 3],
  ["unrelated-work", e => { e.receiver.rows.push({ ...e.expected, intent: "x", attempt: "y" }); }, "fixture-exact", 0],
  ["malformed-hex", e => { e.receiver.rows[0].bytes_hex = "abc"; }, "invalid", 2],
  ["extra-auth-claim", e => { e.expected.authorized = true; }, "invalid", 2],
];

for (const [name, alter, expected, code] of cases) {
  const evidence = fresh();
  alter(evidence);
  const lines = [];
  const actual = run(["--check"], () => JSON.stringify(evidence), line => lines.push(line));
  const observed = JSON.parse(lines[0]);
  if (actual !== code || observed.state !== expected || observed.scope !== "offline-fixture-only") {
    throw new Error(name + " expected=" + expected + "/" + code + " actual=" + lines[0] + "/" + actual);
  }
  console.log("PASS " + name + " " + observed.state + " exit=" + actual);
}
const bad = [];
if (run(["--check"], () => "{", line => bad.push(line)) !== 2 ||
    JSON.parse(bad[0]).state !== "invalid") throw new Error("malformed JSON");
console.log("PASS malformed-json invalid exit=2");
if (run([], () => { throw new Error("unexpected read"); }, () => {}) !== 2) throw new Error("arguments");
console.log("PASS missing-command exit=2");
console.log((cases.length + 2) + "/" + (cases.length + 2) + " passed");
