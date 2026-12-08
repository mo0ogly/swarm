//! Readonly managed review custody, acquired outside Root SQL/settings locks.
use super::{journal, managed_execution, publication, runtime::Receipt, store, Request, ReviewSource, TaskValidationPreview};
use crate::{root_store::{finished, review_recovery::Recovery, RootStore, RootStoreError as E}, AgentLaunchError as A};
use std::path::PathBuf;

/// A readonly inspector owns one existing native candidate and its actual
/// completed control job. Keep outside generic result/cleanup wrappers; no
/// provider grant, future freshness lease or task acceptance is represented.
pub(in crate::root_store) struct ReviewCandidate {
    session: managed_execution::Session,
    job: store::Job,
    metadata: serde_json::Value,
    review:Option<crate::IndependentReview>,
    inspection_retry: Option<(i64, Recovery)>,
    focused_inventory: Option<crate::root_store::review_preview::ManagedReviewInventory>,
    opinion_only: bool,
}
impl ReviewCandidate {
    /// Recompute current Root source and bind its initial input inventory to the
    /// original control job. Drift refuses before reviewer/publication, without
    /// Git inside SQL, mutation, fallback or a transferable freshness lease.
    pub(in crate::root_store) fn preview(&self, root: &RootStore, tx: &rusqlite::Connection,
        settings: &crate::EngineSettingsDocument, work: &str, request: &Request,review:Option<&crate::IndependentReview>) -> Result<TaskValidationPreview, A> {
        if review!=self.review.as_ref(){return Err(A::Refused("review-managed-held-record-changed"));}
        let prepared=managed_execution::prepare_for_review(tx,&root.directory,&root.root,settings,work,request,&self.session.data,self.source())?;
        let source=managed_execution::bound_source(tx,&self.job,&prepared.preview.source_sha256,Some(self.candidate()))?;
        if source!=self.job.source_sha256 {return Err(A::Refused("managed-review-inputs-stale"));}
        Ok(prepared.preview)
    }
    /// Borrow the original proof verified during read-only acquisition for
    /// comparison in the caller's snapshot. It confers no launch authority.
    pub(in crate::root_store) fn inspection_retry(&self) -> Option<&Recovery> {
        self.inspection_retry.as_ref().map(|(_, recovery)| recovery)
    }
    /// Preserve the source purpose across initial, current and final reads.
    fn source(&self) -> ReviewSource<'_> {
        review_source(self.review.as_ref(), self.inspection_retry())
    }
    /// Borrow the complete checkpoint; a digest or DTO alone grants no access.
    pub(in crate::root_store) fn candidate(&self) -> &crate::managed_repository::ManagedCandidate { &self.session.data.candidate }
    /// Holder-anchored complete repository path, valid only while this owner lives.
    /// It must not be persisted or returned as a reusable public source reference.
    pub(in crate::root_store) fn repository(&self) -> PathBuf { self.session.repository() }
    /// Retained public-shaped control observations, without kernel/host/path data.
    /// Full original mapping is separately checked before readonly context output.
    pub(in crate::root_store) fn metadata(&self) -> &serde_json::Value { &self.metadata }
    /// Share the bound control inventory. In focused mode this attests the
    /// original control receipt, not current unselected checkout bytes.
    pub(in crate::root_store) fn observed_artifact(&self, name: &str) -> Option<&str> {
        self.session.observed_artifact(name)
    }
    /// Compare the original parent and candidate outside SQL locks when the
    /// complete tracked tree cannot fit the configured delivery limit.
    /// Small candidates preserve their historical context and receipt bytes.
    pub(in crate::root_store) fn focused_inventory(
        &self,
    ) -> Option<&crate::root_store::review_preview::ManagedReviewInventory> {
        self.focused_inventory.as_ref()
    }
    /// Read only a tracked symlink's literal target, never a linked file.
    pub(in crate::root_store) fn link(&self, name:&str) -> Result<String,E> { self.session.review_link(name) }
    /// Reinspect the same source perimeter after materialization. Reacquisition
    /// binds the original Git identities and confirms current selected bytes.
    pub(in crate::root_store) fn refresh(&self,root:&RootStore)->Result<(),E>{
        let fresh=managed_execution::acquire_for_review(root,&self.job,self.candidate(),self.source(),self.opinion_only)?;
        let result = (|| {
            if fresh.data != self.session.data {
                return Err(E::Refused("task-validation-managed-inputs-changed"));
            }
            self.verify_scope(&fresh)?;
            if let Some((revision, _)) = self.inspection_retry.as_ref() {
                if root.read_work(&self.job.work_id)?.revision != *revision {
                    return Err(E::Refused("review-managed-recovery-changed"));
                }
            }
            Ok(())
        })();
        finished(result,fresh.close())
    }
    /// Verify every selected raw path in an opinion session before use.
    /// Full publication sessions already verified the full tree.
    fn verify_scope(&self, session: &managed_execution::Session) -> Result<(), E> {
        if self.opinion_only {
            let scope = self.focused_inventory.as_ref().ok_or(E::Refused("review-focused-inventory-required"))?;
            for (name, _) in scope.focused_paths()? {
                session.verify_review_source(name)?;
            }
        }
        Ok(())
    }
    /// Release every held candidate descriptor and preserve explicit close errors.
    pub(in crate::root_store) fn close(self)->Result<(),E>{self.session.close()}
}

/// Select actual ordinary vs managed Work under a short read snapshot. Managed
/// mode requires a published native v3 job and complete successful originals;
/// only then pin its existing candidate after checked snapshot/lock release.
/// No preparation, file/SQL write, reviewer call or capacity reservation occurs.
pub(in crate::root_store) fn acquire(root:&RootStore,work:&str,request:&Request)->Result<Option<ReviewCandidate>,E>{
    acquire_using(root,work,request,None)
}
/// Pin an exact existing candidate for material inspection. An applicable
/// original retry decision is read from the Root; the public request carries
/// only identity and revision. No debit or provider authority is returned.
pub(in crate::root_store) fn acquire_inspection(root:&RootStore,work:&str,request:&Request)->Result<Option<ReviewCandidate>,E>{
    acquire_bound(root, work, request, None, Purpose::Inspection)
}
/// Internal retained-review variant. Native job callers still require their
/// exact running record; publication inspection may select a completed opinion
/// only after verifying its actual original. Source equality grants no permission.
pub(in crate::root_store) fn acquire_using(root:&RootStore,work:&str,request:&Request,review:Option<&crate::IndependentReview>)->Result<Option<ReviewCandidate>,E>{
    acquire_bound(root, work, request, review, Purpose::Review)
}

/// A task publication always rechecks all original files before an effect.
/// The reviewer may have seen a focused context on the same bound candidate.
pub(in crate::root_store) fn acquire_final(root:&RootStore,work:&str,request:&Request,review:Option<&crate::IndependentReview>)->Result<Option<ReviewCandidate>,E>{
    acquire_bound(root, work, request, review, Purpose::Publication)
}

/// Select an explicit retry only for a Root-verified recovery observation.
fn review_source<'a>(review: Option<&'a crate::IndependentReview>, retry: Option<&'a Recovery>) -> ReviewSource<'a> {
    match retry {
        Some(retry) => ReviewSource::ReviewerRetry(&retry.previous),
        None => managed_execution::review_source(review),
    }
}

/// Separate source inspection from new claims and full publication custody.
enum Purpose { Inspection, Review, Publication }

/// Pin the verified control origin, then verify either the reviewer selection
/// or the complete publication preimage outside Root transactions.
fn acquire_bound(root:&RootStore,work:&str,request:&Request,review:Option<&crate::IndependentReview>,purpose:Purpose)->Result<Option<ReviewCandidate>,E>{
    let reservation=root.directory.reserve(false,false).map_err(E::Storage)?;
    let observed=(||{
        let tx=root.db.unchecked_transaction().map_err(E::Sql)?;
        let result=(||{
            let current=crate::read_recorded_work(&tx,work).map_err(E::Work)?;
            if !current.planning.as_deref().is_some_and(|p|p.repository.is_some()){return Ok(None);}
            if current.revision!=request.expected_revision{return Err(E::Refused("review-revision-conflict"));}
            let task=current.tasks.iter().flatten().find(|t|t.id==request.task_id).ok_or(E::Refused("review-task-missing"))?;
            let inspection_retry = if matches!(purpose, Purpose::Inspection) && task.independent_review.as_deref().is_some_and(|review| review.state == "error") {
                let settings = root.read_settings()?;
                root.managed_review_recovery(&tx, &current, &request.task_id, &settings)?
                    .map(|recovery| (current.revision, recovery))
            } else {
                None
            };
            let validation=task.automatic_validation.as_deref().ok_or(E::Refused("review-native-controls-required"))?;
            let id=store::recorded_id_for_receipt(&tx,work,&task.id,&validation.receipt).map_err(launch)?
                .ok_or(E::Refused("review-native-controls-required"))?;
            let (receipt, hash): (Receipt, String) = journal::read(root, &journal::name("job", &id))?;
            let job = publication::recorded_original(root, &receipt, &hash)?;
            if receipt.schema_version!=3 || !publication::all_passed(&receipt){return Err(E::Refused("review-managed-controls-required"));}
            let candidate=receipt.managed_candidate.as_ref().ok_or(E::Refused("review-managed-candidate-required"))?;
            if job.work_id!=work || job.task_id!=request.task_id || candidate.work!=work || candidate.task!=request.task_id {
                return Err(E::Refused("review-managed-candidate-mismatch"));
            }
            let metadata=recorded_metadata(&receipt,&job,&hash)?;
            let planning = current.planning.as_deref().ok_or(E::Refused("review-managed-plan-required"))?;
            let focus = planning.reviewer.as_deref()
                .and_then(|reviewer| reviewer.max_files.as_deref())
                .copied()
                .filter(|limit| *limit > 0)
                .filter(|limit| usize::try_from(*limit).is_ok_and(|cap| candidate.review_entries().len() > cap))
                .and_then(|limit| planning.repository.as_deref().map(|repository| (limit, repository.project_subdir.clone())));
            Ok(Some((job,candidate.clone(),metadata,focus,inspection_retry)))
        })();
        finished(result,tx.rollback().map_err(E::Sql))
    })();
    let observed=finished(observed,reservation.close().map_err(E::Storage))?;
    observed.map(|(job,candidate,metadata,focus,inspection_retry)|{
        let opinion_only = focus.is_some() && !matches!(purpose, Purpose::Publication);
        let source = review_source(review, inspection_retry.as_ref().map(|(_, recovery)| recovery));
        let session=managed_execution::acquire_for_review(root,&job,&candidate,source,opinion_only)?;
        let mut held = ReviewCandidate{session,job,metadata,review:review.cloned(),inspection_retry,focused_inventory:None,opinion_only};
        if let Some((limit, subdir)) = focus {
            let inventory = root.read_settings().and_then(|settings| {
                crate::root_store::review_preview::inventory::observe(&held, &settings, Some(limit), &subdir)
            });
            match inventory {
                Ok(inventory) => held.focused_inventory = Some(inventory),
                Err(error) => return finished(Err(error), held.close()),
            }
        }
        if let Err(error) = held.verify_scope(&held.session) {
            return finished(Err(error), held.close());
        }
        Ok(held)
    }).transpose()
}
/// Rebuild the exact public-shaped current review metadata from verified native
/// control originals. Caller must establish job/step custody and complete success
/// first. No caller-supplied hashes or observations are promoted into authority;
/// missing managed plans/preimages and codec failures refuse without mutation.
pub(super) fn recorded_metadata(receipt:&Receipt, job:&store::Job, hash:&str)->Result<serde_json::Value,E>{
    let candidate=receipt.managed_candidate.as_ref().ok_or(E::Refused("review-managed-candidate-required"))?;
    candidate.verify_binding().map_err(launch)?;
    let plan=candidate.control_plan.as_ref().ok_or(E::Refused("review-managed-plan-required"))?;
    let observations:Vec<_>=plan.slots.iter().zip(&receipt.steps).map(|(slot,(original,_))|serde_json::json!({
        "task_id":slot.task_id,"ordinal":slot.ordinal,"transport_id":slot.transport_id,
        "control":slot.control,"result":original.result})).collect();
    Ok(serde_json::json!({"schema_version":1,"inspection_only":true,
        "candidate_commit":candidate.commit,"previous_candidate":candidate.previous,
        "candidate_binding_sha256":candidate.binding_digest().map_err(launch)?,
        "cohort_contract_sha256":candidate.contract,"control_job_id":job.id,
        "control_receipt_sha256":hash,"policies":plan.policies,"control_observations":observations}))
}
/// Retain a typed launch cause behind the actual Root error family.
fn launch(error:A)->E{E::Launch(Box::new(error))}
