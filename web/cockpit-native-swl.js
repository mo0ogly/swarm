'use strict';
/** Administration: the SWL_ catalogue, scenarios carried over from Swarm-Lite.
 * Read only. It shows what this binary declares; it activates nothing, runs no
 * recipe, and never presents a declaration as a passed test. The server checks
 * the right to read the settings; hiding a control here protects nothing. */
(()=>{
 const {tr,pick,node,button,problem,read,fail}=SwarmObserverKit;
 const STAGES={candidate:'Candidat',attached:'Rattaché',replayed:'Rejoué avec un modèle'};
 const KINDS={mandatory:'Obligatoire, toujours actif',optional:'Optionnel',undecided:'Non décidé'};
 const FILTERS={attached:'Rattachés',candidate:'Candidats',replayed:'Rejoués avec un modèle',all:'Tous'};

 /** Refuse a reply this page cannot read in full, rather than show a part of it. */
 function validate(value){
  const known=(table,key)=>Object.prototype.hasOwnProperty.call(table,key),ids=new Set();
  if(value?.schema_version!==1||!/^[0-9a-f]{64}$/.test(value.catalogue_sha256)||!Array.isArray(value.modules)||!value.modules.length)throw fail('swl-view-response-invalid');
  for(const m of value.modules){
   if(typeof m?.id!=='string'||ids.has(m.id)||!known(STAGES,m.stage)||!known(KINDS,m.kind)||!m.title?.fr||!m.origin?.case||!known(LITE,m.lite?.state)||!known(SWARM,m.swarm?.state)||!Array.isArray(m.limits))throw fail('swl-view-response-invalid');
   ids.add(m.id);
  }
  return value;
 }
 const LITE={
  measured:m=>pick(m.lite.result)+(m.lite.report?' ('+m.lite.report+')':''),
  running:()=>tr('Campagne non finie : aucun résultat à citer.'),
  listed:()=>tr('Déclaré. Les résultats éventuels se lisent dans Swarm-Lite.')};
 const SWARM={
  none:()=>tr('Aucune preuve.'),
  tested:()=>tr('Recette sans modèle. L’effet sur un modèle n’est pas mesuré.'),
  replayed:m=>tr('Rejoué avec un modèle. Reçu : ')+(m.swarm.receipt||'')};
 /** The candidate stage makes a mandatory control a requirement for later attachment. */
 const planned=m=>m.kind==='mandatory'&&m.stage==='candidate';
 /** Report the declared setting without suggesting a candidate is active. */
 function setting(m){
  if(m.setting)return m.setting;
  if(m.kind==='optional')return tr('Pas encore construit.');
  if(m.kind==='mandatory'&&!planned(m))return tr('Aucun : ce contrôle ne se désactive pas.');
  return tr('Aucun');
 }

 /** One module, closed: its name and stage. Opened: control, evidence, limits. */
 function card(m){
  const box=node('details',undefined,'swl-card'),summary=node('summary'),facts=node('dl');box.dataset.module=m.id;
  const stage=node('span',tr(STAGES[m.stage]),'observer-badge '+(m.stage==='candidate'?'swl-candidate':'tone-info'));
  summary.append(node('span',pick(m.title),'swl-title'),stage,node('code',m.id));
  const fact=(name,value,code)=>{const dd=node('dd');for(const text of [value].flat())dd.append(node(code?'code':'p',text));facts.append(node('dt',tr(name)),dd)};
  fact('Type',planned(m)?tr('Contrôle obligatoire prévu'):tr(KINDS[m.kind]));
  fact('Cas d’origine dans Swarm-Lite',m.origin.case+(m.origin.anomaly?' · '+m.origin.anomaly:''));
  fact('État dans Swarm-Lite',LITE[m.lite.state](m));
  fact('Preuve dans Swarm',SWARM[m.swarm.state](m));
  if(m.control){fact('Contrôle dans le code',m.control.source,true);if(m.control.refusals.length)fact('Codes de refus',m.control.refusals,true)}else fact('Contrôle dans le code',tr('Aucun contrôle rattaché.'));
  fact('Réglage',setting(m));
  if(m.recipe)fact('Recette',m.recipe,true);else fact('Recette',tr('Aucune'));
  if(m.limits.length)fact('Limites',m.limits.map(pick));
  fact('Révision',String(m.revision));
  box.append(summary,facts);return box;
 }

 /** Add the closed section to `host`. The catalogue is read at the first
  * opening only: it is fixed for a given binary. A failure stays visible with
  * its code and a button; nothing is retried alone. */
 function mount(host){
  const section=node('details',undefined,'memory-search swl-catalogue'),status=node('p',undefined,'swl-status'),body=node('div',undefined,'swl-body');section.id='swl-catalogue';status.setAttribute('role','status');
  section.append(node('summary',tr('Catalogue des scénarios (SWL)')),status,body);host.append(section);
  let pending=false,view=null;
  async function load(){
   if(pending||view)return;pending=true;body.replaceChildren();status.textContent=tr('Lecture du catalogue…');
   try{view=validate(await read('/api/v1/swl-catalogue',{}));status.textContent='';render()}
   catch(error){
    view=null;status.textContent='';
    // Only the policy refusal is about rights: a lost session is an outage here.
    const denied=error.code==='authority-policy-denied';
    body.replaceChildren(node('p',denied?tr('Lecture réservée aux personnes qui peuvent consulter les réglages du moteur.'):tr('Catalogue indisponible : ')+problem(error),denied?'notice info':'notice alert'));
    if(!denied){const again=button('Réessayer',()=>{status.tabIndex=-1;status.focus();load()});body.append(again)}
   }finally{pending=false}
  }
  function render(){
   const count=stage=>view.modules.filter(m=>m.stage===stage).length,all=view.modules.length;
   let filter=count('attached')?'attached':'all';
   const tiles=node('ul',undefined,'swl-tiles');
   for(const [value,label]of [[all,'scénarios déclarés'],[count('attached'),'rattachés à un contrôle'],[count('replayed'),'rejoués avec un modèle']]){const li=node('li');li.append(node('strong',String(value)),node('span',tr(label)));tiles.append(li)}
   const search=node('input'),label=node('label',undefined,'swl-search'),bar=node('div',undefined,'swl-filters'),list=node('div',undefined,'swl-list');
   search.type='search';search.autocomplete='off';search.spellcheck=false;label.append(node('span',tr('Rechercher un scénario, un cas ou un code de refus')),search);
   bar.setAttribute('role','group');bar.setAttribute('aria-label',tr('Filtrer les scénarios'));
   for(const [id,name]of Object.entries(FILTERS)){const b=button(name,()=>{filter=id;show()});b.dataset.filter=id;b.append(' ',node('b',String(id==='all'?all:count(id))));bar.append(b)}
   const plain=text=>text.normalize('NFD').replace(/\p{M}/gu,'').toLowerCase();
   const words=new Map(view.modules.map(m=>[m,plain([m.id,m.title.fr,m.title.en,m.origin.case,m.origin.anomaly||'',...(m.control?.refusals||[])].join(' '))]));
   function show(){
    for(const b of bar.children)b.setAttribute('aria-pressed',String(b.dataset.filter===filter));
    const asked=plain(search.value.trim()),found=view.modules.filter(m=>(filter==='all'||m.stage===filter)&&words.get(m).includes(asked));
    list.replaceChildren(...found.map(card));
    if(!found.length)list.append(node('p',tr('Aucun scénario ne correspond. Changez le filtre ou la recherche.')));
    status.textContent=found.length+' / '+all+' '+tr('scénarios affichés');
   }
   search.addEventListener('input',show);
   body.replaceChildren(node('p',tr('Scénarios de Swarm-Lite suivis dans Swarm, tels que ce programme les déclare. Cette page n’active rien et ne lance aucun test.')),
    node('p',tr('« Rattaché » veut dire qu’un contrôle de Swarm et une recette de test y répondent. Une mesure faite dans Swarm-Lite ne prouve rien pour Swarm.')),
    tiles,label,bar,list,node('p',tr('Empreinte du catalogue : ')+view.catalogue_sha256,'swl-digest'));
   show();
  }
  section.addEventListener('toggle',()=>{if(section.open)load()});
 }
 globalThis.SwarmSwlCatalogue=Object.freeze({mount});
})();
