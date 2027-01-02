'use strict';
/** SWL_ catalogue of Administration in a real browser, on the served bytes.
 *
 * Started by rust_swl_admin.py --node, which owns the server and the project.
 * Four profiles: French and English, dark and light, desktop and mobile. The
 * refused right, the lost session, the outage and the malformed reply are browser doubles: the
 * server itself never produces them here. Screenshots are for a human look. */
const assert=require('node:assert/strict'),path=require('node:path'),puppeteer=require('puppeteer');
const {SWL_URL:url,SWL_COOKIE:cookie,SWL_OUTPUT:out,SWL_LISTED}=process.env,listed=JSON.parse(SWL_LISTED);
const count=stage=>listed.filter(m=>m.stage===stage).length;
const fr={title:'Catalogue des scénarios (SWL)',shown:'scénarios affichés',lite:'Une mesure faite dans Swarm-Lite ne prouve rien pour Swarm.',untested:'n’est pas mesuré',always:'ne se désactive pas',planned:'Contrôle obligatoire prévu',active:'toujours actif',unbuilt:'Pas encore construit.',denied:'Lecture réservée',down:'Catalogue indisponible',retry:'Réessayer'};
const en={title:'Scenario catalogue (SWL)',shown:'scenarios shown',lite:'A measure made in Swarm-Lite proves nothing for Swarm.',untested:'is not measured',always:'cannot be turned off',planned:'Planned mandatory control',active:'always on',unbuilt:'Not built yet.',denied:'Only people who can read',down:'Catalogue unavailable',retry:'Try again'};
const profiles=[['fr','sombre',1360,900,fr],['en','etat',390,844,en],['fr','etat',320,740,fr],['en','sombre',1024,800,en]];
(async()=>{
 const browser=await puppeteer.launch({headless:true,executablePath:process.env.CHROME_BIN||'/opt/google/chrome/chrome',args:['--no-sandbox'],userDataDir:path.join(out,'browser')});
 try{
  for(const [lang,theme,width,height,t]of profiles){
   const page=await browser.newPage(),errors=[],asked=[];let double=null;
   page.on('pageerror',e=>errors.push(String(e)));page.setDefaultTimeout(20000);await page.setViewport({width,height});
   await page.setRequestInterception(true);
   page.on('request',r=>{if(!r.url().endsWith('/api/v1/swl-catalogue'))return r.continue();asked.push(r.method());if(double)r.respond({status:double[0],contentType:'application/json',body:double[1]});else r.continue()});
   const [name,value]=cookie.split('=');await page.setCookie({name,value,url});
   const open=async()=>{await page.goto(`${url}/?lang=${lang}&theme=${theme}&view=admin`);await page.waitForSelector('#swl-catalogue',{visible:true})};
   const text=()=>page.$eval('#swl-catalogue',e=>e.textContent),cards=()=>page.$$eval('.swl-card',l=>l.map(e=>e.dataset.module));
   const fits=async n=>{await page.screenshot({path:path.join(out,[lang,theme,width,n].join('-')+'.png'),fullPage:true});
    assert.deepEqual(await page.evaluate(()=>[document.documentElement,...document.querySelectorAll('#swl-catalogue,#swl-catalogue *')].filter(e=>e.checkVisibility()&&getComputedStyle(e).display!=='inline'&&e.scrollWidth>e.clientWidth+1).map(e=>e.tagName+'.'+e.className)),[],n+': no horizontal overflow')};
   await open();
   assert.equal(await page.$eval('#swl-catalogue>summary',e=>e.textContent),t.title);assert.deepEqual(asked,[],'nothing is read before the opening');
   // Keyboard: the summary opens the section, which reads the catalogue once.
   await page.focus('#swl-catalogue>summary');await page.keyboard.press('Enter');await page.waitForSelector('.swl-card');
   assert.deepEqual(await page.$$eval('.swl-tiles strong',l=>l.map(e=>Number(e.textContent))),[listed.length,count('attached'),count('replayed')]);
   assert.deepEqual(await cards(),listed.filter(m=>m.stage==='attached').map(m=>m.id));
   assert.ok((await text()).includes(t.lite));
   const [status,lead]=await page.evaluate(()=>['.swl-status','.swl-body>p'].map(q=>{const r=document.createRange();r.selectNodeContents(document.querySelector(q));return r.getBoundingClientRect().left}));
   // The marker and the title share the first line of every card, even at 320 px.
   assert.ok(await page.$$eval('.swl-card>summary',l=>l.every(s=>s.querySelector('.swl-title').getBoundingClientRect().top-s.getBoundingClientRect().top<20)),'marker beside the title');
   assert.ok(Math.abs(status-lead)<=2,'the counter is aligned with the text: '+status+' / '+lead);await fits('1-list');
   // An attached mandatory module: no switch, and no claim about a model.
   await page.focus('[data-module=SWL_GW_HORS_PROJET]>summary');await page.keyboard.press('Enter');
   const gw=await page.$eval('[data-module=SWL_GW_HORS_PROJET]',e=>({open:e.open,text:e.textContent,inputs:e.querySelectorAll('input,select,button').length}));
   assert.ok(gw.open&&gw.text.includes(t.untested)&&gw.text.includes(t.always)&&gw.text.includes('agent-execution-workspace-witness-required'));assert.equal(gw.inputs,0);await fits('2-module');
   await page.click('[data-filter=all]');assert.deepEqual(await cards(),listed.map(m=>m.id));
   assert.equal(await page.$eval('[data-filter=all]',e=>e.getAttribute('aria-pressed')),'true');
   // The catalogue includes a mandatory candidate with no attached control.
   const planned=await page.$eval('[data-module=SWL_P002_SECOND_ENVOI]',e=>e.textContent);
   assert.ok(planned.includes(t.planned)&&!planned.includes(t.active)&&!planned.includes(t.always));
   // Search ignores accents and case, and reaches refusal codes.
   await page.type('.swl-search input','SWL_P109_FAUSSE');assert.deepEqual(await cards(),['SWL_P109_FAUSSE_FIN']);
   assert.ok((await page.$eval('.swl-card',e=>e.textContent)).includes(t.unbuilt));assert.ok((await page.$eval('.swl-status',e=>e.textContent)).startsWith('1 / '+listed.length));
   const search=async v=>page.$eval('.swl-search input',(e,x)=>{e.value=x;e.dispatchEvent(new Event('input'))},v);
   await search('agent-execution-workspace-witness-required');assert.ok((await cards()).includes('SWL_GW_HORS_PROJET'));
   await search('introuvable-zz');assert.deepEqual(await cards(),[]);await search('');assert.equal((await cards()).length,listed.length);
   assert.ok(await page.$$eval('#swl-catalogue :is(summary,button,input)',l=>l.filter(e=>e.checkVisibility()).every(e=>e.getBoundingClientRect().height>=44)),'touch targets');
   // Closing and opening again reads nothing more.
   await page.click('#swl-catalogue>summary');await page.click('#swl-catalogue>summary');assert.deepEqual(asked,['GET']);
   for(const [n,reply,message]of [['3-denied',[403,'{"error":"authority-policy-denied","action":"read","reason":"policy-no-grant"}'],t.denied],['3-session',[403,'web-access-refused'],t.down],['4-down',[500,'{"error":"swl-document-invalid"}'],t.down],['5-malformed',[200,'{"schema_version":1,"modules":[]}'],t.down]]){
    double=reply;await open();await page.click('#swl-catalogue>summary');await page.waitForSelector('#swl-catalogue .notice');
    assert.ok((await text()).includes(message),n);assert.deepEqual(await cards(),[]);await fits(n);
    const again=await page.$$eval('.swl-body button',l=>l.map(e=>e.textContent));assert.deepEqual(again,n==='3-denied'?[]:[t.retry]);
   }
   // Recovery by the reader's own gesture, once the cause is gone.
   double=null;await page.click('.swl-body button');await page.waitForSelector('.swl-card');
   assert.deepEqual(errors,[]);await page.close();console.log('SWL_ADMIN_UI',lang,theme,width,'ok');
  }
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exit(1)});
