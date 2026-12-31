'use strict';
/** Observer panel in a real browser, on the bytes served by the binary.
 *
 * Started by rust_observer.py --node, which owns the server, the project and the
 * loopback AI double. Two profiles: French, dark, desktop; English, light,
 * mobile. Checks the four answers, inert agent text, log analysis, the exact
 * preview before sending, focus return and absence of horizontal overflow.
 * Screenshots are for a human look; they are not compared here. */
const assert=require('node:assert/strict'),path=require('node:path'),puppeteer=require('puppeteer');
const {OBSERVER_URL:url,OBSERVER_COOKIE:cookie,OBSERVER_WORK:work,OBSERVER_OUTPUT:out}=process.env;
const profiles=[
 {name:'fr-dark-desktop',query:'lang=fr&theme=sombre',width:1280,height:900,open:'Pourquoi ça bloque ?',verdict:'Protection voulue',ask:'Demander à l’IA',log:'Analyser le journal de cet agent',done:'Réponse reçue'},
 {name:'en-light-mobile',query:'lang=en&theme=etat',width:390,height:844,open:'Why is this blocked?',verdict:'Intended protection',ask:'Ask the AI',log:"Analyse this agent's log",done:'Answer received'}];
(async()=>{
 const browser=await puppeteer.launch({headless:true,executablePath:process.env.CHROME_BIN||'/opt/google/chrome/chrome',args:['--no-sandbox'],userDataDir:path.join(out,'browser')});
 try{
  for(const p of profiles){
   const page=await browser.newPage(),errors=[];page.on('pageerror',e=>errors.push(String(e)));
   await page.setViewport({width:p.width,height:p.height});
   const [name,value]=cookie.split('=');await page.setCookie({name,value,url});
   await page.goto(`${url}/?${p.query}&work=${work}`);
   await page.waitForFunction(()=>document.querySelector('#title')?.textContent&&document.querySelector('#observer-open'));
   const click=text=>page.evaluate(t=>{const b=[...document.querySelectorAll('#observer-dialog button')].filter(x=>x.textContent===t&&x.checkVisibility());if(!b.length)throw Error('no visible button '+t);b.at(-1).click()},text);
   const status=text=>page.waitForFunction(t=>document.querySelector('.observer-status').textContent.includes(t),{},text);
   assert.equal(await page.$eval('#observer-open',b=>b.textContent),p.open);
   await page.focus('#observer-open');await page.keyboard.press('Enter');
   await page.waitForSelector('#observer-dialog details[data-subject=agent]');
   assert.equal(await page.$$eval('#observer-dialog details[data-subject=mission][open]',x=>x.length),1);
   await page.screenshot({path:path.join(out,p.name+'-1-sheets.png')});
   await page.$eval('#observer-dialog details[data-subject=agent]',d=>{for(const o of document.querySelectorAll('#observer-dialog details[open]'))o.open=false;d.open=true});
   await click(p.log);await page.waitForFunction(()=>document.querySelector('#observer-dialog details[data-subject=agent] code'));
   const agent=await page.$eval('#observer-dialog details[data-subject=agent]',d=>({text:d.textContent,images:d.querySelectorAll('img').length}));
   assert.match(agent.text,/agent-execution-context-stale/);assert.match(agent.text,/onerror=alert/);assert.equal(agent.images,0,'agent text must stay text');
   await click(p.ask);await page.waitForSelector('.observer-ask select');
   assert.equal(await page.$$eval('.observer-ask button',b=>b.at(-1).disabled),true,'nothing can be sent before the preview');
   await page.$$eval('.observer-ask button',b=>b[0].click());
   await page.waitForFunction(()=>document.querySelector('.observer-ask pre').textContent.includes('Titre Z99'));
   await page.screenshot({path:path.join(out,p.name+'-2-preview.png')});
   await page.$$eval('.observer-ask button',b=>b.at(-1).click());await status(p.done);
   assert.ok(await page.$eval('.observer-ask',(e,v)=>e.textContent.includes(v),p.verdict),'the engine verdict is repeated');
   await page.$eval('.observer-ask>div',e=>e.scrollIntoView({block:'center'}));await page.screenshot({path:path.join(out,p.name+'-3-answer.png')});
   assert.ok(await page.evaluate(()=>{const d=document.querySelector('#observer-dialog');return d.scrollWidth<=d.clientWidth&&d.querySelector('.modal-body').scrollWidth<=d.querySelector('.modal-body').clientWidth}),'no horizontal overflow');
   await page.keyboard.press('Escape');await page.waitForFunction(()=>!document.querySelector('#observer-dialog'));
   assert.equal(await page.evaluate(()=>document.activeElement.id),'observer-open','focus returns to the entry');
   assert.deepEqual(errors,[]);console.log('PASS '+p.name);await page.close();
  }
 }finally{await browser.close()}
})().catch(error=>{console.error(error);process.exitCode=1});
