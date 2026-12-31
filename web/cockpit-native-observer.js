'use strict';
/** "Why is this blocked?": the observer kiosk, opened on demand.
 *
 * Left, the subjects of the mission; right, the engine's four answers, where the
 * mechanism stands, what the team learned, and a dialogue with the optional AI.
 * One gesture makes one read. No polling, retry or mission action. The exact
 * request is shown before it is sent, unless the reader waives that step for
 * this opening; it stays readable afterwards in both cases. */
(()=>{
 const {tr,engine,english,pick,node,button,field,badge,fail,problem,read,TONES,VERDICTS,SUBJECTS}=SwarmObserverKit;
 const BASES={observed_state:'État enregistré par le moteur',code_wording:'Nom du code de refus',family_default:'Sens habituel du mécanisme',none:'Aucun élément suffisant'};
 /** Most urgent first; also the order of the counters. */
 const ORDER=['probable_defect','human_decision','environment_or_setting','not_established','intended_protection','normal_wait','not_blocked'];
 const keyOf=s=>s.subject+'/'+s.id;
 function list(title,items){if(!items.length)return null;const box=node('div');box.append(node('h4',tr(title)));const ul=node('ul');ul.append(...items);box.append(ul);return box}
 /** Mechanism, places and role of one refusal code. */
 function codeItem(c){
  const li=node('li');li.dataset.source=c.code;li.append(node('code',c.code));
  if(!c.catalogued){li.append(node('p',tr('Code non répertorié dans cette version. Aucune cause n’est supposée.')));return li}
  if(c.family)li.append(node('p',pick(c.family.title)+' — '+pick(c.family.role)));
  li.append(node('p',c.places.map(p=>'rust/crates/'+p).join(' · '),'observer-places'));return li;
 }
 /** Who comes before and after the mechanism: where Swarm steps in. */
 function flow(s){
  const f=s.mechanism;if(!f?.before)return null;
  const steps=node('ol',undefined,'observer-flow '+(TONES[s.verdict]||''));steps.setAttribute('aria-label',tr('Où Swarm intervient'));
  for(const [text,here]of [[pick(f.before),false],[pick(f.title),true],[pick(f.after),false]]){const li=node('li',text);if(here){li.setAttribute('aria-current','step');li.append(node('small',tr('Swarm intervient ici')))}steps.append(li)}
  return steps;
 }

 function open(work){
  const opener=document.activeElement,dialog=node('dialog',undefined,'observer-dialog');dialog.id='observer-dialog';dialog.setAttribute('aria-labelledby','observer-title');
  const header=node('header',undefined,'modal-header'),title=node('h2',tr('Pourquoi ça bloque ?')),tabs=node('div',undefined,'observer-tabs'),status=node('p',undefined,'observer-status');title.id='observer-title';title.tabIndex=-1;
  status.setAttribute('role','status');tabs.setAttribute('role','tablist');tabs.setAttribute('aria-label',tr('Kiosque'));
  const refresh=button('Actualiser',()=>load(true)),close=button('Fermer',()=>dialog.close());header.append(title,tabs,refresh,close);
  const kiosk=node('div',undefined,'observer-kiosk'),learning=node('div',undefined,'observer-learning'),aside=node('nav',undefined,'observer-list'),main=node('article',undefined,'observer-detail');aside.setAttribute('aria-label',tr('Sujets de la mission'));kiosk.append(aside,main);
  dialog.append(header,status,kiosk,learning);document.body.append(dialog);
  const state={report:null,selected:'',mechanism:'',text:'',threads:new Map(),logs:new Map(),ai:new Map(),direct:false,changed:new Set(),stale:false};
  const pending=node('b'),setPending=n=>{pending.textContent=n?String(n):'';pending.hidden=!n};setPending(0);
  const admin=SwarmObserverLearning.admin(learning,status,setPending,()=>{state.stale=true});
  const panels=[['Comprendre',kiosk],['Apprentissage',learning]].map(([label,panel],i)=>{
   const tab=button(label,()=>show(i));tab.id='observer-tab-'+i;panel.id='observer-panel-'+i;tab.setAttribute('role','tab');tab.setAttribute('aria-controls',panel.id);panel.setAttribute('role','tabpanel');panel.setAttribute('aria-labelledby',tab.id);
   tab.addEventListener('keydown',event=>{if(['ArrowLeft','ArrowRight'].includes(event.key)){event.preventDefault();show(1-i);panels[1-i].tab.focus()}});tabs.append(tab);return {tab,panel}});
  panels[1].tab.append(pending);
  function show(index){panels.forEach(({tab,panel},i)=>{tab.setAttribute('aria-selected',String(i===index));tab.tabIndex=i===index?0:-1;panel.hidden=i!==index});refresh.hidden=index===1||!work;if(index===1)admin.load();else if(state.stale&&work)load(true);else status.textContent=''}
  show(0);
  dialog.addEventListener('close',()=>{dialog.remove();opener?.focus?.()});
  // "/" reaches the search from anywhere except a text being written.
  dialog.addEventListener('keydown',event=>{if(event.key==='/'&&!/^(INPUT|TEXTAREA|SELECT)$/.test(event.target.tagName)){const box=aside.querySelector('input');if(box?.checkVisibility()){event.preventDefault();box.focus()}}});
  dialog.showModal();title.focus();
  if(work)load(false);else{status.textContent=tr('Aucune mission sélectionnée.');aside.hidden=true;refresh.hidden=true;kiosk.dataset.view='detail';main.append(codeForm())}

  /** Read again on demand and say which verdicts changed since the last read. */
  async function load(again){
   status.textContent=tr('Lecture des enregistrements…');refresh.disabled=true;
   try{
    const report=await read('/api/v1/observer',{work});if(!dialog.isConnected)return;
    if(report?.schema_version!==1||report.work_id!==work||!Array.isArray(report.sheets)||!report.sheets.length)throw fail('observer-response-invalid');
    const before=new Map((state.report?.sheets||[]).map(s=>[keyOf(s),s.verdict]));
    state.changed=new Set(again?report.sheets.filter(s=>before.get(keyOf(s))!==s.verdict).map(keyOf):[]);
    state.report=report;state.stale=false;state.logs.clear();state.ai.clear();setPending(report.learning?.pending||0);
    if(!report.sheets.some(s=>keyOf(s)===state.selected))state.selected=keyOf(report.sheets[0]);
    renderList();select(state.selected,false);
    const blocked=report.sheets.slice(1).filter(s=>s.verdict!=='not_blocked').length;
    status.textContent=again?(state.changed.size?state.changed.size+' '+tr('sujet(s) ont changé depuis la dernière lecture.'):tr('Relu. Aucun verdict n’a changé.')):blocked?blocked+' '+tr('tâche(s) ou agent(s) à regarder.'):tr('Aucune tâche ni aucun agent à regarder.');
   }catch(error){if(dialog.isConnected)status.textContent=tr('Diagnostic indisponible : ')+problem(error)}
   finally{refresh.disabled=false}
  }
  const matches=s=>(!state.mechanism||s.mechanism?.id===state.mechanism)&&
   (!state.text||[s.id,s.title,pick(s.what),pick(s.mechanism?.title),...s.codes.map(c=>c.code)].join(' ').toLocaleLowerCase().includes(state.text));

  function renderList(){
   const search=node('input'),items=node('div',undefined,'observer-subjects');search.type='search';search.placeholder=tr('Tâche, agent ou code…');search.setAttribute('aria-label',tr('Chercher dans la mission'));search.value=state.text;
   const [mission,...others]=state.report.sheets;
   const entry=s=>{
    const li=node('li'),b=node('button',undefined,'observer-subject '+(TONES[s.verdict]||''));b.type='button';b.dataset.key=keyOf(s);b.dataset.subject=s.subject;b.dataset.verdict=s.verdict;
    b.append(node('span',s.title||s.id),node('small',tr(SUBJECTS[s.subject])+(s===mission?' · '+tr(VERDICTS[s.verdict]):' · '+s.id)+(state.changed.has(keyOf(s))?' · '+tr('changé'):'')));
    b.addEventListener('click',()=>select(keyOf(s),true));li.append(b);return li};
   /** Mission first, then one group per verdict, most urgent first. */
   function fill(){
    const top=node('ul');top.append(entry(mission));items.replaceChildren(top);
    if(state.mechanism){const chip=button('Retirer le filtre : ',()=>{state.mechanism='';fill()},'observer-chip');chip.append(pick(others.find(s=>s.mechanism?.id===state.mechanism)?.mechanism?.title));items.append(chip)}
    const shown=others.filter(matches);
    for(const verdict of ORDER){const group=shown.filter(s=>s.verdict===verdict);if(!group.length)continue;const head=node('h3',tr(VERDICTS[verdict]),TONES[verdict]),ul=node('ul');head.id='observer-group-'+verdict;head.append(node('b',String(group.length)));ul.setAttribute('aria-labelledby',head.id);ul.append(...group.map(entry));items.append(head,ul)}
    if(!shown.length&&others.length)items.append(node('p',tr('Aucun autre sujet ne correspond.'),'observer-empty'));
    mark();
   }
   search.addEventListener('input',()=>{state.text=search.value.trim().toLocaleLowerCase();fill()});
   items.addEventListener('keydown',event=>{const step={ArrowDown:1,ArrowUp:-1}[event.key];if(!step)return;const all=[...items.querySelectorAll('.observer-subject')],next=all[all.indexOf(document.activeElement)+step];if(next){event.preventDefault();next.focus()}});
   aside.replaceChildren(search,items,node('p',tr('Version lue : ')+state.report.build+' · '+(state.report.scenarios?state.report.scenarios.total+' '+tr('scénarios Swarm-Lite connus'):tr('Aucun scénario Swarm-Lite importé')),'observer-meta'));fill();
  }
  function mark(){for(const b of aside.querySelectorAll('.observer-subject')){if(b.dataset.key===state.selected)b.setAttribute('aria-current','true');else b.removeAttribute('aria-current')}}
  function select(key,focus){
   state.selected=key;mark();const s=state.logs.get(key)||state.report.sheets.find(x=>keyOf(x)===key);
   main.replaceChildren(...detail(s));kiosk.dataset.view=focus?'detail':'list';main.scrollTop=0;if(focus)main.querySelector('h3').focus();
  }

  /** The four answers first, then what helps, then the proof. */
  function detail(s){
   const parts=[],head=node('header'),name=node('h3',s.title||s.id),back=button('Retour à la liste',()=>{kiosk.dataset.view='list';aside.querySelector('[aria-current]')?.focus()},'observer-back');name.tabIndex=-1;
   head.append(back,node('p',tr(SUBJECTS[s.subject])+' · '+s.id,'observer-meta'),name,badge(s.verdict),node('p',tr('Verdict établi d’après : ')+tr(BASES[s.basis]||s.basis),'observer-meta'));parts.push(head,node('p',engine(pick(s.what)),'observer-what '+(TONES[s.verdict]||'tone-attention')));
   if(s.subject==='mission')parts.push(overview());
   parts.push(flow(s));
   const answers=node('dl',undefined,'observer-answers');
   for(const [label,value]of [['Qui agit',engine(pick(s.actor))],['Étape suivante',engine(pick(s.next_step))],['Pour avancer',s.verdict==='not_blocked'?'':pick(s.mechanism?.unblock)],['Rôle du mécanisme',pick(s.mechanism?.role)]])if(value){const box=node('div');box.append(node('dt',tr(label)),node('dd',value));answers.append(box)}
   parts.push(answers);
   if(s.lessons?.length){const box=node('section',undefined,'observer-lessons');box.append(node('h4',tr('Ce que l’équipe a appris')));for(const l of s.lessons){const p=node('p',l.text);p.dataset.source=l.id;p.append(node('small',l.id+' · '+tr(l.same_code?'même code de refus':'même mécanisme')+' · '+tr('observé avec ')+l.build));box.append(p)}parts.push(box)}
   for(const limit of s.limits)parts.push(node('p',pick(limit),'observer-meta'));
   const actions=node('div',undefined,'observer-actions'),talk=dialogue(s);
   actions.append(button('Demander à l’IA',()=>{talk.scrollIntoView({block:'start'});talk.querySelector('textarea')?.focus({preventScroll:true})},'primary'));
   if(s.subject==='agent'&&!s.logs)actions.append(button('Analyser le journal de cet agent',event=>analyseLog(event.currentTarget,s)));
   actions.append(button('Copier le dossier d’analyse',event=>copy(event.currentTarget,s,actions)));parts.push(actions);
   const proof=node('details',undefined,'observer-proof');proof.append(node('summary',tr('Voir les faits et les codes')+' ('+(s.facts.length+s.codes.length)+')'));proof.open=Boolean(s.logs);
   const sourced=(item,id)=>{item.dataset.source=id;return item};
   for(const part of [list('Faits',s.facts.map(f=>sourced(node('li',f.id+' · '+pick(f.name)+' : '+engine(f.value)+' ['+f.source+']'),f.id))),list('Codes de refus',s.codes.map(codeItem)),
    s.logs&&list('Extraits du journal',s.logs.excerpts.map(l=>node('li',l.at+' · '+l.kind+' · '+l.message))),
    list('Scénarios Swarm-Lite',s.scenarios.map(x=>sourced(node('li',x.id+' · '+(english()?x.title.en||x.title.fr:x.title.fr)+' — '+tr(x.relation==='same_control'?'même contrôle':'même thème, lien non établi')),x.id)))])if(part)proof.append(part);
   parts.push(proof,SwarmObserverLearning.feedback({work,sheet:s,status}),talk);if(s.subject==='mission')parts.push(codeForm());
   return parts.filter(Boolean);
  }
  /** Whole mission at a glance: verdict bar, then the mechanisms that stop work. */
  function overview(){
   const others=state.report.sheets.slice(1),box=node('section',undefined,'observer-overview'),legend=node('ul',undefined,'observer-legend');if(!others.length)return null;
   const bar=node('div',undefined,'observer-bar');bar.setAttribute('aria-hidden','true');
   for(const v of ORDER){const n=others.filter(s=>s.verdict===v).length;if(n){const part=node('span',undefined,TONES[v]);part.style.flexGrow=n;bar.append(part);const li=node('li',tr(VERDICTS[v]),TONES[v]);li.prepend(node('b',String(n)));legend.append(li)}}
   box.append(bar,legend);
   const stops=new Map();for(const s of others.filter(s=>s.verdict!=='not_blocked'&&s.mechanism)){const e=stops.get(s.mechanism.id)||{title:s.mechanism.title,count:0};e.count++;stops.set(s.mechanism.id,e)}
   if(stops.size){const chips=node('div',undefined,'observer-chips');box.append(node('h4',tr('Mécanismes en cause')));
    for(const [id,e]of [...stops].sort((a,b)=>b[1].count-a[1].count)){const chip=node('button',pick(e.title),'observer-chip');chip.type='button';chip.append(node('b',String(e.count)));chip.addEventListener('click',()=>{state.mechanism=id;kiosk.dataset.view='list';renderList();aside.querySelectorAll('.observer-subject')[1]?.focus()});chips.append(chip)}box.append(chips)}
   return box;
  }
  /** Any refusal code, seen elsewhere in Swarm or in a terminal. */
  function codeForm(){
   const form=node('form',undefined,'observer-form'),input=node('input'),answer=node('ul'),submit=node('button',tr('Expliquer'));input.name='code';input.autocomplete='off';input.spellcheck=false;input.required=true;submit.type='submit';
   const row=node('div',undefined,'observer-actions');row.append(submit);form.append(field('Expliquer un code de refus vu ailleurs',input),row,answer);
   form.addEventListener('submit',async event=>{event.preventDefault();answer.replaceChildren();try{answer.append(codeItem(await read('/api/v1/observer',{code:input.value.trim()})))}catch(error){answer.append(node('li',tr('Code illisible : ')+problem(error)))}});return form;
  }
  /** Same sheet, with the log. The server requires the log right for this path. */
  async function analyseLog(control,s){
   control.disabled=true;status.textContent=tr('Lecture du journal…');
   try{const v=await read('/api/v1/logs/observer',{work,kind:s.subject,subject:s.id});if(v?.sheet?.id!==s.id)throw fail('observer-response-invalid');if(!dialog.isConnected)return;
    state.logs.set(keyOf(s),v.sheet);if(state.selected===keyOf(s))select(keyOf(s),true);status.textContent=tr('Journal analysé.')}
   catch(error){control.disabled=false;status.textContent=tr('Journal non analysé : ')+problem(error)}
  }
  /** Clipboard access may be refused: the text is then shown for a manual copy. */
  async function copy(control,s,actions){
   control.disabled=true;
   try{const v=await read(s.logs?'/api/v1/logs/observer':'/api/v1/observer',{work,kind:s.subject,subject:s.id,lang:english()?'en':'fr'});
    try{await navigator.clipboard.writeText(v.dossier);status.textContent=tr('Dossier copié. Relisez-le avant de le transmettre.')}
    catch{let area=actions.querySelector('textarea');if(!area){area=node('textarea');area.readOnly=true;area.rows=12;area.setAttribute('aria-label',tr('Dossier d’analyse'));actions.append(area)}area.value=v.dossier;area.focus();area.select();status.textContent=tr('Copie automatique refusée par le navigateur : copiez le texte sélectionné.')}
   }catch(error){status.textContent=tr('Dossier indisponible : ')+problem(error)}
   finally{control.disabled=false}
  }

  /** Questions a reader usually asks about this kind of sheet. */
  function suggestions(s){
   const all=['Explique-moi simplement','Est-ce normal ou un défaut ?','Comment débloquer ?'];
   if(s.logs)all.push('Que montre le journal ?');if(['probable_defect','not_established'].includes(s.verdict))all.push('Que faut-il vérifier dans le code ?');if(s.scenarios.length)all.push('Quel scénario ressemble à ce cas ?');return all;
  }
  /** Optional AI. The thread belongs to one sheet and lasts for this opening;
   * each question is sent alone, without the previous ones. */
  function dialogue(s){
   const path=(s.logs?'/api/v1/logs/observer':'/api/v1/observer')+'/advice',box=node('section',undefined,'observer-dialogue'),form=node('form',undefined,'observer-composer'),chips=node('div',undefined,'observer-chips'),question=node('textarea'),ask=node('button',tr('Poser la question'),'primary');
   const key=keyOf(s);if(!state.threads.has(key)){const t=node('div',undefined,'observer-thread');t.setAttribute('role','log');t.setAttribute('aria-label',tr('Échanges avec l’IA'));state.threads.set(key,t)}const thread=state.threads.get(key);
   box.append(node('h4',tr('Demander à l’IA')),thread,form);ask.type='submit';question.rows=2;question.maxLength=500;question.placeholder=tr('Votre question sur ce sujet…');question.setAttribute('aria-label',tr('Votre question'));form.append(node('p',tr('Recherche d’une IA disponible…'),'observer-meta'));
   (state.ai.get(path)||state.ai.set(path,read(path,{})).get(path)).then(ready=>{
    if(!ready.available){form.replaceChildren(node('p',problem({code:ready.reason})+' '+tr('La fiche ci-dessus reste complète sans IA.'),'notice info'));return}
    const provider=node('select'),direct=node('input'),options=node('div',undefined,'observer-options'),consent=node('label');for(const p of ready.providers)provider.add(new Option(p.name+' · '+p.model,p.name));
    provider.setAttribute('aria-label',tr('Connexion IA'));direct.type='checkbox';direct.checked=state.direct;direct.addEventListener('change',()=>{state.direct=direct.checked});consent.append(direct,tr('Envoyer directement, sans me montrer le contenu avant'));
    if(ready.dedicated)options.append(node('span',tr('Modèle réservé au kiosque : ')+ready.providers[0].model));else options.append(provider);options.append(consent);
    for(const text of suggestions(s))chips.append(button(text,()=>{question.value=tr(text);prepare()},'observer-chip'));
    const row=node('div',undefined,'observer-actions');row.append(ask);form.replaceChildren(chips,question,options,row);
    form.addEventListener('submit',event=>{event.preventDefault();prepare()});
    question.addEventListener('keydown',event=>{if(event.key==='Enter'&&(event.ctrlKey||event.metaKey)){event.preventDefault();prepare()}});
    const busy=on=>{for(const e of form.querySelectorAll('button,textarea,select'))e.disabled=on};
    /** Build the request, show it, and send only on the second gesture. */
    async function prepare(){
     const asked=question.value.trim(),base={schema_version:1,work,kind:s.subject,subject:s.id,language:english()?'en':'fr',question:asked,provider:provider.value};busy(true);status.textContent=tr('Préparation de la question…');
     thread.querySelector('[data-draft]')?.remove();
     try{
      const shown=await read(path,{},{...base,event_id:crypto.randomUUID(),model:'',prompt_sha256:''}),turn=node('div',undefined,'observer-turn');
      turn.append(node('p',asked||tr('Pourquoi ça bloque, est-ce normal, et comment avancer ?'),'observer-question'));
      const content=node('details');content.append(node('summary',tr('Contenu exact envoyé à l’IA')),node('pre',shown.prompt));turn.append(content);
      const cost=shown.model+' · '+tr('coût réservé estimé : ')+(shown.reserved_estimate_micro_usd/1e6)+' USD';
      const go=()=>submit(turn,{...base,event_id:crypto.randomUUID(),model:shown.model,prompt_sha256:shown.prompt_sha256},asked);
      thread.append(turn);question.value='';
      if(state.direct){status.textContent='';await go()}
      else{turn.dataset.draft='';content.open=true;const actions=node('div',undefined,'observer-actions'),send=button('Envoyer à l’IA',()=>{actions.remove();content.open=false;delete turn.dataset.draft;go()},'primary');
       actions.append(send,button('Annuler',()=>{turn.remove();question.value=asked;question.focus()}),node('small',cost));turn.append(actions);send.focus();status.textContent=tr('Relisez le contenu, puis envoyez.')}
      turn.scrollIntoView({block:'nearest'});
     }catch(error){status.textContent=tr('Question non préparée : ')+problem(error)}finally{busy(false)}
    }
    async function submit(turn,body,asked){
     busy(true);const wait=node('p',undefined,'observer-wait'),started=Date.now(),tick=()=>{wait.textContent=tr('L’IA répond… ')+Math.round((Date.now()-started)/1000)+' s'};tick();const timer=setInterval(tick,1000);turn.append(wait);
     try{const v=await read(path,{},body);if(v.ok)turn.append(answer(v,asked,Math.round((Date.now()-started)/1000)));else refusedAnswer(turn,{code:v.error},asked,true)}
     catch(error){refusedAnswer(turn,error,asked,!error.refused)}
     finally{clearInterval(timer);wait.remove();busy(false);turn.scrollIntoView({block:'nearest'})}
    }
    function refusedAnswer(turn,error,asked,sent){
     const box=node('div',undefined,'observer-answer');box.append(node('p',problem(error)+' '+tr(sent?'La fiche du moteur reste valable. Rien n’est renvoyé automatiquement.':'Rien n’a été envoyé.'),'notice attention'),button('Reprendre la question',()=>{const box=main.querySelector('.observer-composer textarea');if(box){box.value=asked;box.focus()}}));turn.append(box);status.textContent=tr('Pas de réponse utilisable.');
    }
    /** Accepted answer: each sentence leads to the fact that supports it. */
    function answer(v,asked,seconds){
     const box=node('div',undefined,'observer-answer'),{advice}=v,sentence=x=>{const li=node('li',x.text+' ');for(const id of x.sources){const chip=button(id,()=>reveal(id),'observer-source');chip.title=tr('Voir la source');li.append(chip)}return li};
     box.append(badge(advice.verdict));for(const part of [list('Explication',advice.explanation.map(sentence)),list('Pour avancer',advice.way_forward.map(sentence)),list('Ce qui manque',advice.missing.map(x=>node('li',x)))])if(part)box.append(part);
     box.append(node('p',tr('Texte écrit par l’IA, à relire. Le verdict vient du moteur.')+' '+v.model+' · '+seconds+' s','observer-meta'));
     const plain=[...advice.explanation,...advice.way_forward].map(x=>x.text).join('\n');
     box.append(SwarmObserverLearning.feedback({work,sheet:s,status,answer:{model:v.model,question:asked,text:[plain,...advice.missing].join('\n'),explanation:plain}}));
     status.textContent=tr('Réponse reçue.');return box;
    }
   }).catch(error=>{state.ai.delete(path);form.replaceChildren(node('p',tr('IA indisponible : ')+problem(error),'notice info'))});
   return box;
  }
  /** Open the proof and point at the cited fact, code, lesson or scenario. */
  function reveal(id){
   const target=[...main.querySelectorAll('[data-source]')].find(e=>e.dataset.source===id);
   if(!target){status.textContent=tr('Scénario cité, non affiché sur cette fiche : ')+id;return}
   const fold=target.closest('details');if(fold)fold.open=true;for(const e of main.querySelectorAll('.observer-cited'))e.classList.remove('observer-cited');target.classList.add('observer-cited');target.tabIndex=-1;target.focus();target.scrollIntoView({block:'center'});
  }
 }
 /** Add the entry next to the reading controls, available from every page. */
 function mount({selectedWork}){const entry=button('Pourquoi ça bloque ?',()=>open(selectedWork()));entry.id='observer-open';document.getElementById('mission-read-mode').after(entry);return entry}
 globalThis.SwarmObserver=Object.freeze({mount});
})();
