'use strict';
/** Owned fake-provider journey through actual served controls, never page.select.
 * Native trusted keyboard/click events cover send, compare and explicit save.
 * No global watchdog; Python owner keeps the fake endpoint and server supervised.
 */
const fs=require('fs'),path=require('path'),assert=require('assert/strict'),puppeteer=require('puppeteer'),http=require('http');
const cfg=JSON.parse(fs.readFileSync(0,'utf8')),checks=[],errors=[],requests=[];
function check(name,value){assert(value,name);checks.push(name);fs.writeFileSync(path.join(cfg.output,'checks.json'),JSON.stringify(checks,null,2)+'\n');console.log('PASS '+name);}
/** Apply a saved Admin update through its actual protected preview/apply path.
 * Wait for current browser reads to finish without a timed quiet window; this
 * fixture controls concurrency, not product lock contention. Return prior saved
 * values for explicit restoration, never reset consumption. */
async function settings(page,updates,event){await page.waitForNetworkIdle({idleTime:0,concurrency:0,timeout:0});return page.evaluate(async({updates,event})=>{const session=await(await fetch('/api/v1/native-session')).json(),doc=await(await fetch('/api/v1/native-settings')).json(),previous=Object.fromEntries(Object.keys(updates).map(k=>[k,doc.values[k]])),request={schema_version:doc.schema_version,event_id:event,expected_revision:doc.revision,values:{...doc.values,...updates},reason:'Owned level selection fixture',preview_token:''},headers={'Content-Type':'application/json','X-Swarm-CSRF':session.csrf_token},previewResponse=await fetch('/api/v1/native-settings/preview',{method:'POST',headers,body:JSON.stringify(request)});await assertResponse(previewResponse);const preview=await previewResponse.json(),response=await fetch('/api/v1/native-settings/apply',{method:'POST',headers,body:JSON.stringify({...request,preview_token:preview.preview_token})});await assertResponse(response);const saved=await(await fetch('/api/v1/native-settings')).json();for(const [k,v]of Object.entries(updates))if(JSON.stringify(saved.values[k])!==JSON.stringify(v))throw Error('settings readback mismatch');return previous;async function assertResponse(r){if(r.status!==200){const body=await r.json();throw Error('owned Admin operation refused '+r.status+' '+JSON.stringify(body));}}}, {updates,event});}
/** Select an existing enabled native option with trusted keyboard events.
 * The finite DOM option count bounds traversal, not execution/time/provider policy. */
async function chooseLevel(page,level){const options=await page.$eval('#chat-level',e=>[...e.options].map(o=>({value:o.value,disabled:o.disabled})));assert(options.some(o=>o.value===level&&!o.disabled));await page.focus('#chat-level');await page.keyboard.press('Home');for(let i=0;i<options.length&&await page.$eval('#chat-level',e=>e.value)!==level;i++)await page.keyboard.press('ArrowDown');await page.keyboard.press('Enter');await page.waitForFunction(level=>document.querySelector('#chat-level').value===level&&!document.querySelector('#chat-send').disabled,{},level);}
(async()=>{const browser=await puppeteer.launch({headless:true,executablePath:process.env.CHROME_BIN||'/opt/google/chrome/chrome',timeout:0,protocolTimeout:0,args:['--no-sandbox']});try{
 for(const lang of ['fr','en'])for(const theme of ['etat','sombre']){
  const context=await browser.createBrowserContext(),page=await context.newPage(),label=lang+'-'+theme;page.setDefaultTimeout(0);page.setDefaultNavigationTimeout(0);page.on('pageerror',e=>errors.push(e.message));page.on('request',r=>{if(r.method()==='POST')requests.push(new URL(r.url()).pathname)});
  const split=cfg.cookie.indexOf('=');await context.setCookie({name:cfg.cookie.slice(0,split),value:cfg.cookie.slice(split+1),url:cfg.base,httpOnly:true,sameSite:'Strict'});
  await page.goto(cfg.base+'/prepare.html?'+new URLSearchParams({id:cfg.preparation.id,lang,theme}),{waitUntil:'networkidle0'});await page.waitForSelector('#connection.success');await page.waitForFunction(()=>!document.querySelector('#chat-form').hidden&&[...document.querySelector('#chat-provider').options].some(o=>o.value&&!o.disabled));
  await page.click('#chat .chat-settings > summary');await page.waitForFunction(()=>document.querySelector('#chat .chat-settings').open);
  await page.focus('#chat-provider');await page.keyboard.press('ArrowDown');await page.keyboard.press('Enter');await page.waitForFunction(()=>!document.querySelector('#chat-send').disabled||document.querySelector('#chat-status').classList.contains('alert'));check(label+'-configured-api-selected',await page.$eval('#chat-send',e=>!e.disabled));check(label+'-fixed-model-visible',await page.$eval('#chat-model',(e,v)=>e.textContent===v,cfg.model??'fixed-model'));
  if(cfg.explicit_level){await chooseLevel(page,cfg.explicit_level);check(label+'-explicit-level-selected',await page.$eval('#chat-level',(e,level)=>e.value===level,cfg.explicit_level));}
  let forwardedId='',holdCapabilities=null;
  const replayBodies=[];
  if(label==='fr-etat'){await page.setRequestInterception(true);let corrupt=true;page.on('request',async request=>{
   if(holdCapabilities&&new URL(request.url()).pathname==='/api/v1/preparations/capabilities'){
    const hold=holdCapabilities;holdCapabilities=null;hold(request);return;
   }
   if(new URL(request.url()).pathname==='/api/v1/preparations/send'){replayBodies.push(request.postData());if(corrupt){corrupt=false;try{const upstream=await new Promise((resolve,reject)=>{const call=http.request(cfg.base+'/api/v1/preparations/send',{method:'POST',headers:{'Cookie':cfg.cookie,'Origin':cfg.base,'Content-Type':'application/json','X-Swarm-CSRF':request.headers()['x-swarm-csrf']}},response=>{const chunks=[];response.on('data',c=>chunks.push(c));response.on('end',()=>{if(response.statusCode===200)forwardedId=JSON.parse(Buffer.concat(chunks)).id;resolve(response.statusCode);});});call.on('error',reject);call.end(request.postData());});assert.equal(upstream,200);await request.respond({status:200,contentType:'application/json',body:'{}'});return;}catch(error){errors.push('owned-forward-failed');await request.abort();return;}}}await request.continue();});}
  // Context help drafts locally. Reopening with occupied input must preserve it.
  const postsBeforeHelp=requests.length;
  const route=()=>page.evaluate(()=>['chat-provider','chat-level','chat-model'].map(id=>{
   const e=document.getElementById(id);return e.value??e.textContent;
  }));
  const before=await route();
  // Pause one real metadata read. Help opened mid-refresh must remain inert
  // even when the response arrives. Reopening below uses the new capabilities.
  if(label==='fr-etat'){
   const held=new Promise(resolve=>{holdCapabilities=resolve;});
   await page.click('#chat-refresh');
   const request=await held;
   const inert=()=>page.evaluate(()=>document.querySelector('#help-engine').disabled&&
    document.querySelector('#help-draft-question').disabled&&
    !!document.querySelector('#help-dialog[open] [role="status"]').textContent);
   try{
    await page.click('[data-context-help="chat"]');
    assert(await inert());
   }finally{await request.continue();}
   await page.waitForFunction(()=>!document.querySelector('#chat-send').disabled);
   assert(await inert());
   await page.keyboard.press('Escape');
   assert.deepEqual(await route(),before);
   check('help-engine-refresh-requires-reopen',await page.$eval('#chat-message',e=>e.value==='')&&requests.length===postsBeforeHelp);
  }
  await page.click('[data-context-help="chat"]');
  const engineIndex=await page.$eval('#help-engine',e=>e.selectedIndex);assert(engineIndex>0);
  assert(await page.$eval('#help-engine', (e,v)=>e.selectedOptions[0].textContent.includes(v[0])&&e.selectedOptions[0].textContent.includes(v[2]),before));
  await page.focus('#help-engine');await page.keyboard.press('Home');await page.keyboard.press('Enter');
  await page.keyboard.press('Escape');
  assert.deepEqual(await route(),before);
  await page.click('[data-context-help="chat"]');
  await page.focus('#help-engine');await page.keyboard.press('Home');await page.keyboard.press('Enter');
  await page.click('#help-draft-question');
  assert(await page.$eval('#help-dialog[open] [role="status"]',e=>!!e.textContent));
  assert.equal(await page.$eval('#chat-message',e=>e.value),'');
  await page.keyboard.press('Escape');
  await page.focus('#chat-provider');await page.keyboard.press('Home');await page.keyboard.press('Enter');
  await page.waitForNetworkIdle({idleTime:0,concurrency:0,timeout:0});
  assert.equal((await route())[0],'');
  await page.click('[data-context-help="chat"]');
  await page.focus('#help-engine');
  for(let i=0;i<engineIndex;i++)await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await page.click('#help-draft-question');
  assert.deepEqual(await route(),before);
  const draft=await page.$eval('#chat-message',e=>e.value);
  assert(draft.startsWith(lang==='fr'?'À partir du besoin enregistré':'Using the saved need'));
  assert(await page.evaluate(()=>document.activeElement.id==='chat-message'));
  await page.click('[data-context-help="documents"]');
  await page.click('#help-draft-question');
  assert(await page.$eval('#help-dialog[open] [role="status"]',e=>!!e.textContent));
  assert.equal(await page.$eval('#chat-message',e=>e.value),draft);
  await page.keyboard.press('Escape');
  await page.waitForFunction(()=>document.activeElement.dataset.contextHelp==='documents');
  assert.equal(requests.length,postsBeforeHelp);
  await page.focus('#chat-message');
  await page.keyboard.down('Control');await page.keyboard.press('a');await page.keyboard.up('Control');
  await page.keyboard.press('Backspace');
  await page.type('#chat-message','Browser '+label);
  const postsBeforeAssessment=requests.length;
  if(theme==='sombre')await page.setViewport({width:390,height:850});
  await page.click('#help');
  check(label+'-workflow-help-visible',await page.$eval('#help-dialog[open]',(e,lang)=>
    e.textContent.includes(lang==='fr'?'Choisir l’architecture du workflow':'Choose a workflow architecture') &&
    e.textContent.includes('ActionPlan JSON v1') &&
    e.scrollTop===0 && e.querySelector('section').scrollTop===0 &&
    e.querySelector('header').getBoundingClientRect().top>=e.getBoundingClientRect().top &&
    [...e.querySelectorAll('#workflow-architecture-help-patterns li')].map(item=>item.textContent.split(' — ')[0]).join('|') ===
      (lang==='fr'?'Séquentiel|Parallèle|Hiérarchique|Itératif':'Sequential|Parallel|Hierarchical|Iterative'),lang));
  await page.keyboard.press('Escape');
  await page.waitForFunction(()=>!document.querySelector('#help-dialog').open&&document.activeElement.id==='help');
  check(label+'-workflow-help-restores-focus',true);
  await page.setViewport({width:1280,height:900});
  await page.click('#workflow-architecture > summary');
  await page.click('#workflow-assess');
  const initial=await page.$eval('#chat-message',e=>e.value);
  check(label+'-workflow-assessment-draft',initial.startsWith('Browser '+label)&&
    initial.includes(lang==='fr'?'preuves insuffisantes':'insufficient evidence'));
  if(theme==='sombre'){
    await page.click('#workflow-reassess');
    const updated=await page.$eval('#chat-message',e=>e.value);
    check(label+'-workflow-reassessment-draft',updated.startsWith(initial)&&
      updated.includes(lang==='fr'?'preuves qui ont changé':'evidence that changed'));
    await page.click('#workflow-reassess');
    check(label+'-workflow-reassessment-no-duplicate',await page.$eval('#chat-message',e=>e.value)===updated);
  }
  check(label+'-workflow-draft-does-not-send',requests.length===postsBeforeAssessment);

  if(label==='fr-etat'){const malformed=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/send');await page.click('#chat-send');await malformed;await page.waitForFunction(()=>!document.querySelector('#chat-send').disabled);check('malformed-send-keeps-pending-intent',await page.$eval('#chat-send',e=>e.textContent==='Vérifier l’envoi'));}
  if(cfg.explicit_level&&label==='fr-etat'){
   await page.waitForFunction(async({id,preparation})=>{const rows=await(await fetch('/api/v1/preparations/dialogue?id='+encodeURIComponent(preparation))).json();return rows.some(t=>t.id===id&&t.status==='answered');},{},{id:forwardedId,preparation:cfg.preparation.id});
   await settings(page,{preparation_call_enabled:'0'},'withdraw-known-replay');
   const read=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/capabilities');await page.click('#chat-refresh');await read;
   await page.waitForFunction(()=>!document.querySelector('#chat-send').disabled&&document.querySelector('#chat-send').textContent==='Vérifier l’envoi');
   check('pending-replay-survives-capability-withdrawal',await page.$eval('#chat-level',e=>e.disabled));
  }
  const sent=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/send');await page.click('#chat-send');const response=await sent,turn=await response.json();check(label+'-explicit-send-recorded',response.status()===200&&['pending','running','answered'].includes(turn.status));
  const submitted=JSON.parse(response.request().postData()).message;
  check(label+'-workflow-draft-reaches-service',submitted.startsWith(initial)&&
    (theme!=='sombre'||submitted.includes(lang==='fr'?'l’ancien choix':'the previous choice')));
  if(label==='fr-etat')check('malformed-send-replays-exact-event',replayBodies.length===2&&replayBodies[0]===replayBodies[1]);
  if(cfg.explicit_level){check(label+'-explicit-model-route-returned',turn.model_route?.level===cfg.explicit_level);}
  if(cfg.explicit_level&&label==='fr-etat'){
   await settings(page,{preparation_call_enabled:'1'},'restore-after-known-replay');
   const read=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/capabilities');await page.click('#chat-refresh');await read;await page.waitForFunction(()=>!document.querySelector('#chat-send').disabled);
  }
  await page.waitForSelector('#chat-turns button[data-turn="'+turn.id+'"]');check(label+'-complete-answer-visible',await page.$eval('#chat-turns',(e,v)=>e.textContent.includes(v),cfg.message??'Fixture response é'));check(label+'-private-input-not-published',!await page.$eval('#chat',e=>e.textContent.includes('PRIVATE_PREPARATION_FIXTURE')||e.textContent.includes('PRIVATE_REASONING')));
  await page.click('#chat-turns button[data-turn="'+turn.id+'"]');await page.waitForFunction(()=>document.querySelector('#proposal-dialog').open);check(label+'-comparison-before-adoption',await page.$eval('#proposal-new',(e,v)=>e.textContent===v,cfg.brief??'Proposed brief'));
  const saved=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/command');await page.click('#proposal-use');const result=await saved,value=await result.json();check(label+'-proposal-cas-and-provenance',result.status()===200&&value.documents.brief.source_turn===turn.id&&value.documents.brief.text===(cfg.brief??'Proposed brief')&&!value.adopted_brief);await page.waitForFunction(()=>!document.querySelector('#proposal-dialog').open);check(label+'-focus-restored',await page.evaluate(()=>document.activeElement?.dataset.turn!==undefined||document.activeElement?.id==='chat-refresh'));
  if(label==='fr-etat'){
   await settings(page,{preparation_call_message_max_bytes:'8001'},'browser-capability-change');check('capability-admin-change-saved',true);
   await page.type('#chat-message','Refresh current source');const refused=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/send');await page.click('#chat-send');const rejection=await refused;check('stale-capability-refuses',rejection.status()===409);const metadata=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/capabilities');await page.click('#chat-refresh');await metadata;await page.waitForFunction(()=>!document.querySelector('#chat-send').disabled);const retry=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/send');await page.click('#chat-send');const refreshed=await retry,accepted=await refreshed.json();check('explicit-refresh-uses-current-capability',refreshed.status()===200);await page.waitForSelector('#chat-turns button[data-turn="'+accepted.id+'"]');
   check('large-saved-refresh-no-wrap-and-cancellable',await page.evaluate(async()=>{const {scheduleRefresh}=await import('/preparation-native-dialogue.js'),originalSet=globalThis.setTimeout,originalClear=globalThis.clearTimeout,descriptor=Object.getOwnPropertyDescriptor(performance,'now');let now=0,sequence=0,calls=0;const tasks=new Map(),delays=[];try{Object.defineProperty(performance,'now',{value:()=>now,configurable:true});globalThis.setTimeout=(fn,delay)=>{delays.push(delay);tasks.set(++sequence,fn);return sequence;};globalThis.clearTimeout=id=>tasks.delete(id);const owner={};owner.timer=scheduleRefresh(owner,()=>calls++,2147483657,()=>true);const first=owner.timer;now=2147483647;const run=tasks.get(first);tasks.delete(first);run();const latest=owner.timer;clearTimeout(latest);return first!==latest&&tasks.size===0&&calls===0&&delays.join(',')==='2147483647,10';}finally{globalThis.setTimeout=originalSet;globalThis.clearTimeout=originalClear;if(descriptor)Object.defineProperty(performance,'now',descriptor);else delete performance.now;}}));
  }
  if(cfg.explicit_level&&label==='en-sombre'){
   const prior=await settings(page,{agent_model_automatic_levels:['simple']},'auto-unavailable-explicit-allowed');
   const cleared=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/capabilities');
   await page.focus('#chat-provider');await page.keyboard.press('Home');await page.keyboard.press('Enter');await cleared;await page.waitForFunction(()=>document.querySelector('#chat-provider').value===''&&document.querySelector('#chat-level').options.length===1);
   await page.focus('#chat-provider');await page.keyboard.press('ArrowDown');await page.keyboard.press('Enter');
   await page.waitForFunction(()=>document.querySelector('#chat-provider').value&&document.querySelector('#chat-level').value===''&&[...document.querySelector('#chat-level').options].some(o=>o.value==='standard'&&!o.disabled));
   check('unavailable-auto-does-not-select-another-model',await page.$eval('#chat-send',e=>e.disabled));
   await chooseLevel(page,cfg.explicit_level);check('explicit-mode-works-when-auto-denied',await page.$eval('#chat-send',e=>!e.disabled));
   await settings(page,prior,'restore-automatic-policy');
   const read=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/v1/preparations/capabilities');await page.click('#chat-refresh');await read;await page.waitForFunction(()=>!document.querySelector('#chat-send').disabled);
   check('explicit-level-kept-on-refresh',await page.$eval('#chat-level',(e,level)=>e.value===level,cfg.explicit_level));
  }
  for(const width of [1440,390]){await page.setViewport({width,height:1000});check(label+'-no-overflow-'+width,await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));await page.screenshot({path:path.join(cfg.output,label+'-'+width+'.png'),fullPage:true});}
  await context.close();
 }
 check('no-page-errors',errors.length===0);check('only-explicit-dialogue-writes',requests.every(p=>['/api/v1/preparations/send','/api/v1/preparations/command','/api/v1/native-settings/preview','/api/v1/native-settings/apply'].includes(p))&&requests.filter(p=>p==='/api/v1/native-settings/preview').length===(cfg.explicit_level?5:1)&&requests.filter(p=>p==='/api/v1/native-settings/apply').length===(cfg.explicit_level?5:1)&&requests.filter(p=>p==='/api/v1/preparations/send').length===7&&requests.filter(p=>p==='/api/v1/preparations/command').length===4);fs.writeFileSync(path.join(cfg.output,'result.json'),JSON.stringify({passed:true,checks,errors,requests},null,2)+'\n');console.log('PREPARATION_CALLS_BROWSER_PASS '+checks.length);
}finally{await browser.close();}})().catch(e=>{console.error(e.stack);process.exitCode=1});
