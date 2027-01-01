import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  diaryTargetDate,
  formatDateKey,
  parseDateEndMs,
  parseDateStartMs,
} from '../src/lib/format.ts';
test('China midnight, historical scope and daylight-saving day bounds', () => {
  process.env.TZ = 'Asia/Shanghai';
  const start = Date.parse('2026-12-31T16:00:00Z');
  assert.equal(formatDateKey(start), '2027-01-01');
  assert.equal(diaryTargetDate({ start_at_ms: start, end_at_ms: start + 86399999 }), '2027-01-01');
  assert.equal(
    diaryTargetDate({ start_at_ms: start - 86400000, end_at_ms: start - 1 }),
    '2026-12-31'
  );
  process.env.TZ = 'America/New_York';
  for (const [date, hours] of [
    ['2026-03-08', 23],
    ['2026-11-01', 25],
  ]) {
    assert.equal(parseDateEndMs(date) - parseDateStartMs(date) + 1, hours * 3600000);
  }
});
