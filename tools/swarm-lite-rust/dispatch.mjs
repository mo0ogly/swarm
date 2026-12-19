/**
 * Run once in an authorized coordinator. Trusted adapters reread the exact
 * mandate and idle turn, reserve atomically via the Rust CLI, then send through
 * the public host. A resolved thread id acknowledges transport only. On any
 * error reconcile both ledgers and the thread before acting, never retry here.
 */
export async function dispatch(request, io, mode = 'fresh') {
  const {thread, turn, key, revision, reviewer, objective, expected_delivery} = request;
  if (![thread,turn,key,reviewer,objective,expected_delivery].every(v=>typeof v==='string' && v.trim())
      || !Number.isSafeInteger(revision) || revision < 1 || !['fresh','reconciled'].includes(mode))
    throw Error('invalid scope');
  async function check() {
    if (await io.idle(thread,turn) !== true || await io.current(request,mode) !== true)
      throw Error('scope changed, reconcile');
  }
  await check();
  const packet = await io.reserve(mode === 'fresh' ? 'claim' : 'public-handoff',key,revision);
  const e = packet?.envelope;
  if (packet?.thread !== thread || packet.reviewer !== reviewer || e?.schema !== 1
      || e.task !== key || e.revision !== revision || e.objective !== objective
      || e.expected_delivery !== expected_delivery || !Array.isArray(e.upstream)
      || e.upstream.length || Object.keys(e).length !== 6)
    throw Error('packet mismatch, reconcile');
  await check();
  const target = await io.send(thread,{schema:1,task:key,revision,objective,expected_delivery,upstream:[]});
  if (target !== thread) throw Error('uncertain delivery, reconcile');
  return target;
}
