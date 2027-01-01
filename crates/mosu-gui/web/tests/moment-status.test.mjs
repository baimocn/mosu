import { test } from 'node:test';
import assert from 'node:assert/strict';
import { describeArchiveFailure } from '../src/lib/momentStatus.ts';

test('expired or missing credentials wait for new links without exposing diagnostics', () => {
  for (const reason of ['expired', 'missing_token']) {
    const f = { reason, http_status: 400, retry_at_ms: null, details: 'private' };
    const status = describeArchiveFailure(f, true);
    assert.equal(status.scheduled, false);
    assert.match(status.reason, /HTTP 400/);
    assert.match(status.next, /新链接/);
    assert.doesNotMatch(JSON.stringify(status), /private/);
  }
});
test('404 does not assert expiry and retry labels respect auto-save', () => {
  const failure = { reason: 'unavailable', http_status: 404, retry_at_ms: 10000 };
  const active = describeArchiveFailure(failure, true, 1000);
  assert.match(active.reason, /404/);
  assert.doesNotMatch(active.reason, /过期/);
  assert.match(active.next, /预计/);
  assert.equal(describeArchiveFailure(failure, true, 10000).next, '等待重试');
  assert.equal(describeArchiveFailure(failure, false, 1000).scheduled, false);
  assert.match(describeArchiveFailure(failure, false, 1000).next, /暂停/);
});
