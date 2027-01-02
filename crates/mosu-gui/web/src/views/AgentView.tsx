import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import { invoke } from '@tauri-apps/api/core';
import remarkGfm from 'remark-gfm';
import {
  Archive,
  ArchiveRestore,
  ArrowUpRight,
  PanelLeft,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  X,
  Download,
  ExternalLink,
  FolderArchive,
  History,
  PanelRight,
  Plus,
  RotateCcw,
  Send,
  ShieldCheck,
  SlidersHorizontal,
  MessagesSquare,
  Square,
  Trash2,
  XCircle,
} from 'lucide-react';
import type {
  AgentStreamUpdate,
  AttachmentEntry,
  AttachmentDirection,
  ChatMessage,
  Conversation,
  GlobalUiState,
  GuiConfig,
  RunRecord,
  RunSummary,
  Scope,
  Session,
  SourceKind,
  TaskRecord,
  Turn,
} from '@/types/mosu';
import { useAgentModels } from './AgentModels';
import { draftFile } from '@/lib/piPath';
import { api, onAgentStream, pickFile, pickDirectory } from '@/lib/ipc';
import {
  diaryTargetDate,
  formatDateKey,
  formatDateTime,
  parseDateEndMs,
  parseDateStartMs,
  sourceLabel,
} from '@/lib/format';
import { maskContent, maskName } from '@/lib/demo';
import {
  Button,
  CopyActionButton,
  DialogModal,
  Input,
  PillBadge,
  SessionCombobox,
  SourceBadge,
  SubTabs,
} from '@/components/ui';
import { AttachmentCopyDialog } from '@/components/AttachmentCopyDialog';

export interface AgentSeedRequest {
  conversationId?: string;
  title?: string;
  scope?: Scope;
  draft?: string;
  previewMessages?: ChatMessage[];
  nonce: number;
}

interface TraceStep {
  label: string;
  atMs: number;
  status: 'done' | 'running';
}

interface LiveStreamBuffer {
  turnId: string;
  generation: number;
  startedAtMs: number;
  thinkingStartMs?: number;
  thinkingEndMs?: number;
  text: string;
  reasoning: string;
  progress: string;
  traceSteps: TraceStep[];
  task?: TaskRecord;
}

interface CompletedHarnessMeta {
  durationMs: number;
  thinkingMs: number;
  traceSteps: TraceStep[];
}

function formatElapsedSec(ms: number): string {
  if (ms < 1000) return `${Math.max(1, Math.round(ms / 100) * 100)}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

export function AgentView({
  sessions,
  demoMode,
  sample = false,
  onOpenData,
  defaultExportDir,
  seedRequest,
  config,
  onConfigUpdated,
  onOpenModelSettings,
  detached = false,
  onJumpToMessage,
  onAppendToDiary,
  onDetachAgent,
  onToast,
}: {
  sessions: Session[];
  demoMode: boolean;
  sample?: boolean;
  onOpenData?: () => void;
  defaultExportDir: string;
  seedRequest: AgentSeedRequest | null;
  config?: GuiConfig | null;
  onConfigUpdated?: (cfg: GuiConfig, nextUi?: GlobalUiState) => void;
  onOpenModelSettings?: () => void;
  detached?: boolean;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
  onAppendToDiary?: (text: string, date: string) => void;
  onDetachAgent?: (conversationId?: string) => void;
  onToast: (msg: string) => void;
}) {
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [turns, setTurns] = useState<Turn[]>([]);
  const [tasks, setTasks] = useState<TaskRecord[]>([]);
  const [draft, setDraft] = useState('');
  const [scheduleInterval, setScheduleInterval] = useState(86400);
  const [scheduling, setScheduling] = useState(false);
  const scheduleDraft = async () => {
    if (!draft.trim() || scheduling || sample || model.blocked) return;
    setScheduling(true);
    try {
      await invoke('create_pi_job', {
        question: draft.trim(),
        scope,
        intervalSecs: scheduleInterval,
      });
      onToast('定时任务已保存，可在系统设置的管家工作空间中管理');
    } catch (e) {
      onToast(String(e));
    } finally {
      setScheduling(false);
    }
  };
  const [piChoice, setPiChoice] = useState<{ conversation: string | null; path: string } | null>(
    null
  );
  const [dismissed, setDismissed] = useState('');
  const detected = draftFile(draft);
  const piPath =
    detected && detected !== dismissed
      ? detected
      : piChoice?.conversation === activeId
        ? piChoice.path
        : undefined;
  const choosePi = async (directory: boolean) => {
    const selected = directory
      ? await pickDirectory('Pi · 选择工作目录')
      : await pickFile('Pi · 选择只读文件');
    if (selected && activeRef.current === activeId) {
      setDismissed(detected ?? '');
      setPiChoice({ conversation: activeId, path: selected });
    }
  };
  const [scope, setScope] = useState<Scope>({});
  const [scopeDirty, setScopeDirty] = useState(false);
  const [seedPreview, setSeedPreview] = useState<{ id: string; messages: ChatMessage[] } | null>(
    null
  );
  const previewMessages = seedPreview?.id === activeId ? seedPreview.messages : [];
  const [streams, renderStreams] = useState<Record<string, LiveStreamBuffer>>({});
  // Tauri can send a delta or finish before the IPC response or next React render.
  const latestStreams = useRef(streams);
  const completed = useRef(new Map<string, number>());
  const setStreams = useCallback((apply: (prev: typeof streams) => typeof streams) => {
    latestStreams.current = apply(latestStreams.current);
    renderStreams(latestStreams.current);
  }, []);
  const activeRef = useRef(activeId);
  activeRef.current = activeId;
  const loaded = useRef(0);
  const [loading, setLoading] = useState(false);
  const [sending, setSending] = useState(false);
  const submitting = useRef(false);
  const [loadFailed, setLoadFailed] = useState(false);
  const [failure, setFailure] = useState('');
  const [direction, setDirection] = useState<AttachmentDirection>('all');
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const model = useAgentModels({ config, demoMode, onConfigUpdated, onOpenModelSettings, onToast });
  const seenSeed = useRef<number | null>(null);
  const [drawerTab, setDrawerTab] = useState<'scope' | 'task' | 'evidence' | 'attachments'>(
    'scope'
  );
  const [selectedRun, setSelectedRun] = useState<RunRecord | null>(null);
  const [legacyRunsOpen, setLegacyRunsOpen] = useState(false);
  const [legacyRuns, setLegacyRuns] = useState<RunSummary[]>([]);
  const [listFilter, setListFilter] = useState<'active' | 'archived'>('active');
  const [deleteTarget, setDeleteTarget] = useState<Conversation | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [scopeAttachments, setScopeAttachments] = useState<AttachmentEntry[]>([]);
  const [loadingScopeAttachments, setLoadingScopeAttachments] = useState(false);
  const [copyDialogOpen, setCopyDialogOpen] = useState(false);

  // Explicit outbound action approval form
  const [actionChannel, setActionChannel] = useState<'i_link_we_chat' | 'one_bot_qq'>(
    'i_link_we_chat'
  );
  const [actionTarget, setActionTarget] = useState('');
  const [actionText, setActionText] = useState('');
  const [actionApproved, setActionApproved] = useState(false);
  const [sendingAction, setSendingAction] = useState(false);

  const [expandedReasoning, setExpandedReasoning] = useState<Record<string, boolean>>({});
  const [expandedTrace, setExpandedTrace] = useState<Record<string, boolean>>({});
  const [completedMeta, setCompletedMeta] = useState<Record<string, CompletedHarnessMeta>>({});
  const [nowTick, setNowTick] = useState(() => Date.now());
  const threadRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const followLatest = useRef(true);
  const showLatest = useCallback(() => {
    followLatest.current = true;
    const thread = threadRef.current;
    if (thread?.clientHeight) thread.scrollTop = thread.scrollHeight;
  }, []);

  // History arrives after selection. Keep the bottom pinned across late layout
  // and streaming updates only while the reader hasn't scrolled up.
  useLayoutEffect(() => {
    const thread = threadRef.current;
    const content = contentRef.current;
    if (!thread || !content) return;
    followLatest.current = true;
    const resize = new ResizeObserver(() => {
      if (followLatest.current) showLatest();
    });
    resize.observe(thread, { box: 'border-box' });
    resize.observe(content, { box: 'border-box' });
    return () => resize.disconnect();
  }, [activeId, demoMode, showLatest]);
  useLayoutEffect(() => {
    if (followLatest.current && !loading) showLatest();
  }, [activeId, loading, turns, showLatest]);
  const drafts = useRef(new Map<string, { text: string; timer: ReturnType<typeof setTimeout> }>());
  const pending = useRef(new Map<string, Promise<void>>());
  const persistDraft = useCallback(
    (id: string) => {
      const entry = drafts.current.get(id);
      if (!entry) return;
      clearTimeout(entry.timer);
      drafts.current.delete(id);
      const task = (pending.current.get(id) ?? Promise.resolve())
        .then(() => api.updateAgentDraft(id, entry.text))
        .catch((e) => onToast('草稿保存失败，' + String(e)))
        .finally(() => {
          if (pending.current.get(id) === task) pending.current.delete(id);
        });
      pending.current.set(id, task);
    },
    [onToast]
  );
  useEffect(
    () => () => {
      if (activeId) persistDraft(activeId);
    },
    [activeId, persistDraft]
  );

  // Live 250ms ticker only while at least one turn is streaming (for live focus & thinking timers)
  const hasAnyStream = Object.keys(streams).length > 0;
  useEffect(() => {
    if (!hasAnyStream) return;
    const t = window.setInterval(() => setNowTick(Date.now()), 250);
    return () => window.clearInterval(t);
  }, [hasAnyStream]);

  const refreshConversations = useCallback(
    async (selectId?: string) => {
      try {
        const list = await api.listAgentConversations();
        setConversations(list);
        if (selectId) {
          setActiveId(selectId);
        } else {
          setActiveId((prev) => {
            if (prev && list.some((c) => c.id === prev)) return prev;
            const firstActive = list.find((c) => !c.archived_at_ms);
            return firstActive?.id ?? list[0]?.id ?? null;
          });
        }
      } catch (e) {
        onToast(`加载管家会话失败：${String(e)}`);
      }
    },
    [onToast]
  );

  const loadDetail = useCallback(
    async (convId: string, refreshOnly = false) => {
      const sequence = ++loaded.current;
      const current = () => sequence === loaded.current && convId === activeRef.current;
      if (!refreshOnly) {
        setLoading(true);
        setLoadFailed(false);
      }
      try {
        await pending.current.get(convId);
        const detail = await api.getAgentConversationDetail(convId);
        if (!current()) return;
        setTurns(detail.turns);
        setTasks(detail.tasks);
        if (!refreshOnly) {
          setDraft(detail.conversation.draft || '');
          setScope(detail.conversation.scope || {});
          setScopeDirty(false);
        }

        // Load latest completed run evidence automatically
        const latestWithRun = [...detail.turns].reverse().find((t) => t.run_id);
        if (latestWithRun?.run_id) {
          api
            .loadAgentRunRecord(latestWithRun.run_id)
            .then((rec) => {
              if (current()) setSelectedRun(rec);
            })
            .catch(() => {});
        } else {
          setSelectedRun(null);
        }
      } catch (e) {
        if (current()) {
          setLoadFailed(true);
          setFailure('读取会话失败，' + String(e));
        }
      } finally {
        if (current()) setLoading(false);
      }
    },
    [onToast]
  );

  useEffect(() => {
    if (!demoMode) void refreshConversations();
  }, [refreshConversations, demoMode]);

  useEffect(() => {
    setLoadFailed(false);
    setTurns([]);
    setTasks([]);
    setDraft('');
    setScope({});
    setScopeDirty(false);
    setSelectedRun(null);
    setFailure('');
    setHistoryOpen(false);
    setLoading(false);
    setDrawerOpen(false);
    setActionApproved(false);
    setActionText('');
    setActionTarget('');
    if (activeId && !demoMode) void loadDetail(activeId);
    return () => {
      ++loaded.current;
    };
  }, [activeId, loadDetail, demoMode]);

  // Handle incoming seed request (e.g. "问管家" from Chat or Diary)
  useEffect(() => {
    if (demoMode || !seedRequest || seenSeed.current === seedRequest.nonce) return;
    seenSeed.current = seedRequest.nonce;
    setHistoryOpen(false);
    setDrawerOpen(false);
    setListFilter('active');
    if (seedRequest.conversationId) {
      setActiveId(seedRequest.conversationId);
      return;
    }
    (async () => {
      try {
        const created = await api.createAgentConversation(
          seedRequest.title,
          seedRequest.scope,
          seedRequest.draft
        );
        if (seenSeed.current !== seedRequest.nonce) return;
        setSeedPreview({ id: created.id, messages: seedRequest.previewMessages ?? [] });
        await refreshConversations(created.id);
        setDrawerTab('scope');
      } catch (e) {
        onToast(`创建管家会话失败：${String(e)}`);
      }
    })();
  }, [seedRequest, refreshConversations, onToast, demoMode]);

  // Subscribe to Tauri streaming updates across all windows
  useEffect(() => {
    if (demoMode) {
      setStreams(() => ({}));
      return;
    }
    let disposed = false;
    let unlisten: (() => void) | null = null;
    onAgentStream((update: AgentStreamUpdate) => {
      const { conversation_id, turn_id, generation, event } = update;
      if (disposed || (completed.current.get(turn_id) ?? -1) >= generation) return;
      if (event.kind === 'completed') {
        completed.current.set(turn_id, generation);
        let shouldHandleResult = true;
        let finishedBuf: LiveStreamBuffer | undefined;
        setStreams((prev) => {
          const cur = prev[conversation_id];
          if (cur && (cur.turnId !== turn_id || cur.generation > generation)) {
            // Stale completion from a superseded turn/generation: ignore so we never drop the active retry stream.
            shouldHandleResult = false;
            return prev;
          }
          finishedBuf = cur;
          const next = { ...prev };
          delete next[conversation_id];
          return next;
        });
        if (!shouldHandleResult) return;
        if (finishedBuf) {
          const doneAt = Date.now();
          const finalSteps: TraceStep[] = finishedBuf.traceSteps.map((s) => ({
            ...s,
            status: 'done',
          }));
          const thinkMs = finishedBuf.thinkingStartMs
            ? (finishedBuf.thinkingEndMs ?? doneAt) - finishedBuf.thinkingStartMs
            : 0;
          setCompletedMeta((prev) => ({
            ...prev,
            [turn_id]: {
              durationMs: Math.max(0, doneAt - finishedBuf!.startedAtMs),
              thinkingMs: Math.max(0, thinkMs),
              traceSteps: finalSteps,
            },
          }));
        }
        if (event.payload.Ok) {
          const rec = event.payload.Ok;
          if (activeRef.current === conversation_id) setSelectedRun(rec);
          if (rec.status === 'failed' && rec.error) {
            onToast(`管家执行失败：${rec.error}`);
          }
        } else if (event.payload.Err) {
          onToast(event.payload.Err);
        }
        void refreshConversations();
        if (activeRef.current === conversation_id) void loadDetail(conversation_id, true);
        return;
      }

      setStreams((prev) => {
        const cur = prev[conversation_id];
        if (cur && cur.turnId === turn_id && cur.generation > generation) {
          // Drop late events from superseded retry generations.
          return prev;
        }
        const now = Date.now();
        const base: LiveStreamBuffer =
          cur && cur.turnId === turn_id && cur.generation === generation
            ? cur
            : {
                turnId: turn_id,
                generation,
                startedAtMs: now,
                text: '',
                reasoning: '',
                progress: 'Pi 正在处理任务…',
                traceSteps: [{ label: 'Pi 正在处理任务…', atMs: now, status: 'running' }],
              };

        if (event.kind === 'text_delta') {
          const thinkingEndMs =
            base.thinkingStartMs && !base.thinkingEndMs ? now : base.thinkingEndMs;
          const steps =
            base.text.length === 0
              ? [
                  ...base.traceSteps.map((s) => ({ ...s, status: 'done' as const })),
                  { label: '正在综合原文证据并撰写回答…', atMs: now, status: 'running' as const },
                ]
              : base.traceSteps;
          return {
            ...prev,
            [conversation_id]: {
              ...base,
              thinkingEndMs,
              text: base.text + event.payload,
              progress: '正在综合原文证据并撰写回答…',
              traceSteps: steps,
            },
          };
        }
        if (event.kind === 'reasoning_delta') {
          return {
            ...prev,
            [conversation_id]: {
              ...base,
              thinkingStartMs: base.thinkingStartMs ?? now,
              reasoning: base.reasoning + event.payload,
              progress: '正在深度思考并交叉核验…',
            },
          };
        }
        if (event.kind === 'progress') {
          const label = event.payload.trim() || '正在处理…';
          const last = base.traceSteps[base.traceSteps.length - 1];
          const nextSteps: TraceStep[] =
            last && last.label === label
              ? base.traceSteps
              : [
                  ...base.traceSteps.map((s) => ({ ...s, status: 'done' as const })),
                  { label, atMs: now, status: 'running' as const },
                ];
          return {
            ...prev,
            [conversation_id]: { ...base, progress: label, traceSteps: nextSteps },
          };
        }
        if (event.kind === 'task_progress') {
          return {
            ...prev,
            [conversation_id]: { ...base, task: event.payload },
          };
        }
        return prev;
      });
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [loadDetail, refreshConversations, onToast, demoMode, setStreams]);

  // Load scoped attachments when switching drawer to attachments
  useEffect(() => {
    if (demoMode || !drawerOpen || drawerTab !== 'attachments') return;
    setScopeAttachments([]);
    let cancelled = false;
    setLoadingScopeAttachments(true);
    api
      .queryAttachments(sessions, {
        source: (scope.source as SourceKind | null) ?? null,
        session_id: scope.session_id ?? null,
        start_ts_ms: scope.start_at_ms ?? null,
        end_ts_ms: scope.end_at_ms ?? null,
        direction,
        limit: 200,
      })
      .then((res) => {
        if (!cancelled) setScopeAttachments(res.items);
      })
      .catch((e) => {
        if (!cancelled) onToast(`查询范围内附件失败：${String(e)}`);
      })
      .finally(() => {
        if (!cancelled) setLoadingScopeAttachments(false);
      });
    return () => {
      cancelled = true;
    };
  }, [drawerOpen, drawerTab, scope, sessions, onToast, direction, demoMode]);

  const handleDraftChange = (val: string) => {
    setDraft(val);
    if (!activeId) return;
    const id = activeId;
    clearTimeout(drafts.current.get(id)?.timer);
    drafts.current.set(id, { text: val, timer: setTimeout(() => persistDraft(id), 350) });
  };

  const handleCreateNew = async () => {
    try {
      const conv = await api.createAgentConversation('新会话', {}, '');
      setSeedPreview(null);
      setDrawerOpen(false);
      setHistoryOpen(false);
      setListFilter('active');
      await refreshConversations(conv.id);
    } catch (e) {
      onToast(`新建会话失败：${String(e)}`);
    }
  };

  const getConversationDisplayLabel = useCallback(
    (conv: Conversation) => {
      const subject =
        conv.scope?.session_id && conv.scope?.source
          ? sessions.find((s) => s.source === conv.scope.source && s.id === conv.scope.session_id)
              ?.title
          : null;
      return conv.title === '新会话' && subject ? subject : conv.title;
    },
    [sessions]
  );

  const handleToggleArchive = async (conv: Conversation) => {
    const nextArchived = !conv.archived_at_ms;
    try {
      await api.setAgentConversationArchived(conv.id, nextArchived);
      const list = await api.listAgentConversations();
      setConversations(list);
      if (activeId === conv.id && nextArchived && listFilter === 'active') {
        const nextActive = list.find((c) => !c.archived_at_ms);
        setActiveId(nextActive?.id ?? null);
      } else if (activeId === conv.id && !nextArchived && listFilter === 'archived') {
        const nextArch = list.find((c) => Boolean(c.archived_at_ms));
        setActiveId(nextArch?.id ?? null);
      }
      onToast(
        nextArchived
          ? `已归档会话「${getConversationDisplayLabel(conv)}」`
          : `已恢复会话「${getConversationDisplayLabel(conv)}」到进行中`
      );
    } catch (e) {
      onToast(String(e));
    }
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget) return;
    setDeleting(true);
    const target = deleteTarget;
    try {
      await api.deleteAgentConversation(target.id);
      setStreams((prev) => {
        if (!prev[target.id]) return prev;
        const next = { ...prev };
        delete next[target.id];
        return next;
      });
      const list = await api.listAgentConversations();
      setConversations(list);
      if (activeId === target.id) {
        const pool =
          listFilter === 'archived'
            ? list.filter((c) => Boolean(c.archived_at_ms))
            : list.filter((c) => !c.archived_at_ms);
        setActiveId(pool[0]?.id ?? list[0]?.id ?? null);
      }
      setDeleteTarget(null);
      onToast(`已删除管家会话「${getConversationDisplayLabel(target)}」`);
    } catch (e) {
      onToast(String(e));
    } finally {
      setDeleting(false);
    }
  };

  const handleSaveScope = async () => {
    if (!activeId) return;
    try {
      await api.updateAgentScope(activeId, scope);
      setScopeDirty(false);
      onToast('管家查询范围已保存，下一轮生效');
      void refreshConversations(activeId);
    } catch (e) {
      onToast(`保存范围失败：${String(e)}`);
    }
  };

  const handleSend = async () => {
    const q = draft.trim();
    if (
      !q ||
      submitting.current ||
      activeStream ||
      loading ||
      loadFailed ||
      model.blocked ||
      sample ||
      activeConversation?.archived_at_ms
    )
      return;
    submitting.current = true;
    setSending(true);
    setFailure('');
    let convId = activeId;
    try {
      if (!convId) {
        const created = await api.createAgentConversation(q.slice(0, 18), scope, q);
        convId = created.id;
        if (activeRef.current !== null) return;
        setActiveId(convId);
        activeRef.current = convId;
        void refreshConversations();
      }
      persistDraft(convId);
      await pending.current.get(convId);
      if (piPath) setPiChoice({ conversation: convId, path: piPath });
      if (activeRef.current !== convId) return;
      const turn = await api.sendAgentTurn(convId, q, scope, scopeDirty, piPath);
      setDismissed('');
      if (activeRef.current === convId) {
        ++loaded.current;
        showLatest();
        setLoading(false);
        setDraft('');
        setScopeDirty(false);
        if ((completed.current.get(turn.id) ?? -1) >= turn.generation) {
          void loadDetail(convId, true);
          return;
        }
        setTurns((prev) =>
          prev.some((t) => t.id === turn.id)
            ? prev.map((t) => (t.id === turn.id ? turn : t))
            : [...prev, turn]
        );
      }
      if (
        latestStreams.current[convId]?.turnId === turn.id ||
        (completed.current.get(turn.id) ?? -1) >= turn.generation
      )
        return;
      const now = Date.now();
      setStreams((prev) => ({
        ...prev,
        [turn.conversation_id]: {
          turnId: turn.id,
          generation: turn.generation,
          startedAtMs: now,
          text: '',
          reasoning: '',
          progress: 'Pi 正在处理任务…',
          traceSteps: [{ label: 'Pi 正在处理任务…', atMs: now, status: 'running' }],
        },
      }));
    } catch (e) {
      if (activeRef.current === convId) {
        setDraft(q);
        setFailure(String(e));
      } else onToast(String(e));
    } finally {
      submitting.current = false;
      setSending(false);
    }
  };

  const handleRetry = async (turn: Turn, resume: boolean) => {
    if (!activeId) return;
    try {
      const nextTurn = await api.retryAgentTurn(
        activeId,
        turn.id,
        turn.generation,
        scope,
        resume,
        draftFile(turn.user_text) ||
          (piChoice?.conversation === activeId ? piChoice.path : undefined)
      );
      if ((completed.current.get(nextTurn.id) ?? -1) >= nextTurn.generation) return;
      if (activeRef.current === activeId)
        setTurns((prev) => prev.map((t) => (t.id === nextTurn.id ? nextTurn : t)));
      if (
        latestStreams.current[activeId]?.turnId === nextTurn.id &&
        latestStreams.current[activeId]?.generation === nextTurn.generation
      )
        return;
      const now = Date.now();
      const initLabel = resume ? '从检查点继续执行…' : '重新检索并生成中…';
      setStreams((prev) => ({
        ...prev,
        [activeId]: {
          turnId: nextTurn.id,
          generation: nextTurn.generation,
          startedAtMs: now,
          text: '',
          reasoning: '',
          progress: initLabel,
          traceSteps: [{ label: initLabel, atMs: now, status: 'running' }],
        },
      }));
    } catch (e) {
      onToast(String(e));
    }
  };

  const handleStop = async () => {
    if (!activeId) return;
    await api.stopAgentTurn(activeId);
    onToast('已发送停止请求');
  };

  const activeStream = activeId ? streams[activeId] : undefined;
  const latestTask = activeStream?.task ?? (tasks.length > 0 ? tasks[tasks.length - 1] : null);

  const scopeSessionObj = useMemo(() => {
    if (!scope.source || !scope.session_id) return null;
    return sessions.find((s) => s.source === scope.source && s.id === scope.session_id) ?? null;
  }, [sessions, scope]);

  const scopeSummaryText = useMemo(() => {
    const parts: string[] = [];
    parts.push(sourceLabel(scope.source));
    if (scopeSessionObj) parts.push(maskName(scopeSessionObj.title, demoMode));
    else if (scope.session_id) parts.push(scope.session_id);
    else parts.push('全部会话');
    if (scope.start_at_ms || scope.end_at_ms) {
      const s = scope.start_at_ms ? formatDateKey(scope.start_at_ms) : '不限';
      const e = scope.end_at_ms ? formatDateKey(scope.end_at_ms) : '不限';
      parts.push(`${s} ~ ${e}`);
    } else {
      parts.push('全部日期');
    }
    return parts.join(' · ');
  }, [scope, scopeSessionObj, demoMode]);

  const activeConversations = useMemo(
    () => conversations.filter((c) => !c.archived_at_ms),
    [conversations]
  );
  const archivedConversations = useMemo(
    () => conversations.filter((c) => Boolean(c.archived_at_ms)),
    [conversations]
  );
  const visibleConversations =
    listFilter === 'archived' ? archivedConversations : activeConversations;
  const activeConversation = useMemo(
    () => conversations.find((c) => c.id === activeId) ?? null,
    [conversations, activeId]
  );

  if (demoMode) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-3 p-8 text-center">
        <ShieldCheck className="h-10 w-10 text-[var(--accent-primary)]" />
        <h3 className="font-serif-cjk text-lg font-semibold">演示脱敏模式已隐藏 IM 管家会话</h3>
        <p className="max-w-md text-xs text-[var(--text-muted)]">
          为防止共享屏幕时暴露真实聊天证据或向外部模型发送请求，脱敏开启时已暂停管家工作台。关闭右上角「脱敏开启」即可恢复使用。
        </p>
      </div>
    );
  }

  return (
    <div className="agent-space relative flex h-full w-full overflow-hidden bg-[var(--bg-canvas)]">
      {/* Left: Durable Conversation List */}
      {historyOpen && (
        <button
          aria-label="收起会话"
          className="history-mask"
          onClick={() => setHistoryOpen(false)}
        />
      )}
      <aside
        data-open={historyOpen}
        className="history-pane flex w-[264px] shrink-0 flex-col border-r border-[var(--divider)] bg-[var(--bg-sidebar)]"
      >
        <div className="space-y-2 border-b border-[var(--divider)] px-3 py-3">
          <div className="flex items-center justify-between">
            <span className="font-serif-cjk text-sm font-semibold text-[var(--text-primary)]">
              管家会话
            </span>
            <Button variant="secondary" size="xs" onClick={() => void handleCreateNew()}>
              <Plus className="h-3.5 w-3.5" />
              新建
            </Button>
          </div>
          <div className="grid grid-cols-2 gap-1 rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)] p-0.5 text-[11px]">
            <button
              type="button"
              onClick={() => {
                setListFilter('active');
                if (activeConversation?.archived_at_ms) {
                  setActiveId(activeConversations[0]?.id ?? null);
                }
              }}
              className={`inline-flex h-6 items-center justify-center gap-1 rounded-md font-medium transition-colors cursor-pointer ${
                listFilter === 'active'
                  ? 'bg-[var(--bg-card)] text-[var(--text-primary)] shadow-xs'
                  : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
              }`}
            >
              <span>进行中</span>
              <span className="font-mono-code text-[10px] tabular-nums-strict text-[var(--text-muted)]">
                {activeConversations.length}
              </span>
            </button>
            <button
              type="button"
              onClick={() => {
                setListFilter('archived');
                if (activeConversation && !activeConversation.archived_at_ms) {
                  setActiveId(archivedConversations[0]?.id ?? null);
                }
              }}
              className={`inline-flex h-6 items-center justify-center gap-1 rounded-md font-medium transition-colors cursor-pointer ${
                listFilter === 'archived'
                  ? 'bg-[var(--bg-card)] text-[var(--text-primary)] shadow-xs'
                  : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
              }`}
            >
              <span>已归档</span>
              <span className="font-mono-code text-[10px] tabular-nums-strict text-[var(--text-muted)]">
                {archivedConversations.length}
              </span>
            </button>
          </div>
        </div>
        <div className="flex-1 overflow-y-auto p-2 space-y-1">
          {visibleConversations.map((conv) => {
            const active = conv.id === activeId;
            const running = Boolean(streams[conv.id]);
            const isArchived = Boolean(conv.archived_at_ms);
            const label = getConversationDisplayLabel(conv);
            return (
              <div
                key={conv.id}
                className={`group relative flex items-center gap-1 rounded-lg transition-colors ${
                  active
                    ? 'bg-[var(--surface-selected)] text-[var(--text-primary)]'
                    : 'hover:bg-[var(--surface-hover)] text-[var(--text-secondary)]'
                }`}
              >
                <button
                  type="button"
                  onClick={() => {
                    setActiveId(conv.id);
                    if (conv.id === activeId) showLatest();
                    setHistoryOpen(false);
                    setDrawerOpen(false);
                  }}
                  className="min-w-0 flex-1 px-2.5 py-2 text-left cursor-pointer"
                >
                  <div className="flex items-center justify-between gap-1.5">
                    <span className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                      {label}
                    </span>
                    {running && (
                      <span className="h-2 w-2 shrink-0 rounded-full bg-[var(--accent-primary)] animate-pulse" />
                    )}
                  </div>
                  <div className="mt-0.5 truncate text-[11px] text-[var(--text-muted)]">
                    {running
                      ? streams[conv.id].progress
                      : conv.draft?.trim()
                        ? `草稿：${conv.draft}`
                        : formatDateTime(conv.updated_at_ms)}
                  </div>
                </button>
                <div
                  className={`flex shrink-0 items-center gap-0.5 pr-1.5 transition-opacity ${
                    active
                      ? 'opacity-100'
                      : 'opacity-0 group-hover:opacity-100 focus-within:opacity-100'
                  }`}
                >
                  <button
                    type="button"
                    title={isArchived ? '恢复到进行中' : '归档会话'}
                    aria-label={isArchived ? '恢复到进行中' : '归档会话'}
                    onClick={(e) => {
                      e.stopPropagation();
                      void handleToggleArchive(conv);
                    }}
                    className="rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--bg-card)] hover:text-[var(--accent-primary)] cursor-pointer"
                  >
                    {isArchived ? (
                      <ArchiveRestore className="h-3.5 w-3.5" />
                    ) : (
                      <Archive className="h-3.5 w-3.5" />
                    )}
                  </button>
                  <button
                    type="button"
                    title="彻底删除会话"
                    aria-label="彻底删除会话"
                    onClick={(e) => {
                      e.stopPropagation();
                      setDeleteTarget(conv);
                    }}
                    className="rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--bg-card)] hover:text-[var(--status-err)] cursor-pointer"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            );
          })}
          {visibleConversations.length === 0 && (
            <div className="p-4 text-center text-xs text-[var(--text-muted)]">
              {listFilter === 'archived'
                ? '暂无已归档会话'
                : '发送第一条问题后，会话会保存在这里。'}
            </div>
          )}
        </div>
        <div className="border-t border-[var(--divider)] p-2">
          <Button
            variant={legacyRunsOpen ? 'secondary' : 'ghost'}
            size="xs"
            className="w-full justify-start"
            onClick={async () => {
              const next = !legacyRunsOpen;
              setLegacyRunsOpen(next);
              if (next) {
                try {
                  setLegacyRuns(await api.listAgentLegacyRuns(30));
                } catch (e) {
                  onToast(String(e));
                }
              }
            }}
          >
            <History className="h-3.5 w-3.5" />
            历史运行记录
          </Button>
        </div>
      </aside>

      {/* Center: Multi-turn Markdown Stream */}
      <section className="flex min-w-0 flex-1 flex-col bg-[var(--bg-canvas)]">
        <header className="agent-top flex h-12 shrink-0 items-center justify-between gap-2 border-b border-[var(--divider)] bg-[var(--bg-card)] px-4">
          <button
            className="history-button"
            type="button"
            aria-label="管家会话"
            aria-expanded={historyOpen}
            onClick={() => {
              setHistoryOpen(true);
              setDrawerOpen(false);
            }}
          >
            <PanelLeft size={18} />
          </button>
          <button
            type="button"
            onClick={() => {
              setDrawerOpen(true);
              setDrawerTab('scope');
            }}
            className="flex min-w-0 items-center gap-2 rounded-lg bg-[var(--bg-card-elevated)] px-2.5 py-1 text-xs hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <SlidersHorizontal className="h-3.5 w-3.5 shrink-0 text-[var(--accent-primary)]" />
            <span className="truncate font-medium text-[var(--text-primary)]">
              {scopeSummaryText}
            </span>
          </button>
          <div className="flex items-center gap-1.5">
            {activeConversation && (
              <>
                <Button
                  variant="ghost"
                  size="xs"
                  title={activeConversation.archived_at_ms ? '恢复此会话到进行中' : '归档此会话'}
                  onClick={() => void handleToggleArchive(activeConversation)}
                >
                  {activeConversation.archived_at_ms ? (
                    <>
                      <ArchiveRestore className="h-3.5 w-3.5" />
                      <span className="hidden sm:inline">恢复</span>
                    </>
                  ) : (
                    <>
                      <Archive className="h-3.5 w-3.5" />
                      <span className="hidden sm:inline">归档</span>
                    </>
                  )}
                </Button>
                <Button
                  variant="ghost"
                  size="xs"
                  title="删除当前管家会话"
                  className="hover:text-[var(--status-err)]"
                  onClick={() => setDeleteTarget(activeConversation)}
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </Button>
              </>
            )}
            {onDetachAgent && !detached && (
              <Button
                variant="ghost"
                size="xs"
                title="拆分为独立 IM 管家窗口"
                onClick={() => onDetachAgent(activeId ?? undefined)}
              >
                <ExternalLink className="h-3.5 w-3.5" />
                <span className="hidden lg:inline">独立窗口</span>
              </Button>
            )}
            <Button
              aria-expanded={drawerOpen}
              variant={drawerOpen ? 'secondary' : 'ghost'}
              size="xs"
              onClick={() => setDrawerOpen((v) => !v)}
            >
              <PanelRight className="h-3.5 w-3.5" />
              范围与证据
            </Button>
          </div>
        </header>

        {activeConversation?.archived_at_ms && (
          <div className="flex items-center justify-between gap-2 border-b border-[var(--divider)] bg-[var(--bg-card-elevated)]/75 px-4 py-2 text-xs text-[var(--text-secondary)]">
            <span className="flex items-center gap-1.5">
              <Archive className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
              该会话已于 {formatDateTime(activeConversation.archived_at_ms)}{' '}
              归档（历史问答与证据完整保留）
            </span>
            <Button
              variant="secondary"
              size="xs"
              onClick={() => void handleToggleArchive(activeConversation)}
            >
              <ArchiveRestore className="h-3.5 w-3.5" />
              恢复到进行中
            </Button>
          </div>
        )}

        {/* Legacy Runs Banner if opened */}
        {legacyRunsOpen && (
          <div className="max-h-44 overflow-y-auto border-b border-[var(--divider)] bg-[var(--bg-card-elevated)] px-4 py-2.5">
            <div className="mb-1.5 flex items-center justify-between text-xs font-medium">
              <span>历史运行记录（点击在右侧证据抽屉查看）</span>
              <button
                type="button"
                onClick={() => setLegacyRunsOpen(false)}
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                收起
              </button>
            </div>
            <div className="space-y-1">
              {legacyRuns.map((run) => (
                <button
                  key={run.id}
                  type="button"
                  onClick={async () => {
                    try {
                      const rec = await api.loadAgentRunRecord(run.id);
                      if (activeRef.current !== activeId) return;
                      setSelectedRun(rec);
                      setDrawerOpen(true);
                      setDrawerTab('evidence');
                    } catch (e) {
                      onToast(String(e));
                    }
                  }}
                  className="flex w-full items-center justify-between gap-2 rounded-md bg-[var(--bg-card)] px-2.5 py-1.5 text-left text-xs hover:bg-[var(--surface-hover)] cursor-pointer"
                >
                  <span className="truncate font-medium">{run.question}</span>
                  <span className="shrink-0 font-mono-code text-[10px] text-[var(--text-muted)]">
                    {formatDateTime(run.created_at_ms)}
                  </span>
                </button>
              ))}
            </div>
          </div>
        )}

        {/* Turn Stream */}
        <div
          ref={threadRef}
          className="agent-thread flex-1 overflow-y-auto px-6 py-6"
          onScroll={({ currentTarget: el }) => {
            if (el.clientHeight) {
              followLatest.current = el.scrollHeight - el.clientHeight - el.scrollTop <= 32;
            }
          }}
        >
          <div ref={contentRef} className="mx-auto max-w-3xl space-y-6">
            {loading && <p role="status">正在载入会话…</p>}
            {!loading && turns.length === 0 && (
              <div className="agent-start">
                <MessagesSquare size={28} className="text-[var(--accent-primary)]" />
                <h2 className="font-serif-cjk text-2xl font-semibold">
                  {scopeSessionObj
                    ? '继续整理与「' + scopeSessionObj.title + '」的对话'
                    : '想从聊天记录里找什么？'}
                </h2>
                <p>
                  可以连续追问，点击引用可回到聊天原文。提问时，相关消息会交给所选的模型服务处理。
                </p>
                {previewMessages.length > 0 && (
                  <div className="mt-5 w-full space-y-2 text-left">
                    <div className="text-[11px] font-medium text-[var(--text-muted)]">
                      带入的原文线索（点击可回到聊天定位）
                    </div>
                    {previewMessages.slice(-3).map((pm) => (
                      <button
                        key={pm.id}
                        type="button"
                        onClick={() => onJumpToMessage(pm.source, pm.session_id, pm.id)}
                        className="w-full rounded-xl border border-[var(--divider)] bg-[var(--bg-card)] px-3.5 py-2.5 text-left text-xs transition-colors hover:border-[var(--accent-primary)] cursor-pointer"
                      >
                        <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                          <span>{pm.is_self ? '我' : pm.sender_name}</span>
                          <span className="font-mono-code tabular-nums-strict">
                            {formatDateTime(pm.timestamp_ms)}
                          </span>
                        </div>
                        <div className="mt-1 line-clamp-2 text-[var(--text-primary)]">
                          {pm.content}
                        </div>
                      </button>
                    ))}
                  </div>
                )}

                <div className="agent-starters">
                  {[
                    {
                      title: '梳理待办与未决事项',
                      prompt: '整理这个范围最近讨论的事项，列出尚未解决的问题并附原文',
                    },
                    {
                      title: '提取文件与链接清单',
                      prompt: '列出这个范围内发送过的所有文件、课件和链接清单',
                    },
                    {
                      title: '提炼关键时间与约定',
                      prompt: '总结双方近期关注的重点和时间约定，全部给出原话依据',
                    },
                    {
                      title: '按月统计互动趋势',
                      prompt: '统计这个范围最近几个月的消息频率变化与高频讨论主题',
                    },
                  ].map((item) => (
                    <button
                      key={item.title}
                      type="button"
                      onClick={() => handleDraftChange(item.prompt)}
                      className="group"
                      title={item.prompt}
                    >
                      <span>{item.title}</span>
                      <ArrowUpRight size={16} />
                    </button>
                  ))}
                </div>
              </div>
            )}

            {turns.map((turn, turnIdx) => {
              const isStreamingThis =
                activeStream &&
                activeStream.turnId === turn.id &&
                activeStream.generation === turn.generation;
              const isLatestTurn = turnIdx === turns.length - 1;
              const assistantText = isStreamingThis
                ? activeStream.text || turn.assistant_text
                : turn.assistant_text;
              const reasoningText = isStreamingThis
                ? activeStream.reasoning
                : turn.reasoning_text || '';
              const meta = completedMeta[turn.id];
              const isActivelyThinking = Boolean(
                isStreamingThis && reasoningText && !assistantText
              );
              const showReasoning =
                expandedReasoning[turn.id] !== undefined
                  ? Boolean(expandedReasoning[turn.id])
                  : isActivelyThinking;
              const traceSteps = isStreamingThis
                ? activeStream.traceSteps
                : (meta?.traceSteps ?? []);
              const liveTask = isStreamingThis ? activeStream.task : undefined;
              const elapsedMs = isStreamingThis
                ? Math.max(0, nowTick - activeStream.startedAtMs)
                : (meta?.durationMs ?? 0);
              const thinkingElapsedMs = isStreamingThis
                ? activeStream.thinkingStartMs
                  ? Math.max(
                      0,
                      (activeStream.thinkingEndMs ?? nowTick) - activeStream.thinkingStartMs
                    )
                  : 0
                : (meta?.thinkingMs ?? 0);
              const showTrace =
                expandedTrace[turn.id] !== undefined
                  ? Boolean(expandedTrace[turn.id])
                  : Boolean(isStreamingThis);
              const inlineQuotes =
                !isStreamingThis && selectedRun && turn.run_id && selectedRun.id === turn.run_id
                  ? selectedRun.evidence.flatMap((e) => e.verbatim_quotes || []).slice(0, 4)
                  : [];

              return (
                <div key={`${turn.id}:${turn.generation}`} className="space-y-3">
                  {/* User prompt */}
                  <div className="flex justify-end">
                    <div
                      className="max-w-[80%] rounded-2xl rounded-tr-sm bg-[var(--bubble-self)] px-4 py-2.5 text-sm text-[var(--bubble-self-text)] select-text"
                      style={{
                        border:
                          '1px solid color-mix(in srgb, var(--accent-primary) 20%, transparent)',
                        boxShadow: 'var(--shadow-subtle)',
                      }}
                    >
                      {turn.user_text}
                    </div>
                  </div>

                  {/* Open Editorial Assistant Response (Claude / Antigravity reading flow) */}
                  <div className="px-1 py-2">
                    <div className="mb-3 flex flex-wrap items-center justify-between gap-2 text-xs">
                      <div className="flex items-center gap-2 min-w-0">
                        <img
                          src="/mosu-128.png"
                          alt=""
                          className="h-5 w-5 shrink-0 rounded-md ring-1 ring-black/10"
                        />
                        <span className="font-serif-cjk text-[13px] font-semibold text-[var(--text-primary)]">
                          墨溯管家
                        </span>
                        {isStreamingThis ? (
                          <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--accent-primary)]/30 bg-[var(--surface-selected)]/70 px-2.5 py-0.5 text-[11px] font-medium text-[var(--accent-primary)]">
                            <span className="h-1.5 w-1.5 rounded-full bg-[var(--accent-primary)] animate-pulse" />
                            <span className="truncate max-w-[280px]">{activeStream.progress}</span>
                            <span className="font-mono-code tabular-nums-strict opacity-75">
                              {formatElapsedSec(elapsedMs)}
                            </span>
                          </span>
                        ) : elapsedMs > 0 ? (
                          <span className="font-mono-code text-[11px] tabular-nums-strict text-[var(--text-muted)]">
                            · 耗时 {formatElapsedSec(elapsedMs)}
                          </span>
                        ) : null}
                      </div>
                      <TurnStatusBadge status={isStreamingThis ? 'in_progress' : turn.status} />
                    </div>

                    {/* Live / Collapsible Harness Step Checklist */}
                    {(liveTask || traceSteps.length > 0) && (
                      <div className="mb-3 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/55">
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedTrace((prev) => ({
                              ...prev,
                              [turn.id]: !showTrace,
                            }))
                          }
                          className="flex w-full items-center justify-between gap-2 px-3 py-1.5 text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                        >
                          <span className="flex items-center gap-1.5">
                            {showTrace ? (
                              <ChevronDown className="h-3.5 w-3.5" />
                            ) : (
                              <ChevronRight className="h-3.5 w-3.5" />
                            )}
                            {liveTask
                              ? `执行清单 · ${liveTask.steps.filter((s) => s.status === 'completed').length}/${liveTask.steps.length} 步`
                              : isStreamingThis
                                ? `执行轨迹 · 第 ${traceSteps.length} 阶段`
                                : `已完成 ${traceSteps.length} 步操作`}
                          </span>
                          <span className="font-mono-code text-[10px] text-[var(--text-muted)]">
                            {showTrace ? '收起' : '展开审计'}
                          </span>
                        </button>
                        {showTrace && (
                          <div className="space-y-1 border-t border-[var(--divider)] px-3 py-2 text-[11.5px]">
                            {liveTask
                              ? liveTask.steps.map((step) => (
                                  <div
                                    key={step.index}
                                    className="flex items-center gap-2 text-[var(--text-secondary)]"
                                  >
                                    {step.status === 'completed' ? (
                                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[var(--status-ok)]" />
                                    ) : step.status === 'failed' ? (
                                      <XCircle className="h-3.5 w-3.5 shrink-0 text-[var(--status-err)]" />
                                    ) : step.status === 'in_progress' ? (
                                      <span className="h-3 w-3 shrink-0 rounded-full border-2 border-[var(--accent-primary)] border-t-transparent animate-spin" />
                                    ) : (
                                      <span className="h-3 w-3 shrink-0 rounded-full border border-[var(--divider)]" />
                                    )}
                                    <span
                                      className={
                                        step.status === 'in_progress'
                                          ? 'font-medium text-[var(--text-primary)]'
                                          : ''
                                      }
                                    >
                                      {step.title}
                                    </span>
                                  </div>
                                ))
                              : traceSteps.map((step, idx) => (
                                  <div
                                    key={`${step.label}-${idx}`}
                                    className="flex items-center gap-2 text-[var(--text-secondary)]"
                                  >
                                    {step.status === 'done' ? (
                                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[var(--status-ok)]" />
                                    ) : (
                                      <span className="h-3 w-3 shrink-0 rounded-full border-2 border-[var(--accent-primary)] border-t-transparent animate-spin" />
                                    )}
                                    <span
                                      className={
                                        step.status === 'running'
                                          ? 'font-medium text-[var(--text-primary)]'
                                          : ''
                                      }
                                    >
                                      {step.label}
                                    </span>
                                  </div>
                                ))}
                          </div>
                        )}
                      </div>
                    )}

                    {/* Collapsible Thinking / Reasoning Block */}
                    {reasoningText && (
                      <div className="mb-3 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/60">
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedReasoning((prev) => ({
                              ...prev,
                              [turn.id]: !showReasoning,
                            }))
                          }
                          className="flex w-full items-center justify-between gap-1.5 px-3 py-1.5 text-[11px] font-medium text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                        >
                          <span className="flex items-center gap-1.5">
                            {showReasoning ? (
                              <ChevronDown className="h-3.5 w-3.5" />
                            ) : (
                              <ChevronRight className="h-3.5 w-3.5" />
                            )}
                            {isActivelyThinking
                              ? `正在深度思考${thinkingElapsedMs > 0 ? ` · ${formatElapsedSec(thinkingElapsedMs)}` : ''}…`
                              : `思考过程${thinkingElapsedMs > 0 ? `（用时 ${formatElapsedSec(thinkingElapsedMs)}）` : ''}`}
                          </span>
                          <span className="font-mono-code text-[10px]">
                            {showReasoning ? '折叠' : '展开'}
                          </span>
                        </button>
                        {showReasoning && (
                          <div className="max-h-56 overflow-y-auto border-t border-[var(--divider)] px-3 py-2 text-xs leading-relaxed whitespace-pre-wrap text-[var(--text-muted)]">
                            {reasoningText}
                          </div>
                        )}
                      </div>
                    )}

                    <div className="mosu-prose select-text">
                      {assistantText ? (
                        <ReactMarkdown remarkPlugins={[remarkGfm]}>{assistantText}</ReactMarkdown>
                      ) : isStreamingThis ? (
                        <p className="text-xs text-[var(--text-muted)]">
                          {activeStream.progress || 'Pi 正在处理任务…'}
                        </p>
                      ) : (
                        <p className="text-xs text-[var(--text-muted)]">
                          {turn.error || '本轮未生成完整文本回答，可点击下方重试。'}
                        </p>
                      )}
                    </div>

                    {/* Inline clickable evidence anchor pills */}
                    {inlineQuotes.length > 0 && (
                      <div className="mt-3 space-y-1.5">
                        <div className="text-[11px] font-medium text-[var(--text-muted)]">
                          关键原文锚点（点击直接跳转聊天定位）
                        </div>
                        <div className="flex flex-wrap gap-1.5">
                          {inlineQuotes.map((q, idx) => (
                            <button
                              key={`${q.message_id}-${idx}`}
                              type="button"
                              onClick={() => onJumpToMessage(q.source, q.session_id, q.message_id)}
                              className="inline-flex max-w-full items-center gap-1.5 rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)]/70 px-2.5 py-1 text-left text-[11px] text-[var(--text-secondary)] hover:border-[var(--accent-primary)] hover:text-[var(--text-primary)] cursor-pointer"
                            >
                              <span className="shrink-0 font-medium text-[var(--accent-primary)]">
                                {q.is_self ? '我' : maskName(q.sender_name, demoMode)}
                              </span>
                              <span className="truncate max-w-[200px]">
                                {maskContent(q.content, demoMode)}
                              </span>
                              <ArrowUpRight className="h-3 w-3 shrink-0 opacity-70" />
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    {turn.context_notices && turn.context_notices.length > 0 && (
                      <div className="mt-3 space-y-1 rounded-lg bg-[var(--status-warn)]/10 px-3 py-2 text-[11px] text-[var(--status-warn)]">
                        {turn.context_notices.map((n, i) => {
                          if (!n.startsWith('diary-ref:')) return <div key={i}>• {n}</div>;
                          if (demoMode) return null;
                          try {
                            const ref = JSON.parse(n.slice('diary-ref:'.length));
                            if (
                              !['wechat', 'qqnt'].includes(ref.source) ||
                              !ref.message ||
                              !ref.session
                            )
                              return null;
                            return (
                              <Button
                                key={i}
                                variant="ghost"
                                size="xs"
                                onClick={() =>
                                  onJumpToMessage(ref.source, ref.session, ref.message)
                                }
                              >
                                日记 #{ref.key} · {ref.date} · {sourceLabel(ref.source)}原文
                                <ArrowUpRight className="h-3 w-3" />
                              </Button>
                            );
                          } catch {
                            return null;
                          }
                        })}
                      </div>
                    )}

                    <div className="mt-3 flex flex-wrap items-center gap-1.5 border-t border-[var(--divider)] pt-2.5">
                      {turn.run_id && (
                        <Button
                          variant="secondary"
                          size="xs"
                          onClick={async () => {
                            try {
                              const rec = await api.loadAgentRunRecord(turn.run_id!);
                              if (activeRef.current !== activeId) return;
                              setSelectedRun(rec);
                              setDrawerOpen(true);
                              setDrawerTab('evidence');
                            } catch (e) {
                              onToast(String(e));
                            }
                          }}
                        >
                          查看完整证据与原文
                        </Button>
                      )}
                      {assistantText && (
                        <CopyActionButton
                          text={assistantText}
                          label="复制回答"
                          copiedLabel="已复制"
                          size="xs"
                          onCopied={() => onToast('已复制管家回答')}
                        />
                      )}
                      {assistantText && onAppendToDiary && (
                        <Button
                          variant="ghost"
                          size="xs"
                          disabled={demoMode || isStreamingThis}
                          onClick={() =>
                            onAppendToDiary(
                              assistantText,
                              diaryTargetDate(activeConversation?.scope ?? {})
                            )
                          }
                        >
                          追加到 {diaryTargetDate(activeConversation?.scope ?? {})} 日记
                        </Button>
                      )}
                      {!isStreamingThis &&
                        ['failed', 'stopped', 'interrupted'].includes(
                          turn.status.toLowerCase()
                        ) && (
                          <>
                            <Button
                              variant="secondary"
                              size="xs"
                              onClick={() => void handleRetry(turn, true)}
                            >
                              <RotateCcw className="h-3 w-3" />
                              从检查点继续
                            </Button>
                            <Button
                              variant="ghost"
                              size="xs"
                              onClick={() => void handleRetry(turn, false)}
                            >
                              重新运行
                            </Button>
                          </>
                        )}
                    </div>

                    {/* Smart follow-up chips on the latest completed turn */}
                    {isLatestTurn && !isStreamingThis && assistantText && (
                      <div className="mt-2.5 flex flex-wrap items-center gap-1.5 pt-1">
                        <span className="text-[10.5px] text-[var(--text-muted)]">继续追问：</span>
                        {[
                          '把未解决事项按时间线整理成待办并附原话',
                          '只列出这段讨论涉及的所有文件、课件与链接',
                          '结合上述上下文帮我拟一段得体的回复草稿',
                        ].map((chip) => (
                          <button
                            key={chip}
                            type="button"
                            onClick={() => handleDraftChange(chip)}
                            className="rounded-full border border-[var(--divider)] bg-[var(--bg-canvas)] px-2.5 py-0.5 text-[11px] text-[var(--text-secondary)] hover:border-[var(--accent-primary)] hover:text-[var(--accent-primary)] cursor-pointer"
                          >
                            {chip}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>

        <footer className="agent-composer">
          <div className="mx-auto max-w-3xl">
            {(sample || model.problem || failure) && (
              <div role="status" className="agent-alert">
                <span>
                  {failure ||
                    (sample ? '示例档案仅供浏览。接入本地聊天后即可提问。' : model.problem)}
                </span>
                {failure ? (
                  <button
                    onClick={() => {
                      setFailure('');
                      if (activeId && loadFailed) void loadDetail(activeId);
                    }}
                  >
                    {loadFailed ? '重新载入' : '知道了'}
                  </button>
                ) : sample && onOpenData ? (
                  <button onClick={onOpenData}>接入数据</button>
                ) : null}
              </div>
            )}
            <div className="agent-field">
              <div className="flex min-w-0 items-center gap-2 px-1 pb-1 text-xs text-[var(--text-muted)]">
                <span className="font-semibold text-[var(--text-primary)]">Pi</span>
                {piPath ? (
                  <>
                    <span title={piPath} className="min-w-0 flex-1 truncate" dir="ltr">
                      {piPath}
                    </span>
                    <button
                      type="button"
                      disabled={sending || !!activeStream}
                      className="shrink-0"
                      onClick={() => {
                        setPiChoice(null);
                        setDismissed(detected ?? '');
                      }}
                    >
                      移除
                    </button>
                  </>
                ) : (
                  <>
                    <button
                      type="button"
                      disabled={sample || sending || !!activeStream}
                      onClick={() => void choosePi(false).catch((e) => onToast(String(e)))}
                    >
                      添加文件
                    </button>
                    <button
                      type="button"
                      disabled={sample || sending || !!activeStream}
                      onClick={() => void choosePi(true).catch((e) => onToast(String(e)))}
                    >
                      工作目录
                    </button>
                  </>
                )}
              </div>
              <div className="flex flex-wrap items-center gap-2 px-1 pb-1 text-xs text-[var(--text-muted)]">
                <select
                  aria-label="定时周期"
                  value={scheduleInterval}
                  onChange={(e) => setScheduleInterval(Number(e.target.value))}
                >
                  <option value={3600}>每小时</option>
                  <option value={86400}>每天</option>
                  <option value={604800}>每周</option>
                </select>
                <button
                  type="button"
                  disabled={
                    !draft.trim() || scheduling || sample || model.blocked || !!activeStream
                  }
                  onClick={() => void scheduleDraft()}
                >
                  将当前问题设为定时任务
                </button>
              </div>
              <textarea
                aria-label="向管家提问"
                disabled={loading || sending || !!activeConversation?.archived_at_ms}
                rows={2}
                value={draft}
                onChange={(e) => handleDraftChange(e.target.value)}
                onKeyDown={(e) => {
                  if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault();
                    if (!activeStream) void handleSend();
                  } else if (e.key === 'ArrowUp' && draft.trim() === '' && turns.length > 0) {
                    e.preventDefault();
                    handleDraftChange(turns[turns.length - 1].user_text);
                  }
                }}
                placeholder={
                  piPath
                    ? '描述任务，访问本机资源时将请求确认'
                    : turns.length
                      ? '继续追问，或按 ↑ 取回上一条问题'
                      : '输入问题，Shift + Enter 换行'
                }
                className="max-h-40 w-full resize-none bg-transparent px-1 py-1 text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
              />

              <div className="agent-tools">
                {model.controls}
                <div>
                  {activeStream ? (
                    <Button variant="danger" size="sm" onClick={() => void handleStop()}>
                      <Square className="h-3.5 w-3.5" />
                      停止生成
                    </Button>
                  ) : (
                    <Button
                      variant="primary"
                      size="sm"
                      disabled={
                        !draft.trim() ||
                        model.blocked ||
                        sending ||
                        loading ||
                        loadFailed ||
                        sample ||
                        !!activeConversation?.archived_at_ms
                      }
                      onClick={() => void handleSend()}
                      className="rounded-xl px-4"
                    >
                      <Send className="h-3.5 w-3.5" />
                      发送
                    </Button>
                  )}
                </div>
              </div>
            </div>
            <div className="agent-limit">{model.info}</div>
          </div>
        </footer>
      </section>

      {/* Right Linked Inspector Drawer: overlay on narrow screens, docked on wide screens */}
      {drawerOpen && (
        <aside className="agent-inspector absolute right-0 top-0 bottom-0 z-30 flex w-[320px] max-w-[85vw] shrink-0 flex-col border-l border-[var(--divider)] bg-[var(--bg-card)] shadow-xl xl:static xl:w-[356px] xl:shadow-none">
          <div className="flex items-center justify-between border-b border-[var(--divider)] px-2 py-2">
            <SubTabs
              value={drawerTab}
              onChange={setDrawerTab}
              tabs={[
                { id: 'scope', label: '范围' },
                { id: 'task', label: '任务' },
                {
                  id: 'evidence',
                  label: '证据',
                  badge: selectedRun?.evidence?.length || undefined,
                },
                {
                  id: 'attachments',
                  label: '附件',
                  badge: scopeAttachments.length || undefined,
                },
              ]}
            />
            <button className="p-2" aria-label="收起面板" onClick={() => setDrawerOpen(false)}>
              <X size={16} />
            </button>
          </div>

          <div className="flex-1 overflow-y-auto p-3.5 text-xs">
            {drawerTab === 'scope' && (
              <div className="space-y-3">
                <p className="text-[11px] leading-relaxed text-[var(--text-muted)]">
                  检索会限定在所选平台、会话和时间内。范围变更从下轮提问生效。
                </p>
                <div className="space-y-1.5">
                  <label className="font-medium text-[var(--text-secondary)]">数据平台</label>
                  <div className="flex gap-1.5">
                    {([null, 'wechat', 'qqnt'] as (SourceKind | null)[]).map((src) => (
                      <button
                        key={src ?? 'all'}
                        type="button"
                        onClick={() => {
                          setScope((prev) => ({
                            ...prev,
                            source: src,
                            session_id: src && prev.source !== src ? null : prev.session_id,
                          }));
                          setScopeDirty(true);
                        }}
                        className={`flex-1 rounded-lg border py-1.5 text-xs font-medium cursor-pointer ${
                          (scope.source ?? null) === src
                            ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)] text-[var(--text-primary)]'
                            : 'border-[var(--divider)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                        }`}
                      >
                        {src === null ? '全平台' : src === 'wechat' ? '微信' : 'QQ NT'}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="space-y-1.5">
                  <label className="font-medium text-[var(--text-secondary)]">限定会话</label>
                  <SessionCombobox
                    sessions={sessions}
                    value={
                      scope.source && scope.session_id
                        ? { source: scope.source as SourceKind, id: scope.session_id }
                        : null
                    }
                    onChange={(next) => {
                      setScope((prev) => ({
                        ...prev,
                        source: next ? next.source : prev.source,
                        session_id: next ? next.id : null,
                      }));
                      setScopeDirty(true);
                    }}
                    demoMode={demoMode}
                    sourceFilter={(scope.source as SourceKind | null) ?? null}
                  />
                </div>

                <div className="grid grid-cols-2 gap-2">
                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">开始日期</label>
                    <Input
                      type="date"
                      value={scope.start_at_ms ? formatDateKey(scope.start_at_ms) : ''}
                      onChange={(e) => {
                        setScope((prev) => ({
                          ...prev,
                          start_at_ms: parseDateStartMs(e.target.value),
                        }));
                        setScopeDirty(true);
                      }}
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">结束日期</label>
                    <Input
                      type="date"
                      value={scope.end_at_ms ? formatDateKey(scope.end_at_ms) : ''}
                      onChange={(e) => {
                        setScope((prev) => ({
                          ...prev,
                          end_at_ms: parseDateEndMs(e.target.value),
                        }));
                        setScopeDirty(true);
                      }}
                    />
                  </div>
                </div>

                <div className="flex gap-2 pt-1">
                  <Button variant="primary" size="xs" onClick={() => void handleSaveScope()}>
                    保存范围
                  </Button>
                  <Button
                    variant="secondary"
                    size="xs"
                    onClick={() => {
                      setScope({});
                      setScopeDirty(true);
                    }}
                  >
                    重置全部数据
                  </Button>
                </div>
              </div>
            )}

            {drawerTab === 'task' && (
              <div className="space-y-4">
                {latestTask ? (
                  <div className="space-y-2.5 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/60 p-3">
                    <div className="flex items-center justify-between">
                      <span className="font-medium text-[var(--text-primary)]">多步任务进度</span>
                      <PillBadge tone="ok">
                        {latestTask.steps.filter((s) => s.status === 'done').length} /{' '}
                        {latestTask.steps.length} 步
                      </PillBadge>
                    </div>
                    <div className="space-y-1.5">
                      {latestTask.steps.map((step) => (
                        <div
                          key={step.index}
                          className="flex items-start justify-between gap-2 rounded-lg bg-[var(--bg-card)] px-2.5 py-2"
                        >
                          <div className="flex items-start gap-2">
                            {step.status === 'done' ? (
                              <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--status-ok)]" />
                            ) : step.status === 'failed' ? (
                              <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--status-err)]" />
                            ) : (
                              <Clock className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--status-warn)]" />
                            )}
                            <div>
                              <div className="font-medium text-[var(--text-primary)]">
                                {step.index + 1}. {step.title}
                              </div>
                              {step.error && (
                                <div className="text-[11px] text-[var(--status-err)]">
                                  {step.error}
                                </div>
                              )}
                            </div>
                          </div>
                          {step.run_id && (
                            <button
                              type="button"
                              onClick={async () => {
                                const rec = await api.loadAgentRunRecord(step.run_id!);
                                if (activeRef.current !== activeId) return;
                                setSelectedRun(rec);
                                setDrawerTab('evidence');
                              }}
                              className="shrink-0 text-[11px] text-[var(--accent-primary)] hover:underline cursor-pointer"
                            >
                              看证据
                            </button>
                          )}
                        </div>
                      ))}
                    </div>
                  </div>
                ) : (
                  <div className="rounded-xl border border-dashed border-[var(--divider)] p-4 text-center text-[var(--text-muted)]">
                    当前会话尚无多步任务记录。复杂复合问题会自动拆解步骤并保存检查点。
                  </div>
                )}

                {/* Explicit Approval Outbound Action Box */}
                <div className="space-y-2.5 rounded-xl border border-[var(--divider)] p-3">
                  <div className="flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                    <ShieldCheck className="h-3.5 w-3.5 text-[var(--status-warn)]" />
                    外部通道审批动作（iLink / OneBot）
                  </div>
                  <p className="text-[11px] text-[var(--text-muted)]">
                    严格需要人工核对对象、正文并勾选确认后才发送，绝不会由模型自动触发。
                  </p>
                  <select
                    value={actionChannel}
                    onChange={(e) =>
                      setActionChannel(e.target.value as 'i_link_we_chat' | 'one_bot_qq')
                    }
                    className="h-8 w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
                  >
                    <option value="i_link_we_chat">微信 iLink</option>
                    <option value="one_bot_qq">QQ OneBot</option>
                  </select>
                  <Input
                    value={actionTarget}
                    onChange={(e) => setActionTarget(e.target.value)}
                    placeholder="目标接收者 ID"
                  />
                  <textarea
                    rows={2}
                    value={actionText}
                    onChange={(e) => setActionText(e.target.value)}
                    placeholder="待发送正文"
                    className="w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] p-2 text-xs focus:border-[var(--accent-primary)] focus:outline-none"
                  />
                  <label className="flex items-center gap-2 text-[11px] text-[var(--text-secondary)] cursor-pointer">
                    <input
                      type="checkbox"
                      checked={actionApproved}
                      onChange={(e) => setActionApproved(e.target.checked)}
                      className="accent-[var(--accent-action)]"
                    />
                    我已核对目标与正文，明确授权发送此条消息
                  </label>
                  <Button
                    variant="primary"
                    size="xs"
                    disabled={
                      !actionApproved || !actionTarget.trim() || !actionText.trim() || sendingAction
                    }
                    onClick={async () => {
                      setSendingAction(true);
                      try {
                        const res = await api.executeAgentAction(
                          actionChannel,
                          actionTarget.trim(),
                          actionText.trim(),
                          null,
                          'text_only'
                        );
                        onToast(res);
                        setActionApproved(false);
                      } catch (e) {
                        onToast(String(e));
                      } finally {
                        setSendingAction(false);
                      }
                    }}
                  >
                    {sendingAction ? '正在发送…' : '经授权执行发送'}
                  </Button>
                </div>
              </div>
            )}

            {drawerTab === 'evidence' && (
              <div className="space-y-3">
                {selectedRun ? (
                  <>
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate font-medium text-[var(--text-primary)]">
                        运行 {selectedRun.id.slice(0, 12)}
                      </span>
                      <Button
                        variant="secondary"
                        size="xs"
                        onClick={async () => {
                          try {
                            const out = await api.exportAgentRunMarkdown(selectedRun.id);
                            onToast(`已导出运行记录：${out}`);
                          } catch (e) {
                            onToast(String(e));
                          }
                        }}
                      >
                        <Download className="h-3 w-3" />
                        导出 MD
                      </Button>
                    </div>
                    {!!selectedRun.steps?.length && (
                      <details className="space-y-2 rounded-xl border border-[var(--divider)] p-3">
                        <summary className="cursor-pointer font-medium">
                          工具执行记录 · {selectedRun.steps.length} 步
                        </summary>
                        {selectedRun.steps.map((step) => {
                          const path =
                            step.arguments &&
                            typeof step.arguments === 'object' &&
                            'path' in step.arguments
                              ? String(step.arguments.path)
                              : '';
                          return (
                            <div key={step.index} className="mt-2 break-all text-sm">
                              <span
                                className={
                                  step.ok ? 'text-[var(--status-ok)]' : 'text-[var(--text-muted)]'
                                }
                              >
                                {step.ok ? '完成' : '失败'}
                              </span>
                              {' · '}
                              {step.tool} · {step.elapsed_ms} ms
                              {path && (
                                <div className="text-xs text-[var(--text-muted)]">{path}</div>
                              )}
                              <div className="text-xs text-[var(--text-muted)]">{step.summary}</div>
                            </div>
                          );
                        })}
                      </details>
                    )}
                    {selectedRun.evidence.length === 0 ? (
                      <div className="py-8 text-center text-[var(--text-muted)]">
                        本次运行没有工具证据条目
                      </div>
                    ) : (
                      selectedRun.evidence.map((ev) => (
                        <div
                          key={ev.id}
                          className="space-y-2 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/45 p-3"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <PillBadge tone="ok">{ev.tool}</PillBadge>
                            <span className="text-[10px] text-[var(--text-muted)]">
                              {ev.source}
                            </span>
                          </div>
                          <div className="font-medium text-[var(--text-primary)]">{ev.summary}</div>
                          {ev.verbatim_quotes.length > 0 && (
                            <div className="space-y-1.5 pt-1">
                              {ev.verbatim_quotes.slice(0, 12).map((q) => (
                                <button
                                  key={`${q.source}:${q.session_id}:${q.message_id}`}
                                  type="button"
                                  onClick={() =>
                                    onJumpToMessage(q.source, q.session_id, q.message_id)
                                  }
                                  className="group w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] p-2 text-left hover:border-[var(--accent-primary)] cursor-pointer"
                                >
                                  <div className="flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                                    <span className="flex items-center gap-1">
                                      <SourceBadge source={q.source} compact />
                                      <span>{q.is_self ? '我' : q.sender_name}</span>
                                    </span>
                                    <span className="inline-flex items-center gap-0.5 text-[var(--accent-primary)]">
                                      {formatDateTime(q.timestamp_ms)}
                                      <ArrowUpRight className="h-3 w-3" />
                                    </span>
                                  </div>
                                  <div className="mt-1 line-clamp-3 text-[11px] text-[var(--text-secondary)]">
                                    {q.content}
                                  </div>
                                </button>
                              ))}
                            </div>
                          )}
                        </div>
                      ))
                    )}
                  </>
                ) : (
                  <div className="py-10 text-center text-[var(--text-muted)]">
                    点击任意已完成轮次的「查看证据与原文」，即可在此核对每条原话并一键回跳聊天定位。
                  </div>
                )}
              </div>
            )}

            {drawerTab === 'attachments' && (
              <div className="space-y-3">
                <label className="flex items-center justify-between">
                  发送方
                  <select
                    className="h-8 rounded-md border bg-[var(--bg-input)] px-2"
                    value={direction}
                    onChange={(e) => setDirection(e.target.value as AttachmentDirection)}
                  >
                    <option value="all">全部</option>
                    <option value="other_only">对方发来</option>
                    <option value="self_only">我发出</option>
                  </select>
                </label>
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[var(--text-muted)]">
                    当前显示 {scopeAttachments.length} 项，最多 200 项
                  </span>
                  <Button
                    variant="primary"
                    size="xs"
                    disabled={scopeAttachments.every((a) => a.status !== 'verified')}
                    onClick={() => setCopyDialogOpen(true)}
                  >
                    <FolderArchive className="h-3 w-3" />
                    确认整理复制
                  </Button>
                </div>
                {loadingScopeAttachments ? (
                  <div className="py-8 text-center text-[var(--text-muted)]">
                    正在核对当前范围附件…
                  </div>
                ) : scopeAttachments.length === 0 ? (
                  <div className="py-8 text-center text-[var(--text-muted)]">
                    当前锁定范围内未发现文件、图片、视频或链接
                  </div>
                ) : (
                  <div className="space-y-2">
                    {scopeAttachments.map((item) => (
                      <div
                        key={item.entry_id}
                        className="rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] p-2.5"
                      >
                        <div className="flex items-start justify-between gap-2">
                          <span className="truncate font-medium text-[var(--text-primary)]">
                            {item.name}
                          </span>
                          <PillBadge
                            tone={
                              item.status === 'verified'
                                ? 'ok'
                                : item.status === 'link'
                                  ? 'qq'
                                  : item.status === 'uncertain'
                                    ? 'warn'
                                    : 'neutral'
                            }
                          >
                            {item.status === 'verified'
                              ? '已核对'
                              : item.status === 'link'
                                ? '链接'
                                : item.status === 'uncertain'
                                  ? '不确定'
                                  : '待下载'}
                          </PillBadge>
                        </div>
                        <div className="mt-1 flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                          <span>
                            {item.session_title} · {item.is_self ? '我' : item.sender_name}
                          </span>
                          <button
                            type="button"
                            onClick={() =>
                              onJumpToMessage(item.source, item.session_id, item.message_id)
                            }
                            className="text-[var(--accent-primary)] hover:underline cursor-pointer"
                          >
                            回原消息
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}
          </div>
        </aside>
      )}

      <AttachmentCopyDialog
        open={copyDialogOpen}
        onClose={() => setCopyDialogOpen(false)}
        entries={scopeAttachments}
        defaultDir={defaultExportDir}
        onCopied={(r) => onToast(`已整理复制 ${r.copied_count} 个文件到 ${r.target_dir}`)}
      />

      <DialogModal
        open={Boolean(deleteTarget)}
        onClose={() => {
          if (!deleting) setDeleteTarget(null);
        }}
        title="确认删除该管家会话？"
        subtitle="仅删除本地 AI 管家对话记录，不会影响微信 / QQ NT 原始聊天档案。"
        maxWidthClass="max-w-md"
        footer={
          <>
            <Button
              variant="secondary"
              size="sm"
              disabled={deleting}
              onClick={() => setDeleteTarget(null)}
            >
              取消
            </Button>
            <Button
              variant="danger"
              size="sm"
              disabled={deleting}
              onClick={() => void handleConfirmDelete()}
            >
              <Trash2 className="h-3.5 w-3.5" />
              {deleting ? '删除中…' : '彻底删除'}
            </Button>
          </>
        }
      >
        <div className="space-y-2 text-xs text-[var(--text-secondary)]">
          <p>
            即将永久删除会话「
            <span className="font-semibold text-[var(--text-primary)]">
              {deleteTarget ? getConversationDisplayLabel(deleteTarget) : ''}
            </span>
            」及其全部多轮问答、压缩摘要与步骤记录，此操作不可撤销。
          </p>
          <p className="text-[var(--text-muted)]">
            如果只是暂时收起列表，建议改用「归档」以便日后随时恢复查阅。
          </p>
        </div>
      </DialogModal>
    </div>
  );
}

function TurnStatusBadge({ status }: { status: string }) {
  const s = status.toLowerCase();
  if (s === 'completed') return <PillBadge tone="ok">已完成</PillBadge>;
  if (s === 'in_progress' || s === 'inprogress') return <PillBadge tone="warn">生成中</PillBadge>;
  if (s === 'failed') return <PillBadge tone="err">失败</PillBadge>;
  if (s === 'interrupted') return <PillBadge tone="warn">中断待续</PillBadge>;
  return <PillBadge tone="neutral">已停止</PillBadge>;
}
