import assert from 'node:assert/strict';
import test from 'node:test';
import { sourceFields, sourcePatch } from '../src/lib/sourceSettings.ts';

const original = sourceFields({
  key_hex: 'wx-old',
  img_key_hex: 'wx-img',
  db_path: 'wx-path',
  qqnt_key: 'qq-old',
  qqnt_db_path: 'qq-path',
});
const fresh = { ...original, key_hex: 'wx-new', llm: { api_key: 'updated-model-key' } };
test('QQ sync preserves a concurrent WeChat and model key rotation', () => {
  const patch = sourcePatch('qq', original, fresh, { ...original, qqnt_key: 'qq-updated' });
  assert.deepEqual(patch, { qqnt_key: 'qq-updated', qqnt_db_path: 'qq-path' });
  assert.deepEqual({ ...fresh, ...patch }, { ...fresh, qqnt_key: 'qq-updated' });
  // The untouched part of the form still has its original baseline.
  assert.throws(
    () => sourcePatch('wx', { ...original, ...patch }, { ...fresh, ...patch }, original),
    /暂停同步/
  );
});
test('reject stale single-source edits and rebuilds before invoking sync', () => {
  for (const action of ['wx', 'rebuild']) {
    assert.throws(() => sourcePatch(action, original, fresh, original), /暂停同步/);
  }
  const newQq = { ...original, qqnt_key: 'updated' };
  assert.throws(() => sourcePatch('qq', original, newQq, original), /暂停同步/);
  const patch = sourcePatch('wx', original, newQq, { ...original, db_path: 'new-path' });
  assert.equal('qqnt_key' in patch, false);
});
test('a legacy passphrase remains in its own field', () => {
  const cfg = { db_path: 'wx-path', passphrase: 'old' };
  const patch = sourcePatch('wx', cfg, cfg, { db_path: 'wx-path', key_hex: 'updated' });
  assert.equal(patch.passphrase, 'updated');
  assert.equal('key_hex' in patch, false);
});
