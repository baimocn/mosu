import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'vite';
import { draftFile } from '../src/lib/piPath.ts';

test('explicit draft path detection does not grant URLs', () => {
  assert.equal(draftFile('核对 /tmp/测试/时间线.md 和微信'), '/tmp/测试/时间线.md');
  assert.equal(draftFile('“/tmp/hello world.md”'), '/tmp/hello world.md');
  assert.equal(draftFile('https://example.test/foo.md'), undefined);
  assert.equal(draftFile('read C:\\Docs\\file.txt'), 'C:\\Docs\\file.txt');
});
test('GitHub Pi loop validates arguments and requests the next round', async () => {
  const server = await createServer({
    server: { middlewareMode: true, watch: null },
    appType: 'custom',
    optimizeDeps: { noDiscovery: true },
  });
  try {
    const { runPi } = await server.ssrLoadModule('/src/lib/piLoop.ts');
    const calls = [];
    const result = await runPi(
      {
        question: '核对',
        model: 'local',
        token: 'test',
        tools: [
          {
            name: 'read',
            description: 'read',
            parameters: {
              type: 'object',
              properties: { path: { type: 'string' } },
              required: ['path'],
            },
          },
        ],
      },
      async (op, id) => {
        calls.push([op, id]);
        if (op === 'tool') return { data: 'fixture', failed: false };
        return calls.length === 1
          ? {
              text: '',
              calls: [
                { name: 'read', id: 'invalid', arguments: {} },
                { name: 'read', id: 'valid', arguments: { path: '.' } },
              ],
            }
          : { text: 'verified', calls: [] };
      }
    );
    assert.deepEqual(calls, [
      ['next', undefined],
      ['result', 'invalid'],
      ['tool', 'valid'],
      ['result', 'valid'],
      ['next', undefined],
    ]);
    assert.equal(result.at(-1).content[0].text, 'verified');
    assert.ok(result.some((m) => m.role === 'toolResult' && m.isError));
  } finally {
    await server.close();
  }
});
