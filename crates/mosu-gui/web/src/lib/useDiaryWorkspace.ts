import { useEffect, useState } from 'react';
import { todayDateKey } from './format';

type Edits = Record<string, { value: string; base: string }>;

// Keep unsaved text in this window only, even when jumping back to an original message.
export function useDiaryWorkspace(path?: string) {
  const [selectedDate, setSelectedDate] = useState(todayDateKey);
  const [source, setSource] = useState(path);
  const [edits, setEdits] = useState<Edits>({});
  useEffect(() => {
    if (source !== path) {
      setEdits({});
      setSource(path);
      setSelectedDate(todayDateKey());
    }
  }, [source, path]);
  return {
    selectedDate,
    setSelectedDate,
    edits: source === path ? edits : ({} as Edits),
    setEdits,
  };
}
export type DiaryWorkspace = ReturnType<typeof useDiaryWorkspace>;
