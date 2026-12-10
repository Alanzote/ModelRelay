import {compare} from './compare-r01.mjs';
import assert from 'node:assert/strict';
const info={instanceReference:'fixture-ref',identifier:'fixture-id',modelKey:'fixture-key'};
const config={fields:[{key:'unknown.hardware',value:{checked:true,value:[1,null,false]}}]};
const fixture=()=>structuredClone({residents:[{info,loadKV:config,basePredictionKV:config}],afterInfo:[info]});
assert.equal(compare(fixture(),fixture(),fixture()).verdict,'PASS');
for(const position of [0,1,2]){
 for(const malformed of ['duplicate','missing','shape']){
  const inputs=[fixture(),fixture(),fixture()],fields=inputs[position].residents[0].loadKV.fields;
  if(malformed==='duplicate') fields.push(structuredClone(fields[0]));
  if(malformed==='missing') delete fields[0].value;
  if(malformed==='shape') fields[0].extra=true;
  assert.throws(()=>compare(...inputs));
 }
}
const mismatch=fixture();mismatch.residents[0].loadKV.fields[0].value=false;
assert.equal(compare(fixture(),mismatch,fixture()).verdict,'FAIL');
const missing=fixture();missing.residents[0].loadKV.fields=[];
assert.equal(compare(fixture(),missing,fixture()).verdict,'FAIL');
const changed=fixture();changed.afterInfo[0].instanceReference='changed';
assert.equal(compare(fixture(),fixture(),changed).verdict,'FAIL');
console.log('R01 comparator synthetic self-test PASS');
