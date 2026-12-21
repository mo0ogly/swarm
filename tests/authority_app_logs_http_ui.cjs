'use strict';

/**
 * Check the app log console through a real authority + engine fixture, without
 * using a live Admin session. Arguments: ENGINE DAEMON FRESH_OUTPUT. TMPDIR and
 * the unique SWARM_LOGS_FIXTURE_TMP must be on the admitted fixture volume.
 * Compares protected asset bytes against source and checks routes/UI together.
 */
const fs=require('node:fs'),path=require('node:path'),net=require('node:net'),{spawn,spawnSync}=require('node:child_process'),{once}=require('node:events'),puppeteer=require('puppeteer');
const {openAuthorityLogShortcut}=require('./authority_log_shortcut.cjs');
if(process.argv.length!==5)throw Error('Usage: authority_app_logs_http_ui.cjs ENGINE_BIN DAEMON_BIN OUTPUT');
const [engineBin,daemonBin,output]=process.argv.slice(2).map(p=>path.resolve(p));
if(fs.existsSync(output))throw Error('Fresh output required');fs.mkdirSync(output,{recursive:true});
const repo=process.cwd();
const scratch=path.resolve(process.env.SWARM_LOGS_FIXTURE_TMP);
if (!fs.statSync(scratch).isDirectory()) throw Error('An existing private fixture area is required');
const dir=fs.mkdtempSync(path.join(scratch,'authority-'));
const env={...process.env,TMPDIR:scratch},checks=[],errors=[],children=[];
const workAdmissionRefusals=[];
const check=(name,ok,detail)=>{checks.push({name,ok:!!ok,detail});if(!ok)throw Error('check failed: '+name+(detail?' '+JSON.stringify(detail):''))};
function run(bin,args,input,actorToken){const r=spawnSync(bin,args,{env:actorToken?{...env,SWARM_TRUST_TOKEN:actorToken}:env,input,encoding:'utf8'});if(r.status!==0)throw Error(args.join(' ')+': '+r.stderr);return r.stdout?JSON.parse(r.stdout):null}
const free=()=>new Promise(res=>{const s=net.createServer();s.listen(0,'127.0.0.1',()=>{const p=s.address().port;s.close(()=>res(p))})});
async function listening(port,child){for(;;){if(child.exitCode!==null||child.signalCode!==null)throw Error('fixture child exited before listen: '+child.exitCode);const ok=await new Promise(res=>{const c=net.connect(port,'127.0.0.1',()=>{c.end();res(true)});c.on('error',()=>res(false))});if(ok)return;await new Promise(r=>setTimeout(r,50))}}
/**
 * Wait for the fixture's authenticated native capabilities before opening the
 * cockpit. Socket bind can precede runtime readiness. Poll transport startup
 * with per-request deadlines and report actual HTTP refusals immediately.
 * The private fixture credential stays in memory and is never traced.
 */
async function engineReady(address,root,child){
 const addressHash=require('node:crypto').createHash('sha256').update(address).digest('hex');
 const keyPath=path.join(root,'.swarm','web-session-'+addressHash.slice(0,16));
 for(;;){
  if(child.exitCode!==null||child.signalCode!==null)throw Error('engine exited before HTTP readiness: '+(child.exitCode??child.signalCode));
  if(fs.existsSync(keyPath)){
   const key=fs.readFileSync(keyPath,'utf8').trim();
   let response;
   try{
    response=await fetch('http://'+address+'/api/v1/native-capabilities',{redirect:'manual',signal:AbortSignal.timeout(1000),
      headers:{Cookie:'swarm_session_'+addressHash.slice(0,12)+'='+key}});
   }catch(error){
    if(error.name!=='TimeoutError'&&!['ECONNREFUSED','ECONNRESET','UND_ERR_SOCKET'].includes(error.cause?.code))throw error;
   }
   if(response){
    if(response.status!==200)throw Error('engine readiness refused: HTTP '+response.status);
    const value=await response.json();
    return value.schema_version===1&&value.profile==='rust-native-http1-observed';
   }
  }
  await new Promise(resolve=>setTimeout(resolve,50));
 }
}
/**
 * Open the exact audit group and require the HTTP response and visible
 * session-table result from that action. Reject terminal errors explicitly.
 * The only retained diagnostics are HTTP status and fixture booleans.
 */
async function openAccessAudit(page, origin, expectedNetwork) {
 const group='details.engine-settings-group:has([data-audit-tab="connections"])';
 const panel=group+' [role="tabpanel"]';
 const action=group+' > summary';
 const state=await page.$eval(group,element=>({open:element.open,tables:element.querySelectorAll('[role="tabpanel"] table').length}));
 if(state.open)throw Error('Audit fixture group was already open');
 if(state.tables)throw Error('Audit fixture group was already populated');
 const [response]=await Promise.all([
  page.waitForResponse(item=>{
   const url=new URL(item.url());
   return url.origin===origin&&url.pathname==='/api/v1/authority/audit/sessions'&&
    url.searchParams.get('page')==='1'&&item.request().method()==='GET';
  }),
  page.locator(action).click(),
 ]);
 if(response.status()!==200)throw Error('Admin access audit sessions: HTTP '+response.status());
 const rendered=await page.waitForFunction((selector,expected)=>{
  const panel=document.querySelector(selector);
  if(!panel?.checkVisibility())return false;
  if(panel.querySelector('.notice.alert'))return 'error';
  const table=panel.querySelector('table');
  if(!table)return false;
  return [...table.querySelectorAll('tbody td')].some(cell=>cell.textContent===expected)?'matched':'missing-network';
 },{},panel,expectedNetwork);
 const outcome=await rendered.jsonValue();
 if(outcome!=='matched')throw Error('Admin access audit did not render the fixture network: '+outcome);
}
(async()=>{let browser,success=false;try{
 const prep=run(daemonBin,['prepare','--dir',dir,'--controller-uid','4242','--admin','ana','--json']);
 fs.writeFileSync(path.join(dir,'configuration/authority.json'),JSON.stringify({schema_version:1,session_absolute_seconds:3600,session_idle_seconds:1800,argon2:{memory_kib:8,passes:1,parallelism:1},relay_body_max_bytes:16777216}));
 const base=['--declaration',prep.declaration,'--pin',prep.pin];
 run(daemonBin,['init','--admin','ana','--display','Ana Admin',...base,'--json'],'ana pass\n');
 const root=path.join(scratch,'root');fs.mkdirSync(root,{mode:0o700});
 const cli=(args,input)=>run(engineBin,['--root',root,...args],input);
 cli(['init','--json']);const shown=cli(['engine-settings','show','--json']);const values={...shown.values,runtime_temporary_directory:scratch,web_access_mode:'authority',web_authority_public_key:prep.assertion_public_key};
 const change={schema_version:shown.schema_version,event_id:'authority-ui',expected_revision:shown.revision,values,reason:'Authority Admin UI fixture',preview_token:''};const input=path.join(root,'change.json');
 fs.writeFileSync(input,JSON.stringify(change));change.preview_token=cli(['engine-settings','preview','--input',input,'--json']).preview_token;fs.writeFileSync(input,JSON.stringify(change));cli(['engine-settings','apply','--input',input,'--json']);
 const adminToken='t301-fixture-admin-private-token';
 const requesterToken='t301-fixture-requester-private-token';
 const approverToken='t301-fixture-approver-private-token';
 const secondAdminToken='t302-fixture-second-admin-private-token';
 const trust=(op,value,token)=>run(engineBin,['--root',root,'--json','trust',op,'--input','-'],
  JSON.stringify({schema_version:1,...value}),token);
 trust('config-apply',{event_id:'t301-config',expected_revision:0,reason:'Isolated Trust audit fixture',
  policy:{mandate_ttl_seconds:3600,unknown_reconcile_seconds:0,evidence_retention_days:7,require_separation:true},
  evidence_signing:{enabled:true,key_ttl_seconds:3600},
  identities:[
   {subject:'admin',token:adminToken,integrity:3,roles:['admin']},
   {subject:'requester',token:requesterToken,integrity:1,roles:['requester']},
   {subject:'approver',token:approverToken,integrity:2,roles:['approver']},
   {subject:'second-admin',token:secondAdminToken,integrity:3,roles:['admin']},
  ]});
 const mandate={mandate_id:'t301-private-mandate',resource:'invoice/t301-private-resource',currency:'EUR',beneficiary:'supplier'};
 check('Trust audit fixture admits mandate',trust('mandate-create',{...mandate,event_id:'t301-mandate',
  subject:'requester',actions:['settle'],max_amount_minor:1000},adminToken).state==='admitted');
 const auditAction=trust('request',{...mandate,event_id:'t301-request',amount_minor:450,
  idempotency_key:'t301-fixture-effect'},requesterToken);
 check('Trust audit fixture creates transaction',auditAction.state==='pending_approval'&&Boolean(auditAction.id));
 const memoryWork=run(engineBin,['--root',root,'--json','work','create','--input','-'],
  JSON.stringify({schema_version:1,event_id:'t305-setup',expected_revision:0,title:'Memory withdrawal fixture',
   objective:'Observe the refusal',scope:'Private test root',criteria:['Keep the existing revision']})).work;
 const [enginePort,frontPort]=[await free(),await free()];
 const engineAddress='127.0.0.1:'+enginePort;
 children.push(spawn(engineBin,['--root',root,'web',engineAddress],{env,stdio:['ignore',fs.openSync(path.join(output,'engine.stdout'),'w'),fs.openSync(path.join(output,'engine.stderr'),'w')]}));
 check('protected engine readiness before Admin starts',await engineReady(engineAddress,root,children.at(-1)));
 children.push(spawn(daemonBin,['serve',...base,'--listen','127.0.0.1:'+frontPort,'--engine','127.0.0.1:'+enginePort],{env,stdio:['ignore',fs.openSync(path.join(output,'daemon.stdout'),'w'),fs.openSync(path.join(output,'daemon.stderr'),'w')]}));await listening(frontPort,children.at(-1));
 const origin='http://127.0.0.1:'+frontPort;
 browser=await puppeteer.launch({headless:true,executablePath:process.env.CHROME_BIN||'/opt/google/chrome/chrome',args:['--no-sandbox']});
 const page=await browser.newPage();page.setDefaultTimeout(0);page.setDefaultNavigationTimeout(0);
 const expectedRefusals=new Map();
 const responseDiagnostics=[];
 page.on('pageerror',e=>errors.push('pageerror: '+e.message));
 page.on('console',m=>{
  if(m.type()!=='error')return;
  const expected=expectedRefusals.get(m.location().url);
  if(expected!==undefined&&m.text().startsWith('Failed to load resource:')&&m.text().includes('status of '+expected))return;
  errors.push('console: '+m.text()+' ('+m.location().url+')')
 });
 page.on('response',r=>{
  if(r.status()<400)return;
  const header=r.headers()['x-authority-failure'];
  errors.push('http: '+r.status()+' '+r.request().method()+' '+r.url()+(header?' ['+header+']':''));
  if(r.status()!==503||new URL(r.url()).pathname!=='/api/v1/works')return;
  const frame=r.request().frame();
  workAdmissionRefusals.push({page:frame?new URL(frame.url()).pathname:null,status:r.status()});
  // Preserve only public codes from this failure boundary, never response bytes.
  const known=new Set(['web-workers-saturated','web-workers-stopping','web-server-stopping',
   'authority-audit-unavailable','authority-entropy','authority-state','busy']);
  responseDiagnostics.push(r.text().then(raw=>{
   let code=raw.trim();
   if(code.startsWith('{')){
    try {const body=JSON.parse(code);code=body.failure?.code??body.error;}
    catch {code=null;}
   }
   errors.push('works-503-code: '+(known.has(code)?code:'unrecognized'));
  },()=>{errors.push('works-503-code: response-unavailable')}));
 });
 await page.setViewport({width:1440,height:960});

 const digest = b => require('node:crypto').createHash('sha256').update(b).digest('hex');
 const sources = [
  ['/native-runtime/authority-admin.js','web/native-authority-admin.js'],
  ['/native-runtime/admin.css','frontend/engine-settings/admin.css'],
  ['/i18n-en.js','web/i18n-en.js'],
 ];
 for (const [url] of sources) {
  const refusal = await fetch(origin+url, {redirect:'manual'});
  check('anonymous protected '+url, [302,303,401,403].includes(refusal.status),refusal.status);
 }
 const reject = await fetch(origin+'/api/v1/mission', {redirect:'manual'});
 check('real anonymous mission refusal', reject.status===401,reject.status);
 const rejectTask = await fetch(origin+'/api/v1/task', {redirect:'manual'});
 check('real anonymous task refusal', rejectTask.status===401,rejectTask.status);
 const deniedHistory = await fetch(origin+'/api/v1/authority/log?position=all', {redirect:'manual'});
 check('anonymous history access is refused', [401,403].includes(deniedHistory.status),deniedHistory.status);
 // Sign in directly to the page whose logs are under examination. Loading the
 // default Cockpit first also starts mission reads in this same browser.
 const signedInPage='/native-runtime.html?lang=fr';
 const login=new URL('/login',origin);
 login.searchParams.set('lang','fr');
 login.searchParams.set('next',signedInPage);
 await page.goto(login.href);
 await page.type('input[name=subject]','ana');await page.type('input[name=password]','ana pass');
 await Promise.all([page.waitForNavigation(),page.click('button[type=submit]')]);
 check('real sign-in',new URL(page.url()).pathname==='/native-runtime.html');
 for (const [url,file] of sources) {
  const result=await page.evaluate(async url=>{const response=await fetch(url);return {status:response.status, bytes:Array.from(new Uint8Array(await response.arrayBuffer()))}},url);
  check('matched protected asset '+url,result.status===200&&digest(Buffer.from(result.bytes))===digest(fs.readFileSync(path.join(repo,file))));
 }
 /** Read one document using the real authenticated browser session. */
 const getLog = query => page.evaluate(async query=>{
  const response=await fetch('/api/v1/authority/log'+query);
  return {status:response.status, body:await response.json()};
 }, query);
 const historyQuery = '?position=all&order=oldest&limit=1&q=identity&minimum_level=warn';
 const firstPage=await getLog(historyQuery);
 const firstRead=firstPage.body;
 check('history enumerates two refused operations',firstPage.status===200&&firstRead.total===2&&firstRead.lines.length===1);
 const nextRead=await getLog(historyQuery+'&offset=1&snapshot='+firstRead.snapshot);
 check('real snapshot reads a distinct next page',nextRead.status===200&&nextRead.body.offset===1&&
  JSON.parse(nextRead.body.lines[0]).operation!==JSON.parse(firstRead.lines[0]).operation);
 const invalidQuery='?position=all&window_bytes=1&q=private-filter-sentinel';
 expectedRefusals.set(origin+'/api/v1/authority/log'+invalidQuery,400);
 const invalid=await getLog(invalidQuery);
 check('invalid window refuses',invalid.status===400&&invalid.body.error==='authority-log-filter-invalid');
 const sameSnapshot=await getLog(historyQuery+'&snapshot='+firstRead.snapshot);
 check('invalid read leaves the journal snapshot intact',sameSnapshot.status===200&&sameSnapshot.body.snapshot===firstRead.snapshot);
 const startup=await getLog('?position=all&q=authority-service');
 check('Rust daemon startup is visible in the application journal',startup.status===200&&startup.body.lines.some(raw=>{
  const row=JSON.parse(raw);
  return row.component==='swarm-authority'&&row.operation==='serve'&&row.phase==='listening'&&row.level==='info';
 }));
 await fetch(origin+'/api/v1/mission', {redirect:'manual'});
 const staleQuery=historyQuery+'&offset=1&snapshot='+firstRead.snapshot;
 expectedRefusals.set(origin+'/api/v1/authority/log'+staleQuery,409);
 const expired=await getLog(staleQuery);
 check('append invalidates a real snapshot',expired.status===409&&expired.body.error==='authority-log-snapshot-stale');
 const logStderr=fs.readFileSync(path.join(output,'daemon.stderr'),'utf8');
 const refusals=logStderr.split('\n').filter(line=>line.startsWith('{')).map(JSON.parse)
  .filter(row=>row.component==='swarm-authority'&&row.operation==='read-history');
 check('Rust reports structured invalid and stale reads out of band',[
  [400,'authority-log-filter-invalid'],[409,'authority-log-snapshot-stale'],
 ].every(([status,code])=>refusals.some(row=>row.status===status&&row.code===code&&row.level==='warn'&&row.phase==='refused')));
 check('diagnostics omit filter text and the snapshot value',!logStderr.includes('private-filter-sentinel')&&!logStderr.includes(firstRead.snapshot));
 await page.waitForSelector('[data-native-view="admin"]');
 await page.click('[data-native-view="admin"]');
 await page.waitForSelector('[data-authority-log-jump]',{visible:true});
 const beforeRead=await getLog('?position=all');
 const relayRead=await page.evaluate(async()=> (await fetch('/api/v1/log-read-policy')).status);
 const afterRead=await getLog('?position=all');
 const unchangedSnapshot=beforeRead.body.snapshot===afterRead.body.snapshot;
 check('successful background reads keep the Info log snapshot stable',relayRead===200&&unchangedSnapshot,
  {relayRead,unchangedSnapshot});

 const filteredAudit=await page.evaluate(async()=>{
  const get=async suffix=>{
   const response=await fetch('/api/v1/authority/audit/'+suffix);
   if(!response.ok)throw Error('Audit returned '+response.status);
   return response.json();
  };
  return {
   session:await get('sessions?subject=ana'),
   blank:await get('dashboard?subject=absent-fixture'),
   export:await get('sessions?subject=ana&format=json'),
  };
 });
 check('audit data shows the observed TCP peer and network',filteredAudit.session.sessions.some(row=>
  row.peer_ips.includes('127.0.0.1')&&row.networks.includes('127.0.0.0/24')));
 check('audit dashboard and export use the session filter',filteredAudit.blank.kpis.sign_ins===0&&
  filteredAudit.blank.total===0&&filteredAudit.export.total===filteredAudit.session.total);
 await openAccessAudit(page,origin,'127.0.0.0/24');
 check('authorized audit table renders the recorded network',true);
 // Use a stable, visible shortcut after audit navigation scrolls the page.
 await openAuthorityLogShortcut(page);
 const dialog='[data-authority-log-dialog]';
 const query='[data-authority-log-search]';
 const journalTab='[data-authority-log-journal-tab]', rotationTab='[data-authority-log-rotation-tab]';
 await page.waitForSelector(dialog,{visible:true});
 const logReady=await page.waitForFunction((dialog, query)=>{
  const root=document.querySelector(dialog);
  if(root?.querySelector('[data-authority-log-status].alert')?.checkVisibility())return 'load-error';
  return root?.querySelector(query)?.checkVisibility() ? 'ready' : false;
 },{},dialog,query);
 if(await logReady.jsonValue()!=='ready')throw Error('Admin application log dialog reported a load error');
 check('Journal opens by default with rotation in a separate tab',
  await page.$eval(journalTab,tab=>tab.getAttribute('aria-selected')==='true')&&
  !await page.$eval('[data-authority-log-rotation]',metrics=>metrics.checkVisibility()));
 await page.click(rotationTab);
 await page.waitForSelector('[data-authority-log-rotation] progress',{visible:true});
 check('rotation metrics appear in the authenticated console',await page.$eval('[data-authority-log-rotation] progress',bar=>bar.value>0&&bar.max>=bar.value));
 await page.click(journalTab);
 const auditUrl='/api/v1/trust-actions?action=audit-transaction';
 expectedRefusals.set(origin+auditUrl,403);
 const auditRead=await page.evaluate(async({auditUrl,adminToken,requesterToken,actionId})=>{
  const csrf=(await (await fetch('/api/v1/native-session')).json()).csrf_token;
  const submit=async token=>{
   const r=await fetch(auditUrl,{method:'POST',headers:{'Content-Type':'application/json',
    'X-Swarm-CSRF':csrf,Authorization:'Bearer '+token},body:JSON.stringify({action_id:actionId})});
   return {status:r.status,body:await r.json()};
  };
  return {allowed:await submit(adminToken),denied:await submit(requesterToken)};
 },{auditUrl,adminToken,requesterToken,actionId:auditAction.id});
 check('Trust audit succeeds and returns recorded receipt',auditRead.allowed.status===200&&
  auditRead.allowed.body.access_recorded&&Boolean(auditRead.allowed.body.report_prefix_hash));
 check('Trust audit refusal comes from the engine',auditRead.denied.status===403&&
  auditRead.denied.body.failure?.code==='authorization_required');
 const log=await getLog('?position=all&q=trust-audit-transaction');
 const trustRows=log.body.lines.map(line=>JSON.parse(line));
 const done=trustRows.filter(row=>row.operation==='trust-audit-transaction'&&row.phase==='engine-reply');
 check('Trust audit outcomes are correlated Info and Warn rows',log.status===200&&done.length===2&&
  done.some(row=>row.status===200&&row.level==='info')&&
  done.some(row=>row.status===403&&row.level==='warn'&&row.code==='authorization_required')&&
  done.every(row=>Boolean(row.request_id))&&new Set(done.map(row=>row.request_id)).size===2);
 check('Trust audit diagnostics omit tokens, request values and report',[
  adminToken,requesterToken,approverToken,auditAction.id,mandate.resource,auditRead.allowed.body.report_base64,
 ].every(value=>typeof value==='string'&&value.length>0&&log.body.lines.every(line=>!line.includes(value))));
 /** Submit the actual Admin filter and return rendered cells for one operation
  * once its HTTP response has been processed. Empty results fail at the caller. */
 async function renderedOutcomeRows(operation){
  await Promise.all([
   page.waitForResponse(response=>response.url().includes('/api/v1/authority/log?')&&
    new URL(response.url()).searchParams.get('q')===operation),
   page.$eval(query,(input,label)=>{input.value=label;input.form.requestSubmit()},operation),
  ]);
  const rows=await page.waitForFunction(label=>{
   const root=document.querySelector('[data-authority-log-results]');
   if(root.getAttribute('aria-busy')!=='false')return false;
   return [...root.querySelectorAll('tbody tr')].filter(row=>
    row.cells[6]?.textContent===label).map(row=>[1,3,4,5].map(i=>row.cells[i].textContent));
  },{},operation);
  return rows.jsonValue();
 }
 const trustCells=await renderedOutcomeRows('trust-audit-transaction');
 check('Trust audit Info and Warn are visible in Admin',trustCells.some(([level,phase,,status])=>
  level==='info'&&phase==='engine-reply'&&status==='200')&&trustCells.some(([level,phase,code,status])=>
  level==='warn'&&phase==='engine-reply'&&status==='403'&&code==='authorization_required'));
 const checkpointUrl='/api/v1/trust-actions?action=public-verify-checkpoint';
 const anchorUrl='/api/v1/trust-actions?action=public-anchor';
 expectedRefusals.set(origin+checkpointUrl,409);
 expectedRefusals.set(origin+anchorUrl,500);
 const checkpointChecks=await page.evaluate(async({adminToken,secondAdminToken,checkpointUrl,anchorUrl})=>{
  const csrf=(await (await fetch('/api/v1/native-session')).json()).csrf_token;
  const send=async(url,body,token)=>{
   const headers={'Content-Type':'application/json','X-Swarm-CSRF':csrf};
   if(token)headers.Authorization='Bearer '+token;
   const response=await fetch(url,{method:'POST',headers,body:JSON.stringify(body)});
   return {status:response.status,body:await response.json()};
  };
  const trustUrl='/api/v1/trust-actions?action=';
  const unavailable=await send(anchorUrl,{},adminToken);
  const prepare=await send(trustUrl+'evidence-key-prepare',{schema_version:1,event_id:'t302-prepare',
   expected_registry_revision:0,reason:'Prepare an isolated fixture key'},adminToken);
  if(prepare.status!==200)throw Error('Fixture key preparation returned '+prepare.status);
  const keyId=prepare.body.key_id;
  const activate=await send(trustUrl+'evidence-key-activate',{schema_version:1,event_id:'t302-activate',
   expected_registry_revision:1,key_id:keyId,reason:'Second fixture administrator activates key'},secondAdminToken);
  if(activate.status!==200)throw Error('Fixture key activation returned '+activate.status);
  const trustedKey=activate.body.registry.keys[keyId];
  const read=await send(anchorUrl,{},adminToken);
  if(read.status!==200)throw Error('Fixture anchor returned '+read.status);
  const decode=raw=>{
   const bytes=Uint8Array.from(atob(raw.replace(/-/g,'+').replace(/_/g,'/')),c=>c.charCodeAt(0));
   return JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes));
  };
  const proof={export:decode(read.body.export_base64),anchor:decode(read.body.anchor_base64),trusted_key:trustedKey};
  // Same-chain proof in a fixture. Operational custody and acquisition are separate.
  const missing=await send(checkpointUrl,proof);
  const verified=await send(checkpointUrl,{...proof,trusted_checkpoint:{anchor:proof.anchor,trusted_key:trustedKey}});
  return {missing,verified,anchorBytes:read.body.anchor_base64,exportBytes:read.body.export_base64,
   signature:proof.anchor.signature,keyId,unavailable};
 },{adminToken,secondAdminToken,checkpointUrl,anchorUrl});
 check('Public anchor reports missing signing key without a bundle',checkpointChecks.unavailable.status===500&&
  checkpointChecks.unavailable.body.failure?.code==='trust-signing-key-absent'&&
  !('anchor_base64' in checkpointChecks.unavailable.body));
 const anchorLog=await getLog('?position=all&q=trust-public-anchor');
 const anchorRows=anchorLog.body.lines.map(line=>JSON.parse(line)).filter(row=>
  row.operation==='trust-public-anchor'&&row.phase==='engine-reply');
 check('Public anchor diagnostics correlate the issue and unavailable key',anchorLog.status===200&&anchorRows.length===2&&
  anchorRows.some(row=>row.level==='info'&&row.status===200)&&
  anchorRows.some(row=>row.level==='critical'&&row.status===500&&row.code==='trust-signing-key-absent')&&
  anchorRows.every(row=>Boolean(row.request_id))&&new Set(anchorRows.map(row=>row.request_id)).size===2);
 check('Public anchor diagnostics omit proof material',[
  adminToken,secondAdminToken,checkpointChecks.anchorBytes,checkpointChecks.exportBytes,
  checkpointChecks.signature,checkpointChecks.keyId,
 ].every(value=>typeof value==='string'&&value.length>0&&anchorLog.body.lines.every(line=>!line.includes(value))));
 const anchorCells=await renderedOutcomeRows('trust-public-anchor');
 check('Public anchor Info and Critical are visible in Admin',anchorCells.some(([level,phase,,status])=>
  level==='info'&&phase==='engine-reply'&&status==='200')&&anchorCells.some(([level,phase,code,status])=>
  level==='critical'&&phase==='engine-reply'&&status==='500'&&code==='trust-signing-key-absent'));
 check('Strict checkpoint returns verified or explicit refusal',checkpointChecks.verified.status===200&&
  checkpointChecks.verified.body.checkpoint_verified===true&&checkpointChecks.missing.status===409&&
  checkpointChecks.missing.body.failure?.reason==='trust-public-checkpoint-required');
 const checkpointLog=await getLog('?position=all&q=trust-public-verify-checkpoint');
 const checkpointRows=checkpointLog.body.lines.map(line=>JSON.parse(line)).filter(row=>
  row.operation==='trust-public-verify-checkpoint'&&row.phase==='engine-reply');
 check('Strict checkpoint diagnostics retain correlation and safe code',checkpointLog.status===200&&checkpointRows.length===2&&
  checkpointRows.some(row=>row.level==='info'&&row.status===200)&&
  checkpointRows.some(row=>row.level==='warn'&&row.status===409&&row.code==='trust-proof-integrity')&&
  checkpointRows.every(row=>Boolean(row.request_id))&&new Set(checkpointRows.map(row=>row.request_id)).size===2);
 check('Strict checkpoint diagnostics omit proof material',[
  checkpointChecks.anchorBytes,checkpointChecks.exportBytes,checkpointChecks.signature,checkpointChecks.keyId,
 ].every(value=>typeof value==='string'&&value.length>0&&checkpointLog.body.lines.every(line=>!line.includes(value))));
 const checkpointCells=await renderedOutcomeRows('trust-public-verify-checkpoint');
 check('Strict checkpoint Info and Warn are visible in Admin',checkpointCells.some(([level,phase,,status])=>
  level==='info'&&phase==='engine-reply'&&status==='200')&&checkpointCells.some(([level,phase,code,status])=>
  level==='warn'&&phase==='engine-reply'&&status==='409'&&code==='trust-proof-integrity'));
 const withdrawUrl='/api/v1/project-memory?action=withdraw';
 const withdrawal={schema_version:1,event_id:'t305-withdraw',expected_revision:memoryWork.revision,
  work:memoryWork.id,id:'memory-fixture-private-id',reason:'memory-fixture-private-reason'};
 expectedRefusals.set(origin+withdrawUrl,400);
 const memoryRefusal=await page.evaluate(async({withdrawUrl,withdrawal})=>{
  const csrf=(await (await fetch('/api/v1/native-session')).json()).csrf_token;
  const response=await fetch(withdrawUrl,{method:'POST',headers:{'Content-Type':'application/json',
   'X-Swarm-CSRF':csrf},body:JSON.stringify(withdrawal)});
  return {status:response.status,body:await response.json()};
 },{withdrawUrl,withdrawal});
 check('Unknown memory withdrawal is refused by the engine',memoryRefusal.status===400&&
  memoryRefusal.body.failure?.code==='project-memory-refused');
 const memoryLog=await getLog('?position=all&q=project-memory-withdraw');
 const memoryRows=memoryLog.body.lines.map(line=>JSON.parse(line)).filter(row=>
  row.operation==='project-memory-withdraw'&&row.phase==='engine-reply');
 check('Memory withdrawal refusal is correlated without request contents',memoryLog.status===200&&
  memoryRows.length===1&&memoryRows[0].status===400&&memoryRows[0].level==='warn'&&
  memoryRows[0].code==='project-memory-refused'&&Boolean(memoryRows[0].request_id)&&
  [withdrawal.id,withdrawal.reason,withdrawal.work].every(value=>memoryLog.body.lines.every(line=>!line.includes(value))));
 const memoryCells=await renderedOutcomeRows('project-memory-withdraw');
 check('Memory withdrawal Warn is visible in Admin',memoryCells.some(([level,phase,code,status])=>
  level==='warn'&&phase==='engine-reply'&&status==='400'&&code==='project-memory-refused'));
 const memoryCliArgs=['--root',root,'--json','memory'];
 const refusedCli=spawnSync(engineBin,[...memoryCliArgs,'withdraw',memoryWork.id,'--input','-'],
  {env,input:JSON.stringify({...withdrawal,event_id:'t305-withdraw-cli'}),encoding:'utf8'});
 check('Memory withdrawal refuses on stderr only',refusedCli.status===2&&refusedCli.stdout===''&&
  JSON.parse(refusedCli.stderr).failure?.code==='project-memory-refused'&&
  !refusedCli.stderr.includes(withdrawal.id)&&!refusedCli.stderr.includes(withdrawal.reason));
 const listedCli=spawnSync(engineBin,[...memoryCliArgs,'list'],{env,encoding:'utf8'});
 check('Memory catalogue writes successful JSON on stdout only',listedCli.status===0&&
  listedCli.stderr===''&&Array.isArray(JSON.parse(listedCli.stdout).entries));
 const reread=cli(['work','show',memoryWork.id,'--json']).work;
 check('Memory refusals preserve the work revision and catalogue',reread.revision===memoryWork.revision&&
  JSON.stringify(reread.project_memory)===JSON.stringify(memoryWork.project_memory));
 await page.$eval(query,input=>{input.value=''});
 const logged = await page.evaluate(async () => {
  const response=await fetch('/api/v1/authority/log?level=warn&q=identity');
  return {status:response.status, rows:(await response.json()).lines.map(raw=>JSON.parse(raw))};
 });
 check('refusal was recorded by real daemon',logged.status===200&&logged.rows.some(row=>row.phase==='identity'&&row.status===401&&row.operation==='mission'));
 await page.type(query,'identity');
 await page.select('[data-authority-log-level]','warn');
 await page.focus(query);await page.keyboard.press('Enter');
 await page.waitForFunction(()=>[...document.querySelectorAll('[data-authority-log-results] tbody tr')].some(row=>row.cells[1].textContent==='warn'&&row.cells[3].textContent==='identity'&&row.cells[5].textContent==='401'));
 check('refusal visible through real authenticated UI',true);
 check('search terms are highlighted in rendered Rust rows',await page.$eval('[data-authority-log-results] tbody tr',row=>
  [...row.querySelectorAll('mark')].map(mark=>mark.textContent).join(',')==='identity,identity'));
 await page.$eval('[data-authority-log-options]',options=>{options.open=true});
 await page.select('[data-authority-log-position]','all');
 await page.$eval('[data-authority-log-rows]',field=>{field.value='1';field.form.requestSubmit()});
 await page.waitForFunction(()=>!document.querySelector('[data-authority-log-next-page]').disabled);
 await page.click('[data-authority-log-next-page]');
 await page.waitForFunction(()=>document.querySelector('[data-authority-log-status]').textContent.includes('2 à 2'));
 check('real browser pages retained events',true);
 await page.click('[data-authority-log-next-match]');
 check('real occurrence is focused',await page.evaluate(()=>document.activeElement.classList.contains('authority-log-match')));
 await page.select('[data-authority-log-source]','archives');
 await page.$eval(query,field=>field.form.requestSubmit());
 await page.waitForFunction(()=>document.querySelector('[data-authority-log-status]').textContent.includes('0 ligne'));
 check('empty archives are distinguished from a filtered-out result',await page.$eval('[data-authority-log-results]',e=>e.textContent.includes('Aucune archive conservée.')));
 await page.click('[data-authority-log-filter-source]');
 await page.waitForFunction(()=>document.querySelector('[data-authority-log-results] tbody tr'));
 check('removing the source chip retained the other filters',await page.$eval(query,field=>field.value==='identity')&&
  await page.$eval('[data-authority-log-level]',field=>field.value==='warn'));
 await page.select('[data-authority-log-source]','active');
 await page.$eval(query,field=>field.form.requestSubmit());
 await page.waitForFunction(()=>document.querySelector('[data-authority-log-results] tbody tr'));
 check('active log origin is visible',await page.$eval('[data-authority-log-results] tbody tr',row=>row.cells[7].textContent==='Journal actif'));
 const threshold='[data-authority-log-setting="max_bytes"]';
 await page.click(rotationTab);
 await page.$eval(threshold,control=>{control.value='256'});
 await page.$eval('[data-authority-log-save]',button=>button.click());
 await page.waitForFunction(()=>document.querySelector('[data-authority-log-save]').parentElement.nextElementSibling.textContent.includes('enregistrés'));
 const saved=await page.evaluate(async()=>(await fetch('/api/v1/authority/config')).json());
 check('rotation policy saved through the UI',saved.config.diagnostics.max_bytes===256);
 // Six synthetic, fixed-size relay events cross the fixture's 256-byte trigger.
 for(let index=0;index<6;index++){
  const refused=await fetch(origin+'/api/v1/mission',{redirect:'manual'});
  if(refused.status!==401)throw Error('fixture stopped producing authorization refusals');
 }
 const archive=await getLog('?position=all&source=archives&limit=1&minimum_level=warn');
 check('rotation retains archived bytes',archive.status===200&&archive.body.archives>0&&
  archive.body.rotation.archived_bytes>0&&archive.body.rotation.last_rotation_at>0);
 await page.click(journalTab);
 await page.select('[data-authority-log-source]','archives');
 await page.$eval(query,field=>field.form.requestSubmit());
 await page.waitForFunction(()=>document.querySelector('[data-authority-log-results] tbody tr')?.cells[7].textContent.startsWith('Archive du'));
 check('real archive origin and rotation are visible',true);
 await page.click('[data-authority-log-refresh]');
 await page.waitForFunction(()=>document.querySelector('[data-authority-log-results]').getAttribute('aria-busy')==='false');
 check('refresh retained criteria',await page.$eval(query,input=>input.value==='identity'));
 for (const lang of ['fr','en']) {
  if (lang==='en') {
   await page.goto(origin+'/native-runtime.html?lang=en');
   await page.click('[data-native-view="admin"]'); await page.waitForSelector('[data-authority-log-jump]',{visible:true}); await openAuthorityLogShortcut(page);
  }
  const selector='[data-authority-log-refresh]';
  await page.waitForSelector(selector,{visible:true});
  check('render language '+lang,(await page.$eval(selector,element=>element.textContent))===(lang==='en'?'Refresh':'Actualiser'));
  for (const theme of ['etat','sombre']) {
   await page.evaluate(theme=>document.documentElement.dataset.theme=theme,theme);
   await page.setViewport({width:390,height:844});
   check('no page overflow '+lang+' '+theme,await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
   const view=await page.$('[data-authority-log-dialog]');
   await view.screenshot({path:path.join(output,lang+'-'+theme+'.png')});
  }
 }
 await page.keyboard.press('Escape');
 await page.waitForFunction(()=>!document.querySelector('[data-authority-log-dialog]'));
 check('Escape returns to Admin shortcut',await page.evaluate(()=>document.activeElement.hasAttribute('data-authority-log-jump')));
 await Promise.all(responseDiagnostics);
 check('work list has no admission failure',!errors.some(error=>error.startsWith('works-503-code:')));
 // Finish the observed UI session before intentionally shutting down its relay.
 await page.close();
 const oldDaemon=children.at(-1), exited=once(oldDaemon,'exit');
 oldDaemon.kill('SIGINT');
 await exited;
 const restarted=spawn(daemonBin,['serve',...base,'--listen','127.0.0.1:'+frontPort,'--engine',engineAddress],
  {env,stdio:['ignore',fs.openSync(path.join(output,'restarted.stdout'),'w'),fs.openSync(path.join(output,'restarted.stderr'),'w')]});
 children.push(restarted);await listening(frontPort,restarted);
 const restartedPage=await browser.newPage();
 const restartedLogin=await restartedPage.goto(origin+'/login?lang=fr');
 if(restartedLogin.url().includes('/login')){
  await restartedPage.type('input[name=subject]','ana');await restartedPage.type('input[name=password]','ana pass');
  await Promise.all([restartedPage.waitForNavigation(),restartedPage.click('button[type=submit]')]);
 }
 const reopenedConfig=await restartedPage.evaluate(async()=>(await fetch('/api/v1/authority/config')).json());
 check('Authority reopens the configured log level and rotation after restart',
  reopenedConfig.config?.log_level==='info'&&reopenedConfig.config?.diagnostics.max_bytes===256);
 check('no page errors',!errors.some(error=>error.startsWith('pageerror:')||error.startsWith('console:')));
 success=true;
}catch(error){console.error(error.stack||error);process.exitCode=1}
finally{
 if(browser)await browser.close();
 for(const child of children)child.kill('SIGINT');
 fs.writeFileSync(path.join(output,'checks.json'),JSON.stringify({success,checks,errors,workAdmissionRefusals},null,2)+'\n');
 if(success)console.log('PASS AUTHORITY_APPLICATION_LOGS_AUTHENTICATED '+checks.length);
}})();
