'use strict';
/** Explicit historical agent-log reader in the canonical Journaux section.
 * No polling, execution, provenance inference or mutation. Text is never HTML. */
globalThis.SwarmNativeLogs=(()=>{
 const $=id=>document.getElementById(id),tr=s=>globalThis.SwarmI18n?.t(s)??s;
 /** Closed vocabularies of the engine's structured review events
  * (reviewer_native/diagnostics.rs). Client copies used only to label a code;
  * a code missing here is displayed as written by the producer. LEVELS maps a
  * level to the existing journal tone class and its French label. */
 const LEVELS={debug:['neutral','Détail'],info:['activity','Info'],warn:['warning','Attention'],error:['error','Erreur'],critical:['error','Critique']};
 const PHASES={preflight:'Prévol',reservation:'Réservation de l’appel',execution:'Exécution',grant:'Autorisation de départ',process:'Processus du vérificateur',reply:'Réponse du vérificateur',receipt:'Conservation du reçu',publication:'Publication du résultat',summary:'Synthèse de la tentative','selector-hold':'Sélecteur arrêté sur une revue à réconcilier','selector-pass':'Revue retenue dépassée par le sélecteur','selector-await':'Publication attendue avant toute nouvelle revue','selector-reconcile':'Réconciliation automatique commencée','intent-completed-stale':'Intention de verdict achevée par retrait périmé'};
 const OUTCOMES={observed:'Observé',refused:'Refusé',failed:'Échec'};
 const RESUMES={'resolve-effective-review-limit':'Ajuster la limite de revue effective','review-call-budget-availability':'Attendre ou rétablir le budget d’appels de revue','reconcile-current-review':'Réconcilier la revue en cours','publish-reviewed-task':'Publier la tâche revue','retire-stale-review':'Retirer la revue comme périmée','retire-unstarted-review':'Retirer la revue jamais démarrée','wait-for-review-owner':'Attendre le propriétaire de la revue','no-public-recovery':'Aucune reprise publique : examen requis'};
 const known=(map,code)=>Object.hasOwn(map,code)?tr(map[code]):'';
 /** Describe one journal row for the guided reading, or return null.
  * Input: a row of /api/v1/agent-logs ({seq, message, …}). A description is
  * produced only when the message is one JSON object with a non-empty string
  * `phase`, a `level` of the logging vocabulary, and `cause`, `outcome`,
  * `resume` each absent, null or a string. Anything else returns null and the
  * row stays in the literal reader only: no event is inferred from free text.
  * Output: stable codes as written plus translated labels; a label is '' when
  * the code is unknown here. `elapsedMs` is null unless a non-negative safe
  * integer. Pure: no DOM, network or state; values are data, never markup. */
 function describe(row){
  if(!row||typeof row!=='object'||!Number.isSafeInteger(row.seq)||row.seq<0||typeof row.message!=='string')return null;
  let v;try{v=JSON.parse(row.message)}catch{return null}
  if(!v||typeof v!=='object'||Array.isArray(v)||typeof v.phase!=='string'||!v.phase||typeof v.level!=='string'||!Object.hasOwn(LEVELS,v.level))return null;
  const [cause,outcome,resume]=['cause','outcome','resume'].map(k=>v[k]===undefined||v[k]===null?'':v[k]);
  if(![cause,outcome,resume].every(x=>typeof x==='string'))return null;
  const [tone,label]=LEVELS[v.level];
  return{seq:row.seq,level:v.level,tone,levelLabel:tr(label),phase:v.phase,phaseLabel:known(PHASES,v.phase),outcome,outcomeLabel:known(OUTCOMES,outcome),cause,resume,resumeLabel:known(RESUMES,resume),elapsedMs:Number.isSafeInteger(v.elapsed_ms)&&v.elapsed_ms>=0?v.elapsed_ms:null};
 }
 /** Keep original transport/JSON/HTTP causes; publish only stable diagnostic codes. */
 function failure(code,cause){const e=new Error(code,{cause});e.code=code;return e}
 /** Same-origin protected read; no retry, local deadline or hidden page ceiling. */
 async function read(path){let response;try{response=await fetch(path,{credentials:'same-origin',headers:{Accept:'application/json'}})}catch(cause){throw failure('agent-logs-unavailable',cause)}let value;try{value=await response.json()}catch(cause){throw failure('agent-logs-response-invalid',cause)}if(!response.ok){const code=value?.failure?.code||value?.error;throw failure(typeof code==='string'&&/^[a-z][a-z0-9_.-]*$/.test(code)?code:'agent-logs-read-refused',{status:response.status,response:value})}return value}
 /** Mount existing controls. Selected Work is data, not a new Root/authority.
  * Opening the page reads agent choices only; an explicit choice reads latest
  * historical rows. The CLI's cursor semantics remain server-owned. Filters
  * cover the loaded page only. A generation drops replies from an old selection.
  * Errors clear content/export; successful empty results remain distinguishable.
  * Export contains exactly visible rows as NDJSON, no extra reads or redaction.
  * Typed transcript metadata is a separate explicit read, never raw capture.
  * Returns setWork/refresh; neither can launch a provider or change a Work. */
 function mount(){let work='',agent='',generation=0,rows=[],visibleRows=[];
  const section=$('logs'),source=$('log-agent'),state=$('journal-console-state'),lines=$('log-lines');
  let transcriptGeneration=0;
  const details=document.createElement('details');details.className='cockpit-accordion';details.id='native-agent-transcript';
  const summary=document.createElement('summary');summary.textContent=tr('Transcript typé — contenu masqué');
  const body=document.createElement('div');body.className='accordion-body';
  const transcriptRead=document.createElement('button');transcriptRead.type='button';transcriptRead.id='native-transcript-read';transcriptRead.textContent=tr('Lire le transcript typé');
  const transcriptState=document.createElement('p');transcriptState.id='native-transcript-status';transcriptState.className='notice info';transcriptState.setAttribute('role','status');
  const transcriptText=document.createElement('pre');transcriptText.id='native-transcript-text';transcriptText.tabIndex=0;transcriptText.setAttribute('aria-label',tr('Métadonnées du transcript enregistré'));
  const disclaimer=document.createElement('p');disclaimer.textContent=tr('Ces événements enregistrés ne prouvent ni l’identité ni l’activité actuelle.');
  body.append(disclaimer,transcriptRead,transcriptState,transcriptText);details.append(summary,body);$('journal-console-mode').after(details);
  /** A source/Work change clears this independent observation immediately.
   * No implicit read, capture export, retry, execution or identity inference. */
  function resetTranscript(){++transcriptGeneration;details.removeAttribute('aria-busy');details.open=false;transcriptRead.disabled=!work||!agent;transcriptText.textContent='';transcriptState.className='notice info';transcriptState.textContent=tr('Lecture explicite des métadonnées ; aucun contenu des messages ou outils.');}
  /** Validate and display only the producer's typed metadata, never its raw
   * capture, prompts, replies or tool input/output. Unknown shapes are errors,
   * not empty success. Numeric checks protect exact JS representation only. */
  function transcriptContent(v,chosenWork,chosenAgent){
   const count=n=>Number.isSafeInteger(n)&&n>=0,map=o=>o&&typeof o==='object'&&!Array.isArray(o)&&Object.values(o).every(count);
   if(v?.schema_version!==1||v.observation!=='recorded'||v.work_id!==chosenWork||v.agent_id!==chosenAgent||typeof v.recorded_status!=='string')throw failure('agent-transcript-view-invalid');
   if(v.state==='unavailable'){if(!['receipt-absent','capture-not-retained'].includes(v.reason)||v.transcript!==null||v.capture_truncated!==null||v.capture_invalid_utf8!==null||v.output_complete!==null)throw failure('agent-transcript-view-invalid');return{status:tr('Aucun transcript retenu pour cet agent.'),text:'',partial:false};}
   const t=v.transcript,kinds=new Set(['system_prompt','assistant_message','model_call','tool','tool_result','tool_rejected','note']);
   if(v.state!=='available'||v.reason!==null||!['capture_truncated','capture_invalid_utf8','output_complete'].every(k=>typeof v[k]==='boolean')||!t||!['claude','codex','unknown'].includes(t.format)||typeof t.truncated!=='boolean'||!Array.isArray(t.entries)||!map(t.counts)||!map(t.unknown)||!t.entries.every(e=>e&&kinds.has(e.kind)&&['tool','id','label'].every(k=>!Object.hasOwn(e,k)||typeof e[k]==='string')&&(!Object.hasOwn(e,'error')||typeof e.error==='boolean')&&(!Object.hasOwn(e,'bytes')||count(e.bytes))&&(!Object.hasOwn(e,'tokens')||map(e.tokens))))throw failure('agent-transcript-view-invalid');
   const labels={system_prompt:tr('Début de session'),assistant_message:tr('Message de l’assistant'),model_call:tr('Appel de modèle'),tool:tr('Outil'),tool_result:tr('Résultat d’outil'),tool_rejected:tr('Outil refusé'),note:tr('Note')};
   const text=t.entries.map((e,i)=>{const parts=[String(i+1),labels[e.kind]];for(const k of ['tool','id','label'])if(e[k])parts.push(e[k]);if(e.error)parts.push(tr('Erreur déclarée'));if(e.bytes!==undefined)parts.push(e.bytes+' '+tr('octets masqués'));if(e.tokens)for(const [name,n]of Object.entries(e.tokens))parts.push(name+'='+n);return parts.join(' · ')}).join('\n');
   const partial=v.capture_truncated||v.capture_invalid_utf8||!v.output_complete||t.truncated;
   return{status:(partial?tr('Capture partielle ou altérée ; événements incomplets.'):tr(t.entries.length?'Transcript enregistré — métadonnées uniquement.':'Aucun événement typé dans la capture enregistrée.'))+' '+tr('Format observé')+' : '+t.format+' · '+tr('Événements')+' : '+t.entries.length,text,partial};
  }
  /** Observe one selected source on an explicit click. Preserve typed read
   * causes, visible absent/partial/error states and stale-response isolation. */
  async function loadTranscript(){if(!work||!agent)return;const ticket=++transcriptGeneration,chosenWork=work,chosenAgent=agent;transcriptText.textContent='';transcriptState.className='notice info';transcriptState.textContent=tr('Lecture du transcript…');transcriptRead.disabled=true;details.setAttribute('aria-busy','true');try{const value=await read('/api/v1/agent-transcript?'+new URLSearchParams({work:chosenWork,agent:chosenAgent}));if(ticket!==transcriptGeneration)return;const view=transcriptContent(value,chosenWork,chosenAgent);transcriptText.textContent=view.text;transcriptState.textContent=view.status;transcriptState.className=view.partial?'notice attention':'notice info';}catch(cause){if(ticket!==transcriptGeneration)return;transcriptState.className='notice alert';transcriptState.textContent=tr('Lecture impossible. Actualisez pour reprendre.')+' ('+(cause.code||'agent-transcript-read-refused')+')';}finally{if(ticket===transcriptGeneration){details.removeAttribute('aria-busy');transcriptRead.disabled=false;}}}
  transcriptRead.addEventListener('click',loadTranscript);resetTranscript();
  lines.tabIndex=0;lines.setAttribute('aria-label',tr('Journaux enregistrés de l’agent'));
  const guided=document.createElement('section');guided.id='log-guided';guided.hidden=true;guided.tabIndex=0;guided.setAttribute('aria-label',tr('Lecture guidée des événements de revue'));
  const guidedTitle=document.createElement('h3');guidedTitle.id='log-guided-title';const guidedList=document.createElement('ol');guidedList.id='log-guided-list';
  guided.append(guidedTitle,guidedList);$('journal-console-wrap').before(guided);
  /** Exact character span of each visible row inside the literal reader's one
   * text node, keyed by row number; rebuilt with every rendering. */
  let offsets=new Map();
  /** Show one row of the literal reader: scroll it into view, select exactly
   * its text and move focus to the reader. Uses a DOM range over the existing
   * text node; the reader's content is not modified and gains no element.
   * Does nothing when the row is not on the displayed page. */
  function reveal(seq){const span=offsets.get(seq),node=lines.firstChild;if(!span||!node||node.nodeType!==3||span[1]>node.data.length)return;
   const range=document.createRange();range.setStart(node,span[0]);range.setEnd(node,span[1]);
   lines.scrollTop+=range.getBoundingClientRect().top-lines.getBoundingClientRect().top-8;
   const selection=getSelection();selection.removeAllRanges();selection.addRange(range);lines.focus({preventScroll:true});lines.scrollIntoView({block:'nearest'})}
  /** Present the structured review events of the visible rows above the
   * literal reader, which stays the exact record and the export source.
   * One item per described row, in row order: line number, level as a word
   * with the journal tone class, phase, outcome, cause, recovery, duration.
   * The line number is a button that shows that row in the literal reader.
   * The title counts the items and, when present, those of error and warning
   * tone, so a refusal below the visible part of the list is announced.
   * Text nodes only. No described row hides the section; nothing is read,
   * retried or inferred here. */
  function renderGuided(){const items=visibleRows.map(describe).filter(Boolean);guidedList.replaceChildren();guided.hidden=items.length===0;const count=tone=>items.filter(d=>d.tone===tone).length,alerts=[['error','Erreur'],['warning','Attention']].filter(([tone])=>count(tone)).map(([tone,label])=>tr(label)+' : '+count(tone));
   guidedTitle.textContent=tr('Lecture guidée des événements de revue')+' : '+items.length+(alerts.length?' — '+alerts.join(' · '):'');
   for(const d of items){const li=document.createElement('li');li.className='journal-guided-row'+(d.tone==='warning'||d.tone==='error'?' journal-row-'+d.tone:'');li.dataset.seq=String(d.seq);li.dataset.level=d.level;
    const add=(text,className,tag)=>{const e=document.createElement(tag||'span');if(className)e.className=className;e.textContent=text;li.append(e)};
    const go=document.createElement('button');go.type='button';go.className='journal-guided-seq';go.textContent='#'+d.seq;go.setAttribute('aria-label',tr('Voir la ligne dans le journal exact')+' #'+d.seq);go.addEventListener('click',()=>reveal(d.seq));li.append(go);add(d.levelLabel,'journal-guided-level journal-level-'+d.tone);
    add(d.phaseLabel||d.phase,'journal-guided-phase');if(d.phaseLabel)add(d.phase,'journal-guided-code','code');
    if(d.outcome)add(d.outcomeLabel||d.outcome,'journal-guided-outcome');
    if(d.cause){add(tr('Cause')+' : ','journal-guided-label');add(d.cause,'journal-guided-code','code')}
    if(d.resume){add(tr('Reprise')+' : '+d.resumeLabel,'journal-guided-label');add(d.resume,'journal-guided-code','code')}
    if(d.elapsedMs!==null)add(d.elapsedMs+' ms','journal-guided-duration');
    guidedList.append(li)}}
  $('log-prev').textContent=tr('Depuis le début');$('log-next').textContent=tr('Page suivante');$('log-form').querySelector('button').textContent=tr('Filtrer cette page');$('log-form').querySelector('button').disabled=false;
  $('journal-console-mode').textContent=tr('Historique enregistré · filtres sur la page chargée · aucun suivi automatique.');
  for(const id of ['log-search','log-kind'])$(id).disabled=false;
  /** Publish only validated rows as literal text and derive local filter/export
   * state. No regex evaluation or successful placeholder for a failed read. */
  function render(){const text=$('log-search').value,kind=$('log-kind').value;visibleRows=rows.filter(r=>(!text||r.message.includes(text))&&(!kind||r.kind===kind));const texts=visibleRows.map(r=>'#'+r.seq+' '+r.at+' ['+r.kind+'] '+r.message);offsets=new Map();let at=0;for(const [i,t] of texts.entries()){offsets.set(visibleRows[i].seq,[at,at+t.length]);at+=t.length+1}lines.textContent=texts.join('\n')||tr('Aucune ligne correspondante.');$('log-export').disabled=visibleRows.length===0;$('log-position').textContent=tr('Lignes affichées')+' : '+visibleRows.length+' / '+rows.length;renderGuided();}
  /** Clear previous bytes before any pending/failing read or Work switch. */
  function clear(message){rows=[];visibleRows=[];offsets=new Map();lines.textContent='';renderGuided();$('log-position').textContent='';for(const id of ['log-prev','log-next','log-export'])$(id).disabled=true;state.className='notice info';state.textContent=message;}
  /** Read one exact cursor and reject malformed, cross-agent or reordered rows.
   * A failed response never advances the cursor or keeps stale export content. */
  async function load(after){const ticket=++generation,chosenWork=work,chosenAgent=agent;clear(tr('Lecture des journaux…'));section.setAttribute('aria-busy','true');try{const v=await read('/api/v1/agent-logs?'+new URLSearchParams({work:chosenWork,agent:chosenAgent,after:String(after)}));if(ticket!==generation)return;
    let previous=after>0?after:0;if(v?.schema_version!==1||v.work_id!==chosenWork||v.agent_id!==chosenAgent||v.after!==after||!Array.isArray(v.rows)||!v.rows.every(r=>{const valid=r&&r.agent_id===chosenAgent&&Number.isSafeInteger(r.seq)&&r.seq>previous&&['at','kind','message'].every(k=>typeof r[k]==='string');if(valid)previous=r.seq;return valid}))throw failure('agent-logs-view-invalid');
    rows=v.rows;render();$('log-prev').disabled=false;$('log-next').disabled=!rows.length||rows.at(-1).seq===Number.MAX_SAFE_INTEGER;state.textContent=tr(rows.length?'Page historique reçue.':'Aucune ligne enregistrée pour cette page.');
   }catch(cause){if(ticket!==generation)return;clear(tr('Lecture impossible. Actualisez pour reprendre.')+' ('+(cause.code||'agent-logs-read-refused')+')');state.className='notice alert';$('log-prev').disabled=false;
   }finally{if(ticket===generation)section.removeAttribute('aria-busy')}}
  /** Observe narrow agent choices for the selected Work without reading a log.
   * Hidden-page selection clears immediately and makes no implicit request. */
  async function refresh(){const ticket=++generation;agent='';resetTranscript();source.replaceChildren();source.disabled=true;clear(tr(work?'Choisissez un agent pour lire son historique.':'Aucune mission sélectionnée.'));section.removeAttribute('aria-busy');if(!work||section.hidden)return;section.setAttribute('aria-busy','true');try{const v=await read('/api/v1/cockpit-read?'+new URLSearchParams({work}));if(ticket!==generation)return;if(v?.schema_version!==1||v.work_id!==work||!Array.isArray(v.agents)||!v.agents.every(a=>a&&a.work_id===work&&typeof a.id==='string'&&a.id&&typeof a.status==='string')||new Set(v.agents.map(a=>a.id)).size!==v.agents.length)throw failure('agent-logs-agents-invalid');const placeholder=document.createElement('option');placeholder.value='';placeholder.textContent=tr('Choisissez un agent');source.append(placeholder);for(const a of v.agents){const o=document.createElement('option');o.value=a.id;o.textContent=a.id+' · '+a.status;source.append(o)}source.disabled=v.agents.length===0;if(!v.agents.length)state.textContent=tr('Aucun agent enregistré pour cette mission.');
   }catch(cause){if(ticket!==generation)return;clear(tr('Lecture impossible. Actualisez pour reprendre.')+' ('+(cause.code||'agent-logs-read-refused')+')');state.className='notice alert'}finally{if(ticket===generation)section.removeAttribute('aria-busy')}}
  source.addEventListener('change',()=>{agent=source.value;resetTranscript();if(agent)load(0);else{++generation;section.removeAttribute('aria-busy');clear(tr('Choisissez un agent pour lire son historique.'))}});
  $('log-prev').addEventListener('click',()=>{if(agent)load(-1)});$('log-next').addEventListener('click',()=>{if(agent&&rows.length)load(rows.at(-1).seq)});
  $('log-form').addEventListener('submit',event=>{event.preventDefault();if(rows.length)render()});for(const id of ['log-search','log-kind'])$(id).addEventListener('input',()=>{if(rows.length)render()});
  $('log-export').addEventListener('click',()=>{if(!visibleRows.length)return;const href=URL.createObjectURL(new Blob([visibleRows.map(r=>JSON.stringify(r)).join('\n')+'\n'],{type:'application/x-ndjson'}));try{const a=document.createElement('a');a.href=href;a.download='agent-logs.ndjson';a.click()}finally{URL.revokeObjectURL(href)}});
  return{setWork(id){work=id;refresh()},refresh};
 }
 /** Label of one engine recovery code (`resume`), or '' when unknown or not a
  * string (a one-item array would otherwise be coerced to its key). Shared
  * with the task card so a recovery has one wording in the console. */
 const recoveryLabel=code=>typeof code==='string'?known(RESUMES,code):'';
 return{mount,describe,recoveryLabel};
})();
