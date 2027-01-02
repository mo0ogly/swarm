'use strict';

/** Activate the visible Admin log shortcut with one real pointer event.
 * On the native page the engine settings panel sits above the shortcut and
 * grows when its reads finish, which moves the shortcut by several hundred
 * pixels. Wait for the panel's own end-of-read signal (its reload controls are
 * disabled during a read and enabled after success or failure), center the
 * shortcut, then require the same position on two consecutive frames before
 * the click. Pages without this panel have nothing to wait for.
 * Each wait has its own 10 s limit, even when the page timeout is disabled.
 * On expiry the check fails before clicking. The page settings stay unchanged.
 * An obstructed or hidden shortcut, a missing reload control and a click that
 * does not open the dialog are terminal refusals: the click is never retried.
 * The dialog is created synchronously by the click handler. Diagnostics hold
 * only viewport coordinates, the observed displacement and DOM booleans.
 */
async function openAuthorityLogShortcut(page) {
 const selector='[data-authority-log-jump]';
 await (await page.waitForFunction(()=>{
  const settings=document.querySelector('#native-settings-admin');
  if(!settings)return true;
  if(!settings.querySelector('[data-action="reload"]'))throw Error('Engine settings panel has no reload control to observe');
  return [...settings.querySelectorAll('[data-action="reload"],[data-budget-reload]')].every(control=>!control.disabled);
 },{polling:'raf',timeout:10000})).dispose();
 await page.$eval(selector,button=>{
  const probe={trusted:false};
  probe.listener=event=>{probe.trusted=event.isTrusted&&button.contains(event.target)};
  button.__swarmLogShortcutProbe=probe;
  button.addEventListener('click',probe.listener,{capture:true});
  button.scrollIntoView({block:'center',inline:'center'});
 });
 let failure;
 try {
  const settled=await page.waitForFunction(selector=>{
   const button=document.querySelector(selector), probe=button.__swarmLogShortcutProbe;
   const box=button.getBoundingClientRect(), last=probe.box;
   probe.box=box;
   if(!last||['x','y','width','height'].some(key=>box[key]!==last[key]))return false;
   const x=box.left+box.width/2, y=box.top+box.height/2;
   const hit=document.elementFromPoint(x,y);
   return {x,y,targeted:button.checkVisibility()&&!button.disabled&&button.contains(hit)};
  },{polling:'raf',timeout:10000},selector);
  const pointer=await settled.jsonValue();
  if(!pointer.targeted)throw Error('Admin log shortcut pointer is obstructed: '+JSON.stringify(pointer));
  await page.mouse.click(pointer.x,pointer.y);
  const result=await page.$eval(selector,button=>{
   const probe=button.__swarmLogShortcutProbe, box=button.getBoundingClientRect();
   return {
    trusted:probe.trusted,
    opened:document.querySelector('[data-authority-log-dialog]')?.open===true,
    moved:{x:Math.round(box.x-probe.box.x),y:Math.round(box.y-probe.box.y)},
   };
  });
  if(!result.trusted||!result.opened)throw Error('Admin log shortcut activation did not open dialog: '+JSON.stringify(result));
 } catch(error) {
  failure=error;
  throw error;
 } finally {
  try {
   await page.evaluate(selector=>{
    const button=document.querySelector(selector);
    const probe=button?.__swarmLogShortcutProbe;
    if(probe){button.removeEventListener('click',probe.listener,true);delete button.__swarmLogShortcutProbe}
   },selector);
  } catch(cleanup) {
   if(failure)throw new AggregateError([failure,cleanup],'Admin log shortcut activation and cleanup failed');
   throw cleanup;
  }
 }
}

module.exports={openAuthorityLogShortcut};
