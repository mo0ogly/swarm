/* Recorded Work and protected task review in the Conduite workbench. */
(()=>{
 'use strict';
 const t=s=>globalThis.SwarmI18n?.t(s)??s,engine=s=>globalThis.SwarmI18n?.engine(s)??s;
 let mounted=false,view='graph',workId='',model=null,selected='',query='',role='',host,lanes,detail,feedback,search,roleSelect,buttons,summary,filters,filter='',observer,missionCard,taskDialog,taskDialogHeader,taskDialogFiles,taskDialogSelection,disposeTaskFiles,returnToTaskButton,reviewInFlight=false;
 const preference='swarm-conduite:view:v1';
 /** Create a detached text-only element. User records are never parsed as HTML. */
 function el(tag,text,cls){const node=document.createElement(tag);if(text!==undefined)node.textContent=text;if(cls)node.className=cls;return node}
 /** Render the recorded text and allow only exact local Codex chat URIs.
  * Other schemes and malformed IDs remain literal. The desktop handler
  * receives a URI only on user activation, with no task or authority changes. */
 function deliverableText(text){
  const value=String(text),result=el('p');
  const links=/(^|[\s(])(codex:\/\/threads\/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})(?=$|[\s)])/gu;
  let position=0;
  for(const match of value.matchAll(links)){
   const start=match.index+match[1].length,url=match[2],link=el('a',url);
   link.href=url;
   result.append(value.slice(position,start),link);
   position=start+url.length;
  }
  result.append(value.slice(position));
  return result;
 }
 /** Choose a visual signal for an exact recorded state, without deriving rights
  * or inferring execution from a title/reason. Unknown states remain neutral. */
 function signal(state){if(['validated','accepted','done','completed'].includes(state))return 'success';if(['blocked','failed','error','rejected'].includes(state))return 'alert';if(['review','in_review','awaiting_review','submitted','stale','waived'].includes(state))return 'warn';if(['running','active','in_progress'].includes(state))return 'info';return 'neutral'}
 /** Translate exact recorded state codes when a detailed status label is absent.
  * Input is an engine string, output a local UI label; unknown values keep the
  * existing engine translator. No state, validation or permission is inferred. */
 function stateLabel(value){const known={accepted:'Acceptée',blocked:'Bloquée',todo:'À faire',running:'En cours',submitted:'À vérifier',stale:'À vérifier',waived:'Dérogation',abandoned:'Abandonnée',failed:'Échec'};return Object.hasOwn(known,value)?t(known[value]):engine(value)}
 /** Build a detached text-only status badge for an exact recorded state and
  * optional display label. Tone depends only on state; unknown states stay
  * neutral and missing labels explicit. No DOM insertion, writes or authority;
  * DOM/translation errors propagate to the rendering caller. */
 function statusBadge(state,label=state){const badge=el('span',label?stateLabel(label):t('État non disponible.'),'workbench-badge '+signal(state));badge.dataset.taskState=state??'';return badge}
 /** Build a detached badge from an exact recorded agent state. Unlike task
  * acceptance, completed means only that the attempt ended. Unconfirmed and
  * interrupted observations warn; unknown codes remain neutral literal text.
  * No liveness probe, task validation, network or write; DOM errors propagate. */
 function agentStatusBadge(state){
  const names={queued:'En attente',starting:'Démarrage',running:'En cours',stopping:'Arrêt demandé',completed:'Terminé',failed:'Échec',interrupted:'Interrompu','queued/unconfirmed':'En attente — processus non confirmé','starting/unconfirmed':'Démarrage — processus non confirmé','running/unconfirmed':'En cours — processus non confirmé','unknown/other-host':'Inconnu — autre poste','unknown/supervisor-lost':'Inconnu — superviseur perdu'};
  const tone=state==='completed'?'success':state==='failed'?'alert':['queued','starting','running'].includes(state)?'info':['stopping','interrupted','queued/unconfirmed','starting/unconfirmed','running/unconfirmed','unknown/other-host','unknown/supervisor-lost'].includes(state)?'warn':'neutral';
  const badge=el('span',Object.hasOwn(names,state)?t(names[state]):state?engine(state):t('État non disponible.'),'workbench-badge '+tone);badge.dataset.agentState=state??'';return badge;
 }
 /** Select an in-memory presentation. Storage contains only the enum, never Work
  * data; refused storage reports loss of persistence and does not block reading. */
 function choose(next,persist=true){view=next;const graph=document.getElementById('graph');if(graph)graph.hidden=view!=='graph';lanes.hidden=view!=='lanes';for(const [key,button]of Object.entries(buttons))button.setAttribute('aria-pressed',String(key===view));if(persist)try{localStorage.setItem(preference,view)}catch{feedback.textContent=t('Préférence d’affichage non mémorisée sur cet appareil.')}if(view==='graph')graph?.graphRestoreView?.()}
 /** Explain the next approval condition in user-facing text. The caller
  * displays the safe engine code separately for diagnosis. */
 function reviewReason(code){
  const labels={
   'native-scoped-submitted-review-required':t('Un avis indépendant d’origine est requis pour cette tâche planifiée.'),
   'gate-required':t('Une preuve de livraison validée est requise.'),
   'gate-known-stale':t('La preuve de livraison doit être requalifiée.'),
   'settings-quality-policy-not-configured':t('La politique qualité de livraison est indisponible.'),
   'task-review-revision-changed':t('La révision a changé. Actualisez la mission.'),
   revision_conflict:t('La révision a changé. Actualisez la mission.'),
   'task-validation-controller-active':t('Un contrôle de validation est actif ou reste à réconcilier.'),
   'task-active-agents':t('Un agent est actif sur cette tâche.'),
   'planning-closure-review-active':t('Le résultat de la revue indépendante est requis avant validation.'),
   'web-native-task-review-outcome-unknown':t('Enregistrement incertain. Actualisez la mission avant de réessayer.'),
   'web-native-task-review-readback-unconfirmed':t('La relecture de la validation a échoué. Actualisez la mission.'),
  };
  return Object.hasOwn(labels,code)?labels[code]:t('Actualisez la mission et consultez le diagnostic si le blocage persiste.');
 }
 /** Explain a missing original review using the same recorded Work revision.
  * Only finite recorded counts and known review failures receive labels.
  * This is a readback of the mission limit and does not enable approval. */
 function independentReviewContext(code,work,task){
  const reviewer=work.planning?.reviewer;
  if(code!=='native-scoped-submitted-review-required'||!reviewer||
     !Number.isSafeInteger(reviewer.calls)||reviewer.calls<0||
     !Number.isSafeInteger(reviewer.max_calls)||reviewer.max_calls<1)return '';
  const parts=[t('{used}/{limit} appels de revue utilisés.').replace('{used}',reviewer.calls).replace('{limit}',reviewer.max_calls)];
  if(reviewer.calls>=reviewer.max_calls)parts.push(t('Budget de revue épuisé.'));
  const previous=Array.isArray(task.previous_reviews)?task.previous_reviews.at(-1):null;
  if(task.independent_review?.state==='error'){
   parts.push(t('La dernière revue a échoué sans avis applicable.'));
   return parts.join(' ');
  }
  if(previous?.state==='error'){
   if(previous.reason==='native-review-owner-departed-before-grant')
    parts.push(t('La dernière revue s’est arrêtée avant l’appel : le processus propriétaire a quitté.'));
   if(previous.reason==='native-review-helper-waited-before-grant')
    parts.push(t('La dernière revue s’est arrêtée avant l’appel : le processus auxiliaire s’est terminé.'));
  }
  return parts.join(' ');
 }
 /** Command line of one engine recovery code for this review, or '' when the
  * recovery is a wait. Text only; nothing is executed from the page. */
 function recoveryCommand(code,work,review){
  return {
   'publish-reviewed-task':'swarm-rust task publish '+work+' --root ROOT --input REQUEST.json',
   'reconcile-current-review':'swarm-rust task review-reconcile '+review+' --root ROOT',
   'retire-stale-review':'swarm-rust task review-retire-stale '+review+' --root ROOT',
   'retire-unstarted-review':'swarm-rust task review-retire-unstarted '+review+' --root ROOT --input REQUEST.json',
  }[code]||'';
 }
 /** Show, read-only, what the review role waits for on this task.
  * Reads the engine's wait for this same Work revision through the protected
  * task-actions route (`wait`, from RootStore::review_waits). Nothing is shown
  * when the role waits for nothing on this task. A failed or mismatched read is
  * said, never shown as "no wait". The recovery is advice with its CLI command;
  * the page offers no action and starts nothing. */
 function appendReviewWait(task){
  const {work,taskReview}=model,dialog=taskDialog,review=task.independent_review;
  if(!dialog?.open||!taskReview||!review||!['running','passed'].includes(review.state))return;
  const panel=el('section',undefined,'workbench-review-wait');panel.hidden=true;
  panel.setAttribute('aria-live','polite');taskDialogHeader.append(panel);
  const live=()=>taskDialog===dialog&&dialog.open&&panel.isConnected&&model?.work.id===work.id
   &&model.work.revision===work.revision&&selected===task.id;
  const query=new URLSearchParams({work:work.id,task:task.id,review_revision:String(work.revision)});
  void taskReview.read('/api/v1/agent-logs/task-actions?'+query,true).then(data=>{
   if(!live())return;
   if(data.work!==work.id||data.task!==task.id||data.revision!==work.revision)throw Error('task-review-wait-binding');
   if(typeof data.wait_error==='string')throw Error(data.wait_error);
   const wait=data.wait;
   if(!wait)return;
   if(wait.task_id!==task.id||wait.review_id!==review.id)throw Error('task-review-wait-binding');
   const facts=[];
   if(wait.kind==='publication')facts.push(t('Un avis favorable attend sa publication ; aucune autre revue n’est ouverte d’ici là.'));
   else {
    facts.push(t('La revue en cours doit être réconciliée avant la revue suivante.'));
    if(wait.owner==='present')facts.push(t('Son propriétaire est encore actif.'));
    if(wait.owner==='unknown')facts.push(t('Le départ de son propriétaire n’est pas confirmé.'));
    if(wait.register==='historical')facts.push(t('Revue antérieure au registre de publication.'));
    if(wait.register==='publication_committed')facts.push(t('Sa publication était engagée.'));
    if(wait.original==='not-applicable')facts.push(t('Son original enregistré ne peut pas être appliqué.'));
    if(wait.original==='unavailable')facts.push(t('Son original enregistré est illisible ou absent.'));
    if(wait.settings_current===false)facts.push(t('Un réglage a changé depuis son départ : son avis ne peut plus être publié.'));
    if(wait.automatic)facts.push(t('Le conducteur la réconciliera lui-même.'));
   }
   const label=globalThis.SwarmNativeLogs?.recoveryLabel?.(wait.recovery)||wait.recovery;
   const recovery=el('p',t('Reprise : {action}').replace('{action}',label));
   const command=recoveryCommand(wait.recovery,work.id,review.id);
   panel.replaceChildren(el('h4',t('Revue en attente')),el('p',facts.join(' '),'hint'),recovery);
   if(command)panel.append(el('code',command));
   panel.hidden=false;
  }).catch(()=>{
   if(!live())return;
   panel.replaceChildren(el('p',t('La lecture de l’attente de revue est indisponible.'),'hint'));panel.hidden=false;
  });
 }
 /** Present human validation only in the open task dialog. Preview and commit
  * use the captured Work revision. Closing or repainting invalidates the
  * panel before a write, and the pending lock excludes concurrent sends.
  * Only a protected readback can change the accepted status in the workbench. */
 function appendTaskReview(task){
  const {work,taskReview}=model,dialog=taskDialog;
  if(!dialog?.open||!taskReview||task.status!=='submitted'||task.validation_policy?.mode!=='human')return;
  const panel=el('section',undefined,'workbench-review'),button=el('button',t('Valider'),'task-detail-approve');
  const status=el('p',t('Vérification des conditions…'),'hint');
  const reviewContext=el('p',undefined,'hint');reviewContext.hidden=true;reviewContext.dataset.reviewContext='';
  status.setAttribute('role','status');status.tabIndex=-1;
  button.type='button';button.disabled=true;
  const diagnostic=el('details',undefined,'task-detail-diagnostic');
  const codeLabel=el('code');
  diagnostic.append(el('summary',t('Diagnostic')),codeLabel);diagnostic.hidden=true;
  const incident=el('p',undefined,'hint');incident.hidden=true;
  diagnostic.append(incident);
  panel.append(button,status,reviewContext,diagnostic);taskDialogHeader.append(panel);
  const live=()=>taskDialog===dialog&&dialog.open&&panel.isConnected&&model?.work.id===work.id
   &&model.work.revision===work.revision&&selected===task.id;
  /** Complete the visible rejection with verified facts for this same revision. */
  async function readIncident(blocker){
   const reviewBlockers=['native-scoped-submitted-review-required','publication-preview-original-required',
    'publication-preview-current-opinion-required','managed-passed-opinion-required'];
   if(task.independent_review?.state!=='error'||!reviewBlockers.includes(blocker))return;
   const query=new URLSearchParams({work:work.id,task:task.id,review_revision:String(work.revision)});
   try {
    const data=await taskReview.read('/api/v1/agent-logs/task-actions?'+query,true);
    if(!live())return;
    if(data.work!==work.id||data.task!==task.id||data.revision!==work.revision)throw Error('task-review-incident-binding');
    const value=data.incident;
    if(!value)return;
    if(value.review_id!==task.independent_review.id)throw Error('task-review-incident-binding');
    const parts=[value.stage==='private-admission-refused'
     ?t('L’auxiliaire a refusé l’admission avant exécution.')
     :t('Le canal privé a été ouvert. La revue s’est arrêtée sans avis applicable.')];
    if(value.provider_hint==='provider-reported-unix-stream-permission-denied')
     status.textContent=t('Le fournisseur signale un refus de création de canal Unix (EPERM).');
    if(Number.isInteger(value.exit_code))parts.push(t('Code de sortie {code}.').replace('{code}',value.exit_code));
    if(value.managed_repository)parts.push(t('La relance directe est bloquée. Le reçu d’origine est conservé.'));
    incident.textContent=parts.join(' ');incident.hidden=false;
    codeLabel.textContent+=' · '+value.review_id;
   } catch {
    if(live()){
     incident.textContent=t('La lecture du reçu de la dernière revue est indisponible.');
     incident.hidden=false;
    }
   }
  }
  const showError=error=>{
   if(!live())return;
   status.className='notice warn';
   const code=error.code||'web-native-task-review-refused';
   status.textContent=reviewReason(code);
   reviewContext.textContent=independentReviewContext(code,work,task);
   reviewContext.hidden=!reviewContext.textContent;
   codeLabel.textContent=code;diagnostic.hidden=false;
   void readIncident(code);
   if(document.activeElement===button)status.focus();
  };
  if(!Number.isSafeInteger(work.revision)||work.revision<1){
   showError({code:'task-review-revision-changed'});
   return;
  }
  taskReview.preview(work.id,task.id,work.revision).then(()=>{
   if(!live())return;
   status.textContent=t('Cette tâche attend votre validation.');
   diagnostic.hidden=true;
   button.disabled=false;
  }).catch(showError);
  button.addEventListener('click',async()=>{
   if(button.disabled||!live()||reviewInFlight)return;
   reviewInFlight=true;
   status.textContent=t('Enregistrement et relecture de la validation…');status.focus();
   button.disabled=true;
   try{await taskReview.accept(work.id,task.id,work.revision,live)}
   catch(error){showError(error)}
   finally{reviewInFlight=false}
  });
 }
 /** Open the shared dialog from a current Work/task identity, never a captured
  * task object. Stale/disposed callbacks or an already open modal do nothing;
  * no write, provider, acceptance or permission is requested. */
 function openRecordedTaskDetail(expectedWork,id,trigger){
  if(!model||model.work.id!==expectedWork||taskDialog||!trigger.isConnected)return;
  const task=model.work.tasks.find(item=>item.id===id);
  if(task)openSummaryTask(task,trigger);
 }
 /** Own one wide task dialog and restore focus when it closes. The native
  * Work inspector stays in the cockpit. Its bounded header is keyboard-scrollable.
  * Dialog readers are disposed on rerender
  * and close so delayed responses cannot display another task's files. */
 function openSummaryTask(task,button){
  const openedTaskId=task.id,openedWorkId=model.work.id;
  const fromInspector=button?.dataset?.taskDetailOpen===openedTaskId;
  selected=task.id;
  paint();
  const dialog=el('dialog',undefined,'workbench-task-dialog');
  const title=el('h2',t('Détail de la tâche'));
  title.id='workbench-task-dialog-title';title.tabIndex=-1;
  dialog.setAttribute('aria-labelledby',title.id);
  const top=el('div',undefined,'task-detail-titlebar');
  const close=el('button',t('Fermer'));close.type='button';close.addEventListener('click',()=>dialog.close());
  top.append(title,close);
  taskDialogHeader=el('header',undefined,'task-detail-header');
  taskDialogHeader.tabIndex=0;taskDialogHeader.setAttribute('aria-label',t('Informations sur la tâche'));
  taskDialogFiles=el('div',undefined,'task-detail-files');
  dialog.append(top,taskDialogHeader,taskDialogFiles);document.body.append(dialog);
  taskDialog=dialog;returnToTaskButton=true;
  dialog.addEventListener('close',()=>{
   disposeTaskFiles?.();disposeTaskFiles=null;
   dialog.remove();
   if(taskDialog!==dialog)return;
   taskDialog=null;taskDialogSelection=null;
   if(returnToTaskButton){
    const sameWork=model?.work.id===openedWorkId;
    const resumed=sameWork?model.work.tasks.find(item=>item.id===openedTaskId):null;
    const summaryTarget=resumed?summary.querySelector('[data-summary="'+signal(stateOf(resumed))+'"] button'):null;
    const target=sameWork&&button?.isConnected?button
     :fromInspector&&inspectorDetailTrigger(openedTaskId,openedWorkId)||summaryTarget||buttons[view];
    target?.focus();
   }
  },{once:true});
  dialog.showModal();paintTaskDialog(task);close.focus();
 }

 /** Find the current inspector trigger after repaint replaced the original.
  * Work and task identities must still match. Returns null for a removed task,
  * switched Work or disconnected control; DOM reads never grant an action. */
 function inspectorDetailTrigger(taskId,openedWorkId){
  if(!model||model.work.id!==openedWorkId||!detail||!model.work.tasks.some(item=>item.id===taskId))return null;
  return [...detail.querySelectorAll('[data-task-detail-open]')]
   .find(node=>node.dataset.taskDetailOpen===taskId&&node.isConnected)||null;
 }

 /** Supply local metadata plus independently reloadable originals and Logs
  * for the current Work revision. Keys resolve only through these readers.
  * Discovery errors surface in their own group without replacing a file. */
 function taskDocuments({work,taskReview},task){
  const files=[], readers=new Map(), query=new URLSearchParams({work:work.id,task:task.id});
  const add=(id,path,kind,read,readable=true)=>{
   const entry={id,path,kind,readable},index=files.findIndex(file=>file.id===id);
   if(index<0)files.push(entry);
   else files[index]=entry;
   if(readable)readers.set(id,read);
   else readers.delete(id);
  };
  const json=value=>({text:JSON.stringify(value,null,2),language:'json'});
  const technical=t('Détails techniques'),deliverables=t('Livrables'),logs=t('Journaux');
  const summary={id:task.id,revision:work.revision,title:task.title,status:task.status,
   deliverable:task.deliverable,criteria:task.criteria,owner:task.owner,depends:task.depends,next:task.next};
  add('summary',technical+'/'+t('Résumé')+'.json','json',()=>json(summary));
  if(task.automatic_validation||task.independent_review){
   add('review',technical+'/'+t('Validation')+'.json','json',()=>json({
    validation_policy:task.validation_policy?.mode,
    controls:task.automatic_validation?.controls,
    independent_review:task.independent_review,
   }));
  }
  if(taskReview){
   add('actions',technical+'/'+t('Actions')+'.json','json',async()=>json(
    await taskReview.read('/api/v1/agent-logs/task-actions?'+query,true)));
  }
  const addLog=agent=>{
   const id='log:'+agent;
   add(id,logs+'/'+agent+'.log','log',async()=>{
    const page=await taskReview.read('/api/v1/agent-logs?'+new URLSearchParams({work:work.id,agent,after:'0'}),true);
    if(page.work_id!==work.id||page.agent_id!==agent||!Array.isArray(page.rows))throw Error('task-detail-log-invalid');
    return {text:page.rows.map(row=>[row.at,row.kind,row.message].filter(part=>typeof part==='string').join(' · ')).join('\n'),
     truncated:page.rows.length===200};
   });
  };
  if(taskReview&&task.independent_review?.state==='error'){
   const incidentQuery=new URLSearchParams({work:work.id,task:task.id,review_revision:String(work.revision)});
   add('review-incident',logs+'/'+t('Incident de revue')+'.json','json',async()=>{
    const data=await taskReview.read('/api/v1/agent-logs/task-actions?'+incidentQuery,true);
    if(data.work!==work.id||data.task!==task.id||data.revision!==work.revision||data.incident?.review_id!==task.independent_review.id)
     throw Error('task-review-incident-binding');
    return json(data.incident);
   });
  }
  const producer=task.automatic_validation?.producer_agent_id;
  if(taskReview&&typeof producer==='string'&&producer)addLog(producer);
  const hasOriginals=Boolean(taskReview&&task.status==='submitted'&&task.automatic_validation?.receipt);
  const sources=[];
  if(hasOriginals)sources.push({label:deliverables,primary:true,load:async()=>{
   const data=await taskReview.original(work.id,task.id,work.revision,undefined,true);
   // The initial report belongs to this revision-scoped explorer only.
   // Opening it again, including retries, uses a new checked request.
   let initialReport=data.report;
   for(const file of data.files){
    add('original:'+file.id,deliverables+'/'+(file.id==='report'?t('Rapport remis')+'.md':file.path),file.kind,
     ()=>{
      if(file.id==='report'&&initialReport){
       const report=initialReport;
       initialReport=null;
       if(report.error)throw Object.assign(new Error(report.error),{code:report.error});
       return report;
      }
      return taskReview.original(work.id,task.id,work.revision,file.id);
     },file.readable);
   }
   return files.slice();
  }});
  if(taskReview)sources.push({label:logs,load:async()=>{
   const data=await taskReview.read('/api/v1/cockpit-read?'+new URLSearchParams({work:work.id}),true);
   if(data.work_id!==work.id||!Array.isArray(data.agents))throw Error('task-detail-agent-list-invalid');
   for(const agent of data.agents.filter(agent=>agent.work_id===work.id&&agent.task_id===task.id))addLog(agent.id);
   return files.slice();
  }});
  return {
   initialFiles:files.slice(),sources,groupOrder:[deliverables,logs,technical],technical,
   preferredId:'original:report',
   async read(id){
    const reader=readers.get(id);
    if(!reader)throw Error('task-review-file-unavailable');
    return reader();
   }
  };
 }
 /** Reveal the selected task in the existing graph. A dialog close defers
  * focus restoration to the graph target rather than the summary opener. */
 function taskGraphButton(task){
  const button=el('button',t('Voir dans le graphe'));
  button.type='button';
  button.addEventListener('click',()=>{
   if(taskDialog?.open){returnToTaskButton=false;taskDialog.close()}
   choose('graph');
   const graph=document.getElementById('graph');
   if(graph?.graphRevealTask){graph.graphRevealTask(task.id);return}
   const target=[...document.querySelectorAll('#graph [data-task]')].find(node=>node.dataset.task===task.id);
   target?.scrollIntoView({block:'nearest',inline:'center'});
   target?.querySelector('.graph-task-open')?.focus();
  });
  return button;
 }
 /** Build an explicit detail entry for any recorded state using ordinary
  * shared button styling. Only Work/id strings are captured; click resolves
  * the current task. No status, authority or execution is changed. */
 function taskDetailButton(task){
  const id=task.id,expectedWork=model.work.id;
  const button=el('button',t('Détail de la tâche'));
  button.type='button';button.dataset.taskDetailOpen=id;
  button.addEventListener('click',()=>openRecordedTaskDetail(expectedWork,id,button));
  return button;
 }

 /** Paint the modal header and mount a revision-scoped, read-only file reader.
  * Recorded metadata is available immediately. Optional originals and Logs
  * loads use their own protected requests, so they cannot hide approval status. */
 /** Show one task's correction receipts and explicit record/withdraw controls.
  * Reads and writes use the protected adapter at the observed Work revision.
  * Detached or superseded panels ignore late reads. Receipt states describe
  * engine delivery only; agent acceptance and application stay unestablished. */
 function appendOperatorCorrections(task){
  const {work,taskReview}=model,dialog=taskDialog;
  if(!taskReview?.correct||!dialog?.open)return;
  const panel=el('section',undefined,'workbench-review operator-correction-panel');panel.dataset.operatorCorrections=task.id;
  const heading=el('h3',t('Corrections de l’agent')),status=el('p',t('Lecture des corrections…'),'hint'),list=el('div');
  status.setAttribute('role','status');
  const button=el('button',t('Corriger l’agent'));button.type='button';button.disabled=true;
  panel.append(heading,status,list,button);taskDialogHeader.append(panel);
  const live=()=>dialog===taskDialog&&dialog.open&&panel.isConnected&&model?.work.id===work.id&&model.work.revision===work.revision;
  const failureText=error=>t('Actualisez la mission avant de réessayer.')+' ('+(error.code||'web-native-correction-unavailable')+')';
  const names={recorded:'Enregistrée',delivered:'Remise',stale:'Périmée',withdrawn:'Retirée'};
  let busy=false;
  /** Withdraw the exact still-pending receipt sequence. Never retry a write. */
  async function withdraw(row,control){
   if(busy||!live())return;busy=true;control.disabled=true;button.disabled=true;
   try{await taskReview.correct(work.id,task.id,work.revision,'withdraw',{correction_id:row.id,expected_sequence:row.sequence},live)}
   catch(error){if(live())status.textContent=failureText(error)}
  }
  button.addEventListener('click',()=>{
   if(busy||!live())return;
   const edit=el('dialog',undefined,'operator-correction-dialog'),form=el('form'),header=el('header'),title=el('h2',t('Corriger l’agent'));
   title.id='operator-correction-title';edit.setAttribute('aria-labelledby',title.id);
   const close=el('button',t('Fermer'));close.type='button';close.addEventListener('click',()=>edit.close());header.append(title,close);
   const label=el('label',t('Consigne pour la prochaine tentative')),input=el('textarea');input.id='operator-correction-text';label.htmlFor=input.id;input.required=true;
   const help=el('p',t('La consigne sera remise à la prochaine tentative. Elle n’accorde aucun droit supplémentaire.'),'hint');
   const error=el('p',undefined,'notice alert');error.hidden=true;error.setAttribute('role','alert');
   const submit=el('button',t('Enregistrer la correction'));submit.type='submit';
   const cancel=el('button',t('Annuler'));cancel.type='button';cancel.addEventListener('click',()=>edit.close());
   form.append(header,label,input,help,error,submit,cancel);edit.append(form);document.body.append(edit);
   edit.addEventListener('close',()=>{edit.remove();if(button.isConnected)button.focus()},{once:true});
   const cancelOnParent=()=>edit.close();dialog.addEventListener('close',cancelOnParent,{once:true});
   edit.addEventListener('close',()=>dialog.removeEventListener('close',cancelOnParent),{once:true});
   form.addEventListener('submit',async event=>{
    event.preventDefault();if(busy||!live()||!input.value.trim())return;
    busy=true;submit.disabled=true;error.hidden=true;
    try{
     await taskReview.correct(work.id,task.id,work.revision,'record',{text:input.value},()=>live()&&edit.open);
     edit.close();
    }catch(cause){
     // Keep the text on every failure, including a lost commit response. The
     // user must refresh rather than generate a second uncertain mutation.
     error.textContent=failureText(cause);error.hidden=false;
    }
   });
   edit.showModal();input.focus();
  });
  void taskReview.read('/api/v1/task-corrections?'+new URLSearchParams({work:work.id,task:task.id}),true).then(rows=>{
   if(!live())return;
   if(!Array.isArray(rows)||!rows.every(r=>r.task_id===task.id&&typeof r.id==='string'&&typeof r.text==='string'&&Object.hasOwn(names,r.state)&&Number.isSafeInteger(r.sequence)&&r.sequence>=1&&r.engine_decision===r.state&&typeof r.engine_decision_at==='string'&&r.agent_decision==='not-established'&&['not-established','cited-in-report'].includes(r.effect)&&(r.effect!=='cited-in-report'||typeof r.effect_at==='string'&&/^[0-9a-f]{64}$/.test(r.report_sha256))))throw Error('task-correction-response-invalid');
   status.textContent=rows.length?t('La remise ne prouve pas l’application. Effet : non établi.'):t('Aucune correction enregistrée.');
   for(const row of rows){
    const item=el('article'),title=el('h4',t(names[row.state]));
    item.append(title,el('p',[row.recorded_at,row.actor,row.attempt_id].filter(Boolean).join(' · ')),el('pre',row.text));
    item.append(el('p',t('Décision moteur :')+' '+t(names[row.state])+' · '+(row.engine_decision_at||row.recorded_at)),el('p',t('Décision de l’agent : non établie.')));
    item.append(el('p',row.effect==='cited-in-report'
     ?t('Consigne citée dans le rapport de cette tentative ; application non établie.')+' '+row.effect_at+' · '+row.report_sha256
     :t('Effet : non établi.')+' '+t(({absent:'Rapport non disponible.', 'attempt-not-current':'La correction concerne une tentative précédente.', 'report-for-another-attempt':'Le rapport concerne une autre tentative.', 'not-cited':'La consigne n’est pas citée dans le rapport vérifié.'})[row.report_status]||'Rapport non vérifié.')));

    if(row.closed_at)item.append(el('p',[row.closed_at,row.delivered_attempt].filter(Boolean).join(' · ')));
    if(row.state==='recorded'){const remove=el('button',t('Retirer la correction'));remove.type='button';remove.addEventListener('click',()=>void withdraw(row,remove));item.append(remove)}
    list.append(item);
   }
   button.disabled=!task.attempts?.length||rows.some(r=>r.state==='recorded');
   if(!task.attempts?.length)status.textContent=t('Une tentative est nécessaire avant une correction.');
  }).catch(error=>{if(live())status.textContent=failureText(error)});
 }

 function paintTaskDialog(task){
  if(!taskDialog?.open)return;
  const next=[model.work.id,model.work.revision,task.id];
  if(taskDialogSelection?.every((item,index)=>item===next[index]))return;
  taskDialogSelection=next;
  disposeTaskFiles?.();disposeTaskFiles=null;
  taskDialogHeader.replaceChildren();taskDialogFiles.replaceChildren();
  const top=el('div',undefined,'task-detail-task');
  top.append(el('h3',task.title||task.id),statusBadge(task.status));
  const metadata=el('details',undefined,'task-detail-metadata');
  metadata.append(el('summary',t('Informations sur la tâche')),el('p',task.id,'hint'));
  if(task.deliverable)metadata.append(deliverableText(task.deliverable));
  metadata.append(taskGraphButton(task));top.append(metadata);
  taskDialogHeader.append(top);
  appendTaskReview(task);
  appendReviewWait(task);
  if(!taskDialogHeader.querySelector('.workbench-review')){
   const message=task.status==='accepted'?'Validation enregistrée.':task.status!=='submitted'
    ?'La tâche doit être soumise avant validation.':task.validation_policy?.mode==='human'
     ?'La validation est indisponible dans cette vue.':'La tâche ne relève pas de la validation humaine.';
   const panel=el('section',undefined,'workbench-review');
   panel.append(el('p',t(message),'hint'));
   if(task.status!=='accepted'){
    const button=el('button',t('Valider'),'task-detail-approve');
    button.type='button';button.disabled=true;panel.append(button);
   }
   taskDialogHeader.append(panel);
  }
  appendOperatorCorrections(task);
  if(!globalThis.SwarmTaskDetailFiles){
   taskDialogFiles.append(el('p',t('Le lecteur de pièces est indisponible.'),'notice warn'));
   return;
  }
  try{disposeTaskFiles=globalThis.SwarmTaskDetailFiles.mount(taskDialogFiles,taskDocuments(model,task))}
  catch{taskDialogFiles.replaceChildren(el('p',t('Le lecteur de pièces est indisponible.'),'notice warn'))}
 }
 /** Render the selected recorded task; dependencies come from Work, observations
  * from its matching projection. For a submitted human-mode task the open
  * dialog attaches the protected review action. Rendering only observes it. */
 function inspect(){detail.replaceChildren();const task=model?.work.tasks.find(task=>task.id===selected);if(!task){detail.append(el('h3',t('Choisissez une tâche')),el('p',t('Sélectionnez une fiche pour consulter son état et ses dépendances.')));return}const projection=model.projections.get(task.id),heading=el('h3',task.title||task.id);heading.tabIndex=-1;detail.append(el('p',task.id,'eyebrow'),heading);const state=projection?.label||projection?.state||task.status;detail.append(statusBadge(projection?.state||task.status,state));
  const facts=el('dl',undefined,'native-facts');for(const [label,value]of [[t('Rôle'),task.plan_role||task.owner||t('Non attribué')],[t('Dépend de'),task.depends?.join(', ')||t('Aucune dépendance enregistrée')],[t('Débloque'),model.work.tasks.filter(item=>item.depends?.includes(task.id)).map(item=>item.id).join(', ')||'—']])facts.append(el('dt',label),el('dd',value));detail.append(facts);if(projection?.reason)detail.append(el('p',engine(projection.reason),'notice warn'));if(task.deliverable)detail.append(deliverableText(task.deliverable));detail.append(taskGraphButton(task),taskDetailButton(task));if(taskDialog?.open)paintTaskDialog(task);
 }
 /** Rebuild role × recorded-state lanes from the current model. Search, role
  * and state-chip filters are local; empty matches and unavailable observations stay explicit. */
 function paint(){if(!model)return;const grid=lanes.querySelector('.workbench-matrix');grid.replaceChildren();const all=model.work.tasks,shown=all.filter(task=>inFilter(task)&&(!role||(task.plan_role||task.owner||'')===role)&&[task.id,task.title,task.plan_role,task.owner].filter(Boolean).join(' ').toLocaleLowerCase().includes(query.toLocaleLowerCase()));
  if(!shown.length){grid.append(el('p',t(all.length?'Aucune tâche ne correspond à votre recherche.':'Aucune tâche enregistrée.')));inspect();return}
  const stateOf=task=>{const p=model.projections.get(task.id);return p?.state||task.status||''};const states=[...new Set(shown.map(stateOf))],roles=[...new Set(shown.map(task=>task.plan_role||task.owner||''))];
  const table=el('table',undefined,'workbench-table'),caption=el('caption',t('Rôles et états enregistrés'));table.append(caption);const head=el('thead'),row=el('tr');row.append(el('th',t('Rôle')));for(const state of states){const sample=shown.find(task=>stateOf(task)===state),label=model.projections.get(sample?.id)?.label||state;const th=el('th',label?stateLabel(label):t('État non disponible.'));th.scope='col';row.append(th)}head.append(row);table.append(head);const body=el('tbody');
  for(const lane of roles){const tr=el('tr'),label=el('th',lane||t('Non attribué'));label.scope='row';tr.append(label);for(const state of states){const cell=el('td');for(const task of shown.filter(task=>(task.plan_role||task.owner||'')===lane&&stateOf(task)===state)){const p=model.projections.get(task.id),button=el('button',undefined,'workbench-task');button.type='button';button.dataset.laneTask=task.id;button.setAttribute('aria-pressed',String(task.id===selected));button.append(el('span',task.id,'eyebrow'),el('strong',task.title||task.id),statusBadge(state,p?.label||state));button.addEventListener('click',()=>{selected=task.id;for(const peer of grid.querySelectorAll('[data-lane-task]'))peer.setAttribute('aria-pressed',String(peer.dataset.laneTask===selected));inspect()});cell.append(button)}tr.append(cell)}body.append(tr)}table.append(body);grid.append(table);inspect();
 }

 /** Recorded state of one task: matching projection state first, else the Work
  * status. Pure read of the current model; infers no activity or validation. */
 function stateOf(task){const p=model?.projections.get(task.id);return p?.state||task.status||''}
 /** Paint the recorded review, blocked and accepted counts. The summary
  * action opens the corresponding task inspector in a dialog and leaves the
  * current view selected. No engine operation or mutation is performed. */
 function summarize(){if(!summary)return;summary.replaceChildren();const tasks=model?.work.tasks||[],known=!!model;
  const pick=tone=>tasks.filter(task=>signal(stateOf(task))===tone);
  for(const [tone,title]of [['warn','À vérifier'],['alert','Bloquées']]){const matches=pick(tone),card=el('article',undefined,'workbench-summary-card '+tone);card.dataset.summary=tone;const count=el('strong',known?String(matches.length):'—','workbench-count '+tone),text=el('div');text.append(el('h3',t(title)),el('p',known?(matches.length?(matches[0].title||matches[0].id):t('Aucune tâche dans cet état.')):t('Aucune mission sélectionnée.')));card.append(count,text);
   if(known&&matches.length){const see=el('button',t('Voir'));see.type='button';see.addEventListener('click',()=>openSummaryTask(matches[0],see));card.append(see)}summary.append(card)}
  const done=pick('success').length,card=el('article',undefined,'workbench-summary-card progress');card.dataset.summary='progress';const text=el('div');text.append(el('h3',t('Avancement')));const ratio=el('p',undefined,'workbench-ratio');ratio.append(el('strong',known?`${done} / ${tasks.length}`:'—'),el('span',' '+t('tâches acceptées')));text.append(ratio);const bar=el('progress');bar.max=Math.max(tasks.length,1);bar.value=known?done:0;bar.setAttribute('aria-label',t('Avancement'));text.append(bar);card.append(text);summary.append(card)}

 /** State filter groups shared by lanes and graph. Keys are local UI enums;
  * membership derives only from the recorded-state signal, never from titles. */
 const filterGroups=[['','Toutes',[]],['act','À traiter',['warn','alert']],['info','En cours',['info']],['success','Acceptées',['success']]];
 /** True when a task belongs to the active filter (always true for "Toutes"). */
 function inFilter(task){const group=filterGroups.find(([key])=>key===filter);return!filter||!!group&&group[2].includes(signal(stateOf(task)))}
 /** Dim graph cards outside the active filter. Visual only: cards stay in the
  * layout, focusable and openable; no Work, layout or preference is written. */
 function dimGraph(){const tasks=new Map((model?.work.tasks||[]).map(task=>[task.id,task]));for(const node of document.querySelectorAll('#graph .graph-noeud[data-task]')){const task=tasks.get(node.dataset.task);node.classList.toggle('graph-state-dim',!!filter&&!!task&&!inFilter(task))}}
 /** Repaint chips with per-group counts and pressed state; "—" without a model.
  * Selecting a chip filters lanes and dims graph cards; it starts nothing. */
 function paintFilters(){if(!filters)return;filters.replaceChildren();const tasks=model?.work.tasks||[];for(const [key,label,tones]of filterGroups){const chip=el('button',undefined,'workbench-chip');chip.type='button';chip.dataset.filter=key;chip.setAttribute('aria-pressed',String(key===filter));const n=model?(key?tasks.filter(task=>tones.includes(signal(stateOf(task)))).length:tasks.length):'—';chip.append(el('span',t(label)),el('span',String(n),'workbench-chip-count'));chip.addEventListener('click',()=>{filter=key;paintFilters();paint();dimGraph()});filters.append(chip)}}

 /** Show a graph card in the shared inspector when it receives focus (keyboard
  * or pointer). Ignores ids absent from the validated model and unchanged
  * selections; the card's own open/edit behaviour is untouched. Local only. */
 function follow(id){if(taskDialog?.open||!id||id===selected||!model?.work.tasks.some(task=>task.id===id))return;selected=id;for(const peer of lanes.querySelectorAll('[data-lane-task]'))peer.setAttribute('aria-pressed',String(peer.dataset.laneTask===selected));inspect()}

 /** Group the secondary Conduite accordions (assistant, work state, inbox,
  * activity feed) under one closed "Détails de la mission" disclosure, as on
  * the board. Elements are moved, not copied: their ids, listeners and
  * producers are unchanged. Missing elements are skipped. */
 function groupDetails(){const section=document.getElementById('conduite');if(!section||section.querySelector('#conduite-more'))return;const parts=[document.getElementById('assistant'),document.getElementById('conduite-overview'),document.getElementById('conduite-inbox-section'),section.querySelector('.conduite-fil')].filter(Boolean);if(!parts.length)return;const more=el('details',undefined,'workbench-more');more.id='conduite-more';more.append(el('summary',t('Détails de la mission')));parts[0].before(more);more.append(...parts)}
 /** Paint the rail "selected mission" card from the validated Work (title and
  * id as text only); hidden without a model. The select stays the control. */
 function paintMissionCard(){if(!missionCard)return;missionCard.replaceChildren();if(!model){missionCard.hidden=true;return}missionCard.hidden=false;missionCard.append(el('span',t('Mission sélectionnée'),'rail-mission-label'),el('strong',model.work.title||model.work.id),el('code',model.work.id))}
 /** Mount once into the canonical cockpit. A missing host is a harmless non-
  * cockpit page. The component owns only its controls, lanes and inspector;
  * it moves #graph into a stage whose side inspector serves graph and lanes. */
 function mount(){if(mounted)return;host=document.querySelector('#conduite .conduite-principal');if(!host)return;mounted=true;document.body.classList.add('workbench-cockpit');groupDetails();const workSelect=document.getElementById('work');if(workSelect){missionCard=el('div',undefined,'rail-mission-card');missionCard.hidden=true;missionCard.setAttribute('aria-live','polite');workSelect.after(missionCard)}const top=el('div',undefined,'workbench-view-switch');top.setAttribute('role','group');top.setAttribute('aria-label',t('Vue de la conduite'));buttons={};for(const [key,label]of [['graph','Graphe'],['lanes','Couloirs']]){const button=el('button',t(label));button.type='button';button.dataset.workbenchView=key;button.addEventListener('click',()=>choose(key));buttons[key]=button;top.append(button)}feedback=el('p',undefined,'hint');feedback.setAttribute('role','status');host.querySelector('.graph-heading')?.append(top);summary=el('section',undefined,'workbench-summary');summary.setAttribute('aria-label',t('Synthèse des états enregistrés'));host.querySelector('.graph-heading')?.before(summary);host.querySelector('.graph-heading')?.after(feedback);filters=el('div',undefined,'workbench-filters');filters.setAttribute('role','group');filters.setAttribute('aria-label',t('Filtrer par état enregistré'));feedback.after(filters);const graphHost=document.getElementById('graph');if(graphHost&&typeof MutationObserver==='function'){observer=new MutationObserver(()=>{if(filter)dimGraph()});observer.observe(graphHost,{childList:true,subtree:true})}
  lanes=el('section',undefined,'workbench-lanes');lanes.id='workbench-lanes';lanes.setAttribute('aria-label',t('Couloirs de la mission'));const toolbar=el('div',undefined,'toolbar'),searchLabel=el('label',t('Rechercher une tâche'));search=el('input');search.type='search';search.id='workbench-search';search.addEventListener('input',()=>{query=search.value;paint()});searchLabel.append(search);const roleLabel=el('label',t('Rôle'));roleSelect=el('select');roleSelect.id='workbench-role';roleSelect.addEventListener('change',()=>{role=roleSelect.value;paint()});roleLabel.append(roleSelect);toolbar.append(searchLabel,roleLabel);const content=el('div',undefined,'workbench-lanes-content'),matrix=el('div',undefined,'workbench-matrix');matrix.tabIndex=0;matrix.setAttribute('aria-label',t('Rôles et états enregistrés'));detail=el('aside',undefined,'workbench-inspector');detail.setAttribute('aria-label',t('Détail de la tâche'));content.append(matrix);lanes.append(toolbar,content);const graphEl=document.getElementById('graph'),stage=el('div',undefined,'workbench-stage'),column=el('div',undefined,'workbench-stage-main');graphEl.before(stage);column.append(graphEl,lanes);stage.append(column,detail);graphEl.addEventListener('focusin',event=>follow(event.target?.closest?.('[data-task]')?.dataset.task));try{const saved=localStorage.getItem(preference);if(['graph','lanes'].includes(saved))view=saved}catch{feedback.textContent=t('Préférence d’affichage non mémorisée sur cet appareil.')}choose(view,false);clear(t('Aucune mission sélectionnée.'));
 }
 /** Validate a new read model, rejecting cross-Work or duplicate records before
  * display. Changed Work clears selection/filter. Does not turn read errors into
  * success: a missing/failed projection keeps the visible recorded-only notice.
  * Repaints the recorded-state summary cards from the same validated model. */
 function render(data){mount();if(!mounted)return;try{const work=data?.work;if(!work||typeof work.id!=='string'||!Array.isArray(work.tasks)||!work.tasks.every(task=>task&&typeof task.id==='string'&&typeof task.title==='string'&&(task.depends===undefined||task.depends===null||Array.isArray(task.depends)&&task.depends.every(id=>typeof id==='string')))||new Set(work.tasks.map(task=>task.id)).size!==work.tasks.length)throw Error('workbench-work-invalid');if(work.id!==workId){selected='';query='';role='';filter='';search.value='';workId=work.id}const projections=new Map();if(!data.missionError&&Array.isArray(data.mission?.tasks)){for(const p of data.mission.tasks){if(!p||typeof p.id!=='string'||!work.tasks.some(task=>task.id===p.id)||projections.has(p.id))throw Error('workbench-projection-invalid');projections.set(p.id,p)}}model={work,projections,taskReview:data.taskReview};if(!work.tasks.some(task=>task.id===selected))selected=work.tasks[0]?.id||'';roleSelect.replaceChildren(new Option(t('Tous les rôles'),''));for(const name of new Set(work.tasks.map(task=>task.plan_role||task.owner||'').filter(Boolean)))roleSelect.append(new Option(name,name));roleSelect.value=role;paint();summarize();paintFilters();dimGraph();paintMissionCard();lanes.dataset.work=work.id;lanes.dataset.observed=String(!data.missionError&&!!data.mission);if(data.missionError)feedback.textContent=t('Suivi détaillé indisponible. Les fiches affichent les données enregistrées.');else feedback.textContent=t('Les couloirs présentent les rôles et états reçus, sans autoriser une action.');}catch(error){clear(t('Lecture des couloirs impossible. Actualisez pour reprendre.')+' ('+error.message+')');return false}return true}
 /** Clear the old mission immediately, including inspector and filters. Called
  * before new reads; never exposes previous-Work data while loading fails.
  * Summary cards return to "—" with the lanes. */
 function clear(message){if(!mounted)return;if(taskDialog?.open){returnToTaskButton=false;taskDialog.close()}model=null;selected='';workId='';query='';role='';search.value='';roleSelect.replaceChildren(new Option(t('Tous les rôles'),''));lanes.querySelector('.workbench-matrix').replaceChildren(el('p',message));detail.replaceChildren();delete lanes.dataset.work;filter='';summarize();paintFilters();dimGraph();paintMissionCard()}
 globalThis.SwarmWorkbench=Object.freeze({mount,render,clear,statusBadge,agentStatusBadge});
})();
