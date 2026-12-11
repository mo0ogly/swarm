'use strict';
/** Real protected cockpit regression, private provider-free fixture. No global
 * or page watchdog. Credentials arrive on stdin and are never reported. */
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),assert=require('node:assert/strict'),puppeteer=require('puppeteer');
const cfg=JSON.parse(fs.readFileSync(0,'utf8')),checks=[],errors=[],consoleErrors=[];
function check(name,ok){assert(ok,name);checks.push(name);console.log('PASS '+name)}
/** Observe error events without retaining console text, arguments, URLs or
 * credentials. The witness runs on a blank page before any product request;
 * later console errors belong to the normal path and fail the recipe. */
function observeConsole(page,label){
 let phase='normal';
 page.on('console',message=>{if(message.type()==='error')consoleErrors.push({label,phase,kind:'console-error'})});
 return async()=>{
  phase='witness';const before=consoleErrors.length;
  const seen=new Promise(resolve=>page.once('console',message=>resolve(message.type())));
  await page.evaluate(()=>console.error('operator-correction-console-witness'));
  const kind=await seen;
  check(label+'-console-error-witness',kind==='error'&&consoleErrors.length===before+1&&consoleErrors.at(-1).phase==='witness');
  phase='normal';
 };
}
(async()=>{let browser;try{
 browser=await puppeteer.launch({headless:true,executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',timeout:0,protocolTimeout:0,userDataDir:path.join(cfg.root,'browser-corrections'),args:['--no-sandbox']});
 for(const lang of ['fr','en'])for(const theme of ['etat','sombre']){
  const label=lang+'-'+theme,context=await browser.createBrowserContext(),page=await context.newPage(),base='http://'+cfg.address;
  page.setDefaultTimeout(0);page.setDefaultNavigationTimeout(0);page.on('pageerror',()=>errors.push({label,kind:'page-error'}));page.on('requestfailed',()=>errors.push({label,kind:'request-failed'}));
  await observeConsole(page,label)();
  await context.setCookie({name:'swarm_session_'+crypto.createHash('sha256').update(cfg.address).digest('hex').slice(0,12),value:cfg.key,url:base,httpOnly:true,sameSite:'Strict'});
  await page.setViewport({width:390,height:900});
  console.log('RUN '+label+' page');await page.goto(base+'/?'+new URLSearchParams({lang,theme,work:cfg.work}));
  await page.waitForFunction(()=>!document.querySelector('#main-content').hasAttribute('aria-busy')&&document.querySelector('#tasks-body tr'));
  await page.click('[data-summary="alert"] button');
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
  await context.close();
 }
 // Marked client transport faults on the same real protected fixture. They
 // never change server policy or retry mutations; successful requests still
 // traverse the actual route and Root.
 const context=await browser.createBrowserContext(),page=await context.newPage(),base='http://'+cfg.address;
 page.setDefaultTimeout(0);page.setDefaultNavigationTimeout(0);page.on('pageerror',()=>errors.push({label:'client-faults',kind:'page-error'}));
 await observeConsole(page,'client-faults')();
 await context.setCookie({name:'swarm_session_'+crypto.createHash('sha256').update(cfg.address).digest('hex').slice(0,12),value:cfg.key,url:base,httpOnly:true,sameSite:'Strict'});
 async function openFaultDialog(){
  await page.goto(base+'/?'+new URLSearchParams({lang:'en',theme:'etat',work:cfg.work}));
  await page.waitForFunction(()=>!document.querySelector('#main-content').hasAttribute('aria-busy')&&document.querySelector('#tasks-body tr'));
  await page.click('[data-summary="alert"] button');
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
 await page.waitForFunction(()=>!document.querySelector('#main-content').hasAttribute('aria-busy')&&document.querySelector('#tasks-body tr'));await page.click('[data-summary="alert"] button');
 await page.waitForSelector('[data-operator-corrections] article button');
 check('post-commit-fault-real-record-observed',await page.$eval('[data-operator-corrections]',e=>e.textContent.includes('Retain this exact correction after failure')));
 await page.click('[data-operator-corrections] article button');await page.waitForFunction(()=>document.querySelector('[data-operator-corrections] > button')?.disabled===false);
 await openFaultDialog();
 await page.evaluate(()=>{window.__posts=0;window.__waiting=false;const actual=fetch.bind(window);window.fetch=async(url,options)=>{if(options?.method==='POST'&&String(url).startsWith('/api/v1/task-corrections'))window.__posts++;if(String(url)==='/api/v1/native-session'){const r=await actual(url,options);window.__waiting=true;await new Promise(resolve=>window.__release=resolve);return r}return actual(url,options)}});
 await page.click('.operator-correction-dialog button[type=submit]');await page.waitForFunction(()=>window.__waiting===true);
 await page.evaluate(()=>{document.querySelector('.workbench-task-dialog').close();window.__release()});
 await page.waitForFunction(()=>!document.querySelector('.operator-correction-dialog'));
 check('closed-dialog-no-late-post',await page.evaluate(()=>window.__posts===0));
 await context.close();

 check('no-page-or-request-errors',errors.length===0);
 check('console-observer-witnesses-present',consoleErrors.filter(e=>e.phase==='witness').length===5);
 check('no-unexpected-console-errors',consoleErrors.every(e=>e.phase==='witness'));
 fs.writeFileSync(path.join(cfg.output,'result.json'),JSON.stringify({status:'PASS',checks,errors,console_errors:consoleErrors,scope:'protected fixture; no provider, deployment or global acceptance'},null,2)+'\n');
}finally{await browser?.close()}})().catch(e=>{console.error(e.stack);process.exitCode=1});
