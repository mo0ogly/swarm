'use strict';

/** Activate the visible Admin log shortcut with a real pointer event.
 * Center the control after audit navigation, allow the layout to settle and
 * verify the actual hit target. The dialog is created synchronously by the
 * click handler; a wrong target or missing dialog is a terminal observation,
 * with no retry or unbounded wait for a dialog that was never opened.
 * Diagnostics include only viewport coordinates and boolean DOM observations.
 */
async function openAuthorityLogShortcut(page) {
 const selector='[data-authority-log-jump]';
 await page.$eval(selector, button => button.scrollIntoView({block:'center', inline:'center'}));
 await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
 const pointer=await page.$eval(selector, button => {
  const box=button.getBoundingClientRect();
  const x=box.left+box.width/2, y=box.top+box.height/2;
  const hit=document.elementFromPoint(x,y);
  return {x,y,targeted:button.checkVisibility()&&!button.disabled&&button.contains(hit)};
 });
 if(!pointer.targeted)throw Error('Admin log shortcut pointer is obstructed: '+JSON.stringify(pointer));
 await page.$eval(selector,button=>{
  const probe={trusted:false};
  probe.listener=event=>{probe.trusted=event.isTrusted&&button.contains(event.target)};
  button.__swarmLogShortcutProbe=probe;
  button.addEventListener('click',probe.listener,{capture:true});
 });
 let failure;
 try {
  await page.mouse.click(pointer.x,pointer.y);
  const result=await page.$eval(selector,button=>({
   trusted:button.__swarmLogShortcutProbe.trusted,
   opened:document.querySelector('[data-authority-log-dialog]')?.open===true,
  }));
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
