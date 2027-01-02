import test from 'node:test';
import assert from 'node:assert/strict';

import {
  buildAtMentionItems,
  findAtMention,
  stripAtMention,
} from '../src/lib/atMention.ts';

test('findAtMention triggers at start, after whitespace, and after CJK punctuation', () => {
  assert.deepEqual(findAtMention('@', 1), { start: 0, end: 1, query: '' });
  assert.deepEqual(findAtMention('@张三', 3), { start: 0, end: 3, query: '张三' });
  assert.deepEqual(findAtMention('请总结 @产品群 的重点', 8), { start: 4, end: 8, query: '产品群' });
  assert.deepEqual(findAtMention('帮我看，@今天', 7), { start: 4, end: 7, query: '今天' });
});

test('findAtMention ignores email addresses and closes after space or newline', () => {
  assert.equal(findAtMention('alice@example.com', 17), null);
  assert.equal(findAtMention('联系 bob@qq', 9), null);
  assert.equal(findAtMention('@张三 昨天说了啥', 9), null);
  assert.equal(findAtMention('@张三\n继续', 6), null);
});

test('stripAtMention removes @query cleanly without leaving double spaces', () => {
  const m1 = findAtMention('帮我总结 @产品群 最近讨论', 9);
  assert.ok(m1);
  assert.deepEqual(stripAtMention('帮我总结 @产品群 最近讨论', m1), {
    nextText: '帮我总结 最近讨论',
    nextCaret: 5,
  });

  const m2 = findAtMention('@张三', 3);
  assert.ok(m2);
  assert.deepEqual(stripAtMention('@张三', m2), {
    nextText: '',
    nextCaret: 0,
  });
});

test('buildAtMentionItems distinguishes same-name WeChat and QQ sessions and filters workspaces', () => {
  const sessions = [
    { source: 'wechat', id: 'wx_alice', title: 'Alice', message_count: 12 },
    { source: 'qqnt', id: 'qq_alice', title: 'Alice', message_count: 8 },
  ];
  const registry = {
    default_id: 'ws1',
    workspaces: [{ id: 'ws1', path: '/tmp/demo-project', access: 'read', shell: false }],
  };
  const both = buildAtMentionItems({ query: 'Alice', sessions, registry });
  assert.equal(both.length, 2);
  assert.deepEqual(
    both.map((x) => x.key),
    ['session:wechat:wx_alice', 'session:qqnt:qq_alice']
  );

  const qqOnly = buildAtMentionItems({ query: 'qq', sessions, registry });
  assert.deepEqual(
    qqOnly.filter((x) => x.kind === 'session').map((x) => x.key),
    ['session:qqnt:qq_alice']
  );

  const wsHit = buildAtMentionItems({ query: 'demo-project', sessions, registry });
  assert.deepEqual(
    wsHit.map((x) => x.kind),
    ['workspace']
  );
});
