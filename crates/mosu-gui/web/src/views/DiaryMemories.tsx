import { useEffect, useState } from 'react';
import { api } from '@/lib/ipc';
import { Button } from '@/components/ui';
import { sourceLabel } from '@/lib/format';
import type { DiaryEvent, DiaryMemory, SourceKind } from '@/types/mosu';

const categories = ['事件', '人物', '项目', '承诺', '待办', '偏好'];
function candidate(date: string, { label, evidence: m }: DiaryEvent): DiaryMemory {
  const text = (m.is_self ? '我' : m.sender_name) + ' · ' + m.content;
  const category =
    label === '约定'
      ? '承诺'
      : label === '待办'
        ? '待办'
        : /喜欢|偏好|习惯/.test(m.content)
          ? '偏好'
          : /项目|发布|开发/.test(m.content)
            ? '项目'
            : /同事|同学|老师|联系人/.test(m.content)
              ? '人物'
              : '事件';
  return {
    date,
    at: m.timestamp_ms,
    source: m.source,
    session: m.session_id,
    message: m.id,
    category,
    text: Array.from(text).slice(0, 400).join(''),
  };
}

export function DiaryMemories({
  date,
  events,
  onJump,
  onAbsorbMemory,
}: {
  date: string;
  events: DiaryEvent[];
  onJump: (source: SourceKind, session: string, id: string) => void;
  onAbsorbMemory?: (memoryId: number, date: string, text: string, category: string) => void;
}) {
  const [items, setItems] = useState<[number, DiaryMemory][]>([]);
  const [edit, setEdit] = useState<DiaryMemory>();
  const [problem, setProblem] = useState('');
  const [version, refresh] = useState(0);
  useEffect(() => {
    let alive = true;
    api
      .diaryMemories()
      .then((rows) => {
        if (alive) setItems(rows ?? []);
      })
      .catch((e) => {
        if (alive) setProblem(String(e));
      });
    return () => {
      alive = false;
    };
  }, [version]);
  const pending = events
    .map((e) => candidate(date, e))
    .filter(
      (m) =>
        !items.some(
          ([, v]) => v.message === m.message && v.source === m.source && v.session === m.session
        )
    );
  return (
    <details className="border-t border-[var(--divider)] pt-3 text-sm">
      <summary className="cursor-pointer font-medium">管家记忆 · 已确认 {items.length} 条</summary>
      <div className="mt-3 space-y-3 text-xs text-[var(--text-secondary)]">
        <p>确认后，相关记忆会随问题发送给管家模型。删除会停止后续检索，已生成的对话仍会保留。</p>
        {problem && <p role="alert">{problem}</p>}
        {pending.length > 0 && (
          <select
            className="diary-select w-full"
            value=""
            aria-label="选择当天线索"
            onChange={(e) => {
              if (e.target.value) setEdit(pending[Number(e.target.value)]);
            }}
          >
            <option value="">从当天的 {pending.length} 条线索中选择…</option>
            {pending.map((m, i) => (
              <option value={i} key={i}>
                {m.category} · {m.text.slice(0, 60)}
              </option>
            ))}
          </select>
        )}
        {edit && (
          <>
            <div className="flex flex-wrap gap-2">
              <select
                aria-label="记忆类别"
                className="diary-select"
                value={edit.category}
                onChange={(e) => setEdit({ ...edit, category: e.target.value })}
              >
                {categories.map((c) => (
                  <option key={c}>{c}</option>
                ))}
              </select>
              <Button
                size="xs"
                variant="ghost"
                onClick={() => onJump(edit.source, edit.session, edit.message)}
              >
                {edit.date} · 核对原文
              </Button>
            </div>
            <textarea
              className="w-full rounded-md border bg-[var(--bg-input)] p-2 text-sm"
              rows={3}
              aria-label="记忆内容"
              maxLength={400}
              value={edit.text}
              onChange={(e) => setEdit({ ...edit, text: e.target.value })}
            />
            <div className="flex flex-wrap gap-2">
              <Button
                size="xs"
                variant="secondary"
                disabled={!edit.text.trim()}
                onClick={async () => {
                  try {
                    await api.approveMemory(edit);
                    setEdit(undefined);
                    setProblem('');
                    refresh((n) => n + 1);
                  } catch (e) {
                    setProblem(String(e));
                  }
                }}
              >
                确认让管家记住
              </Button>
              <Button size="xs" variant="ghost" onClick={() => setEdit(undefined)}>
                取消
              </Button>
            </div>
          </>
        )}
        <div className="max-h-64 divide-y divide-[var(--divider)] overflow-y-auto">
          {items.map(([id, m]) => (
            <div className="space-y-1 py-2" key={id}>
              <p className="break-all text-sm text-[var(--text-primary)]">{m.text}</p>
              <div className="flex flex-wrap items-center gap-2">
                <span>
                  {m.date} · {m.category}
                </span>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => onJump(m.source, m.session, m.message)}
                >
                  {sourceLabel(m.source)}原文
                </Button>
                <Button variant="ghost" size="xs" onClick={() => setEdit(m)}>
                  更正
                </Button>
                {onAbsorbMemory && (
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => onAbsorbMemory(id, m.date, m.text, m.category)}
                  >
                    吸收进 Mind Core
                  </Button>
                )}
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={async () => {
                    try {
                      await api.forgetMemory(id);
                      setEdit(undefined);
                      refresh((n) => n + 1);
                    } catch (e) {
                      setProblem(String(e));
                    }
                  }}
                >
                  忘记
                </Button>
              </div>
            </div>
          ))}
        </div>
      </div>
    </details>
  );
}
