import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  derivePiTier,
  effectivePiAccess,
  pathWithin,
  tierAllowedByCap,
  turnAccessForTier,
  workspaceForPath,
} from '../src/lib/piAccess.ts';

test('saved workspaces cap file and command access across four tiers', () => {
  const ask = { mode: 'ask', shell: false, tier: 'confirm' };
  const edit = { mode: 'edit', shell: true, tier: 'full' };
  assert.deepEqual(
    effectivePiAccess(edit, { id: '1', path: '/w', access: 'read_only', shell: false }, false),
    { mode: 'read_only', shell: false, tier: 'plan' }
  );
  assert.deepEqual(
    effectivePiAccess(edit, { id: '1', path: '/w', access: 'ask', shell: false }, false),
    ask
  );
  assert.deepEqual(
    effectivePiAccess(edit, { id: '1', path: '/w', access: 'edit', shell: true }, false),
    edit
  );
  assert.deepEqual(
    effectivePiAccess(
      { mode: 'edit', shell: false, tier: 'autonomous' },
      { id: '1', path: '/w', access: 'edit', shell: false },
      false
    ),
    { mode: 'edit', shell: false, tier: 'autonomous' }
  );
  assert.deepEqual(effectivePiAccess(edit, undefined, true), {
    mode: 'read_only',
    shell: false,
    tier: 'plan',
  });
});

test('turn tier mapping preserves plan/confirm/autonomous/full semantics', () => {
  assert.deepEqual(turnAccessForTier('plan', true), {
    mode: 'read_only',
    shell: false,
    tier: 'plan',
  });
  assert.deepEqual(turnAccessForTier('confirm', false), {
    mode: 'ask',
    shell: false,
    tier: 'confirm',
  });
  assert.deepEqual(turnAccessForTier('autonomous', false), {
    mode: 'edit',
    shell: false,
    tier: 'autonomous',
  });
  assert.deepEqual(turnAccessForTier('full', false), {
    mode: 'edit',
    shell: true,
    tier: 'full',
  });
  assert.equal(derivePiTier({ mode: 'read_only', shell: false }), 'plan');
  assert.equal(derivePiTier({ mode: 'ask', shell: false }), 'confirm');
  assert.equal(derivePiTier({ mode: 'edit', shell: false }), 'autonomous');
  assert.equal(derivePiTier({ mode: 'edit', shell: true, tier: 'full' }), 'full');
  assert.equal(tierAllowedByCap('plan', 'read_only', false), true);
  assert.equal(tierAllowedByCap('confirm', 'read_only', false), false);
  assert.equal(tierAllowedByCap('autonomous', 'ask', false), false);
  assert.equal(tierAllowedByCap('full', 'edit', false), true);
  assert.equal(tierAllowedByCap('confirm', undefined, true), false);
});

test('the most specific workspace wins at path boundaries', () => {
  const registry = {
    default_id: null,
    workspaces: [
      { id: 'a', path: '/work', access: 'edit', shell: true },
      { id: 'b', path: '/work/private', access: 'read_only', shell: false },
    ],
  };
  assert.equal(workspaceForPath('/work/private/file.md', registry)?.id, 'b');
  assert.equal(workspaceForPath('/work/file.md', registry)?.id, 'a');
  assert.equal(workspaceForPath('/workspace/file.md', registry), undefined);
  assert.equal(pathWithin('/work/file.md', '/work'), true);
  assert.equal(pathWithin('/workspace/file.md', '/work'), false);
  assert.equal(
    workspaceForPath('C:\\work\\file', {
      default_id: null,
      workspaces: [{ id: 'c', path: 'C:\\work', access: 'ask', shell: false }],
    })?.id,
    'c'
  );
});
