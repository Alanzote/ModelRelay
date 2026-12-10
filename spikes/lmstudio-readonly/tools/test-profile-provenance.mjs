// OFFLINE ONLY: hashes files; never imports SDK, opens a socket or calls model APIs.
import { readFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const fixtures = 'spikes/lmstudio-readonly/tests/fixtures/';
const provenance = JSON.parse(await readFile(resolve(root, fixtures, 'sdk-profile-provenance.json')));
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
assert.equal(provenance.sdkVersion, '2.1.0');
assert.equal(provenance.sdkSourceSha256, 'd44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66');
for (const [role, filename, goldenHash] of [
  ['architect', 'qwen4-q6-512k.load.json', '22e2227b570a33b5781863625bfb2870b5c7b945c4aff02b4846ce896d0f5c4a'],
  ['developer', 'qwen4-q6-64k.load.json', '2c85ac4719d178f4a09ddee38b1bc346ebc5a8e58405d477b44a61e1e41d25f5'],
]) {
  const bytes = await readFile(resolve(root, 'reference/lmstudio', filename));
  assert.equal(hash(bytes), provenance.profiles[role].sha256);
  assert.equal(Object.keys(JSON.parse(bytes)).length, provenance.profiles[role].publicFields);
  const golden = await readFile(resolve(root, fixtures, `${role}-sdk-native.json`));
  assert.equal(hash(golden), goldenHash);
  assert.equal(JSON.parse(golden).fields.length, provenance.profiles[role].nativeFields);
}
if (!process.argv[2]) throw new Error('Supply installed SDK dist/index.mjs for offline provenance verification');
const sdkSource = resolve(process.argv[2]);
assert.equal(hash(await readFile(sdkSource)), provenance.sdkSourceSha256);
assert.equal(JSON.parse(await readFile(resolve(sdkSource, '../../package.json'))).version, provenance.sdkVersion);
console.log('Offline reference/profile/golden/installed SDK provenance PASS; no SDK execution');
