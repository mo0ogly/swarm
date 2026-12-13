/** Local task editor assistance. The editor owns its inputs and persistence.
 * No mission data crosses into the preparation or a provider. */
import {createFieldProposalSession,fieldProposalMessage} from './field-proposals.js';

const schema=[
 {name:'title',labels:{fr:'Titre',en:'Title'}},
 {name:'deliverable',labels:{fr:'Livrable',en:'Deliverable'}}
].map(field=>({...field,kind:'description',choices:[],maxLength:null}));

/** Bind one disclosure to a live task editor. Only a user-confirmed preview
 * may fill empty descriptive inputs. Any edit or closure expires it. No save. */
export function mountTaskHelp({panel,form,fields,dependencies,work,t,blocked}){
 const el=(tag,text='')=>{const x=document.createElement(tag);x.textContent=text;return x;};
 const language=document.documentElement.lang==='fr'?'fr':'en';
 const prompt=el('textarea'),answer=el('textarea'),rows=el('div'),status=el('p');
 const review=el('button',t('Voir les suggestions')),apply=el('button',t('Insérer la sélection'));
 review.type=apply.type='button';review.id='task-help-review';apply.id='task-help-apply';
 status.setAttribute('role','status');status.id='task-help-status';
 prompt.readOnly=true;prompt.id='task-help-prompt';answer.id='task-help-answer';
 prompt.value=t('À partir de mon objectif, propose un titre et un livrable vérifiable sur une ligne chacun. Donne uniquement un JSON avec les clés title et deliverable. Omets toute valeur inconnue. Objectif à préciser.');
 const instruction=el('label',t('Consigne à copier et à compléter sans données sensibles'));
 instruction.htmlFor=prompt.id;instruction.append(prompt);
 const paste=el('label',t('Réponse JSON à examiner'));
 paste.htmlFor=answer.id;paste.append(answer);
 const link=el('a',t('Choisir le moteur IA dans Préparation (nouvel onglet)'));
 link.href='/prepare.html';link.target='_blank';link.rel='noopener noreferrer';
 const info=el('p',t('Utilisez une préparation dédiée. Vérifiez le moteur et les documents joints avant tout envoi. Revenez ici avec la réponse. Le graphe ne transmet rien.'));
 const sample=el('code',JSON.stringify({title:t('Vérifier la facture'),deliverable:t('Rapport de vérification')}));
 panel.append(info,link,instruction,paste,sample,review,rows,apply,status);
 let generation=0,preview=null,token=null,signature='',choices=[];
 /** Discard stale preview controls without changing the user’s pasted text. */
 function reset(){
  generation++;preview=null;token=null;choices=[];rows.replaceChildren();apply.disabled=true;
 }
 /** Bind the session to all editor inputs, even those excluded from proposals. */
 function state(){
  if(blocked())throw Object.assign(Error(),{code:'field-proposal-stale'});
  if(!panel.open||!form.isConnected||!Number.isSafeInteger(work.revision)||
     [fields.title,fields.deliverable].some(x=>x.readOnly||x.disabled))throw Error();
  const current=JSON.stringify([fields.id.value,fields.criteria.value,
   [...dependencies.selectedOptions].map(o=>o.value),answer.value]);
  if(signature!==current)throw Error();
  return {entity:work.id,revision:String(work.revision),generation,request:token,
   values:{title:fields.title.value,deliverable:fields.deliverable.value}};
 }
 /** Only expose fixed diagnostics. JSON parser errors can contain private text. */
 function refuse(error){
  reset();status.textContent=fieldProposalMessage(error?.code,language);
 }
 reset();
 const invalidate=event=>{
  if(choices.some(c=>c.input===event.target))return;
  if(preview){reset();status.textContent=fieldProposalMessage('field-proposal-stale',language);}
 };
 form.addEventListener('input',invalidate);form.addEventListener('change',invalidate);
 form.addEventListener('submit',invalidate);
 panel.addEventListener('toggle',()=>{if(!panel.open){reset();status.textContent='';}});
 review.addEventListener('click',event=>{
  if(!event.isTrusted)return;
  reset();
  try{
   const data=JSON.parse(answer.value);
   if(!data||typeof data!=='object'||Array.isArray(data))throw Error();
   const proposals=Object.entries(data).map(([field,value])=>{
    if(typeof value!=='string'||/[\r\n\0]/.test(value))throw Error();
    return {field,value};
   });
   // The validated shape is flat, one quoted key and one quoted value per
   // entry. JSON.parse alone silently collapses repeated keys, even escaped ones.
   if((answer.value.match(/"(?:[^"\\]|\\.)*"/g)??[]).length!==2*proposals.length)
    throw Object.assign(Error(),{code:'field-proposal-duplicate'});
   token=crypto.randomUUID();
   signature=JSON.stringify([fields.id.value,fields.criteria.value,
    [...dependencies.selectedOptions].map(o=>o.value),answer.value]);
   preview=createFieldProposalSession(schema,state()).preview({proposals,missing:[]},state());
   for(const row of preview.rows){
    const input=el('input');input.type='checkbox';input.disabled=!row.eligible;input.value=row.field;
    const label=el('label');label.append(input,el('span',row.labels[language]+' — '+row.proposed));
    if(!row.eligible)label.append(el('span',t('Valeur conservée')+' — '+row.initial));
    rows.append(label);choices.push({input,field:row.field});
    input.addEventListener('change',()=>{apply.disabled=!choices.some(c=>c.input.checked&&!c.input.disabled);});
   }
   status.textContent=choices.some(c=>!c.input.disabled)?t('Cochez les valeurs à insérer. Rien ne sera enregistré.'):t('Les champs proposés sont déjà remplis.');
  }catch(error){refuse(error);}
 });
 apply.addEventListener('click',event=>{
  if(!event.isTrusted||!preview)return;
  try{
   const result=preview.apply(choices.filter(c=>c.input.checked).map(c=>c.field),state());
   for(const name of result.changed)fields[name].value=result.values[name];
   reset();status.textContent=t('Sélection insérée dans le formulaire. Vérifiez-la avant de continuer.');
   fields[result.changed[0]].focus();
  }catch(error){refuse(error);}
 });
}
