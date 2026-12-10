// Offline source declaration check only. Never imports or executes installed SDK.
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
const bytes = readFileSync(process.argv[2]);
assert.equal(createHash('sha256').update(bytes).digest('hex'), 'd44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66');
const source = bytes.toString('utf8');
for (const declaration of [
 '.addChannelEndpoint("loadModel", {',
 'loadConfigStack: kvConfigStackSchema,',
 'type: z.literal("resolved"),',
 'ambiguous: z.array(z.string()).optional(),',
 'type: z.literal("success"),',
 '.addRpcEndpoint("unloadModel", {\n        parameter: z.object({\n            identifier: z.string(),\n            deviceIdentifier: z.string().nullable().optional(),\n        }),\n        returns: z.void(),',
 '.addRpcEndpoint("getInstanceProcessingState", {\n        parameter: z.object({\n            specifier: modelSpecifierSchema,\n            throwIfNotFound: z.boolean(),\n        }),\n        returns: modelProcessingStateSchema,',
 'const modelProcessingStateSchema = z.object({\n    status: modelProcessingStatusSchema,\n    queued: z.number(),\n});',
]) assert.ok(source.replaceAll('\r\n', '\n').includes(declaration), 'version-bound declaration mismatch');
console.log('PASS: pinned SDK source declarations; no SDK import or backend contact');
