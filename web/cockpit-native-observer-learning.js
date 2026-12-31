'use strict';
/** Supervised learning of the observer: a reader rates, an administrator
 * decides, and only accepted lessons are used. The server checks both rights;
 * hiding a control here protects nothing. */
(()=>{
 const {tr,pick,node,button,field,badge,problem,read,english}=SwarmObserverKit;
 const STATES={pending:'À traiter',accepted:'En service',refused:'Refusée',withdrawn:'Retirée'};

 /** Rating row for a sheet, or for one AI answer when `answer` is given.
  * "Useful" is recorded at once; "Wrong" asks what was wrong and, if the reader
  * knows it, the right explanation. */
 function feedback({work,sheet,answer,status}){
  const box=node('div',undefined,'observer-feedback'),row=node('div',undefined,'observer-actions'),useful=button('Utile',()=>send('useful','','')),wrong=button('Inexact ou incomplet',()=>form('wrong',''));
  row.append(node('span',tr(answer?'Cette réponse vous aide ?':'Cette fiche vous aide ?')),useful,wrong);box.append(row);
  async function send(rating,comment,lesson){
   for(const b of box.querySelectorAll('button'))b.disabled=true;
   try{
    const v=await read((sheet.logs?'/api/v1/logs/observer':'/api/v1/observer')+'/feedback',{},{schema_version:1,event_id:crypto.randomUUID(),work,kind:sheet.subject,subject:sheet.id,language:english()?'en':'fr',rating,
     model:answer?.model||null,question:answer?.question||'',answer:answer?.text||'',comment,lesson});
    const thanks=node('div',undefined,'observer-actions');thanks.append(node('span',tr(lesson?'Leçon proposée. Un administrateur doit l’accepter avant qu’elle serve.':'Avis enregistré.')+' ('+v.id+')'));
    if(rating==='useful'&&!lesson&&answer)thanks.append(button('En faire une leçon',()=>{form('useful',answer.explanation)}));
    box.replaceChildren(thanks);status.textContent=tr('Avis enregistré.');
   }catch(error){for(const b of box.querySelectorAll('button'))b.disabled=false;status.textContent=tr('Avis non enregistré : ')+problem(error)}
  }
  function form(rating,proposal){
   const f=node('form',undefined,'observer-form'),comment=node('textarea'),lesson=node('textarea'),actions=node('div',undefined,'observer-actions'),ok=node('button',tr('Envoyer l’avis'),'primary');ok.type='submit';
   comment.rows=2;lesson.rows=4;comment.maxLength=lesson.maxLength=1500;lesson.value=proposal.slice(0,1500);
   if(rating==='wrong')f.append(field('Qu’est-ce qui ne va pas ?',comment));
   f.append(field(rating==='wrong'?'La bonne explication, si vous la connaissez':'La leçon à retenir',lesson,'N’écrivez ni secret ni donnée personnelle : la leçon servira aux autres missions et à l’IA.'));
   actions.append(ok,button('Annuler',()=>box.replaceWith(feedback({work,sheet,answer,status}))));f.append(actions);
   f.addEventListener('submit',event=>{event.preventDefault();if(!comment.value.trim()&&!lesson.value.trim()){status.textContent=tr('Écrivez au moins un des deux textes.');return}send(rating,comment.value,lesson.value)});
   box.replaceChildren(f);f.querySelector('textarea').focus();
  }
  return box;
 }

 /** Administrator tab. Every action names the revision it was prepared on; a
  * conflict reads the list again and leaves the decision to the reader.
  * `changed` runs after each saved action: sheets read before are then old. */
 function admin(host,status,counted,changed){
  let view,filter='pending';
  const mechanism=id=>id==='none'?tr('Mécanisme non établi'):pick(view.mechanisms[id])||id;
  const outdated=f=>view.insights.outdated.includes(f.id);
  const waiting=f=>f.status==='pending'&&(f.lesson||f.rating==='wrong');
  const FILTERS={pending:['À traiter',waiting],accepted:['En service',f=>f.status==='accepted'&&!outdated(f)],outdated:['À revoir',outdated],all:['Tout l’historique',()=>true]};
  async function load(){
   status.textContent=tr('Lecture des leçons…');
   try{view=await read('/api/v1/observer/knowledge',{});if(host.isConnected){render();status.textContent=''}}
   catch(error){host.replaceChildren(node('p',error.status===403?tr('Onglet réservé aux administrateurs. Vos avis leur parviennent.'):tr('Leçons indisponibles : ')+problem(error),'notice info'));status.textContent=''}
  }
  async function change(body,done){
   status.textContent=tr('Enregistrement…');
   try{view=await read('/api/v1/observer/knowledge',{},{schema_version:1,expected_revision:view.knowledge.revision,...body});changed();render();status.textContent=tr(done)}
   catch(error){if(error.code==='observer-knowledge-revision-conflict')await load();status.textContent=tr('Non enregistré : ')+problem(error)}
  }
  function render(){
   const {knowledge,insights}=view;counted(insights.pending);
   const rated=Object.values(insights.by_model).reduce((a,x)=>[a[0]+x.useful,a[1]+x.useful+x.wrong],[0,0]);
   const tiles=node('ul',undefined,'observer-tiles');
   for(const [value,label]of [[insights.pending,'avis à traiter'],[insights.accepted-insights.outdated.length,'leçons en service'],[insights.outdated.length,'leçons à revoir'],[rated[1]?rated[0]+' / '+rated[1]:'—','avis « utile »']]){const li=node('li');li.append(node('strong',String(value)),node('span',tr(label)));tiles.append(li)}
   host.replaceChildren(node('p',tr('Un lecteur propose, vous décidez. Seules les leçons acceptées s’affichent sur les fiches et sont données à l’IA. Elles ne changent jamais un verdict.'),'observer-lead'),tiles,queue(),modelForm(),figures());
  }
  /** The kiosk model is independent of the roles used by missions. */
  function modelForm(){
   const saved=view.knowledge.model,f=node('form',undefined,'observer-form observer-card'),select=node('select'),model=node('input'),ok=node('button',tr('Enregistrer le modèle'),'primary'),actions=node('div',undefined,'observer-actions');ok.type='submit';
   select.add(new Option(tr('Aucune : le lecteur choisit à chaque question'),''));
   for(const c of view.connections)select.add(new Option(c.name+' · '+c.model,c.name));
   if(saved&&!view.connections.some(c=>c.name===saved.connection))select.add(new Option(saved.connection+' · '+tr('indisponible'),saved.connection));
   select.value=saved?.connection||'';model.value=saved?.model||'';model.maxLength=200;model.autocomplete='off';model.spellcheck=false;
   const sync=()=>{const c=view.connections.find(x=>x.name===select.value);model.disabled=!select.value;model.placeholder=c?.model||''};select.addEventListener('change',()=>{model.value='';sync()});sync();actions.append(ok);
   f.append(node('h3',tr('Modèle réservé au kiosque')),node('p',tr('Indépendant des IA choisies pour les missions. Il répond seul aux questions du kiosque, sans remplacement automatique s’il tombe en panne.')),
    field('Connexion IA',select),field('Autre modèle sur cette connexion (facultatif)',model),actions);
   if(!view.connections.length)f.append(node('p',tr('Aucune connexion IA utilisable. Vérifiez « IA et connexions ».'),'notice info'));
   f.addEventListener('submit',event=>{event.preventDefault();change({action:'set_model',model:select.value?{connection:select.value,model:model.value.trim()||null}:null},select.value?'Modèle du kiosque enregistré.':'Le lecteur choisit de nouveau la connexion.')});
   return f;
  }
  function queue(){
   const box=node('section'),bar=node('div',undefined,'observer-chips'),list=node('div',undefined,'observer-cards');bar.setAttribute('role','group');bar.setAttribute('aria-label',tr('Filtrer les avis'));
   for(const [id,[label,keep]]of Object.entries(FILTERS)){const b=button(label,()=>{filter=id;box.replaceWith(queue());host.querySelector('.observer-chips [aria-pressed=true]').focus()},'observer-chip');b.append(node('b',String(view.knowledge.feedback.filter(keep).length)));b.setAttribute('aria-pressed',String(id===filter));bar.append(b)}
   const shown=view.knowledge.feedback.filter(FILTERS[filter][1]).reverse();
   for(const f of shown)list.append(card(f));
   if(!shown.length)list.append(node('p',tr('Rien dans cette liste.'),'observer-empty'));
   box.append(node('h3',tr('Avis et leçons')),bar,list);return box;
  }
  function card(f){
   const box=node('article',undefined,'observer-card'),head=node('header'),lesson=node('textarea'),reason=node('input'),actions=node('div',undefined,'observer-actions');box.dataset.lesson=f.id;
   head.append(node('strong',f.id+' · '+mechanism(f.situation.mechanism||'none')),badge(f.situation.verdict),node('span',tr(outdated(f)?'À revoir':STATES[f.status]),'observer-state'));box.append(head);
   box.append(node('p',tr(f.rating==='useful'?'Jugé utile':'Jugé inexact')+' · '+(f.model||tr('fiche du moteur'))+' · '+f.by+' · '+new Date(f.at).toLocaleString(english()?'en':'fr'),'observer-meta'));
   if(f.situation.codes.length)box.append(node('p',f.situation.codes.join(' · '),'observer-codes'));
   if(f.comment)box.append(node('blockquote',f.comment));
   if(f.question||f.answer){const d=node('details');d.append(node('summary',tr('Question et réponse jugées')),node('p',f.question||tr('Question par défaut')),node('p',f.answer));box.append(d)}
   if(outdated(f))box.append(node('p',tr('Les codes de cette leçon n’existent plus dans cette version : elle n’est plus utilisée. Retirez-la, ou proposez-en une nouvelle depuis une fiche actuelle.'),'notice attention'));
   if(f.reason)box.append(node('p',tr('Décision : ')+f.reason+' · '+f.decided_by,'observer-meta'));
   if(!['pending','accepted'].includes(f.status)){if(f.lesson)box.append(node('p',f.lesson));return box}
   lesson.rows=3;lesson.maxLength=1500;lesson.value=f.lesson;reason.maxLength=1500;
   const decide=(state,done)=>()=>{if(!reason.value.trim()){status.textContent=tr('Indiquez le motif de la décision.');reason.focus();return}change({action:'decide',id:f.id,status:state,lesson:lesson.value,reason:reason.value},done)};
   actions.append(button(f.status==='pending'?'Accepter la leçon':'Enregistrer la correction',decide('accepted','Leçon en service.'),'primary'),
    f.status==='pending'?button('Refuser',decide('refused','Avis refusé, conservé dans l’historique.')):button('Retirer du service',decide('withdrawn','Leçon retirée, conservée dans l’historique.')));
   box.append(field('Leçon',lesson),field('Motif de la décision',reason),actions);return box;
  }
  /** Where the observer helps and where it does not: useful out of rated. */
  function figures(){
   const box=node('details',undefined,'observer-card');box.append(node('summary',tr('Où le kiosque aide, où il se trompe')));
   for(const [title,rows,name]of [['Par mécanisme',view.insights.by_mechanism,mechanism],['Par modèle',view.insights.by_model,id=>id==='engine'?tr('Fiche du moteur, sans IA'):id]]){
    const entries=Object.entries(rows).sort((a,b)=>b[1].wrong-a[1].wrong);box.append(node('h4',tr(title)));
    if(!entries.length){box.append(node('p',tr('Aucun avis pour l’instant.')));continue}
    const table=node('table'),head=node('tr'),body=node('tbody');for(const h of ['Nom','Utiles','Inexacts','Part utile'])head.append(node('th',tr(h)));const thead=node('thead');thead.append(head);
    for(const [id,x]of entries){const row=node('tr'),total=x.useful+x.wrong,bar=node('meter'),cell=node('td');bar.max=total;bar.value=x.useful;bar.setAttribute('aria-label',name(id));cell.append(bar);row.append(node('td',name(id)),node('td',String(x.useful)),node('td',String(x.wrong)),cell);body.append(row)}
    table.append(thead,body);box.append(table)}
   return box;
  }
  return {load};
 }
 globalThis.SwarmObserverLearning=Object.freeze({feedback,admin});
})();
