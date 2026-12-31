'use strict';
/** Shared pieces of the observer screens: labels, safe text nodes, one bounded
 * read, and readable refusals. Recorded, agent and AI text is always inserted
 * as text, never as markup. */
(()=>{
 const tr=s=>globalThis.SwarmI18n?.t(s)??s,engine=s=>globalThis.SwarmI18n?.engine(s)??s;
 const english=()=>globalThis.SwarmI18n?.language==='en',pick=t=>english()?(t?.en||t?.fr||''):(t?.fr||'');
 /** Own class names: the shared `.info` or `.alert` would also paint a background. */
 const TONES={not_blocked:'tone-success',normal_wait:'tone-info',human_decision:'tone-attention',intended_protection:'tone-info',environment_or_setting:'tone-attention',probable_defect:'tone-alert',not_established:'tone-attention'};
 const VERDICTS={not_blocked:'Rien ne bloque',normal_wait:'Attente normale',human_decision:'Décision humaine attendue',intended_protection:'Protection voulue',environment_or_setting:'Environnement ou réglage',probable_defect:'Anomalie probable',not_established:'Non établi'};
 const SUBJECTS={mission:'Mission',task:'Tâche',agent:'Agent'};
 /** Codes a reader can act on; any other code is shown as it is. */
 const PROBLEMS={
  'observer-advice-budget-not-configured':'L’IA est désactivée. Un administrateur l’active en réglant le budget « conseil » dans l’Administration.',
  'observer-advice-connection-missing':'Aucune connexion IA utilisable. Vérifiez « IA et connexions ».',
  'observer-dedicated-connection-unavailable':'La connexion réservée au kiosque n’est plus active. Un administrateur peut en choisir une autre dans l’onglet Apprentissage.',
  'observer-advice-connection-not-dedicated':'Le modèle du kiosque vient de changer. Actualisez, puis reposez la question.',
  'observer-advice-request-changed':'Les faits ou le modèle ont changé depuis l’aperçu. Posez de nouveau la question.',
  'observer-advice-already-sent':'Cette question est déjà partie. Elle n’est pas renvoyée.',
  'observer-question-invalid':'Question trop longue ou caractères non acceptés.',
  'observer-request-exceeds-saved-limit':'Question trop volumineuse pour la limite enregistrée dans l’Administration.',
  'observer-answer-invalid':'L’IA n’a pas suivi le format demandé. Sa réponse est écartée.',
  'observer-answer-changes-verdict':'L’IA a voulu changer le verdict du moteur. Sa réponse est écartée.',
  'observer-answer-source-unknown':'L’IA a cité une source qui n’existe pas. Sa réponse est écartée.',
  'observer-answer-markup-refused':'L’IA a renvoyé un lien ou une balise. Sa réponse est écartée.',
  'observer-answer-size-invalid':'La réponse de l’IA est vide ou trop longue. Elle est écartée.',
  'observer-knowledge-revision-conflict':'Quelqu’un a modifié les leçons entre-temps. La liste vient d’être relue : reprenez votre décision.',
  'observer-decision-reason-required':'Indiquez le motif de la décision.',
  'observer-lesson-required':'Écrivez la leçon avant de l’accepter.',
  'preparation-provider-not-configured':'Cette connexion IA n’est plus active.',
  'preparation-provider-unavailable':'Cette connexion IA n’est plus active.',
  'admin-budget-exhausted':'Le budget « conseil » est épuisé. Un administrateur peut l’augmenter.',
  'observer-advice-disabled-by-deployment':'Les appels à l’IA sont coupés sur cette installation.',
  'blp-preparation-quarantined':'Ce travail est protégé : son contenu ne peut pas sortir vers une IA ou une leçon.',
  'work-reader-authentication-required':'Ce travail est réservé à des lecteurs autorisés. Son contenu ne peut pas sortir vers une IA ou une leçon.',
  'web-access-refused':'Votre compte n’a pas ce droit.'};
 function node(tag,text,cls){const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e}
 function button(label,action,cls){const b=node('button',tr(label),cls);b.type='button';b.addEventListener('click',action);return b}
 /** Label above its control; the control keeps its accessible name. */
 function field(name,input,hint){const label=node('label',undefined,'observer-field');label.append(node('span',tr(name)),input);if(hint)label.append(node('small',tr(hint)));return label}
 function badge(verdict){return node('span',tr(VERDICTS[verdict]||verdict),'observer-badge '+(TONES[verdict]||'tone-attention'))}
 function fail(code,cause){return Object.assign(Error(code,{cause}),{code})}
 /** Readable sentence followed by the code, which support can search for. */
 function problem(error){const code=error?.code||'observer-view-failed';return PROBLEMS[code]?tr(PROBLEMS[code])+' ('+code+')':code}
 /** One same-origin exchange, a POST when `body` is given. Only a safe code
  * reaches the reader. `refused` tells a refusal before any effect from an
  * unknown result; nothing is retried. */
 async function read(path,query,body){
  const options={credentials:'same-origin',headers:{Accept:'application/json'}};
  if(body){const session=await read('/api/v1/native-session',{});if(!/^[0-9a-f]{64}$/.test(session?.csrf_token))throw fail('web-native-session-invalid');
   Object.assign(options,{method:'POST',body:JSON.stringify(body)});Object.assign(options.headers,{'Content-Type':'application/json','X-Swarm-CSRF':session.csrf_token})}
  const search=new URLSearchParams(query).toString();let response,value;
  try{response=await fetch(path+(search?'?'+search:''),options);value=await response.json()}catch(cause){throw fail('web-native-response-unavailable',cause)}
  if(!response.ok){const raw=value?.failure?.code||value?.error,code=typeof raw==='string'&&/^[a-z][a-z0-9_.-]*$/.test(raw)?raw:'web-native-request-refused';throw Object.assign(fail(code),{refused:response.status<500,status:response.status})}
  return value;
 }
 globalThis.SwarmObserverKit=Object.freeze({tr,engine,english,pick,node,button,field,badge,fail,problem,read,TONES,VERDICTS,SUBJECTS});
})();
