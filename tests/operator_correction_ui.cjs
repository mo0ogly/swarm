'use strict';
/** Real protected cockpit regression, private provider-free fixture. No global
 * or page watchdog. Credentials arrive on stdin and are never reported. */
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),assert=require('node:assert/strict'),puppeteer=require('puppeteer');
const {attach,isExpectedRefusalRecord}=require('./operator_correction_observer.cjs');
const cfg=JSON.parse(fs.readFileSync(0,'utf8')),checks=[],errors=[],consoleErrors=[],refusals=[],networkErrors=[];
let lastCheck;
/** Open the real inspector entry by task identity, independent of status tone. */
async function openTaskDetail(page,label){
 const entry=await page.$('[data-task-detail-open="task"]');
 check(label+'-detail-entry-present',Boolean(entry));
 await entry.click();
 await page.waitForSelector('.workbench-task-dialog[open]');
}
function check(name,ok){lastCheck=name;assert(ok,name);checks.push(name);console.log('PASS '+name)}
(async()=>{let browser,failure;const cleanupErrors=[];try{
 browser=await puppeteer.launch({headless:true,executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',timeout:0,protocolTimeout:0,userDataDir:path.join(cfg.root,'browser-corrections'),args:['--no-sandbox']});
 for(const lang of ['fr','en'])for(const theme of ['etat','sombre']){
  const label=lang+'-'+theme,context=await browser.createBrowserContext(),page=await context.newPage(),base='http://'+cfg.address;
  page.setDefaultTimeout(0);page.setDefaultNavigationTimeout(0);page.on('pageerror',()=>errors.push({label,kind:'page-error'}));page.on('requestfailed',()=>errors.push({label,kind:'request-failed'}));
  const observer=await attach(page,label,{address:cfg.address,work:cfg.work,task:'task',consoleErrors,refusals,networkErrors});
  check(label+'-console-error-witness',(await observer.witness()).ok);
  await context.setCookie({name:'swarm_session_'+crypto.createHash('sha256').update(cfg.address).digest('hex').slice(0,12),value:cfg.key,url:base,httpOnly:true,sameSite:'Strict'});
  await page.setViewport({width:390,height:900});
  console.log('RUN '+label+' page');await page.goto(base+'/?'+new URLSearchParams({lang,theme,work:cfg.work}));
  await page.waitForFunction(()=>!document.querySelector('#main-content').hasAttribute('aria-busy')&&document.querySelector('#tasks-body tr'));
  await openTaskDetail(page,label);
  await page.waitForFunction(()=>document.querySelector('[data-operator-corrections] > button')?.disabled===false);
  check(label+'-validation-notice-preserved',await page.$eval('.task-detail-approve',e=>e.disabled));
  check(label+'-translated-button',await page.$eval('[data-operator-corrections] > button',(e,en)=>e.textContent===(en?'Correct the agent':'Corriger l’agent'),lang==='en'));
  await page.click('[data-operator-corrections] > button');
  await page.waitForSelector('#operator-correction-text');
  check(label+'-focus-input',await page.$eval('#operator-correction-text',e=>e===document.activeElement));
  check(label+'-dialog-named',await page.$eval('.operator-correction-dialog',e=>e.getAttribute('aria-labelledby')==='operator-correction-title'));
  check(label+'-mobile-no-overflow',await page.$eval('.operator-correction-dialog',e=>e.scrollWidth<=e.clientWidth));
  await page.keyboard.press('Escape');
  check(label+'-escape-focus-return',await page.$eval('[data-operator-corrections] > button',e=>e===document.activeElement));
  await page.click('[data-operator-corrections] > button');await page.type('#operator-correction-text','<img src=x onerror=alert(1)> Use the approved fixture');
  await page.click('.operator-correction-dialog button[type=submit]');
  await page.waitForFunction(()=>!document.querySelector('.operator-correction-dialog')&&document.querySelector('[data-operator-corrections] pre')?.textContent.includes('<img'));
  check(label+'-record-receipt-text-only',await page.$eval('[data-operator-corrections]',e=>!e.querySelector('img')&&e.querySelector('pre').textContent.includes('Use the approved fixture')));
  check(label+'-pending-prevents-second-record',await page.$eval('[data-operator-corrections] > button',e=>e.disabled));
  await page.screenshot({path:path.join(cfg.output,label+'-390.png'),fullPage:true});
  await page.setViewport({width:1280,height:900});
  await page.click('[data-operator-corrections] article button');
  await page.waitForFunction(()=>document.querySelector('[data-operator-corrections] > button')?.disabled===false);
  check(label+'-withdrawn-visible',await page.$eval('[data-operator-corrections]',(e,en)=>[...e.querySelectorAll('h4')].some(x=>x.textContent===(en?'Withdrawn':'Retirée')),lang==='en'));
  check(label+'-effect-not-inferred',await page.$eval('[data-operator-corrections]',(e,en)=>e.textContent.includes(en?'Effect: not established.':'Effet : non établi.'),lang==='en'));
  await page.screenshot({path:path.join(cfg.output,label+'-1280.png'),fullPage:true});
  for(const name of ['swarm-workbench.js','cockpit-native.js','i18n-en.js']){
   const bytes=await page.evaluate(async name=>{const r=await fetch('/'+name);if(!r.ok)throw Error('asset-refused');return r.text()},name);
   check(label+'-served-'+name,bytes===fs.readFileSync(path.join(__dirname,'../web',name),'utf8'));
  }
  await page.keyboard.press('Escape');
  await page.waitForFunction(()=>!document.querySelector('.workbench-task-dialog'));
  check(label+'-detail-focus-return',await page.$eval('[data-task-detail-open="task"]',element=>element===document.activeElement));
  await observer.finish();
  await context.close();
 }
 // Marked client transport faults on the same real protected fixture. They
 // never change server policy or retry mutations; successful requests still
 // traverse the actual route and Root.
 const context=await browser.createBrowserContext(),page=await context.newPage(),base='http://'+cfg.address;
 page.setDefaultTimeout(0);page.setDefaultNavigationTimeout(0);page.on('pageerror',()=>errors.push({label:'client-faults',kind:'page-error'}));page.on('requestfailed',()=>errors.push({label:'client-faults',kind:'request-failed'}));
 const clientFaultsObserver=await attach(page,'client-faults',{address:cfg.address,work:cfg.work,task:'task',consoleErrors,refusals,networkErrors});
 check('client-faults-console-error-witness',(await clientFaultsObserver.witness()).ok);
 await context.setCookie({name:'swarm_session_'+crypto.createHash('sha256').update(cfg.address).digest('hex').slice(0,12),value:cfg.key,url:base,httpOnly:true,sameSite:'Strict'});
 async function openFaultDialog(){
  await page.goto(base+'/?'+new URLSearchParams({lang:'en',theme:'etat',work:cfg.work}));
  await page.waitForFunction(()=>!document.querySelector('#main-content').hasAttribute('aria-busy')&&document.querySelector('#tasks-body tr'));
  await openTaskDetail(page,'client-faults');
  await page.waitForFunction(()=>document.querySelector('[data-operator-corrections] > button')?.disabled===false);
  await page.click('[data-operator-corrections] > button');await page.type('#operator-correction-text','Retain this exact correction after failure');
 }
 await openFaultDialog();
 await page.evaluate(()=>{window.__posts=0;const actual=fetch.bind(window);window.fetch=(url,options)=>{if(options?.method==='POST'&&String(url).startsWith('/api/v1/task-corrections'))window.__posts++;if(String(url)==='/api/v1/native-session')return Promise.reject(Error('marked-pre-post-fault'));return actual(url,options)}});
 await page.click('.operator-correction-dialog button[type=submit]');
 await page.waitForFunction(()=>document.querySelector('.operator-correction-dialog .notice.alert')?.hidden===false);
 check('pre-post-fault-no-mutation',await page.evaluate(()=>window.__posts===0));
 check('pre-post-fault-retains-text',await page.$eval('#operator-correction-text',e=>e.value==='Retain this exact correction after failure'));
 check('pre-post-fault-requires-refresh',await page.$eval('.operator-correction-dialog button[type=submit]',e=>e.disabled));
 await openFaultDialog();
 await page.evaluate(()=>{window.__posts=0;window.__afterPost=false;const actual=fetch.bind(window);window.fetch=async(url,options)=>{if(options?.method==='POST'&&String(url).startsWith('/api/v1/task-corrections')){window.__posts++;const r=await actual(url,options);window.__afterPost=true;return r}if(window.__afterPost&&String(url).startsWith('/api/v1/planning?'))throw Error('marked-post-commit-readback-fault');return actual(url,options)}});
 await page.click('.operator-correction-dialog button[type=submit]');await page.waitForFunction(()=>document.querySelector('.operator-correction-dialog .notice.alert')?.hidden===false);
 check('post-commit-fault-single-post',await page.evaluate(()=>window.__posts===1));
 check('post-commit-fault-retains-text',await page.$eval('#operator-correction-text',e=>e.value==='Retain this exact correction after failure'));
 check('post-commit-fault-requires-refresh',await page.$eval('.operator-correction-dialog button[type=submit]',e=>e.disabled));
 await page.goto(base+'/?'+new URLSearchParams({lang:'en',theme:'etat',work:cfg.work}));
 await page.waitForFunction(()=>!document.querySelector('#main-content').hasAttribute('aria-busy')&&document.querySelector('#tasks-body tr'));await openTaskDetail(page,'client-faults');
 await page.waitForSelector('[data-operator-corrections] article button');
 check('post-commit-fault-real-record-observed',await page.$eval('[data-operator-corrections]',e=>e.textContent.includes('Retain this exact correction after failure')));
 await page.click('[data-operator-corrections] article button');await page.waitForFunction(()=>document.querySelector('[data-operator-corrections] > button')?.disabled===false);
 await openFaultDialog();
 await page.evaluate(()=>{window.__posts=0;window.__waiting=false;const actual=fetch.bind(window);window.fetch=async(url,options)=>{if(options?.method==='POST'&&String(url).startsWith('/api/v1/task-corrections'))window.__posts++;if(String(url)==='/api/v1/native-session'){const r=await actual(url,options);window.__waiting=true;await new Promise(resolve=>window.__release=resolve);return r}return actual(url,options)}});
 await page.click('.operator-correction-dialog button[type=submit]');await page.waitForFunction(()=>window.__waiting===true);
 await page.evaluate(()=>{document.querySelector('.workbench-task-dialog').close();window.__release()});
 await page.waitForFunction(()=>!document.querySelector('.operator-correction-dialog'));
 check('closed-dialog-no-late-post',await page.evaluate(()=>window.__posts===0));
 // Explicit read-only fixture witness; blocked-task UI does not request
 // validation preview on its own. Use the actual top-level Work identity and
 // revision, never a recursive search or an inferred/default revision.
 await page.goto(base+'/?'+new URLSearchParams({lang:'en',theme:'etat',work:cfg.work}));
 await page.waitForFunction(()=>!document.querySelector('#main-content').hasAttribute('aria-busy')&&document.querySelector('#tasks-body tr'));
 const refusalsBeforeWitness=refusals.length;
 const witness=await page.evaluate(async work=>{
  const response=await fetch('/api/v1/planning?'+new URLSearchParams({work}));
  const planning=await response.json();
  if(!response.ok||planning.id!==work||!Number.isSafeInteger(planning.revision)||planning.revision<0)throw Error('fixture-witness-planning-invalid');
  const preview=await fetch('/api/v1/action?'+new URLSearchParams({work,task:'task',revision:planning.revision}));
  const result=await preview.json();
  return {status:preview.status,schema:result.schema_version,code:result.failure?.code};
 },cfg.work);
 check('fixture-review-preview-refuses',witness.status===409&&witness.schema===1&&witness.code==='task-review-submission-required');
 // The fence drains pending response-body reads before checking their records.
 await clientFaultsObserver.finish();
 check('fixture-preview-refusal-observed',refusals.length>refusalsBeforeWitness&&refusals.slice(refusalsBeforeWitness).every(isExpectedRefusalRecord));
 await context.close();

 check('no-page-or-request-errors',errors.length===0);
 check('console-observer-witnesses-present',consoleErrors.filter(e=>e.phase==='witness').length===5);
 check('no-unexpected-console-errors',consoleErrors.every(e=>e.phase==='witness'));
 check('fixture-preview-refusal-witnessed',refusals.length>0&&refusals.every(isExpectedRefusalRecord));
 check('no-unexpected-network-errors',networkErrors.length===0);
 }catch(runError){failure=runError}
 finally{try{await browser?.close()}catch(cleanupError){cleanupErrors.push(cleanupError)}}
 if(failure||cleanupErrors.length){
  const all=failure?[failure,...cleanupErrors]:cleanupErrors;
  throw all.length===1?all[0]:new AggregateError(all,'original and browser cleanup faults preserved');
 }
 fs.writeFileSync(path.join(cfg.output,'result.json'),JSON.stringify({status:'PASS',checks,errors,console_errors:consoleErrors,expected_preview_refusals:refusals,unexpected_network_errors:networkErrors,scope:'protected fixture; no provider, deployment or global acceptance'},null,2)+'\n');
})().catch(error=>{
 const causes=[];const seen=new Set();
 /** Keep every primary/cleanup cause, without printing stdin credentials or
  * URLs. This redacts diagnostics only; it never classifies an error as expected.
  * Cycles terminate explicitly; original Error objects remain unmodified. */
 function collect(value){
  if(seen.has(value))return;seen.add(value);
  const raw=String(value?.stack||value);
  causes.push({sha256:crypto.createHash('sha256').update(raw).digest('hex'),stack:raw.split(cfg.key).join('<fixture-key-redacted>').replace(/\b(?:https?|wss?):\/\/[^\s)]+/g,'<url-redacted>')});
  if(Array.isArray(value?.errors))for(const child of value.errors)collect(child);
  if(value?.cause)collect(value.cause);
 }
 collect(error);
 try{fs.writeFileSync(path.join(cfg.output,'failure.json'),JSON.stringify({status:'FAIL',last_check:lastCheck,checks_passed:checks.length,page_or_request_errors:errors,console_errors:consoleErrors,expected_preview_refusals:refusals,unexpected_network_errors:networkErrors,causes,scope:'content-free event metadata; error stacks redacted; no acceptance'},null,2)+'\n')}
 catch(publicationError){collect(publicationError)}
 for(const cause of causes)console.error(cause.stack);
 process.exitCode=1;
});
