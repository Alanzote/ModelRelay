// Developer-only R02 oracle. Fixed read-only operations; never a runtime bridge.
import { readFile, realpath } from 'node:fs/promises';
import { createHash, randomBytes } from 'node:crypto';
import { dirname, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const deadline = setTimeout(() => process.exit(2), 9000);
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
try {
  const [mode, sdk, sdkHash, nodeHash] = process.argv.slice(2);
  if (process.argv.length !== 6 || !['--preflight', '--observe'].includes(mode) || !/^[a-f0-9]{64}$/.test(sdkHash) || !/^[a-f0-9]{64}$/.test(nodeHash)) throw Error();
  // Recheck installed trusted user-level code before import. No SDK copying/install.
  const canonical = await realpath(sdk);
  const normalize = p => {
    if (process.platform !== 'win32') return p;
    const slash = String.fromCharCode(92);
    const native = p.replaceAll('/', slash);
    return (native.startsWith(slash + slash + '?' + slash) ? native.slice(4) : native).toLowerCase();
  };
  if (normalize(canonical) !== normalize(resolve(sdk)) || digest(await readFile(canonical)) !== sdkHash || digest(await readFile(process.execPath)) !== nodeHash) throw Error();
  const pkg = JSON.parse(await readFile(resolve(dirname(sdk), '../package.json'), 'utf8'));
  if (pkg.name !== '@lmstudio/sdk' || pkg.version !== '2.1.0') throw Error();
  if (mode === '--preflight') {
    process.stdout.write(JSON.stringify({schema:'modelrelay-r02-sdk-preflight-v1', sdkVersion:pkg.version, sdkSHA256:sdkHash, nodeSHA256:nodeHash}), () => { clearTimeout(deadline); });
  } else {
  const { LMStudioClient } = await import(pathToFileURL(canonical).href);
  const quiet = Object.fromEntries(['debug', 'info', 'warn', 'error', 'log'].map(k => [k, () => {}]));
  const client = new LMStudioClient({ baseUrl: 'ws://127.0.0.1:1234', logger: quiet,
    clientIdentifier: `guest:${randomBytes(18).toString('base64')}`, clientPasskey: randomBytes(18).toString('base64') });
  const before = await client.llm.listLoaded();
  if (before.length !== 1) throw Error();
  const info = await before[0].getModelInfo();
  const loadKV = await before[0].getLoadKVConfig();
  const basePredictionKV = await before[0].getBasePredictionKVConfig();
  const after = await client.llm.listLoaded();
  if (after.length !== 1) throw Error();
  const afterInfo = await after[0].getModelInfo();
  await client[Symbol.asyncDispose]();
  const output = JSON.stringify({ schema: 'modelrelay-r02-sdk-observation-v1', sdkVersion: pkg.version,
    sdkSHA256: sdkHash, nodeSHA256: nodeHash, info, loadKV, basePredictionKV, afterInfo });
  if (Buffer.byteLength(output) > 1048576) throw Error();
  // Raw config only on stdout redirected by Rust to a new ignored local file.
  process.stdout.write(output, () => { clearTimeout(deadline); });
  }
} catch {
  // No SDK errors/payloads/credentials on either stream.
  clearTimeout(deadline);
  process.exit(1);
}
