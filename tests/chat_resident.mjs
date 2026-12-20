// Standalone test observer. Only identity and idle checks. No inference or lifecycle calls.
import {createHash, randomBytes} from 'node:crypto';
import {readFile} from 'node:fs/promises';
import {pathToFileURL} from 'node:url';
import assert from 'node:assert/strict';

const fail = () => process.exit(2);
process.on('unhandledRejection', fail);
setTimeout(fail, 10000).unref();
try {
    const [flag, sdk] = process.argv.slice(2);
    assert.equal(flag, '--exclusive-local-test');
    assert.equal(createHash('sha256').update(await readFile(sdk)).digest('hex'),
        'd44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66');
    const {LMStudioClient} = await import(pathToFileURL(sdk).href);
    const client = new LMStudioClient({
        baseUrl: 'ws://127.0.0.1:1234',
        logger: Object.fromEntries(['debug','info','warn','error','log'].map(k => [k, () => {}])),
        clientIdentifier: 'guest:' + randomBytes(18).toString('hex'),
        clientPasskey: randomBytes(18).toString('hex')
    });
    const models = await client.llm.listLoaded();
    assert(models.length <= 1);
    let result = null;
    if (models.length) {
        const info = await models[0].getModelInfo();
        assert.equal(info.modelKey, 'qwen4-35b-a3b@q6_k_xl');
        assert.match(info.identifier, /^mr-[0-9a-f]{48}-[1-9][0-9]*$/i);
        assert(info.instanceReference);
        const state = await models[0].getInstanceProcessingState();
        assert(state.status === 'idle' && state.queued === 0);
        result = {id: info.identifier, ref: info.instanceReference, context: info.contextLength};
    }
    const after = await client.llm.listLoaded();
    assert.equal(after.length, models.length);
    if (result) assert.equal((await after[0].getModelInfo()).instanceReference, result.ref);
    await client[Symbol.asyncDispose]();
    console.log(JSON.stringify(result));
} catch {
    fail();
}
