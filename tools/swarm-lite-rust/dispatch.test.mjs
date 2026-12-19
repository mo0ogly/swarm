import assert from 'node:assert/strict';
import {dispatch} from './dispatch.mjs';
const request = {thread:'target',turn:'end',key:'key',revision:1,reviewer:'reviewer',objective:'scope',expected_delivery:'report'};
const packet = {thread:'target',reviewer:'reviewer',envelope:{task:'key',schema:1,revision:1,objective:'scope',expected_delivery:'report',upstream:[]}};
let sends = 0, claims = 0;
const io = {current:async()=>true, idle:async()=>true,
  reserve:async op=>{assert.equal(op,'claim'); if(claims++) throw Error('duplicate');return packet},
  send:async thread=>{sends++;return thread}};
await assert.rejects(dispatch(request,{...io,idle:async()=>false}), /scope/);
assert.equal(claims,0);
await assert.rejects(dispatch(request,{...io,reserve:async()=>({...packet,thread:'wrong'})}),/packet/);
await assert.rejects(dispatch(request,{...io,reserve:async()=>({...packet,envelope:{...packet.envelope,token:'private'}})}),/packet/);
let checks=0;
await assert.rejects(dispatch(request,{...io,current:async()=>++checks===1,reserve:async()=>packet}),/scope/);
assert.equal(sends,0);
assert.equal(await dispatch(request,io),'target');
await assert.rejects(dispatch(request,io),/duplicate/);
assert.equal(sends,1);
await assert.rejects(dispatch(request,{...io,reserve:async op=>{assert.equal(op,'public-handoff');return packet},send:async()=>undefined},'reconciled'),/uncertain/);
console.log('PASS idle, identity, token, withdrawal, dispatch, duplicate, uncertain recovery');
