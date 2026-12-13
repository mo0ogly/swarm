//! SQL references here target main explicitly, independent of temporary namesakes.
//! Stored preparation documents and current method observations.
//! These reads never adopt a plan, authorize a launch or mutate preparation data.
use super::{RootStore, RootStoreError as E};
use crate::{Preparation, PreparationDocument};
use std::{error::Error, fmt};

/// A safe preparation read/write boundary and its original codec/SQL/IO cause.
/// Display never renders source documents, supplied IDs or private paths.
pub struct PreparationReadError {
    code: &'static str,
    cause: Box<dyn Error + Send + Sync>,
}
impl PreparationReadError {
    /// Static diagnostic family; neither absence nor permission follows from it.
    pub fn code(&self) -> &'static str { self.code }
}
impl fmt::Display for PreparationReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.code) }
}
impl fmt::Debug for PreparationReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, f) }
}
impl Error for PreparationReadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> { Some(self.cause.as_ref()) }
}
/// Retain a typed primary failure; Root's existing Cleanup wrapper owns siblings.
pub(crate) fn cause(code: &'static str, cause: impl Error + Send + Sync + 'static) -> E {
    E::Preparation(Box::new(PreparationReadError { code, cause: Box::new(cause) }))
}
/// Data deliberately separated from method-unavailability causes. Consumers must
/// select the DTO and preserve original causes on later output/close failure.
/// Neither the DTO nor the sidecar is an execution or conversion permission.
pub struct PreparationReadObservation<T> {
    pub value: T,
    pub causes: Vec<E>,
}

/// Go list envelope. An explicit null limit is the saved unlimited policy;
/// zero rows is a presentation choice, never deletion or lack of preparations.
#[derive(serde::Serialize)]
pub struct PreparationList {
    pub preparations: Vec<Preparation>,
    pub limit: Option<usize>,
}
/// Read a retained SQLite text/blob body without coercing another SQL type.
/// Finalization belongs to the caller; allocation/SQL causes propagate safely.
pub(super) fn body(row: &rusqlite::Row<'_>, index: usize) -> Result<Vec<u8>, E> {
    match row.get_ref(index).map_err(E::Sql)? {
        rusqlite::types::ValueRef::Blob(raw) | rusqlite::types::ValueRef::Text(raw) => Ok(raw.to_vec()),
        other => Err(E::Sql(rusqlite::Error::InvalidColumnType(index, "preparation body".into(), other.data_type()))),
    }
}
/// Decode stored Go fields using the shared ordered duplicate/null/type rules,
/// then bind the projection to actual row identity/revision/Work association.
/// Malformed records never become a successful absent preparation.
fn preparation(row: &rusqlite::Row<'_>) -> Result<Preparation, E> {
    let id: String = row.get(0).map_err(E::Sql)?;
    let work: Option<String> = row.get(1).map_err(E::Sql)?;
    let revision: i64 = row.get(2).map_err(E::Sql)?;
    let value: Preparation = crate::work::decode(&body(row, 3)?, crate::preparation_models::shape_preparation())
        .map_err(|e| cause("preparation-document-invalid", e))?;
    if value.id != id || value.work_id != work.unwrap_or_default() || value.revision != revision {
        return Err(E::Refused("preparation-row-identity-mismatch"));
    }
    Ok(value)
}
/// Select one known row with parameterized SQL; no default ID or creation.
pub(super) fn stored(db: &rusqlite::Connection, id: &str) -> Result<Preparation, E> {
    let mut statement = db.prepare("SELECT id,work_id,revision,body FROM main.preparations WHERE id=?1").map_err(E::Sql)?;
    let result = (|| {
        let mut rows = statement.query([id]).map_err(E::Sql)?;
        let row = rows.next().map_err(E::Sql)?.ok_or(E::Refused("preparation-not-found"))?;
        preparation(row)
    })();
    super::finished(result, statement.finalize().map_err(E::Sql))
}
/// Convert an already validated nullable row bound to SQLite's unlimited -1.
/// This is SQLite vocabulary/representation, never a second operator ceiling.
fn sql_limit(limit: Option<usize>) -> Result<i64, E> {
    limit.map(i64::try_from).transpose().map(|value| value.unwrap_or(-1))
        .map_err(|e| cause("preparation-limit-representation", e))
}
/// Only Go's freshness branch with a verdict, adopted brief and current need
/// consumes method sources. Other rows do not acquire an irrelevant IO failure.
fn needs_method(p: &Preparation) -> bool {
    p.verdict.is_some() && !p.receipt_historical && p.adopted_brief.as_deref().is_some_and(|brief|
        brief.need_hash == p.documents.as_ref().and_then(|d| d.get("besoin")).map(|d| d.sha256.as_str()).unwrap_or(""))
}
#[cfg(target_os = "linux")]
impl RootStore {
    /// Observe embedded framing/work models under current saved caps and role
    /// body policy, with the shared Root/material/transaction guard. No draft,
    /// provider, authority, visit or execution mutation; catalogue/schema errors
    /// refuse instead of returning partial or empty success.
    pub fn preparation_templates(&self)->Result<PreparationReadObservation<Vec<super::preparation_templates::PreparationTemplate>>,E>{
        self.preparation_observed(|_,_,_|super::preparation_templates::catalogue(&self.read_settings()?.values))
    }
    /// Resolve a current or historical template ID without adopting its data.
    /// Unknown IDs refuse, retaining the same role/graph validation and Root
    /// cleanup semantics as catalogue reads. No user text enters diagnostics.
    pub fn preparation_template(&self,id:&str)->Result<PreparationReadObservation<super::preparation_templates::PreparationTemplate>,E>{
        self.preparation_observed(|_,_,_|{
            let templates=super::preparation_templates::catalogue(&self.read_settings()?.values)?;
            super::preparation_templates::select(&templates,id)
        })
    }
    /// Validate questionnaire JSON and project a fresh draft under saved answer,
    /// document/plan/task policies. The read-only snapshot owns no receipt or
    /// adoption: completeness never authorizes launch. Unknown/malformed data,
    /// policy, catalogue, encoding and cleanup causes propagate unchanged.
    pub fn preparation_template_check(&self,raw:&[u8])->Result<PreparationReadObservation<super::preparation_template_check::Check>,E>{
        self.preparation_observed(|_,_,_|{
            let r=super::preparation_template_check::decode(raw)?;
            let settings=self.read_settings()?.values;
            let limits=settings.preparation_template_policy().map_err(E::Settings)?;
            let plan=settings.preparation_plan_policy().map_err(E::Settings)?;
            let task=settings.mutation_limits().map_err(E::Settings)?.task;
            let templates=super::preparation_templates::catalogue(&settings)?;
            let template=super::preparation_templates::select(&templates,&r.template_id)?;
            super::preparation_template_check::check(&template,&r,&limits,&plan,&task)
        })
    }
    /// Guard read-only SQL/material association, saved policy and explicit rollback.
    /// Retain unavailable-method causes even if an outer path/close check fails;
    /// no snapshot atomicity, policy adoption or execution authority is inferred.
    fn preparation_observed<T>(&self, read: impl FnOnce(&rusqlite::Connection, &crate::PreparationReadPolicy, &mut Vec<E>) -> Result<T, E>) -> Result<PreparationReadObservation<T>, E> {
        let mut causes = Vec::new();
        let result = super::material_path::with_material_read(self, || {
            let policy = self.read_settings()?.values.preparation_read_policy().map_err(E::Settings)?;
            let mut tx = self.db.unchecked_transaction().map_err(E::Sql)?;
            tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            let result = read(&tx, &policy, &mut causes);
            super::finished(result, tx.rollback().map_err(E::Sql))
        });
        match result {
            Ok(value) => Ok(PreparationReadObservation { value, causes }),
            Err(mut primary) => {
                for cause in causes { primary = E::Cleanup { primary: Some(Box::new(primary)), cleanup: Box::new(cause) }; }
                Err(primary)
            }
        }
    }
    /// Project Go plan_ready from stored hashes and observed current method bytes.
    /// Unavailable methods or incoherent recorded document digests retain false
    /// plus safe original causes. Data remains readable for supported repair;
    /// this establishes no acceptance, authorship or OS confinement.
    pub(super) fn preparation_project(&self, p: &mut Preparation, policy: &crate::PreparationReadPolicy, causes: &mut Vec<E>) -> Result<(), E> {
        if !needs_method(p) { crate::preparation_models::apply_freshness(p, None); return Ok(()); }
        if !crate::preparation_models::verdict_document_digests_match(p) {
            p.plan_ready=false;causes.push(E::Refused("preparation-document-digest-mismatch"));return Ok(());
        }
        let mut observed = super::preparation_methods::catalogue(&self.root, policy.method_max_bytes)?;
        causes.append(&mut observed.causes);
        let id = if p.method == "audit_pdca" { "audit-pdca" } else { &p.method };
        let hash = observed.value.iter().find(|method| method.id == id && method.available).map(|method| method.sha256.as_str());
        crate::preparation_models::apply_freshness(p, hash); Ok(())
    }
    /// Read a finite supported method catalogue and actual source hashes under
    /// current saved policy. Unavailable entries retain safe reason and causes;
    /// they do not select fallback or become conversion/launch authorization.
    pub fn preparation_methods(&self) -> Result<PreparationReadObservation<Vec<crate::PreparationMethod>>, E> {
        self.preparation_observed(|_, policy, causes| {
            let mut observed = super::preparation_methods::catalogue(&self.root, policy.method_max_bytes)?;
            causes.append(&mut observed.causes); Ok(observed.value)
        })
    }
    /// List newest recorded rows by SQLite rowid, with the persisted row bound
    /// and freshly projected plan_ready. Empty/unlimited/zero remain distinct;
    /// typed SQL/codec/material/close errors refuse, no history is changed.
    /// `reader_token` is the caller's local bearer credential (`None` = bare
    /// session, never authorization), with the BF-16 frontier semantics of
    /// `preparation_show`: any listed preparation whose recorded turns match
    /// an admission receipt inherits its source dialogue's classified domain,
    /// and the whole list refuses before serving any byte.
    pub fn preparation_list(&self, reader_token: Option<&str>) -> Result<PreparationReadObservation<PreparationList>, E> {
        self.preparation_observed(|db, policy, causes| {
            let mut statement = db.prepare("SELECT id,work_id,revision,body FROM main.preparations ORDER BY rowid DESC LIMIT ?1").map_err(E::Sql)?;
            let result = (|| {
                let mut rows = statement.query([sql_limit(policy.list_limit)?]).map_err(E::Sql)?;
                let mut preparations = Vec::new();
                while let Some(row) = rows.next().map_err(E::Sql)? {
                    let mut p = preparation(row)?; self.preparation_project(&mut p, policy, causes)?;
                    // BF-16d: each listed row is judged like `preparation_show`;
                    // the first matched-admission row without a sufficient
                    // reader refuses the WHOLE list before any byte is served.
                    super::preparation_dialogue::reader_verdict(self, db, &p, &recorded_turn_keys(db, &p)?, reader_token)?;
                    preparations.push(p);
                }
                Ok(PreparationList { preparations, limit: policy.list_limit })
            })();
            super::finished(result, statement.finalize().map_err(E::Sql))
        })
    }
    /// Read one retained preparation, recomputing plan_ready from actual method
    /// observations. ID is a query parameter, never a path or default Work.
    /// Missing/malformed/misbound data and all enclosing IO/close errors refuse.
    /// `reader_token` is the caller's local bearer credential (`None` = bare
    /// session, never authorization), with the same semantics as
    /// `preparation_dialogue`. BF-16a presentation frontier (BF-16b): when at
    /// least one admission receipt matches this preparation's recorded turns,
    /// the same reader verdict as the dialogue frontier runs BEFORE any byte is
    /// served — the adopted documents exposed here inherit their source turn's
    /// classified domain, so an under-cleared reader is refused with the shared
    /// `blp-dialogue-*` codes. Zero matched receipts keeps the legacy
    /// bare-session read.
    pub fn preparation_show(&self, id: &str, reader_token: Option<&str>) -> Result<PreparationReadObservation<Preparation>, E> {
        if !crate::valid_preparation_key(id) { return Err(E::Refused("preparation-id-invalid")); }
        self.preparation_observed(|db, policy, causes| {
            let mut p = stored(db, id)?; self.preparation_project(&mut p, policy, causes)?;
            super::preparation_dialogue::reader_verdict(self, db, &p, &recorded_turn_keys(db, &p)?, reader_token)?;
            Ok(p)
        })
    }
    /// Observe retained dialogue for one reader under one readonly
    /// SQL/material/settings guard (BF-16a domain inheritance). `reader_token`
    /// is the caller's local bearer credential (`None` = bare session, never
    /// authorization). Decision is scan-then-decide: the dialogue rows and the
    /// admission receipt directory are read first (a data read that discloses
    /// nothing by itself), and only when at least one receipt matches this
    /// preparation's recorded turns does the reader verdict run — bare session
    /// → `blp-dialogue-authentication-required`, absent trust journal →
    /// `blp-dialogue-policy-required`, unknown/disabled token → typed
    /// `TrustError::Authorization`, non-current recorded policy →
    /// `blp-dialogue-policy-stale`, failed capsule re-verification or missing
    /// clearance → `blp-dialogue-access-denied`. Zero matched receipts serves
    /// the legacy unclassified read without any Trust state, so existing bare
    /// session consumers keep working. A refusal discloses no turn byte. All
    /// other legacy properties hold unchanged: current method hashes and
    /// document source-turn references determine stale/used flags; method
    /// failures remain sidecars even on later SQL/refusal/close errors; all
    /// turns are read without a second history cap; legacy active turns
    /// refuse; native active records must bind this physical Root. No stop,
    /// timeout heuristic, budget/reservation/history mutation or provider
    /// call. Receipt reads are fail-closed: an unreadable or undecodable
    /// matching candidate refuses rather than authorizes. This is a
    /// presentation frontier only, no acceptance, dispatch or execution
    /// authority; producer-internal dialogue reads stay uncontrolled.
    pub fn preparation_dialogue(&self,id:&str,reader_token:Option<&str>)->Result<PreparationReadObservation<Vec<crate::PreparationTurn>>,E>{
        if !crate::valid_preparation_key(id){return Err(E::Refused("preparation-id-invalid"));}
        self.preparation_observed(|db,policy,causes|{
            let p=stored(db,id)?;
            let mut methods=super::preparation_methods::catalogue(&self.root,policy.method_max_bytes)?;
            causes.append(&mut methods.causes);
            let id=if p.method=="audit_pdca"{"audit-pdca"}else{p.method.as_str()};
            let hash=methods.value.iter().find(|m|m.id==id && m.available).map(|m|m.sha256.as_str());
            super::preparation_dialogue::read_controlled(self,db,&p,hash,&self.instance()?,reader_token)
        })
    }
    /// Observe preparation estimates/cost coverage in one read-only SQL snapshot.
    /// Saved warning policy is read before SQL; this is not a policy lease. All
    /// stored monetary/identity/codec/SQL and enclosing material/close failures
    /// propagate. No provider, visit, reservation, document or budget mutation.
    pub fn preparation_budget(&self,id:&str)->Result<PreparationReadObservation<super::PreparationBudgetView>,E>{
        if !crate::valid_preparation_key(id){return Err(E::Refused("preparation-id-invalid"));}
        let settings=self.read_settings()?;
        if settings.values.work_budget_warning_percent.is_none(){return Err(E::Refused("budget-warning-policy-missing"));}
        self.preparation_observed(|db,_,_|super::preparation_budget::read(db,&stored(db,id)?,settings.values.budget_warning_percent()))
    }
    /// Observe one project source with a full-file digest under actual connected
    /// Root association. Range/content caps come from saved source policy; the
    /// supplied environment contributes capture time only. No snapshot lease,
    /// source authentication, transmission, adoption or mutation is established.
    pub fn preparation_source<W:crate::WorkEnvironment>(&self,id:&str,path:&str,start:i64,end:i64,environment:&mut W)->Result<PreparationReadObservation<crate::PreparationSource>,E>{
        if !crate::valid_preparation_key(id){return Err(E::Refused("preparation-id-invalid"));}
        let at=environment.timestamp().map_err(E::Runtime)?;
        self.preparation_observed(|db,_,_|{
            stored(db,id)?;let policy=self.read_settings()?.values.preparation_source_policy().map_err(E::Settings)?;
            let project=super::preparation_capture::project(&self.root,&self.instance()?)?;
            let reference=super::preparation_capture::SourceRef{path:path.into(),start_line:start,end_line:end,sha256:String::new()};
            super::finished(super::preparation_capture::excerpt(&project,&reference,&policy,&at),super::preparation_capture::close(project))
        })
    }
    /// Discover allowed paths under a descriptor-bound project and a SQL-read
    /// preparation identity. Settings are read under the material reservation;
    /// filesystem contents are a non-atomic observation, not future permission.
    /// Policy truncation is explicit; IO/codec/identity/close failures propagate.
    pub fn preparation_files(&self,id:&str,scope:&str,query:&str)->Result<PreparationReadObservation<super::PreparationSourceFiles>,E>{
        if !crate::valid_preparation_key(id){return Err(E::Refused("preparation-id-invalid"));}
        self.preparation_observed(|db,_,_|{
            stored(db,id)?;let policy=self.read_settings()?.values.preparation_source_policy().map_err(E::Settings)?;
            let project=super::preparation_capture::project(&self.root,&self.instance()?)?;
            super::finished(super::preparation_files::list(&project,scope,query,&policy),super::preparation_capture::close(project))
        })
    }
    /// Read earlier document snapshots newest revision first. Positive before
    /// is exclusive; absence uses Go's i64 max sentinel, not a product cutoff.
    /// The saved history row limit is explicit. No visit, write, adoption or
    /// launch. `reader_token` is the caller's local bearer credential (`None`
    /// = bare session, never authorization), with the same semantics as
    /// `preparation_dialogue`. BF-16a presentation frontier (BF-16b): when at
    /// least one admission receipt matches this preparation's recorded turns,
    /// the same reader verdict as the dialogue frontier runs BEFORE any
    /// document byte is served — adopted documents inherit their source turn's
    /// classified domain, so an under-cleared reader is refused with the
    /// shared `blp-dialogue-*` codes. Zero matched receipts keeps the legacy
    /// bare-session read.
    pub fn preparation_history(&self, id: &str, kind: &str, before: Option<i64>, reader_token: Option<&str>) -> Result<PreparationReadObservation<Vec<PreparationDocument>>, E> {
        if !crate::valid_preparation_key(id) { return Err(E::Refused("preparation-id-invalid")); }
        if !matches!(kind, "besoin" | "brief" | "plan") { return Err(E::Refused("preparation-document-kind-invalid")); }
        if before.is_some_and(|value| value < 1) { return Err(E::Refused("preparation-revision-invalid")); }
        self.preparation_observed(|db, policy, causes| {
            let mut p = stored(db, id)?; self.preparation_project(&mut p, policy, causes)?;
            super::preparation_dialogue::reader_verdict(self, db, &p, &recorded_turn_keys(db, &p)?, reader_token)?;
            let mut statement = db.prepare("SELECT kind,revision,body FROM main.preparation_documents WHERE preparation_id=?1 AND kind=?2 AND revision<?3 ORDER BY revision DESC LIMIT ?4").map_err(E::Sql)?;
            let result = (|| {
                let mut rows = statement.query(rusqlite::params![id, kind, before.unwrap_or(i64::MAX), sql_limit(policy.history_limit)?]).map_err(E::Sql)?;
                let mut documents = Vec::new();
                while let Some(row) = rows.next().map_err(E::Sql)? {
                    let document: PreparationDocument = crate::work::decode(&body(row, 2)?, crate::preparation_models::shape_preparation_document())
                        .map_err(|e| cause("preparation-history-document-invalid", e))?;
                    let stored_kind: String = row.get(0).map_err(E::Sql)?;
                    let revision: i64 = row.get(1).map_err(E::Sql)?;
                    if document.kind != stored_kind || document.revision != revision { return Err(E::Refused("preparation-history-row-mismatch")); }
                    documents.push(document);
                }
                Ok(documents)
            })();
            super::finished(result, statement.finalize().map_err(E::Sql))
        })
    }
}

/// Read only the (provider, request_hash) pairs recorded for one preparation's
/// turns, under the caller's read snapshot — the minimal decision input for the
/// shared reader verdict on the show/history frontiers. Turn bytes ARE read and
/// decoded here (provider/request_hash live in the recorded turn body) but only
/// as a decision input: prompts are cleared before the values are returned, and
/// no turn or document byte is served by this helper. Identity mismatch refuses
/// like the dialogue frontier's row binding; unlike the dialogue read, no
/// active-history observation runs (the show/history frontiers observe
/// documents, not live calls). BF-16c: also consumed by the send/stop
/// frontiers inside their write transaction — same decision input, same
/// zero-serve guarantee.
pub(super) fn recorded_turn_keys(db:&rusqlite::Connection,p:&Preparation)->Result<Vec<crate::PreparationTurn>,E>{
    let mut statement=db.prepare("SELECT id,preparation_id,status,body FROM main.preparation_turns WHERE preparation_id=?1 ORDER BY rowid").map_err(E::Sql)?;
    let result=(||{
        let mut rows=statement.query([&p.id]).map_err(E::Sql)?;
        let mut out=Vec::new();
        while let Some(row)=rows.next().map_err(E::Sql)?{
            let id:String=row.get(0).map_err(E::Sql)?;
            let parent:String=row.get(1).map_err(E::Sql)?;
            let status:String=row.get(2).map_err(E::Sql)?;
            let mut turn:crate::PreparationTurn=crate::work::decode(&body(row,3)?,crate::preparation_turn::shape_preparation_turn()).map_err(|e|cause("preparation-dialogue-document-invalid",e))?;
            if turn.id!=id || turn.preparation_id!=parent || parent!=p.id{return Err(E::Refused("preparation-dialogue-row-identity-mismatch"));}
            turn.status=status;
            turn.prompt.clear();
            out.push(turn);
        }
        Ok(out)
    })();
    super::finished(result,statement.finalize().map_err(E::Sql))
}
