'use strict';
/** Native Admin panel for `SWARM-APEX-HAMADA-R1` (post-relay superseded
 * planning refusals, controlled deputy read/handoff, `P1-08-Hamada-R4`
 * revocation orders/acknowledgements/conflicts, and A4 common-window metrics).
 *
 * Security & rendering invariants:
 * - No raw HTML injection: every string is rendered via `textContent`.
 * - Zero hidden clocks, windows, or defaults: every timestamp, fence, and
 *   window bound is supplied explicitly by the operator.
 * - `stale_ratio === null` renders explicitly as `Indéfini` (never `0%`).
 * - Unreceipted handovers are listed separately (never assigned `0 ms`).
 * - Errors preserve their safe code and retain prior rendered observations.
 */
(()=>{
 function safeCode(error,fallback){
  return typeof error?.code==='string'&&/^[a-z][a-z0-9_.-]*$/.test(error.code)?error.code:fallback;
 }

 function parsePositiveInt(raw,field){
  if(typeof raw!=='string'||!/^[1-9][0-9]*$/.test(raw.trim())){
   const e=new Error(field);e.code='late-decision-input-invalid';throw e;
  }
  const n=Number(raw.trim());
  if(!Number.isSafeInteger(n)||n<=0){
   const e=new Error(field);e.code='late-decision-input-invalid';throw e;
  }
  return n;
 }

 /** Mount the late-decision, revocation, and relay Admin card inside `host`. */
 function mount(host,transport,{translate:tr=x=>x}={}){
  const el=(tag,text,cls,literal=false)=>{
   const node=document.createElement(tag);
   if(text!==undefined)node.textContent=literal?text:tr(text);
   if(cls)node.className=cls;
   return node;
  };
  const field=(labelText,name,placeholder='',type='text')=>{
   const label=el('label',labelText);
   const input=document.createElement('input');
   input.type=type;
   input.name=name;
   if(placeholder)input.placeholder=placeholder;
   label.append(input);
   return {label,input};
  };
  const addPair=(dl,labelText,value,literal=true)=>{
   dl.append(el('dt',labelText),el('dd',String(value),undefined,literal));
  };

  const card=el('article',undefined,'engine-settings-admin');
  card.dataset.lateDecisionAdmin='';
  const heading=el('h3','Décisions tardives, révocation et relais');
  const intro=el('p','Les refus tardifs natifs appliquent la barrière de bail du planificateur (sans signature cryptographique) ; les révocations signées et les métriques s’appuient sur le magasin de relais local hybride obligatoire (Ed25519 + ML-DSA-65). Aucune clôture n’est appliquée depuis cet écran.');

  // 1. Superseded native planning refusals (metadata only).
  const listSection=el('section');
  listSection.append(el('h4','Refus post-relais natifs (métadonnées uniquement)'));
  const listForm=el('form');
  listForm.dataset.ldListForm='';
  const listWork=field('Mission (optionnel)','work','work-1');
  const listBtn=el('button','Charger les refus');
  listBtn.type='submit';
  listBtn.dataset.ldListSubmit='';
  listForm.append(listWork.label,listBtn);
  const listStatus=el('p','Lecture à la demande.','notice info');
  listStatus.setAttribute('role','status');
  listStatus.dataset.ldListStatus='';
  const listOutput=el('div');
  listOutput.dataset.ldListOutput='';
  listSection.append(listForm,listStatus,listOutput);

  // 2. Controlled deputy read & non-closing handoff.
  const readSection=el('details');
  readSection.append(el('summary','Lecture contrôlée et remise suppléant (sans clôture)'));
  const readForm=el('form');
  readForm.dataset.ldReadForm='';
  const rClaim=field('Identifiant du claim','claim_id','claim-1');
  const rHolder=field('Titulaire actif','holder','deputy-planner');
  const rGen=field('Génération active','generation','2');
  const rRev=field('Révision de portée','scope_revision','2');
  const rAt=field('Horodatage RFC 3339','at','2026-12-27T10:00:00Z');
  const readBtn=el('button','Lire la pièce vérifiée');
  readBtn.type='submit';
  readBtn.dataset.ldReadSubmit='';
  readForm.append(rClaim.label,rHolder.label,rGen.label,rRev.label,rAt.label,readBtn);
  const readStatus=el('p','Lecture réservée au titulaire actif vérifié par la barrière de bail.','notice info');
  readStatus.setAttribute('role','status');
  readStatus.dataset.ldReadStatus='';
  const readOutput=el('div');
  readOutput.dataset.ldReadOutput='';

  const handoffForm=el('form');
  handoffForm.dataset.ldHandoffForm='';
  const hClaim=field('Identifiant du claim','claim_id','claim-1');
  const hEvent=field('Identifiant d’événement','event_id','handoff-1');
  const hWorkRev=field('Révision attendue de la mission','expected_revision','2');
  const hHolder=field('Titulaire actif','holder','deputy-planner');
  const hGen=field('Génération active','generation','2');
  const hScopeRev=field('Révision de portée','scope_revision','2');
  const hAt=field('Horodatage RFC 3339','at','2026-12-27T10:00:00Z');
  const handoffBtn=el('button','Remettre au suppléant (sans clôture)');
  handoffBtn.type='submit';
  handoffBtn.dataset.ldHandoffSubmit='';
  handoffForm.append(hClaim.label,hEvent.label,hWorkRev.label,hHolder.label,hGen.label,hScopeRev.label,hAt.label,handoffBtn);
  const handoffStatus=el('p','La remise dépose un événement de relais en boîte de réception sans clôturer la portée.','notice info');
  handoffStatus.setAttribute('role','status');
  handoffStatus.dataset.ldHandoffStatus='';
  const handoffOutput=el('div');
  handoffOutput.dataset.ldHandoffOutput='';
  readSection.append(readForm,readStatus,readOutput,handoffForm,handoffStatus,handoffOutput);

  // 3. Relay scope & R4 revocation order inspector.
  const relaySection=el('details');
  relaySection.append(el('summary','Portée de relais et ordres de révocation R4'));
  const scopeForm=el('form');
  scopeForm.dataset.ldScopeForm='';
  const sWork=field('Mission','work','work-1');
  const sScope=field('Portée','scope','root');
  const scopeBtn=el('button','Inspecter la portée de relais');
  scopeBtn.type='submit';
  scopeBtn.dataset.ldScopeSubmit='';
  scopeForm.append(sWork.label,sScope.label,scopeBtn);
  const scopeStatus=el('p','Lecture seule du magasin de relais (ne crée aucun fichier).','notice info');
  scopeStatus.setAttribute('role','status');
  scopeStatus.dataset.ldScopeStatus='';
  const scopeOutput=el('div');
  scopeOutput.dataset.ldScopeOutput='';

  const revForm=el('form');
  revForm.dataset.ldRevocationForm='';
  const revOrder=field('Identifiant d’ordre de révocation','order_id','rev-order-1');
  const revBtn=el('button','Inspecter l’ordre de révocation');
  revBtn.type='submit';
  revBtn.dataset.ldRevocationSubmit='';
  revForm.append(revOrder.label,revBtn);
  const revStatus=el('p','Affiche l’ordre appliqué, ses accusés (initial et doublons) et les conflits persistés.','notice info');
  revStatus.setAttribute('role','status');
  revStatus.dataset.ldRevocationStatus='';
  const revOutput=el('div');
  revOutput.dataset.ldRevocationOutput='';
  relaySection.append(scopeForm,scopeStatus,scopeOutput,revForm,revStatus,revOutput);

  // 4. A4 common-window metrics.
  const metricsSection=el('details');
  metricsSection.append(el('summary','Métriques A4 sur fenêtre commune'));
  const metricsForm=el('form');
  metricsForm.dataset.ldMetricsForm='';
  const mStart=field('Début de fenêtre (RFC 3339, inclus)','window_start','2026-12-27T00:00:00Z');
  const mEnd=field('Fin de fenêtre (RFC 3339, exclu)','window_end','2026-12-28T00:00:00Z');
  const metricsBtn=el('button','Calculer les métriques');
  metricsBtn.type='submit';
  metricsBtn.dataset.ldMetricsSubmit='';
  metricsForm.append(mStart.label,mEnd.label,metricsBtn);
  const metricsStatus=el('p','Saisissez explicitement la fenêtre commune ; aucun ratio nul n’est inventé sans évaluation.','notice info');
  metricsStatus.setAttribute('role','status');
  metricsStatus.dataset.ldMetricsStatus='';
  const metricsOutput=el('div');
  metricsOutput.dataset.ldMetricsOutput='';
  metricsSection.append(metricsForm,metricsStatus,metricsOutput);

  // 5. Direct planning.decide post-relay refusals (schema 38, SHA3-512).
  const directSection=el('details');
  directSection.append(el('summary','Refus post-relais voie directe planning.decide (schéma 38)'));
  const directListForm=el('form');
  directListForm.dataset.ldDirectListForm='';
  const dlWork=field('Mission (optionnel)','work','work-1');
  const dlBtn=el('button','Charger les refus directs');
  dlBtn.type='submit';
  dlBtn.dataset.ldDirectListSubmit='';
  directListForm.append(dlWork.label,dlBtn);
  const directListStatus=el('p','Lecture à la demande des refus directs (métadonnées uniquement).','notice info');
  directListStatus.setAttribute('role','status');
  directListStatus.dataset.ldDirectListStatus='';
  const directListOutput=el('div');
  directListOutput.dataset.ldDirectListOutput='';

  const directEventsForm=el('form');
  directEventsForm.dataset.ldDirectEventsForm='';
  const deEvent=field('Identifiant d’événement refusé','event_id','ev-late-direct-1');
  const deBtn=el('button','Inspecter le journal du refus direct');
  deBtn.type='submit';
  deBtn.dataset.ldDirectEventsSubmit='';
  directEventsForm.append(deEvent.label,deBtn);
  const directEventsStatus=el('p','Affiche la trace append-only (recorded, replay_refused, payload_conflict).','notice info');
  directEventsStatus.setAttribute('role','status');
  directEventsStatus.dataset.ldDirectEventsStatus='';
  const directEventsOutput=el('div');
  directEventsOutput.dataset.ldDirectEventsOutput='';

  const directReadForm=el('form');
  directReadForm.dataset.ldDirectReadForm='';
  const drEvent=field('Identifiant d’événement refusé','event_id','ev-late-direct-1');
  const drHolder=field('Titulaire actif','holder','deputy-planner');
  const drGen=field('Génération active','generation','2');
  const drRev=field('Révision de portée','scope_revision','1');
  const drAt=field('Horodatage RFC 3339','at','2026-12-28T10:03:00Z');
  const drBtn=el('button','Lire la pièce directe vérifiée');
  drBtn.type='submit';
  drBtn.dataset.ldDirectReadSubmit='';
  directReadForm.append(drEvent.label,drHolder.label,drGen.label,drRev.label,drAt.label,drBtn);
  const directReadStatus=el('p','Lecture réservée au titulaire actif vérifié par la barrière de bail.','notice info');
  directReadStatus.setAttribute('role','status');
  directReadStatus.dataset.ldDirectReadStatus='';
  const directReadOutput=el('div');
  directReadOutput.dataset.ldDirectReadOutput='';

  const directHandoffForm=el('form');
  directHandoffForm.dataset.ldDirectHandoffForm='';
  const dhRefusal=field('Identifiant d’événement refusé','refusal_event_id','ev-late-direct-1');
  const dhEvent=field('Identifiant d’événement de remise','handoff_event_id','ev-ho-1');
  const dhWorkRev=field('Révision attendue de la mission','expected_revision','4');
  const dhHolder=field('Titulaire actif','holder','deputy-planner');
  const dhGen=field('Génération active','generation','2');
  const dhScopeRev=field('Révision de portée','scope_revision','1');
  const dhAt=field('Horodatage RFC 3339','at','2026-12-28T10:03:00Z');
  const dhBtn=el('button','Remettre la pièce directe (sans clôture)');
  dhBtn.type='submit';
  dhBtn.dataset.ldDirectHandoffSubmit='';
  directHandoffForm.append(dhRefusal.label,dhEvent.label,dhWorkRev.label,dhHolder.label,dhGen.label,dhScopeRev.label,dhAt.label,dhBtn);
  const directHandoffStatus=el('p','La remise dépose un événement de relais en boîte de réception sans clôturer la portée.','notice info');
  directHandoffStatus.setAttribute('role','status');
  directHandoffStatus.dataset.ldDirectHandoffStatus='';
  const directHandoffOutput=el('div');
  directHandoffOutput.dataset.ldDirectHandoffOutput='';

  directSection.append(
   directListForm,directListStatus,directListOutput,
   directEventsForm,directEventsStatus,directEventsOutput,
   directReadForm,directReadStatus,directReadOutput,
   directHandoffForm,directHandoffStatus,directHandoffOutput
  );

  card.append(heading,intro,listSection,readSection,directSection,relaySection,metricsSection);
  host.append(card);

  async function loadList(){
   listBtn.disabled=true;
   listStatus.className='notice info';
   listStatus.textContent=tr('Chargement…');
   try{
    const work=listWork.input.value.trim();
    const res=await transport.listSuperseded(work||undefined);
    if(!res||res.schema_version!==1||!Array.isArray(res.items)){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const frag=document.createDocumentFragment();
    if(res.items.length===0){
     frag.append(el('p','Aucun refus post-relais natif enregistré.'));
    }else{
     const table=el('table');
     const thead=el('thead'),hr=el('tr');
     for(const col of ['Claim','Mission','Portée','Titulaire évincé','Titulaire observé','Motif','Horodatage','Action']){
      hr.append(el('th',col));
     }
     thead.append(hr);
     const tbody=el('tbody');
     for(const item of res.items){
      const trRow=el('tr');
      trRow.append(
       el('td',item.claim_id,undefined,true),
       el('td',item.work_id,undefined,true),
       el('td',item.scope_id,undefined,true),
       el('td',`${item.superseded_holder} (g${item.superseded_generation})`,undefined,true),
       el('td',`${item.observed_current_holder} (g${item.observed_current_generation})`,undefined,true),
       el('td',item.reason_code,undefined,true),
       el('td',item.recorded_at,undefined,true),
      );
      const tdAction=el('td');
      const selectBtn=el('button','Sélectionner');
      selectBtn.type='button';
      selectBtn.addEventListener('click',()=>{
       rClaim.input.value=item.claim_id;
       rHolder.input.value=item.observed_current_holder;
       rGen.input.value=String(item.observed_current_generation);
       hClaim.input.value=item.claim_id;
       hHolder.input.value=item.observed_current_holder;
       hGen.input.value=String(item.observed_current_generation);
       sWork.input.value=item.work_id;
       sScope.input.value=item.scope_id;
       readSection.open=true;
      });
      tdAction.append(selectBtn);
      trRow.append(tdAction);
      tbody.append(trRow);
     }
     table.append(thead,tbody);
     const wrap=el('div',undefined,'engine-settings-table-wrap');
     wrap.append(table);
     frag.append(wrap);
    }
    listOutput.replaceChildren(frag);
    listStatus.className='notice success';
    listStatus.textContent=tr('Refus post-relais lus (métadonnées uniquement).');
   }catch(error){
    listStatus.className='notice alert';
    listStatus.textContent=tr('Lecture des refus post-relais refusée.')+' ('+safeCode(error,'late-decision-list-failed')+')';
   }finally{listBtn.disabled=false;}
  }

  async function submitRead(){
   readBtn.disabled=true;
   readStatus.className='notice info';
   readStatus.textContent=tr('Chargement…');
   try{
    const body={
     schema_version:1,
     claim_id:rClaim.input.value.trim(),
     holder:rHolder.input.value.trim(),
     generation:parsePositiveInt(rGen.input.value,'generation'),
     scope_revision:parsePositiveInt(rRev.input.value,'scope_revision'),
     at:rAt.input.value.trim(),
    };
    const res=await transport.readSuperseded(body);
    if(!res||res.schema_version!==1||!res.record||!res.artifact){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const frag=document.createDocumentFragment();
    const dl=el('dl');
    addPair(dl,'Autorité',res.authority||'native-planning-fence');
    addPair(dl,'Artefact',res.artifact.path);
    addPair(dl,'SHA-256 artefact',res.artifact.sha256);
    addPair(dl,'SHA3-512 preuve',res.record.evidence_sha3_512);
    const pre=el('pre',JSON.stringify(res.evidence,null,2),undefined,true);
    frag.append(dl,pre);
    readOutput.replaceChildren(frag);
    readStatus.className='notice success';
    readStatus.textContent=tr('Pièce de refus vérifiée et lue pour le titulaire actif.');
   }catch(error){
    readStatus.className='notice alert';
    readStatus.textContent=tr('Lecture contrôlée refusée.')+' ('+safeCode(error,'late-decision-read-failed')+')';
   }finally{readBtn.disabled=false;}
  }

  async function submitHandoff(){
   handoffBtn.disabled=true;
   handoffStatus.className='notice info';
   handoffStatus.textContent=tr('Chargement…');
   try{
    const body={
     schema_version:1,
     claim_id:hClaim.input.value.trim(),
     event_id:hEvent.input.value.trim(),
     expected_revision:parsePositiveInt(hWorkRev.input.value,'expected_revision'),
     holder:hHolder.input.value.trim(),
     generation:parsePositiveInt(hGen.input.value,'generation'),
     scope_revision:parsePositiveInt(hScopeRev.input.value,'scope_revision'),
     at:hAt.input.value.trim(),
    };
    const res=await transport.handoffSuperseded(body);
    if(!res||res.schema_version!==1||res.closure_applied!==false||typeof res.work_id!=='string'){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const dl=el('dl');
    addPair(dl,'Mission',res.work_id);
    addPair(dl,'Révision enregistrée',res.work_revision);
    addPair(dl,'Événement',res.event_id);
    addPair(dl,'Clôture appliquée',tr('Non'));
    handoffOutput.replaceChildren(dl);
    handoffStatus.className='notice success';
    handoffStatus.textContent=tr('Remise suppléant enregistrée sans clôture.');
   }catch(error){
    handoffStatus.className='notice alert';
    handoffStatus.textContent=tr('Remise suppléant refusée.')+' ('+safeCode(error,'late-decision-handoff-failed')+')';
   }finally{handoffBtn.disabled=false;}
  }

  async function submitScope(){
   scopeBtn.disabled=true;
   scopeStatus.className='notice info';
   scopeStatus.textContent=tr('Chargement…');
   try{
    const res=await transport.showScope({work:sWork.input.value.trim(),scope:sScope.input.value.trim()});
    if(!res||res.schema_version!==1||typeof res.relay_initialized!=='boolean'){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const frag=document.createDocumentFragment();
    if(!res.relay_initialized){
     frag.append(el('p','Magasin de relais non initialisé pour cette racine.'));
    }else if(!res.mandate){
     frag.append(el('p','Aucun mandat enregistré pour cette portée dans le magasin de relais.'));
    }else{
     const m=res.mandate;
     const dl=el('dl');
     addPair(dl,'Titulaire courant',m.holder_principal_id);
     addPair(dl,'Génération',m.generation);
     addPair(dl,'Révision de portée',m.scope_revision);
     addPair(dl,'État',m.state);
     addPair(dl,'Droit de clôture',m.can_close?tr('Oui'):tr('Non'));
     addPair(dl,'Relai effectif',m.transferred_at??tr('Non transféré'));
     addPair(dl,'Autorités de révocation',(res.revocation_authorities||[]).join(', ')||tr('Aucune'));
     addPair(dl,'Pièces de preuve conservées',(res.evidence_pieces||[]).length);
     frag.append(dl);
    }
    scopeOutput.replaceChildren(frag);
    scopeStatus.className='notice success';
    scopeStatus.textContent=tr('Portée de relais consultée.');
   }catch(error){
    scopeStatus.className='notice alert';
    scopeStatus.textContent=tr('Consultation de la portée refusée.')+' ('+safeCode(error,'late-decision-scope-failed')+')';
   }finally{scopeBtn.disabled=false;}
  }

  async function submitRevocation(){
   revBtn.disabled=true;
   revStatus.className='notice info';
   revStatus.textContent=tr('Chargement…');
   try{
    const res=await transport.showRevocation({order_id:revOrder.input.value.trim()});
    if(!res||res.schema_version!==1||typeof res.relay_initialized!=='boolean'){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const frag=document.createDocumentFragment();
    if(!res.relay_initialized){
     frag.append(el('p','Magasin de relais non initialisé pour cette racine.'));
    }else if(!res.order){
     frag.append(el('p','Aucun ordre de révocation enregistré pour cet identifiant.'));
    }else{
     const o=res.order;
     const dl=el('dl');
     addPair(dl,'Décision',o.decision_id);
     addPair(dl,'Version de politique',o.policy_version);
     addPair(dl,'Autorité émettrice',o.authority_principal_id);
     addPair(dl,'Relais',`${o.previous_holder_id} (g${o.previous_generation}) -> ${o.deputy_principal_id} (g${o.resulting_generation})`);
     addPair(dl,'Appliqué le',o.applied_at);
     frag.append(dl);

     frag.append(el('h5','Accusés de réception'));
     const ackList=el('ul');
     for(const ack of res.acknowledgements||[]){
      const kind=ack.is_duplicate?tr('Doublon'):tr('Livraison initiale');
      ackList.append(el('li',`#${ack.delivery_seq} · ${kind} · ${ack.ack_id} · ${ack.decision_id} · ${ack.acknowledged_at}`,undefined,true));
     }
     frag.append(ackList);

     frag.append(el('h5','Conflits persistés'));
     const conflicts=res.conflicts||[];
     if(conflicts.length===0){
      frag.append(el('p','Aucun conflit enregistré pour cet ordre.'));
     }else{
      const cList=el('ul');
      for(const c of conflicts){
       const cLabel=c.conflict_kind==='policy_version_conflict'?tr('Conflit de version de politique'):tr('Conflit de contenu');
       cList.append(el('li',`${cLabel} · ${c.recorded_policy_version} vs ${c.incoming_policy_version} · ${c.authority_principal_id} · ${c.observed_at}`,undefined,true));
      }
      frag.append(cList);
     }
    }
    revOutput.replaceChildren(frag);
    revStatus.className='notice success';
    revStatus.textContent=tr('Ordre de révocation consulté.');
   }catch(error){
    revStatus.className='notice alert';
    revStatus.textContent=tr('Consultation de l’ordre de révocation refusée.')+' ('+safeCode(error,'late-decision-revocation-failed')+')';
   }finally{revBtn.disabled=false;}
  }

  async function submitMetrics(){
   metricsBtn.disabled=true;
   metricsStatus.className='notice info';
   metricsStatus.textContent=tr('Chargement…');
   try{
    const res=await transport.showMetrics({
     window_start:mStart.input.value.trim(),
     window_end:mEnd.input.value.trim(),
    });
    if(!res||res.schema_version!==1||typeof res.relay_initialized!=='boolean'){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const frag=document.createDocumentFragment();
    if(!res.relay_initialized||!res.metrics){
     frag.append(el('p','Magasin de relais non initialisé : aucune métrique calculée.'));
    }else{
     const sp=res.metrics.stale_proposals;
     const rr=res.metrics.relay_receipts;
     const dl=el('dl');
     const ratioText=sp.stale_ratio===null||sp.stale_ratio===undefined
      ?tr('Indéfini')
      :`${(sp.stale_ratio*100).toFixed(1)} % (${sp.distinct_stale} / ${sp.distinct_evaluated})`;
     addPair(dl,'Ratio de propositions tardives',ratioText);
     addPair(dl,'Propositions évaluées distinctes',sp.distinct_evaluated);
     addPair(dl,'Propositions tardives distinctes',sp.distinct_stale);
     addPair(dl,'Reçues sans verdict',sp.received_without_verdict);
     addPair(dl,'Rejeux dupliqués',sp.duplicate_replays);
     addPair(dl,'Conflits de propositions',sp.conflicts);
     addPair(dl,'Remises avec accusé vérifié',(rr.verified_handovers||[]).length);
     addPair(dl,'Délai min / moyen / max (ms)',rr.min_delay_ms===null||rr.min_delay_ms===undefined?tr('Indéfini'):`${rr.min_delay_ms} / ${Number(rr.mean_delay_ms).toFixed(1)} / ${rr.max_delay_ms}`);
     addPair(dl,'Remises sans accusé vérifié',(rr.unreceipted_handovers||[]).length);
     addPair(dl,'Anomalies d’horloge',(rr.clock_anomalies||[]).length);
     frag.append(dl);
    }
    metricsOutput.replaceChildren(frag);
    metricsStatus.className='notice success';
    metricsStatus.textContent=tr('Métriques A4 calculées sur la fenêtre commune.');
   }catch(error){
    metricsStatus.className='notice alert';
    metricsStatus.textContent=tr('Calcul des métriques refusé.')+' ('+safeCode(error,'late-decision-metrics-failed')+')';
   }finally{metricsBtn.disabled=false;}
  }

  async function loadDirectList(){
   dlBtn.disabled=true;
   directListStatus.className='notice info';
   directListStatus.textContent=tr('Chargement…');
   try{
    const work=dlWork.input.value.trim();
    const res=await transport.listDirectSuperseded(work||undefined);
    if(!res||res.schema_version!==1||!Array.isArray(res.items)){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const frag=document.createDocumentFragment();
    if(res.items.length===0){
     frag.append(el('p','Aucun refus post-relais direct enregistré.'));
    }else{
     const table=el('table');
     const thead=el('thead'),hr=el('tr');
     for(const col of ['Événement','Mission','Portée','Titulaire évincé','Titulaire observé','Motif','Rejeux / Conflits','SHA3-512 preuve','Action']){
      hr.append(el('th',col));
     }
     thead.append(hr);
     const tbody=el('tbody');
     for(const item of res.items){
      const row=el('tr');
      row.append(
       el('td',item.event_id,undefined,true),
       el('td',item.work_id,undefined,true),
       el('td',item.scope_id,undefined,true),
       el('td',`${item.superseded_holder} (g${item.superseded_generation})`,undefined,true),
       el('td',`${item.observed_current_holder} (g${item.observed_current_generation})`,undefined,true),
       el('td',item.reason_code,undefined,true),
       el('td',`${item.replay_count} / ${item.conflict_count}`,undefined,true),
       el('td',String(item.artifact_sha3_512||'').slice(0,16)+'…',undefined,true)
      );
      const actCell=el('td');
      const selectBtn=el('button','Sélectionner');
      selectBtn.type='button';
      selectBtn.addEventListener('click',()=>{
       deEvent.input.value=item.event_id;
       drEvent.input.value=item.event_id;
       dhRefusal.input.value=item.event_id;
       drHolder.input.value=item.observed_current_holder||'';
       dhHolder.input.value=item.observed_current_holder||'';
       drGen.input.value=String(item.observed_current_generation||'');
       dhGen.input.value=String(item.observed_current_generation||'');
       drRev.input.value=String(item.observed_current_scope_revision||'');
       dhScopeRev.input.value=String(item.observed_current_scope_revision||'');
       dhWorkRev.input.value=String(item.observed_work_revision||'');
       directSection.open=true;
      });
      actCell.append(selectBtn);
      row.append(actCell);
      tbody.append(row);
     }
     table.append(thead,tbody);
     frag.append(table);
    }
    directListOutput.replaceChildren(frag);
    directListStatus.className='notice success';
    directListStatus.textContent=tr('Refus post-relais directs lus (métadonnées uniquement).');
   }catch(error){
    directListStatus.className='notice alert';
    directListStatus.textContent=tr('Lecture des refus directs refusée.')+' ('+safeCode(error,'late-decision-direct-list-failed')+')';
   }finally{dlBtn.disabled=false;}
  }

  async function loadDirectEvents(){
   deBtn.disabled=true;
   directEventsStatus.className='notice info';
   directEventsStatus.textContent=tr('Chargement…');
   try{
    const ev=deEvent.input.value.trim();
    const res=await transport.listDirectSupersededEvents({event_id:ev});
    if(!res||res.schema_version!==1||!Array.isArray(res.events)){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const frag=document.createDocumentFragment();
    if(res.events.length===0){
     frag.append(el('p','Aucun événement enregistré pour cet identifiant.'));
    }else{
     const table=el('table');
     const thead=el('thead'),hr=el('tr');
     for(const col of ['Seq','Disposition','Motif','SHA3-512 requête','Horodatage']){
      hr.append(el('th',col));
     }
     thead.append(hr);
     const tbody=el('tbody');
     for(const entry of res.events){
      const row=el('tr');
      row.append(
       el('td',String(entry.seq),undefined,true),
       el('td',entry.disposition,undefined,true),
       el('td',entry.reason_code,undefined,true),
       el('td',String(entry.request_sha3_512||'').slice(0,16)+'…',undefined,true),
       el('td',entry.observed_at,undefined,true)
      );
      tbody.append(row);
     }
     table.append(thead,tbody);
     frag.append(table);
    }
    directEventsOutput.replaceChildren(frag);
    directEventsStatus.className='notice success';
    directEventsStatus.textContent=tr('Journal du refus direct chargé.');
   }catch(error){
    directEventsStatus.className='notice alert';
    directEventsStatus.textContent=tr('Lecture du journal direct refusée.')+' ('+safeCode(error,'late-decision-direct-events-failed')+')';
   }finally{deBtn.disabled=false;}
  }

  async function submitDirectRead(){
   drBtn.disabled=true;
   directReadStatus.className='notice info';
   directReadStatus.textContent=tr('Vérification de la barrière de bail…');
   try{
    const res=await transport.readDirectSuperseded({
     schema_version:1,
     event_id:drEvent.input.value.trim(),
     holder:drHolder.input.value.trim(),
     generation:parsePositiveInt(drGen.input.value,'generation'),
     scope_revision:parsePositiveInt(drRev.input.value,'scope_revision'),
     at:drAt.input.value.trim(),
    });
    if(!res||res.schema_version!==1||!res.record||!res.artifact){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const frag=document.createDocumentFragment();
    const dl=el('dl');
    addPair(dl,'Événement',res.record.event_id);
    addPair(dl,'Motif',res.record.reason_code);
    addPair(dl,'Artefact',res.artifact.path);
    addPair(dl,'SHA3-512 preuve',res.record.artifact_sha3_512);
    addPair(dl,'Rejeux / Conflits',`${res.record.replay_count} / ${res.record.conflict_count}`);
    frag.append(dl);
    const pre=el('pre',JSON.stringify(res.evidence,null,2),undefined,true);
    frag.append(pre);
    directReadOutput.replaceChildren(frag);
    directReadStatus.className='notice success';
    directReadStatus.textContent=tr('Pièce directe vérifiée et lue par le titulaire actif.');
   }catch(error){
    directReadStatus.className='notice alert';
    directReadStatus.textContent=tr('Lecture directe refusée.')+' ('+safeCode(error,'late-decision-direct-read-failed')+')';
   }finally{drBtn.disabled=false;}
  }

  async function submitDirectHandoff(){
   dhBtn.disabled=true;
   directHandoffStatus.className='notice info';
   directHandoffStatus.textContent=tr('Remise en cours…');
   try{
    const res=await transport.handoffDirectSuperseded({
     schema_version:1,
     refusal_event_id:dhRefusal.input.value.trim(),
     handoff_event_id:dhEvent.input.value.trim(),
     expected_revision:parsePositiveInt(dhWorkRev.input.value,'expected_revision'),
     holder:dhHolder.input.value.trim(),
     generation:parsePositiveInt(dhGen.input.value,'generation'),
     scope_revision:parsePositiveInt(dhScopeRev.input.value,'scope_revision'),
     at:dhAt.input.value.trim(),
    });
    if(!res||res.schema_version!==1||res.closure_applied!==false||typeof res.work_id!=='string'){
     const e=new Error('invalid');e.code='late-decision-view-invalid';throw e;
    }
    const dl=el('dl');
    addPair(dl,'Mission',res.work_id);
    addPair(dl,'Nouvelle révision',res.work_revision);
    addPair(dl,'Clôture appliquée',tr('Non'));
    directHandoffOutput.replaceChildren(dl);
    directHandoffStatus.className='notice success';
    directHandoffStatus.textContent=tr('Remise directe enregistrée sans clôture.');
   }catch(error){
    directHandoffStatus.className='notice alert';
    directHandoffStatus.textContent=tr('Remise directe refusée.')+' ('+safeCode(error,'late-decision-direct-handoff-failed')+')';
   }finally{dhBtn.disabled=false;}
  }

  listForm.addEventListener('submit',e=>{e.preventDefault();loadList();});
  readForm.addEventListener('submit',e=>{e.preventDefault();submitRead();});
  handoffForm.addEventListener('submit',e=>{e.preventDefault();submitHandoff();});
  directListForm.addEventListener('submit',e=>{e.preventDefault();loadDirectList();});
  directEventsForm.addEventListener('submit',e=>{e.preventDefault();loadDirectEvents();});
  directReadForm.addEventListener('submit',e=>{e.preventDefault();submitDirectRead();});
  directHandoffForm.addEventListener('submit',e=>{e.preventDefault();submitDirectHandoff();});
  scopeForm.addEventListener('submit',e=>{e.preventDefault();submitScope();});
  revForm.addEventListener('submit',e=>{e.preventDefault();submitRevocation();});
  metricsForm.addEventListener('submit',e=>{e.preventDefault();submitMetrics();});

  return Object.freeze({
   loadList,
   submitRead,
   submitHandoff,
   loadDirectList,
   loadDirectEvents,
   submitDirectRead,
   submitDirectHandoff,
   submitScope,
   submitRevocation,
   submitMetrics,
  });
 }

 globalThis.SwarmLateDecisionAdmin=Object.freeze({mount});
})();
