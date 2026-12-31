'use strict';
/** Observer kiosk in a real browser, on the bytes served by the binary.
 *
 * Started by rust_observer.py --node, which owns the server, the project and the
 * loopback AI double. Two profiles: French, dark, desktop; English, light,
 * mobile. The first previews the request, sends it, proposes a lesson and
 * accepts it as administrator; the second finds that lesson, sends directly and
 * filters the list. Both check inert agent text, sources, keyboard, focus
 * return and absence of horizontal overflow. Screenshots are for a human look. */
const assert=require('node:assert/strict'),path=require('node:path'),puppeteer=require('puppeteer');
const {OBSERVER_URL:url,OBSERVER_COOKIE:cookie,OBSERVER_WORK:work,OBSERVER_OUTPUT:out}=process.env;
const LESSON='Relire la tâche dans le cockpit, puis relancer.';
const profiles=[
 {name:'fr-dark-desktop',query:'lang=fr&theme=sombre',width:1360,height:900,open:'Pourquoi ça bloque ?',verdict:'Protection voulue',log:'Analyser le journal de cet agent',send:'Envoyer à l’IA',teach:true},
 {name:'en-light-mobile',query:'lang=en&theme=etat',width:390,height:844,open:'Why is this blocked?',verdict:'Intended protection',log:"Analyse this agent's log"}];
(async()=>{
 const browser=await puppeteer.launch({headless:true,executablePath:process.env.CHROME_BIN||'/opt/google/chrome/chrome',args:['--no-sandbox'],userDataDir:path.join(out,'browser')});
 try{
  for(const p of profiles){
   const page=await browser.newPage(),errors=[];page.on('pageerror',e=>errors.push(String(e)));page.setDefaultTimeout(20000);
   await page.setViewport({width:p.width,height:p.height});
   const [name,value]=cookie.split('=');await page.setCookie({name,value,url});
   await page.goto(`${url}/?${p.query}&work=${work}`);
   await page.waitForFunction(()=>document.querySelector('#title')?.textContent&&document.querySelector('#observer-open'));
   const click=text=>page.evaluate(t=>{const b=[...document.querySelectorAll('#observer-dialog button')].filter(x=>x.textContent===t&&x.checkVisibility());if(!b.length)throw Error('no visible button '+t);b.at(-1).click()},text);
   const shot=async n=>{await page.screenshot({path:path.join(out,p.name+'-'+n+'.png')});
    assert.deepEqual(await page.evaluate(()=>['#observer-dialog','.observer-list','.observer-detail','.observer-learning'].filter(q=>{const e=document.querySelector(q);return e.checkVisibility()&&e.scrollWidth>e.clientWidth+1})),[],n+': no horizontal overflow')};
   assert.equal(await page.$eval('#observer-open',b=>b.textContent),p.open);
   await page.focus('#observer-open');await page.keyboard.press('Enter');
   await page.waitForSelector('.observer-subject[data-subject=agent]');
   assert.equal(await page.$eval('.observer-subject[aria-current]',b=>b.dataset.subject),'mission');await shot('1-mission');
   // "/" reaches the search; the arrows walk through the subjects.
   await page.keyboard.press('/');assert.equal(await page.evaluate(()=>document.activeElement.type),'search');
   await page.keyboard.type('introuvable');assert.equal((await page.$$('.observer-subject')).length,1);
   await page.$eval('.observer-list input',e=>{e.value='';e.dispatchEvent(new Event('input'))});
   await page.focus('.observer-subject');await page.keyboard.press('ArrowDown');assert.notEqual(await page.evaluate(()=>document.activeElement.dataset.subject),'mission');
   await page.click('.observer-subject[data-subject=agent]');assert.equal(await page.evaluate(()=>document.activeElement.tagName),'H3');
   await click(p.log);await page.waitForSelector('.observer-detail [data-source=agent-execution-context-stale]');
   const agent=await page.$eval('.observer-detail',d=>({text:d.textContent,images:d.querySelectorAll('img').length,flow:d.querySelectorAll('.observer-flow li').length}));
   assert.match(agent.text,/onerror=alert/);assert.equal(agent.images,0,'agent text must stay text');assert.equal(agent.flow,3);assert.ok(agent.text.includes(p.verdict));
   assert.equal(agent.text.includes(LESSON),!p.teach,'only an accepted lesson is shown');await shot('2-agent');
   await page.waitForSelector('.observer-composer .observer-chip');
   if(!p.teach)await page.click('.observer-options input');
   await page.click('.observer-composer .observer-chip');
   if(p.teach){await page.waitForSelector('[data-draft]');assert.ok(await page.$eval('[data-draft] pre',e=>e.textContent.includes('Titre Z99')));assert.equal((await page.$$('.observer-answer')).length,0,'nothing is sent before the second gesture');await shot('3-preview');await click(p.send)}
   await page.waitForSelector('.observer-answer .observer-source');
   if(!p.teach)assert.ok(await page.$eval('.observer-turn pre',(e,l)=>e.textContent.includes(l),LESSON),'the accepted lesson reaches the AI');
   await page.$eval('.observer-answer',e=>e.scrollIntoView({block:'center'}));await shot('4-answer');
   await page.click('.observer-answer .observer-source');assert.equal(await page.evaluate(()=>document.activeElement.dataset.source),'agent-execution-context-stale');
   if(p.teach){
    await page.$eval('.observer-answer .observer-feedback button:last-of-type',b=>b.click());await page.waitForSelector('.observer-answer form');
    await page.type('.observer-answer form textarea:nth-of-type(1)','Trop vague');await page.$$eval('.observer-answer form textarea',(all,l)=>{all[1].value=l},LESSON);
    await page.$eval('.observer-answer form button[type=submit]',b=>b.click());await page.waitForFunction(()=>/\(L\d+\)/.test(document.querySelector('.observer-answer').textContent));
   }
   await page.click('#observer-tab-1');await page.waitForSelector('.observer-tiles');await shot('5-learning');
   if(p.teach){
    await page.click('[data-lesson] .primary');assert.equal(await page.evaluate(()=>document.activeElement.tagName),'INPUT','a decision needs a reason');
    await page.keyboard.type('Vérifié sur la fiche');await page.click('[data-lesson] .primary');await page.waitForFunction(()=>!document.querySelector('[data-lesson]')&&document.querySelectorAll('.observer-tiles strong')[1].textContent==='1');await shot('6-accepted');
   }
   await page.keyboard.press('Escape');await page.waitForFunction(()=>!document.querySelector('#observer-dialog'));
   assert.equal(await page.evaluate(()=>document.activeElement.id),'observer-open','focus returns to the entry');
   // Without a mission the kiosk still explains a code, and a round trip through Learning reads nothing.
   await page.evaluate(()=>{const host=document.createElement('div');host.innerHTML='<span id=mission-read-mode></span>';document.getElementById('observer-open').remove();document.getElementById('mission-read-mode').remove();document.body.prepend(host);SwarmObserver.mount({selectedWork:()=>''}).click()});
   await page.waitForFunction(()=>document.querySelector('#observer-dialog [name=code]')?.checkVisibility());
   const reads=[];page.on('request',r=>{if(/observer\?work/.test(r.url()))reads.push(r.url())});
   await page.click('#observer-tab-1');await page.waitForSelector('.observer-tiles');await page.click('.observer-form .primary');await page.waitForFunction(()=>/\S/.test(document.querySelector('.observer-status').textContent));await page.click('#observer-tab-0');
   await page.type('#observer-dialog [name=code]','agent-storage-busy');await page.keyboard.press('Enter');await page.waitForSelector('#observer-dialog [data-source=agent-storage-busy]');await shot('7-no-mission');assert.deepEqual(reads,[]);
   assert.deepEqual(errors,[]);console.log('PASS '+p.name);await page.close();
  }
 }finally{await browser.close()}
})().catch(error=>{console.error(error);process.exitCode=1});
