'use strict';
/** "Why is this blocked?": reads the engine's observer sheets on demand.
 * One explicit gesture makes one read. No polling, retry or mission action. The
 * optional AI is asked only after its exact request was shown. Recorded and agent text is always inserted as text, never as markup. */
(()=>{
 const tr=s=>globalThis.SwarmI18n?.t(s)??s,engine=s=>globalThis.SwarmI18n?.engine(s)??s;
 const english=()=>globalThis.SwarmI18n?.language==='en',pick=t=>english()?(t?.en||t?.fr||''):(t?.fr||'');
 const TONES={not_blocked:'success',normal_wait:'info',human_decision:'attention',intended_protection:'info',environment_or_setting:'attention',probable_defect:'alert',not_established:'attention'};
 const VERDICTS={not_blocked:'Rien ne bloque',normal_wait:'Attente normale',human_decision:'Décision humaine attendue',intended_protection:'Protection voulue',environment_or_setting:'Environnement ou réglage',probable_defect:'Anomalie probable',not_established:'Non établi'};
 const SUBJECTS={mission:'Mission',task:'Tâche',agent:'Agent'};
 const BASES={observed_state:'État enregistré',code_wording:'Nom du code de refus',family_default:'Sens habituel du mécanisme',none:'Aucun élément suffisant'};
 function node(tag,text,cls){const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e}
 function button(label,action){const b=node('button',tr(label));b.type='button';b.addEventListener('click',action);return b}
 /** One same-origin read; only a safe code reaches the reader on failure. */
 async function read(path,query,body){
  const options={credentials:'same-origin',headers:{Accept:'application/json'}};
  if(body){const session=await read('/api/v1/native-session',{});if(!/^[0-9a-f]{64}$/.test(session?.csrf_token))throw Object.assign(Error('web-native-session-invalid'),{code:'web-native-session-invalid'});Object.assign(options,{method:'POST',body:JSON.stringify(body)});Object.assign(options.headers,{'Content-Type':'application/json','X-Swarm-CSRF':session.csrf_token})}
  const search=new URLSearchParams(query).toString();let response,value;
  try{response=await fetch(path+(search?'?'+search:''),options);value=await response.json()}catch(cause){throw Object.assign(Error('web-native-response-unavailable',{cause}),{code:'web-native-response-unavailable'})}
  if(!response.ok){const raw=value?.failure?.code||value?.error,code=typeof raw==='string'&&/^[a-z][a-z0-9_.-]*$/.test(raw)?raw:'web-native-request-refused';throw Object.assign(Error(code),{code,refused:response.status<500})}
  return value;
 }
 function pairs(entries){const dl=node('dl',undefined,'observer-pairs');for(const [name,value]of entries)if(value)dl.append(node('dt',tr(name)),node('dd',value));return dl}
 function list(title,items){if(!items.length)return null;const box=node('div');box.append(node('h4',tr(title)));const ul=node('ul');ul.append(...items);box.append(ul);return box}
 /** Mechanism, places and way forward of one refusal code. */
 function codeItem(c){
  const li=node('li');li.append(node('code',c.code));
  if(!c.catalogued){li.append(node('p',tr('Code non répertorié dans cette version. Aucune cause n’est supposée.')));return li}
  if(c.family)li.append(node('p',pick(c.family.title)+' — '+pick(c.family.role)));
  const places=node('p',undefined,'observer-places');places.append(node('small',c.places.map(p=>'rust/crates/'+p).join(' · ')));li.append(places);return li;
 }
 /** The four answers first; evidence stays folded. */
 function sheetView(s,work,status){
  const box=node('div',undefined,'observer-sheet');
  box.append(node('p',engine(pick(s.what)),'notice '+(TONES[s.verdict]||'attention')));
  box.append(pairs([['Mécanisme',s.mechanism?pick(s.mechanism.title)+' · '+pick(s.mechanism.place):''],['Qui agit',engine(pick(s.actor))],['Étape suivante',engine(pick(s.next_step))],['Pour avancer',s.verdict==='not_blocked'?'':pick(s.mechanism?.unblock)],['Base du verdict',tr(BASES[s.basis]||s.basis)]]));
  for(const limit of s.limits)box.append(node('p',pick(limit),'observer-limit'));
  const actions=node('div',undefined,'observer-actions');
  actions.append(button('Copier le dossier d’analyse',event=>copy(event.currentTarget,s,work,box,status)));
  if(s.subject==='agent'&&!s.logs)actions.append(button('Analyser le journal de cet agent',event=>analyseLog(event.currentTarget,s,work,box,status)));
  actions.append(button('Demander à l’IA',event=>askPanel(event.currentTarget,s,work,box,status)));
  box.append(actions);
  const proof=node('details');proof.append(node('summary',tr('Voir les faits et les codes')));
  const parts=[list('Faits',s.facts.map(f=>node('li',f.id+' · '+pick(f.name)+' : '+engine(f.value)+' ['+f.source+']'))),list('Codes de refus',s.codes.map(codeItem))];
  if(s.logs?.excerpts.length)parts.push(list('Extraits du journal',s.logs.excerpts.map(l=>node('li',l.at+' · '+l.kind+' · '+l.message))));
  parts.push(list('Scénarios Swarm-Lite',s.scenarios.map(x=>node('li',x.id+' · '+(english()?x.title.en||x.title.fr:x.title.fr)+' — '+tr(x.relation==='same_control'?'même contrôle':'même thème, lien non établi')))));
  for(const part of parts)if(part)proof.append(part);
  box.append(proof);return box;
 }
 /** Same sheet, with the log. The server requires the log right for this path. */
 async function analyseLog(control,s,work,box,status){
  control.disabled=true;status.textContent=tr('Lecture du journal…');
  try{const v=await read('/api/v1/logs/observer',{work,kind:s.subject,subject:s.id});if(v?.sheet?.id!==s.id)throw Object.assign(Error('observer-response-invalid'),{code:'observer-response-invalid'});if(!box.isConnected)return;const view=sheetView(v.sheet,work,status);box.replaceWith(view);view.querySelector('details').open=true;view.querySelector('button').focus();status.textContent=tr('Journal analysé.')}
  catch(error){control.disabled=false;status.textContent=tr('Journal non analysé : ')+error.code}
 }
 /** Clipboard access may be refused: the text is then shown for a manual copy. */
 async function copy(control,s,work,box,status){
  control.disabled=true;
  try{const v=await read(s.logs?'/api/v1/logs/observer':'/api/v1/observer',{work,kind:s.subject,subject:s.id,lang:english()?'en':'fr'});
   try{await navigator.clipboard.writeText(v.dossier);status.textContent=tr('Dossier copié. Relisez-le avant de le transmettre.')}
   catch{let area=box.querySelector('textarea');if(!area){area=node('textarea');area.readOnly=true;area.rows=12;area.setAttribute('aria-label',tr('Dossier d’analyse'));box.append(area)}area.value=v.dossier;area.focus();area.select();status.textContent=tr('Copie automatique refusée par le navigateur : copiez le texte sélectionné.')}
  }catch(error){status.textContent=tr('Dossier indisponible : ')+error.code}
  finally{control.disabled=false}
 }
 /** Ask the optional AI about this sheet. The request is rebuilt by the engine
  * and shown in full; a second gesture sends it, once. Changing the question or
  * the connection requires a new preview. */
 async function askPanel(control,s,work,box,status){
  control.disabled=true;const path=(s.logs?'/api/v1/logs/observer':'/api/v1/observer')+'/advice';
  let state;try{state=await read(path,{})}catch(error){control.disabled=false;status.textContent=tr('IA indisponible : ')+error.code;return}
  if(!box.isConnected)return;
  const panel=node('section',undefined,'observer-ask');panel.setAttribute('aria-label',tr('Question à l’IA'));control.after(panel);
  if(!state.available){panel.append(node('p',tr(state.reason==='observer-advice-budget-not-configured'?'L’IA est désactivée. Un administrateur l’active en réglant le budget « conseil » dans l’Administration.':'Aucune connexion IA utilisable. Vérifiez « IA et connexions ».'),'notice info'));status.textContent=state.reason||'';return}
  const provider=node('select'),question=node('textarea'),preview=button('Voir ce qui sera envoyé',show),send=button('Envoyer à l’IA',submit),shown=node('details'),text=node('pre'),result=node('div');
  for(const p of state.providers)provider.add(new Option(p.name+' · '+p.model,p.name));
  question.rows=3;question.maxLength=500;question.placeholder=tr('Pourquoi ça bloque, est-ce normal, et comment avancer ?');send.disabled=true;result.setAttribute('aria-live','polite');
  const field=(name,input)=>{const label=node('label',tr(name));label.append(input);return label};
  shown.hidden=true;shown.append(node('summary',tr('Contenu exact envoyé')),text);
  panel.append(field('Connexion IA',provider),field('Question (facultative)',question),preview,shown,send,result);
  let sha='';const reset=()=>{sha='';send.disabled=true;shown.hidden=true};provider.addEventListener('change',reset);question.addEventListener('input',reset);
  const request=prompt_sha256=>({schema_version:1,event_id:crypto.randomUUID(),work,kind:s.subject,subject:s.id,language:english()?'en':'fr',question:question.value,provider:provider.value,prompt_sha256});
  async function show(){reset();preview.disabled=true;status.textContent=tr('Préparation de la question…');
   try{const v=await read(path,{},request(''));text.textContent=v.prompt;sha=v.prompt_sha256;shown.hidden=false;shown.open=true;send.disabled=false;status.textContent=tr('Relisez le contenu, puis envoyez. Modèle : ')+v.model+' · '+tr('coût réservé estimé : ')+(v.reserved_estimate_micro_usd/1e6)+' USD'}
   catch(error){status.textContent=tr('Question non préparée : ')+error.code}finally{preview.disabled=false}}
  async function submit(){if(!sha)return;const doc=request(sha);send.disabled=true;preview.disabled=true;result.replaceChildren();status.textContent=tr('L’IA répond…');
   try{const v=await read(path,{},doc);if(!panel.isConnected)return;
    if(!v.ok){status.textContent=tr('Réponse refusée ou absente : ')+v.error+'. '+tr('Le diagnostic du moteur reste valable.');return}
    const sentences=items=>items.map(x=>node('li',x.text+' ['+x.sources.join(', ')+']'));
    result.append(node('p',tr('Explication de l’IA, à relire. Verdict du moteur inchangé : ')+tr(VERDICTS[v.advice.verdict]),'notice info'));
    for(const part of [list('Explication',sentences(v.advice.explanation)),list('Pour avancer',sentences(v.advice.way_forward)),list('Ce qui manque',v.advice.missing.map(x=>node('li',x)))])if(part)result.append(part);
    status.textContent=tr('Réponse reçue. Modèle : ')+v.model}
   catch(error){status.textContent=tr(error.refused?'Question refusée avant l’envoi : ':'Résultat inconnu, aucune relance : ')+error.code}
   finally{sha='';preview.disabled=false}}
  question.focus();
 }
 /** One modal dialog; closing it returns the focus and drops pending replies. */
 function open(work){
  const opener=document.activeElement,dialog=node('dialog',undefined,'native-graph-editor native-task-actions observer-dialog');dialog.id='observer-dialog';dialog.setAttribute('aria-labelledby','observer-title');
  const header=node('header'),title=node('h2',tr('Pourquoi ça bloque ?')),close=button('Fermer',()=>dialog.close());title.id='observer-title';header.append(title,close);
  const status=node('p',undefined,'observer-status');status.setAttribute('role','status');const body=node('div',undefined,'observer-body');
  const form=node('form',undefined,'observer-code'),label=node('label',tr('Expliquer un code de refus')),input=node('input');input.name='code';input.autocomplete='off';input.spellcheck=false;input.required=true;label.append(input);
  const submit=node('button',tr('Expliquer'));submit.type='submit';const answer=node('ul');form.append(label,submit);
  form.addEventListener('submit',async event=>{event.preventDefault();answer.replaceChildren();try{answer.append(codeItem(await read('/api/v1/observer',{code:input.value.trim()})))}catch(error){answer.append(node('li',tr('Code illisible : ')+error.code))}});
  const content=node('div',undefined,'modal-body');content.append(status,body,form,answer);dialog.append(header,content);document.body.append(dialog);
  dialog.addEventListener('close',()=>{dialog.remove();opener?.focus?.()});dialog.showModal();
  if(work)load(work,body,status);else status.textContent=tr('Aucune mission sélectionnée.');
 }
 async function load(work,body,status){
  status.textContent=tr('Lecture des enregistrements…');
  try{
   const report=await read('/api/v1/observer',{work});if(!body.isConnected)return;
   if(report?.schema_version!==1||report.work_id!==work||!Array.isArray(report.sheets)||!report.sheets.length)throw Object.assign(Error('observer-response-invalid'),{code:'observer-response-invalid'});
   const [mission,...others]=report.sheets,blocked=others.filter(s=>s.verdict!=='not_blocked');
   status.textContent=blocked.length?blocked.length+' '+tr('tâche(s) ou agent(s) à regarder.'):tr('Aucune tâche ni aucun agent à regarder.');
   for(const s of report.sheets){
    const item=node('details',undefined,'cockpit-accordion');item.dataset.subject=s.subject;item.dataset.verdict=s.verdict;item.open=s===mission;
    item.append(node('summary',tr(VERDICTS[s.verdict]||s.verdict)+' · '+tr(SUBJECTS[s.subject])+' · '+s.title));
    item.append(sheetView(s,work,status));body.append(item);
   }
   body.append(node('p',tr('Version lue : ')+report.build+' · '+(report.scenarios?report.scenarios.total+' '+tr('scénarios Swarm-Lite connus'):tr('Aucun scénario Swarm-Lite importé')),'observer-limit'));
  }catch(error){if(body.isConnected)status.textContent=tr('Diagnostic indisponible : ')+(error.code||'observer-view-failed')}
 }
 /** Add the entry next to the reading controls, available from every page. */
 function mount({selectedWork}){const entry=button('Pourquoi ça bloque ?',()=>open(selectedWork()));entry.id='observer-open';document.getElementById('mission-read-mode').after(entry);return entry}
 globalThis.SwarmObserver=Object.freeze({mount});
})();
