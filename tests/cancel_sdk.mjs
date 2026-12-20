// Isolated test client only. No SDK bridge in ModelRelay.
import {readFile} from 'node:fs/promises';
import {createHash, randomBytes} from 'node:crypto';
import {pathToFileURL} from 'node:url';
import assert from 'node:assert/strict';

const [flag, sdk, expected] = process.argv.slice(2);
assert.equal(flag, '--exclusive-local-test');
assert(expected?.startsWith('mr-'));
assert.equal(createHash('sha256').update(await readFile(sdk)).digest('hex'),
    'd44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66');
const {LMStudioClient} = await import(pathToFileURL(sdk).href);
const quiet = Object.fromEntries(['debug','info','warn','error','log'].map(k=>[k,()=>{}]));
const client = new LMStudioClient({baseUrl:'ws://127.0.0.1:1234',logger:quiet,
    clientIdentifier:'guest:'+randomBytes(18).toString('hex'),clientPasskey:randomBytes(18).toString('hex')});
let stage='initial';
const fail=()=>{console.log(JSON.stringify({stage,ok:false}));process.exit(2)};
process.on('unhandledRejection',fail);
setTimeout(fail,180000).unref();
let original, count;
async function idle(){
    const metrics=await (await fetch('http://127.0.0.1:1236/metrics')).json();
    count ??= metrics.attempts;
    assert.equal(metrics.attempts,count);
    assert(!metrics.active&&!metrics.queued&&!metrics.blocked&&!metrics.draining);
    const models=await client.llm.listLoaded();
    assert.equal(models.length,1);
    const model=models[0];
    const info=await model.getModelInfo();
    assert.equal(info.identifier,expected);
    assert(info.instanceReference);
    original ??= info.instanceReference;
    assert.equal(info.instanceReference,original);
    const state=await model.getInstanceProcessingState();
    assert(state.status==='idle'&&state.queued===0);
    return model;
}
async function run(mode){
    stage=mode+'-before';
    const model=await idle();
    let cancelAt,first,progressAtCancel;
    const start=performance.now();
    function cancel(progress){
        if(cancelAt!==undefined)return;
        cancelAt=performance.now();
        progressAtCancel=progress;
        void prediction.cancel();
    }
    stage=mode+'-prediction';
    const prediction=model.respond((mode==='prefill'?'sample input '.repeat(5000):'')+
      'List all integers from 1 to 1000 in order, one per line.',{
        maxTokens:256,
        onPromptProcessingProgress(p){if(mode==='prefill'&&p>0&&p<1)cancel(p)},
        onFirstToken(){first=performance.now();if(mode==='generation')cancel()}
    });
    const result=await prediction.result();
    const end=performance.now();
    stage=mode+'-after';
    await idle();
    const finish=performance.now();
    const stopped=result.stats.stopReason==='userStopped';
    console.log(JSON.stringify({mode,stop:result.stats.stopReason,tokens:result.stats.predictedTokensCount,
        totalMs:Math.round(end-start),firstMs:first===undefined?null:Math.round(first-start),
        cancelMs:cancelAt===undefined?null:Math.round(cancelAt-start),progressAtCancel,
        terminalAfterCancelMs:cancelAt===undefined?null:Math.round(end-cancelAt),
        idleVerifiedAfterEndMs:Math.round(finish-end),queued:0,sameInstance:true}));
    if(cancelAt!==undefined){
        assert(stopped);
        // Only a matched SDK terminal plus the idle/identity proof above permits
        // this isolated follow-up. Never infer completion from cancel() alone.
        stage=mode+'-handoff';
        const before=await (await fetch('http://127.0.0.1:1236/metrics')).json();
        assert(before.attempts===count&&!before.active&&!before.queued&&!before.blocked&&!before.draining);
        const response=await fetch('http://127.0.0.1:1236/v1/chat/completions',{
            method:'POST', headers:{'Content-Type':'application/json'},
            body:JSON.stringify({model:'developer',stream:false,max_tokens:8,
                messages:[{role:'user',content:'Say OK.'}]})});
        assert(response.ok && (await response.json()).choices.length);
        const returned=performance.now();
        for(let i=0;i<100;i++){
            const m=await (await fetch('http://127.0.0.1:1236/metrics')).json();
            assert(!m.blocked&&!m.draining&&!m.queued&&m.failed===before.failed);
            if(!m.active&&m.completed===before.completed+1){
                assert(m.attempts===count+1&&m.transitions===before.transitions);
                count=m.attempts;
                await idle();
                console.log(JSON.stringify({mode,verifiedHandoff:true,
                    cancelToFollowupMs:Math.round(returned-cancelAt),sameInstance:true}));
                return;
            }
            await new Promise(resolve=>setTimeout(resolve,50));
        }
        throw Error();
    }
}
try{
    stage='tokenization';
    const model=await idle();
    const sample={batch:'B14',state:'running',completed:['T1','T2'],active:'T3',waiting:['T4'],
        phase:'validation',elapsedSec:2040,estimateSec:1800,next:'complete_checks',intervention:false};
    const human='Batch B14 running. T1 and T2 completed. T3 active in validation. T4 waiting. Elapsed 2040 seconds, estimate 1800 seconds. Complete checks next. No intervention.';
    console.log(JSON.stringify({tokens:{compact:await model.countTokens(JSON.stringify(sample)),
      pretty:await model.countTokens(JSON.stringify(sample,null,2)),human:await model.countTokens(human)}}));
    for(const mode of ['baseline','generation','generation','prefill'])await run(mode);
    process.exit(0);
}catch{fail()}
