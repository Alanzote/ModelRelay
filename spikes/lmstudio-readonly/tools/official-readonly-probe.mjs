// Developer-only official SDK oracle, never a production/runtime bridge.
// Usage: node tools/official-readonly-probe.mjs <installed-sdk-dist/index.mjs>
// Run from repository root. Only bounded reads against the explicitly configured loopback.
import { mkdir, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { randomBytes } from 'node:crypto';
const output = resolve('local/protocol-spike/official-readonly.json');
await mkdir(resolve('local/protocol-spike'), { recursive: true });
const started = Date.now();
const deadline = setTimeout(() => {
  console.log('Official SDK read-only probe: TIMEOUT; R01 parity NOT RUN');
  process.exit(2);
}, 8000);
let client;
try {
  const { LMStudioClient } = await import(pathToFileURL(resolve(process.argv[2])).href);
  const quiet = Object.fromEntries(['debug', 'info', 'warn', 'error', 'log'].map(key => [key, () => {}]));
  // Explicit throwaway guest credentials prevent implicit use of LM_API_TOKEN.
  client = new LMStudioClient({baseUrl:'ws://127.0.0.1:1234', logger:quiet,
    clientIdentifier:`guest:${randomBytes(18).toString('base64')}`,
    clientPasskey:randomBytes(18).toString('base64')});
  const models = await client.llm.listLoaded();
  if (models.length > 8) throw new Error('Probe resident bound');
  const residents = [];
  for (const model of models) {
    // These are native read-only endpoints. No model()/getOrLoad/load/predict APIs.
    residents.push({info:await model.getModelInfo(),
      loadKV:await model.getLoadKVConfig(),
      basePredictionKV:await model.getBasePredictionKVConfig()});
  }
  const after = await client.llm.listLoaded();
  const afterInfo = [];
  for (const model of after) afterInfo.push(await model.getModelInfo());
  await writeFile(output, JSON.stringify({status:'OFFICIAL_SDK_ONLY',
    elapsedMs:Date.now()-started, endpoint:'ws://127.0.0.1:1234/llm',
    residents, afterInfo, parity:'NOT RUN: run separate comparator'}, null, 2));
  console.log(`Official SDK read-only probe: ${models.length} resident(s); local evidence saved; run separate R01 comparator`);
  await client[Symbol.asyncDispose]();
  clearTimeout(deadline);
} catch {
  // SDK error text may contain payloads or connection data; never print or persist it.
  console.log('Official SDK read-only probe: FAILED; error details suppressed; R01 parity NOT RUN');
  clearTimeout(deadline);
  process.exit(1);
}
