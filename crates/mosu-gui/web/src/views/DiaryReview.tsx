import { useEffect, useState } from 'react';
import { Button } from '@/components/ui';
import { RoleInfo } from '@/components/ModelRoutes';
import { api } from '@/lib/ipc';
import { formatDateTime } from '@/lib/format';
import type { DiaryDraft, DiaryPeriod } from '@/types/mosu';

export function DiaryReview({
  date,
  onDay,
  onToast,
  notes,
}: {
  notes: Record<string, string>;
  date: string;
  onDay: (day: string) => void;
  onToast: (msg: string) => void;
}) {
  const [unit, setUnit] = useState('week');
  const [period, setPeriod] = useState<DiaryPeriod>();
  const [history, setHistory] = useState<[number, DiaryDraft][]>([]);
  const [key, select] = useState<number>();
  const [pending, setPending] = useState(false);
  const [confirm, setConfirm] = useState<number>();
  const [problem, setProblem] = useState('');
  const [revision, refresh] = useState(0);
  const [id, review] = history.find(([n]) => n === key) ?? history[0] ?? [];
  useEffect(() => {
    let alive = true;
    setProblem('');
    api
      .diaryPeriod(date, unit)
      .then(async (p) => {
        if (!alive || !p) return;
        const rows = await api.diaryDrafts(p.key);
        if (alive) {
          setPeriod(p);
          setHistory(rows);
        }
      })
      .catch((e) => {
        if (alive) setProblem(String(e));
      });
    return () => {
      alive = false;
    };
  }, [date, unit, revision, notes]);
  return (
    <details className="space-y-3 border-t border-[var(--divider)] pt-3 text-sm">
      <summary className="cursor-pointer font-medium">周记与月度回顾</summary>
      <div className="flex flex-wrap items-center gap-2">
        <select
          aria-label="回顾周期"
          disabled={pending}
          value={unit}
          className="diary-select"
          onChange={(e) => {
            setPeriod(undefined);
            setHistory([]);
            setUnit(e.target.value);
            select(undefined);
          }}
        >
          <option value="week">周记</option>
          <option value="month">月度回顾</option>
        </select>
        {period && (
          <span className="text-xs tabular-nums">
            {period.start} 至 {period.end} · 已写 {period.dates.length} 天
          </span>
        )}
      </div>
      <RoleInfo field="write_model" />
      <p className="text-xs text-[var(--text-secondary)]">
        仅将本周期已保存的日记正文发送给写作模型，回顾独立保存。
        {period?.shortened ? `其中 ${period.shortened} 篇长日记只取首尾。` : ''}
      </p>
      <Button
        variant="secondary"
        disabled={pending || !period?.dates.length}
        onClick={async () => {
          try {
            setPending(true);
            select(await api.generateReview(date, unit));
            refresh((n) => n + 1);
          } catch (e) {
            setProblem(String(e));
          } finally {
            setPending(false);
          }
        }}
      >
        {pending ? '正在回顾…' : '发送日记并生成回顾'}
      </Button>
      {problem && (
        <p role="alert" className="text-xs text-[var(--status-err)]">
          {problem}
        </p>
      )}
      {review && (
        <>
          <select
            className="diary-select"
            aria-label="回顾版本"
            value={id}
            onChange={(e) => {
              select(Number(e.target.value));
              setConfirm(undefined);
            }}
          >
            {history.map(([n, d]) => (
              <option key={n} value={n}>
                #{n} · {formatDateTime(d.created)}
              </option>
            ))}
          </select>
          {review.paragraphs.map((para, i) => (
            <div key={i}>
              <p className="diary-prose">{para.text}</p>
              <div className="flex flex-wrap gap-1">
                {para.refs
                  .map((n) => review.basis[n - 1]?.id)
                  .filter(Boolean)
                  .map((day, j) => (
                    <Button key={j} variant="ghost" size="xs" onClick={() => onDay(day)}>
                      查看 {day}
                    </Button>
                  ))}
              </div>
            </div>
          ))}
          <div className="flex flex-wrap gap-2">
            <Button
              variant="secondary"
              size="xs"
              onClick={async () => {
                try {
                  const text = review.paragraphs
                    .map(
                      (p) =>
                        p.text +
                        '\n\n依据 · ' +
                        p.refs.map((n) => review.basis[n - 1].id).join('、')
                    )
                    .join('\n\n');
                  onToast('已导出 ' + (await api.exportDiaryMarkdown(review.date, text)));
                } catch (e) {
                  setProblem(String(e));
                }
              }}
            >
              导出回顾
            </Button>
            <Button
              variant="ghost"
              size="xs"
              onClick={async () => {
                if (confirm !== id) {
                  setConfirm(id);
                  return;
                }
                try {
                  await api.discardDraft(review.date, id);
                  refresh((n) => n + 1);
                } catch (e) {
                  setProblem(String(e));
                }
              }}
            >
              {confirm === id ? '确认删除回顾' : '删除回顾'}
            </Button>
          </div>
        </>
      )}
    </details>
  );
}
