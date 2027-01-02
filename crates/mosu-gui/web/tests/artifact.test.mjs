import test from 'node:test';
import assert from 'node:assert/strict';
import {
  artifactTitleFromPath,
  buildArtifactFromTurn,
  computeLineDiff,
  extractChecklists,
  extractTimelineNodes,
  hasStructuredArtifact,
} from '../src/lib/artifact.ts';

test('extractChecklists parses unchecked and checked markdown tasks', () => {
  const md = [
    '# 准备清单',
    '- [ ] 学生证',
    '- [x] 相机',
    '* [X] 充电宝',
    '1. [ ] 饮用水',
  ].join('\n');
  const items = extractChecklists(md);
  assert.equal(items.length, 4);
  assert.deepEqual(
    items.map((x) => [x.text, x.checked]),
    [
      ['学生证', false],
      ['相机', true],
      ['充电宝', true],
      ['饮用水', false],
    ]
  );
});

test('extractTimelineNodes parses time and date rows accurately', () => {
  const md = [
    '## 周末行程',
    '- **08:30** 学校集合，乘 17 路公交',
    '- 10:00 南门街步行考察',
    '- 2026-12-30 14:20 提交记录',
  ].join('\n');
  const nodes = extractTimelineNodes(md);
  assert.equal(nodes.length, 3);
  assert.equal(nodes[0].time, '08:30');
  assert.equal(nodes[0].title, '学校集合');
  assert.equal(nodes[2].time, '2026-12-30 14:20');
});

test('computeLineDiff marks same, removed, and added lines cleanly', () => {
  const diff = computeLineDiff('a\nb\nc', 'a\nb2\nc\nd');
  assert.deepEqual(diff, [
    { type: 'same', text: 'a' },
    { type: 'remove', text: 'b' },
    { type: 'add', text: 'b2' },
    { type: 'same', text: 'c' },
    { type: 'add', text: 'd' },
  ]);
});

test('hasStructuredArtifact and buildArtifactFromTurn detect headings and checklists', () => {
  const md = '# 考察时间线\n- [ ] 学生证\n- [ ] 充电宝';
  assert.equal(hasStructuredArtifact(md), true);
  assert.equal(hasStructuredArtifact('好的。'), false);
  const art = buildArtifactFromTurn('conv_1', 'turn_1', 'fallback', md, 42);
  assert.equal(art.title, '考察时间线');
  assert.equal(art.status, 'analysis');
  assert.equal(artifactTitleFromPath('/tmp/notes/考察时间线.md'), '考察时间线.md');
});
