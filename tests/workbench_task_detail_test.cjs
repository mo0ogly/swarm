'use strict';
/** Exercise the real read-only workbench component in Chromium, without a
 * server, Root, provider or admission. Source override is for a retained
 * before-fix counterexample only. Evidence directory is explicit and fresh;
 * no page/global watchdog or retry is added. Served bytes are tested separately
 * by operator-correction-public, never inferred from this component fixture. */
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),puppeteer=require('puppeteer');
const output=process.argv[2],source=process.argv[3]||path.join(__dirname,'../web/swarm-workbench.js');
if(!output||!path.isAbsolute(output))throw Error('explicit-absolute-component-evidence-required');
fs.mkdirSync(output,{mode:0o700});
const checks=[],faults=[];
function check(name,ok){assert(ok,name);checks.push(name);console.log('PASS '+name)}
(async()=>{let browser,failure;const cleanup=[];try{
 browser=await puppeteer.launch({headless:true,executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',timeout:0,protocolTimeout:0,userDataDir:path.join(output,'profile'),args:['--no-sandbox']});
 const page=await browser.newPage();page.setDefaultTimeout(0);page.setDefaultNavigationTimeout(0);
 page.on('pageerror',()=>faults.push('page-error'));page.on('console',message=>{if(message.type()==='error')faults.push('console-error')});
 await page.setContent('<main id="main-content"><section id="conduite"><div class="conduite-principal"><div class="graph-heading"></div><div id="graph"></div></div></section><div id="stale-host"></div></main>');
 await page.addScriptTag({content:fs.readFileSync(source,'utf8')});
 for(const state of ['intervention','stopped_early','future-state']){
  await page.evaluate(state=>SwarmWorkbench.render({work:{id:'fixture-one',revision:2,tasks:[{id:'task',title:'Recorded task',status:'blocked'}]},mission:{tasks:[{id:'task',state,label:state}]}}),state);
  check(state+'-detail-entry',Boolean(await page.$('[data-task-detail-open="task"]')));
  await page.click('[data-task-detail-open="task"]');
  check(state+'-opens-same-task',await page.$eval('.workbench-task-dialog',element=>element.open&&element.textContent.includes('Recorded task')));
  // Repaint the same Work while the modal stays open: the original opener
  // is disconnected and the new, identity-matching opener must receive focus.
  await page.evaluate(state=>SwarmWorkbench.render({work:{id:'fixture-one',revision:3,tasks:[{id:'task',title:'Recorded task',status:'blocked'}]},mission:{tasks:[{id:'task',state,label:state}]}}),state);
  await page.keyboard.press('Escape');
  await page.waitForFunction(()=>!document.querySelector('.workbench-task-dialog'));
  check(state+'-focus-current-trigger',await page.$eval('[data-task-detail-open="task"]',element=>element===document.activeElement));
 }
 // An old callback kept connected by a host still cannot select a same-ID
 // task belonging to another Work. This uses the real click handler.
 await page.evaluate(()=>{
  const stale=document.querySelector('[data-task-detail-open="task"]');
  SwarmWorkbench.clear('Fixture switch');
  SwarmWorkbench.render({work:{id:'fixture-two',revision:1,tasks:[{id:'task',title:'Other Work task',status:'todo'}]},mission:{tasks:[{id:'task',state:'todo',label:'todo'}]}});
  document.querySelector('#stale-host').append(stale);stale.click();
 });
 check('stale-cross-work-callback-refuses',!(await page.$('.workbench-task-dialog')));
 check('current-work-trigger-remains',await page.$eval('.workbench-inspector [data-task-detail-open="task"]',element=>element.isConnected));
 check('no-component-console-or-page-error',faults.length===0);
 }catch(error){failure=error}
 finally{try{await browser?.close()}catch(error){cleanup.push(error)}}
 if(failure||cleanup.length)throw failure&&cleanup.length?new AggregateError([failure,...cleanup],'component and cleanup causes retained'):failure||cleanup[0];
 fs.writeFileSync(path.join(output,'result.json'),JSON.stringify({status:'PASS',checks,faults,scope:'Real Chromium component only; no served bytes, Root or acceptance'},null,2)+'\n');
})().catch(error=>{
 const causes=[error];
 try{fs.writeFileSync(path.join(output,'failure.json'),JSON.stringify({status:'FAIL',checks,faults,cause:String(error.stack||error)},null,2)+'\n')}
 catch(publication){causes.push(publication)}
 for(const cause of causes)console.error(cause);
 process.exitCode=1;
});
