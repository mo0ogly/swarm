-- Additive schema 37 -> 38 migration for durable post-relay direct `planning.decide`
-- superseded refusals (`_LD 12` / `SWARM-APEX-HAMADA-R1` Lot D1, strict post-quantum SHA3-512).
CREATE TABLE direct_planning_superseded_refusals(
 event_id TEXT PRIMARY KEY,
 schema_version INTEGER NOT NULL CHECK(schema_version=1),
 work_id TEXT NOT NULL REFERENCES works(id),
 scope_id TEXT NOT NULL,
 superseded_holder TEXT NOT NULL,
 superseded_generation INTEGER NOT NULL CHECK(superseded_generation>0),
 superseded_scope_revision INTEGER NOT NULL CHECK(superseded_scope_revision>0),
 observed_current_holder TEXT NOT NULL,
 observed_current_generation INTEGER NOT NULL CHECK(observed_current_generation>0),
 observed_current_scope_revision INTEGER NOT NULL CHECK(observed_current_scope_revision>0),
 observed_current_scope_state TEXT NOT NULL,
 observed_work_revision INTEGER NOT NULL CHECK(observed_work_revision>0),
 reason_code TEXT NOT NULL CHECK(reason_code IN ('stale_lease','revision_conflict')),
 request_sha3_512 TEXT NOT NULL,
 artifact_name TEXT NOT NULL,
 artifact_sha256 TEXT NOT NULL,
 artifact_sha3_512 TEXT NOT NULL,
 diagnostic_json BLOB NOT NULL,
 recorded_at TEXT NOT NULL,
 replay_count INTEGER NOT NULL DEFAULT 0 CHECK(replay_count>=0),
 conflict_count INTEGER NOT NULL DEFAULT 0 CHECK(conflict_count>=0),
 last_observed_at TEXT NOT NULL
);
CREATE INDEX direct_planning_superseded_refusals_work ON direct_planning_superseded_refusals(work_id, recorded_at);
CREATE TABLE direct_planning_superseded_refusal_events(
 seq INTEGER PRIMARY KEY AUTOINCREMENT,
 event_id TEXT NOT NULL REFERENCES direct_planning_superseded_refusals(event_id),
 work_id TEXT NOT NULL REFERENCES works(id),
 disposition TEXT NOT NULL CHECK(disposition IN ('recorded','replay_refused','payload_conflict')),
 reason_code TEXT NOT NULL CHECK(reason_code IN ('stale_lease','revision_conflict')),
 request_sha3_512 TEXT NOT NULL,
 observed_current_holder TEXT NOT NULL,
 observed_current_generation INTEGER NOT NULL CHECK(observed_current_generation>0),
 observed_current_scope_revision INTEGER NOT NULL CHECK(observed_current_scope_revision>0),
 observed_at TEXT NOT NULL
);
CREATE INDEX direct_planning_superseded_refusal_events_event ON direct_planning_superseded_refusal_events(event_id, seq);
PRAGMA user_version=38;
