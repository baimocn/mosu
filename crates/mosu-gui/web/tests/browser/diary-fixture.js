import React from 'react';
import ReactDOM from 'react-dom/client';
import { useDiaryWorkspace } from '/src/lib/useDiaryWorkspace.ts';
import { InsightsView } from '/src/views/InsightsView.tsx';
import { todayDateKey } from '/src/lib/format.ts';
document.getElementById('mosu-boot-curtain')?.remove();
const today = todayDateKey();
let nb = { book: { notes: { [today]: '原来的手写日记' }, clips: [] } };
let drafts = [];
let memory = [];
const m = {
  id: 'm1',
  source: 'wechat',
  session_id: 'g',
  sender_name: '同学',
  kind: 'text',
  content: '明天记得交材料',
  timestamp_ms: Date.now(),
  is_self: false,
};
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
window.__TAURI_INTERNALS__ = {
  transformCallback: () => 1,
  invoke: async (cmd, p) => {
    switch (cmd) {
      case 'diary_dates':
        return drafts.filter((row) => row[1].date === today).map((row) => row[1].date);
      case 'diary_timer':
        return { enabled: false, hour: 2, style: '', last: '' };
      case 'diary_memories':
        return memory;
      case 'approve_memory':
        memory = [[1, p.item]];
        return;
      case 'forget_memory':
        memory = [];
        return;
      case 'diary_period':
        return {
          key: 'week-2026-12-28',
          start: '2026-12-28',
          end: '2027-01-03',
          dates: [today],
          shortened: 0,
        };
      case 'generate_review':
        drafts.push([
          2,
          {
            date: 'week-2026-12-28',
            created: Date.now(),
            auto: false,
            paragraphs: [{ text: '周记正文', refs: [1] }],
            basis: [{ id: today }],
          },
        ]);
        return 2;
      case 'diary_day':
        return {
          date: p.date,
          total: 1,
          wechat: 1,
          qqnt: 0,
          sessions: 1,
          sent: 0,
          messages: [m],
          events: [{ label: '待办', evidence: m }],
        };
      case 'diary_drafts':
        return drafts.filter((x) => x[1].date === p.date);
      case 'generate_diary':
        drafts = [
          [
            1,
            {
              date: p.date,
              created: Date.now(),
              auto: false,
              paragraphs: [{ text: '同学提醒我明天交材料。', refs: [1] }],
              basis: [
                {
                  at: Date.now(),
                  who: '同学',
                  text: m.content,
                  label: '待办',
                  source: 'wechat',
                  session: 'g',
                  id: 'm1',
                },
              ],
            },
          ],
        ];
        return 1;
      case 'save_diary_note':
        nb = { book: { ...nb.book, notes: { ...nb.book.notes, [p.date]: p.body } } };
        window.saved = p.body;
        return nb;
      case 'discard_draft':
        drafts = [];
        return;
      default:
        return null;
    }
  },
};
function Test() {
  const [away, setAway] = React.useState(false);
  const workspace = useDiaryWorkspace('test');
  const [book, setBook] = React.useState(nb);
  if (away) return React.createElement('button', { onClick: () => setAway(false) }, '返回日记');
  return React.createElement(InsightsView, {
    initialSubTab: 'diary',
    diaryWorkspace: workspace,
    initialMoments: { items: [] },
    sessions: [],
    notebook: book,
    demoMode: false,
    onNotebookUpdated: setBook,
    onToast: () => {},
    onJumpToMessage: (...args) => {
      window.jumped = args;
      setAway(true);
    },
  });
}
ReactDOM.createRoot(document.getElementById('root')).render(React.createElement(Test));
