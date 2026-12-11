'use strict';
/** Guided reading of structured review events in the native Journaux panel.
 *
 * Loads the served script web/cockpit-native-logs.js in a bare VM context (no
 * DOM, no network) and exercises its pure description of one journal row.
 * The rows are the shapes written by the engine's review diagnostics
 * (reviewer_native/diagnostics.rs): kind review-info / review-warn /
 * review-error, message = one JSON object with phase, level, outcome, cause,
 * resume, elapsed_ms. Covers: known and unknown vocabulary, FR and EN labels,
 * and every malformed variant, each after a valid witness of the same shape.
 * Limits: proves the description only; the rendered list, themes, keyboard
 * and the served bytes are checked by the browser recipe on a built binary. */
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.join(__dirname,'../web/cockpit-native-logs.js'),'utf8');
/** Fresh script instance; `catalogue` (FR source → EN) stands for the loaded i18n module. */
function load(catalogue){
 const context=vm.createContext({});
 if(catalogue)context.SwarmI18n={t:s=>Object.hasOwn(catalogue,s)?catalogue[s]:s};
 vm.runInContext(source,context);
 assert.equal(typeof context.SwarmNativeLogs.describe,'function','SwarmNativeLogs.describe is exported');
 return context.SwarmNativeLogs.describe;
}
const event=(fields)=>JSON.stringify({review_attempt:'0c5b7ce6',phase:'selector-hold',cause:'review-running-state-requires-reconciliation',component:'swarm-engine',family:'review',operation:'task-review',level:'warn',outcome:'refused',work_revision:33,producer_attempt:'a-1',elapsed_ms:0,resume:'reconcile-current-review',facts:{review_id:'review-1',task_id:'task'},...fields});
const row=(message,kind='review-warn')=>({agent_id:'watch-1',seq:18,at:'2026-12-10T11:34:20.248285209Z',kind,message});
let checks=0;const check=(name,fn)=>{fn();checks++;console.log('PASS '+name)};

const fr=load(null);
check('refused selector hold is described in French with its recovery',()=>{
 const d=fr(row(event({})));
 assert.deepEqual(JSON.parse(JSON.stringify(d)),{seq:18,level:'warn',tone:'warning',levelLabel:'Attention',phase:'selector-hold',phaseLabel:'Sélecteur arrêté sur une revue à réconcilier',
  outcome:'refused',outcomeLabel:'Refusé',cause:'review-running-state-requires-reconciliation',resume:'reconcile-current-review',resumeLabel:'Réconcilier la revue en cours',elapsedMs:0});
});
check('observed phase has no cause, no recovery and the activity tone',()=>{
 const d=fr(row(event({phase:'preflight',level:'info',outcome:'observed',cause:null,resume:undefined,elapsed_ms:51}),'review-info'));
 assert.equal(d.tone,'activity');assert.equal(d.levelLabel,'Info');assert.equal(d.phaseLabel,'Prévol');assert.equal(d.outcomeLabel,'Observé');
 assert.equal(d.cause,'');assert.equal(d.resume,'');assert.equal(d.resumeLabel,'');assert.equal(d.elapsedMs,51);
});
check('failed phase uses the error tone',()=>{
 const d=fr(row(event({phase:'process',level:'error',outcome:'failed',cause:'review-process-failed',resume:undefined}),'review-error'));
 assert.equal(d.tone,'error');assert.equal(d.levelLabel,'Erreur');assert.equal(d.outcomeLabel,'Échec');assert.equal(d.phaseLabel,'Processus du vérificateur');
});
check('every level of the logging vocabulary has a tone and a label',()=>{
 const seen=Object.fromEntries(['debug','info','warn','error','critical'].map(level=>{const d=fr(row(event({level})));return [level,d.tone+'/'+d.levelLabel]}));
 assert.deepEqual(seen,{debug:'neutral/Détail',info:'activity/Info',warn:'warning/Attention',error:'error/Erreur',critical:'error/Critique'});
});
check('unknown phase, outcome and recovery are shown as their stable codes, never guessed',()=>{
 const d=fr(row(event({phase:'future-phase',outcome:'deferred',resume:'future-recovery'})));
 assert.equal(d.phase,'future-phase');assert.equal(d.phaseLabel,'');assert.equal(d.outcome,'deferred');assert.equal(d.outcomeLabel,'');
 assert.equal(d.resume,'future-recovery');assert.equal(d.resumeLabel,'');
});
check('every phase written by the producer has a French label',()=>{
 for(const phase of ['preflight','reservation','execution','grant','process','reply','receipt','publication','summary','selector-hold','selector-pass','selector-await','selector-reconcile','intent-completed-stale'])
  assert.notEqual(fr(row(event({phase}))).phaseLabel,'',phase);
 for(const resume of ['resolve-effective-review-limit','review-call-budget-availability','reconcile-current-review','publish-reviewed-task',
   'retire-stale-review','retire-unstarted-review','wait-for-review-owner','no-public-recovery'])
  assert.notEqual(fr(row(event({resume}))).resumeLabel,'',resume);
});
check('labels go through the loaded catalogue',()=>{
 const en=load({'Attention':'Warning','Refusé':'Refused','Sélecteur arrêté sur une revue à réconcilier':'Selector stopped on a review to reconcile','Réconcilier la revue en cours':'Reconcile the current review'});
 const d=en(row(event({})));
 assert.deepEqual([d.levelLabel,d.outcomeLabel,d.phaseLabel,d.resumeLabel],['Warning','Refused','Selector stopped on a review to reconcile','Reconcile the current review']);
 assert.equal(d.cause,'review-running-state-requires-reconciliation','stable codes are not translated');
});
check('rows that are not structured events are left to the literal reader',()=>{
 assert.notEqual(fr(row(event({}))),null,'witness: the same row is described when valid');
 for(const [name,message] of [['plain text','Processus récolté ; tâche non acceptée, validation requise'],['key=value text','work=w-1 task=task attempt=a-1'],
  ['invalid JSON','{"phase":"preflight"'],['JSON array','[{"phase":"preflight","level":"info"}]'],['JSON string','"preflight"'],['JSON null','null'],
  ['no phase',event({phase:undefined})],['empty phase',event({phase:''})],['numeric phase',event({phase:7})],['no level',event({level:undefined})],
  ['level outside the vocabulary',event({level:'notice'})],['inherited level name',event({level:'constructor'})],['numeric cause',event({cause:404})],['object cause',event({cause:{code:'x'}})],
  ['numeric outcome',event({outcome:1})],['object recovery',event({resume:{}})]])
  assert.equal(fr(row(message)),null,name);
});
check('a malformed duration is dropped without dropping the event',()=>{
 for(const elapsed_ms of [-1,1.5,'12',null,Number.MAX_SAFE_INTEGER+2,undefined])assert.equal(fr(row(event({elapsed_ms}))).elapsedMs,null,String(elapsed_ms));
 assert.equal(fr(row(event({elapsed_ms:362}))).elapsedMs,362);
});
check('markup in a code stays data',()=>{
 const d=fr(row(event({phase:'<img src=x onerror=alert(1)>',cause:'<b>x</b>'})));
 assert.equal(d.phase,'<img src=x onerror=alert(1)>');assert.equal(d.phaseLabel,'');assert.equal(d.cause,'<b>x</b>');
});
check('recoveryLabel names a known recovery and nothing else',()=>{
 const context=vm.createContext({});vm.runInContext(source,context);
 const label=context.SwarmNativeLogs.recoveryLabel;
 assert.equal(typeof label,'function','SwarmNativeLogs.recoveryLabel is exported');
 // Valid witness first, with the same function and context.
 assert.equal(label('retire-stale-review'),'Retirer la revue comme périmée');
 for(const bad of ['unknown-recovery','constructor','__proto__','toString','',undefined,null,7,{},['retire-stale-review']])
  assert.equal(label(bad),'',String(bad));
 const en=vm.createContext({SwarmI18n:{t:s=>s==='Retirer la revue comme périmée'?'Retire the review as stale':s}});
 vm.runInContext(source,en);
 assert.equal(en.SwarmNativeLogs.recoveryLabel('retire-stale-review'),'Retire the review as stale');
});
check('a row of the wrong shape is refused, not described',()=>{
 for(const bad of [null,undefined,'row',{},{seq:'18',message:event({})},{seq:18,message:7},{seq:-1,message:event({})}])assert.equal(fr(bad),null);
});
console.log('NATIVE_LOGS_GUIDED_PASS '+checks+' checks');
