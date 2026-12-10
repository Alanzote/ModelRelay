// Developer evidence comparison only; raw snapshots remain under ignored local/.
import {readFile, writeFile} from 'node:fs/promises';
import {createHash} from 'node:crypto';
import {isDeepStrictEqual} from 'node:util';
import {pathToFileURL} from 'node:url';
const canonical=v=>Array.isArray(v)?v.map(canonical):v&&typeof v==='object'?Object.fromEntries(Object.keys(v).sort().map(k=>[k,canonical(v[k])])):v;
const hash=v=>createHash('sha256').update(JSON.stringify(canonical(v))).digest('hex');
function mapKV(v){
 if(!v||typeof v!=='object'||Array.isArray(v)||Object.keys(v).length!==1||!Array.isArray(v.fields)) throw Error('Invalid KV');
 const keys=new Set();
 for(const field of v.fields){
  if(!field||typeof field!=='object'||Array.isArray(field)||Object.keys(field).length!==2||typeof field.key!=='string'||!field.key||!Object.hasOwn(field,'value')||keys.has(field.key)) throw Error('Invalid KV field');
  keys.add(field.key);
 }
 return Object.fromEntries(v.fields.map(f=>[f.key,f.value]));
}
function identities(values){
 if(!Array.isArray(values)) throw Error('Invalid resident list');
 const refs=new Set();
 return values.map(info=>{
  if(!info||!['instanceReference','identifier','modelKey'].every(k=>typeof info[k]==='string'&&info[k])||refs.has(info.instanceReference)) throw Error('Invalid identity');
  refs.add(info.instanceReference); return [info.instanceReference,info.identifier,info.modelKey];
 }).sort((a,b)=>a[0].localeCompare(b[0]));
}
export function compare(before,rust,after){
 const snapshots=[before,rust,after];
 // Validate every config before comparison; never permit map construction to mask duplicates.
 for(const s of snapshots){
  if(!Array.isArray(s.residents)) throw Error('Invalid snapshot');
  identities(s.residents.map(r=>r.info)); identities(s.afterInfo);
  for(const r of s.residents){mapKV(r.loadKV);mapKV(r.basePredictionKV);}
 }
 const initial=identities(before.residents.map(r=>r.info));
 const stable=snapshots.every(s=>isDeepStrictEqual(identities(s.residents.map(r=>r.info)),initial)&&isDeepStrictEqual(identities(s.afterInfo),initial));
 let parity=stable&&rust.residents.length>0;
 const counts=[];
 for(const resident of rust.residents){
  const peers=[before,after].map(s=>s.residents.find(r=>r.info.instanceReference===resident.info.instanceReference));
  const load=mapKV(resident.loadKV), prediction=mapKV(resident.basePredictionKV);
  const loadParity=peers.every(p=>p&&isDeepStrictEqual(mapKV(p.loadKV),load));
  const predictionParity=peers.every(p=>p&&isDeepStrictEqual(mapKV(p.basePredictionKV),prediction));
  // lastUsedTime and ttlMs are time-varying metadata, not configuration/identity.
  const infoFields=Object.keys(peers[0]?.info??{}).filter(k=>!['lastUsedTime','ttlMs'].includes(k));
  const nativeOnlyResidentFields=Object.keys(resident.info).filter(k=>!Object.hasOwn(peers[0]?.info??{},k));
  const infoParity=peers.every(p=>p&&infoFields.every(k=>isDeepStrictEqual(p.info[k],resident.info[k]))&&Object.keys(p.info).filter(k=>!['lastUsedTime','ttlMs'].includes(k)).length===infoFields.length);
  parity&&=loadParity&&predictionParity&&infoParity;
  counts.push({loadFields:Object.keys(load).length,predictionFields:Object.keys(prediction).length,residentFieldsCompared:infoFields.length,nativeOnlyResidentFields,loadParity,predictionParity,infoParity,loadSHA256:hash(load),predictionSHA256:hash(prediction)});
 }
 return {verdict:parity?'PASS':'FAIL',stableIdentity:stable,residents:rust.residents.length,counts,nonAtomic:true,snapshotSHA256:snapshots.map(hash)};
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
 try {
  const root='local/protocol-spike/';
  const snapshots=await Promise.all(['official-before.json','rust-readonly.json','official-readonly.json'].map(async name=>JSON.parse(await readFile(root+name,'utf8'))));
  const summary=compare(...snapshots);
  await writeFile(root+'r01-summary.json',JSON.stringify(summary,null,2));
  console.log(JSON.stringify(summary)); if(summary.verdict!=='PASS')process.exitCode=1;
 }catch{console.log('R01 comparison failed; details suppressed');process.exitCode=1;}
}
