import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import { invoke } from '@tauri-apps/api/core';
import remarkGfm from 'remark-gfm';
import {
  Archive,
  ArchiveRestore,
  ArrowUp,
  ArrowUpRight,
  PanelLeftClose,
  PanelLeftOpen,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  X,
  Download,
  ExternalLink,
  FolderArchive,
  FolderOpen,
  FileText,
  ListChecks,
  Link2,
  History,
  MoreHorizontal,
  PanelRight,
  Pencil,
  Pin,
  PinOff,
  Plus,
  RotateCcw,
  Search,
  ShieldCheck,
  SlidersHorizontal,
  MessagesSquare,
  CalendarClock,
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
  PiApprovalRequest,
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
import { effectivePiAccess, pathWithin, turnAccessForTier, workspaceForPath, type PiTurnAccess, type PiWorkspaceRegistry } from '@/lib/piAccess';
import { PiAccessPanel } from '@/components/PiAccessPanel';
import { PiApprovalCard } from '@/components/PiApprovalCard';
import { ArtifactWorkspace } from '@/components/ArtifactWorkspace';
import {
  artifactTitleFromPath,
  buildArtifactFromTurn,
  hasStructuredArtifact,
  type ArtifactItem,
} from '@/lib/artifact';
import { ContextPicker, contextTimeRange, type ContextSelection } from '@/components/ContextPicker';
import { AtMentionMenu } from '@/components/AtMentionMenu';
import {
  buildAtMentionItems,
  findAtMention,
  stripAtMention,
  type AtMentionItem,
  type AtMentionMatch,
} from '@/lib/atMention';
import { api, onAgentStream, onPiApproval, onPiArtifact, pickFile, pickDirectory } from '@/lib/ipc';
import { useComposerDrop } from '@/lib/useComposerDrop';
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

interface ConversationGroup {
  key: 'active' | 'pinned' | 'today' | 'yesterday' | 'earlier';
  label: string;
  items: Conversation[];
}

function formatConversationTime(tsMs: number): string {
  const date = new Date(tsMs);
  if (Number.isNaN(date.getTime())) return '—';
  const now = new Date();
  const todayKey = formatDateKey(now.getTime());
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  const yesterdayKey = formatDateKey(yesterday.getTime());
  const dayKey = formatDateKey(tsMs);
  const hh = String(date.getHours()).padStart(2, '0');
  const mm = String(date.getMinutes()).padStart(2, '0');
  if (dayKey === todayKey || dayKey === yesterdayKey) return `${hh}:${mm}`;
  const month = String(date.getMonth() + 1).padStart(2, '0');
  const day = String(date.getDate()).padStart(2, '0');
  return date.getFullYear() === now.getFullYear()
    ? `${month}-${day}`
    : `${date.getFullYear()}-${month}-${day}`;
}

function groupConversationsByLocalDay(
  items: Conversation[],
  busyIds?: Set<string>
): ConversationGroup[] {
  const now = new Date();
  const todayKey = formatDateKey(now.getTime());
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  const yesterdayKey = formatDateKey(yesterday.getTime());
  const active: Conversation[] = [];
  const pinned: Conversation[] = [];
  const today: Conversation[] = [];
  const recentYesterday: Conversation[] = [];
  const earlier: Conversation[] = [];
  for (const item of items) {
    if (busyIds?.has(item.id)) {
      active.push(item);
      continue;
    }
    if (item.pinned_at_ms) {
      pinned.push(item);
      continue;
    }
    const key = formatDateKey(item.updated_at_ms);
    if (key === todayKey) today.push(item);
    else if (key === yesterdayKey) recentYesterday.push(item);
    else earlier.push(item);
  }
  const groups: ConversationGroup[] = [
    { key: 'active', label: '进行中 / 待确认', items: active },
    { key: 'pinned', label: '已固定', items: pinned },
    { key: 'today', label: '今天', items: today },
    { key: 'yesterday', label: '昨天', items: recentYesterday },
    { key: 'earlier', label: '更早', items: earlier },
  ];
  return groups.filter((group) => group.items.length > 0);
}

const AGENT_QUICK_STARTS: Array<{
  title: string;
  description: string;
  icon: typeof FileText;
  prompt: string;
  pick?: boolean;
}> = [
  {
    title: '分析本机文件',
    description: '读取所选文件，整理结论并标注行号',
    icon: FileText,
    prompt: '分析所选文件，整理关键结论并标注行号',
    pick: false,
  },
  {
    title: '处理项目目录',
    description: '选择工作目录和本轮允许的操作',
    icon: FolderOpen,
    prompt: '检查所选项目目录，概述结构并提出下一步建议',
    pick: true,
  },
  {
    title: '梳理待办与未决事项',
    description: '从当前聊天范围提取事项和原话',
    icon: ListChecks,
    prompt: '整理这个范围最近讨论的事项，列出尚未解决的问题并附原文',
  },
  {
    title: '提取文件与链接清单',
    description: '汇总聊天中提到的资料',
    icon: Link2,
    prompt: '列出这个范围内发送过的所有文件、课件和链接清单',
  },
];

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
  visible = true,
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
  visible?: boolean;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
  onAppendToDiary?: (text: string, date: string) => void;
  onDetachAgent?: (conversationId?: string) => void;
  onToast: (msg: string) => void;
}) {
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [conversationPreviews, setConversationPreviews] = useState<Record<string, string>>({});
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
  type PiChoice = { conversation: string | null; path?: string; file: boolean };
  const [piChoices, setPiChoices] = useState<Record<string, PiChoice>>({});
  const [piRegistry, setPiRegistry] = useState<PiWorkspaceRegistry | null>(null);
  const [piAccessByConversation, setPiAccessByConversation] = useState<Record<string, PiTurnAccess>>({});
  const accessKey = activeId ?? 'new';
  const piChoice = piChoices[accessKey];
  const setPiChoice = (choice: PiChoice) =>
    setPiChoices((prev) => ({ ...prev, [choice.conversation ?? 'new']: choice }));
  const requestedAccess = piAccessByConversation[accessKey] ?? { mode: 'ask' as const, shell: false };
  const setRequestedAccess = (access: PiTurnAccess) =>
    setPiAccessByConversation((prev) => ({ ...prev, [accessKey]: access }));
  useEffect(() => {
    let alive = true;
    const refresh = () => void invoke<PiWorkspaceRegistry>('list_pi_workspaces')
      .then((r) => { if (alive) setPiRegistry(r); }).catch(() => {});
    if (!demoMode && visible) {
      refresh();
      window.addEventListener('focus', refresh);
    }
    return () => { alive = false; window.removeEventListener('focus', refresh); };
  }, [demoMode, visible]);
  const [dismissedByConversation, setDismissedByConversation] = useState<Record<string, string>>({});
  const dismissedKey = activeId ?? 'new';
  const dismissed = dismissedByConversation[dismissedKey] ?? '';
  const setDismissedFor = (conversation: string | null, value: string) =>
    setDismissedByConversation((prev) => ({
      ...prev,
      [conversation ?? 'new']: value,
    }));
  const setDismissed = (value: string) => setDismissedFor(activeId, value);
  const detected = draftFile(draft);
  const detectedFile = detected !== dismissed ? detected : undefined;
  const selectedPath = piChoice ? piChoice.path
    : piRegistry?.workspaces.find((w) => w.id === piRegistry.default_id)?.path;
  const inSelectedDirectory = Boolean(detectedFile && piChoice?.path && !piChoice.file &&
    pathWithin(detectedFile, piChoice.path));
  const piPath = detectedFile && !inSelectedDirectory ? detectedFile : selectedPath;
  const piFile = detectedFile && !inSelectedDirectory ? true : Boolean(piChoice?.file);
  const savedWorkspace = workspaceForPath(piPath, piRegistry);
  const piAccess = effectivePiAccess(requestedAccess, savedWorkspace, piFile);
  const [scope, setScope] = useState<Scope>({});
  const [scopeDirty, setScopeDirty] = useState(false);
  const applyPiContext = (path: string, file: boolean) => {
    setDismissed(detected ?? '');
    setPiChoice({ conversation: activeId, path, file });
    setRequestedAccess({ mode: 'ask', shell: false });
  };
  const clearPiContext = () => {
    setPiChoice({ conversation: activeId, file: false });
    setDismissed(detected ?? '');
    setRequestedAccess({ mode: 'ask', shell: false });
  };
  // Shared selection entry point for the context menu and future @ / drop paths.
  const applyContextSelection = (selection: ContextSelection) => {
    if (selection.kind === 'session') {
      setScope((prev) => ({
        ...prev,
        source: selection.source,
        session_id: selection.sessionId,
      }));
      setScopeDirty(true);
      return true;
    }
    if (selection.kind === 'time') {
      setScope((prev) => ({
        ...prev,
        start_at_ms: selection.startMs,
        end_at_ms: selection.endMs,
      }));
      setScopeDirty(true);
      return true;
    }
    applyPiContext(selection.path, selection.kind === 'file');
    return true;
  };
  const choosePi = async (directory: boolean) => {
    const selected = directory
      ? await pickDirectory('Pi · 选择工作目录')
      : await pickFile('Pi · 选择只读文件');
    if (selected && activeRef.current === activeId) {
      applyContextSelection({ kind: directory ? 'directory' : 'file', path: selected });
      return true;
    }
    return false;
  };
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
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [compactHistory, setCompactHistory] = useState(false);
  const [topMenuOpen, setTopMenuOpen] = useState(false);
  const [composerOverlay, setComposerOverlay] = useState<
    'pi' | 'models' | 'schedule' | 'context' | 'mention' | null
  >(null);
  const [atMention, setAtMention] = useState<AtMentionMatch | null>(null);
  const [mentionIndex, setMentionIndex] = useState(0);
  const composingRef = useRef(false);
  const stoppedPendingRef = useRef<Record<string, string>>({});
  const justSelectedMentionRef = useRef(0);
  const onModelMenuOpenChange = useCallback(
    (open: boolean) => setComposerOverlay(open ? 'models' : null),
    []
  );
  const onPiMenuOpenChange = useCallback(
    (open: boolean) => setComposerOverlay(open ? 'pi' : null),
    []
  );
  const onContextMenuOpenChange = useCallback(
    (open: boolean) => setComposerOverlay(open ? 'context' : null),
    []
  );
  const model = useAgentModels({
    config,
    demoMode,
    onConfigUpdated,
    onOpenModelSettings,
    onToast,
    menuOpen: composerOverlay === 'models',
    onMenuOpenChange: onModelMenuOpenChange,
  });
  const seenSeed = useRef<number | null>(null);
  const [drawerTab, setDrawerTab] = useState<'scope' | 'task' | 'evidence' | 'attachments'>(
    'scope'
  );
  const [selectedRun, setSelectedRun] = useState<RunRecord | null>(null);
  const [legacyRunsOpen, setLegacyRunsOpen] = useState(false);
  const [legacyRuns, setLegacyRuns] = useState<RunSummary[]>([]);
  const [listFilter, setListFilter] = useState<'active' | 'archived'>('active');
  const [sidebarQuery, setSidebarQuery] = useState('');
  const [deleteTarget, setDeleteTarget] = useState<Conversation | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [renameTarget, setRenameTarget] = useState<Conversation | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const [renaming, setRenaming] = useState(false);
  const [fullAccessConfirmOpen, setFullAccessConfirmOpen] = useState(false);
  const [pendingApprovals, setPendingApprovals] = useState<Record<string, PiApprovalRequest>>({});
  const [resolvingApprovalId, setResolvingApprovalId] = useState<string | null>(null);
  const [artifactsByConversation, setArtifactsByConversation] = useState<
    Record<string, ArtifactItem[]>
  >({});
  const [openArtifact, setOpenArtifact] = useState<ArtifactItem | null>(null);
  const [artifactChecklistState, setArtifactChecklistState] = useState<
    Record<string, Record<string, boolean>>
  >({});
  const artifactTriggerRef = useRef<HTMLElement | null>(null);
  const [widePreview, setWidePreview] = useState(() =>
    typeof window !== 'undefined' ? window.matchMedia('(min-width: 1100px)').matches : true
  );
  const [stoppedPrompts, setStoppedPrompts] = useState<Record<string, string>>({});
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
  const agentSpaceRef = useRef<HTMLDivElement>(null);
  const topMenuRef = useRef<HTMLDivElement>(null);
  const topMenuTriggerRef = useRef<HTMLButtonElement>(null);
  const composerInputRef = useRef<HTMLTextAreaElement>(null);
  const composerFieldRef = useRef<HTMLDivElement>(null);
  const scheduleBoxRef = useRef<HTMLDivElement>(null);
  const scheduleTriggerRef = useRef<HTMLButtonElement>(null);
  const followLatest = useRef(true);
  const showLatest = useCallback(() => {
    followLatest.current = true;
    const thread = threadRef.current;
    if (thread?.clientHeight) thread.scrollTop = thread.scrollHeight;
  }, []);
  const scheduleOpen = composerOverlay === 'schedule';
  const showEmptyStage = !loading && turns.length === 0;

  const resizeComposerInput = useCallback(() => {
    const input = composerInputRef.current;
    if (
      !input ||
      document.visibilityState === 'hidden' ||
      input.getClientRects().length === 0
    ) {
      return;
    }
    const maxHeight = parseFloat(getComputedStyle(input).maxHeight);
    input.style.height = 'auto';
    const nextHeight = Number.isFinite(maxHeight)
      ? Math.min(input.scrollHeight, maxHeight)
      : input.scrollHeight;
    input.style.height = `${nextHeight}px`;
    input.style.overflowY =
      Number.isFinite(maxHeight) && input.scrollHeight > maxHeight ? 'auto' : 'hidden';
  }, []);

  useLayoutEffect(() => {
    resizeComposerInput();
  }, [draft, activeId, resizeComposerInput, showEmptyStage]);

  useLayoutEffect(() => {
    const input = composerInputRef.current;
    if (!input) return;
    let frame = 0;
    let lastWidth = -1;
    const schedule = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        resizeComposerInput();
      });
    };
    const observer = new ResizeObserver((entries) => {
      const width = entries[0]?.contentRect.width ?? 0;
      if (width <= 0) {
        lastWidth = -1;
        return;
      }
      if (Math.abs(width - lastWidth) < 0.5) return;
      lastWidth = width;
      schedule();
    });
    const intersection = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) schedule();
    });
    const onVisibility = () => {
      if (document.visibilityState === 'visible') schedule();
    };
    observer.observe(input);
    intersection.observe(input);
    window.addEventListener('resize', schedule);
    window.visualViewport?.addEventListener('resize', schedule);
    window.addEventListener('focus', schedule);
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      intersection.disconnect();
      window.removeEventListener('resize', schedule);
      window.visualViewport?.removeEventListener('resize', schedule);
      window.removeEventListener('focus', schedule);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [resizeComposerInput, showEmptyStage]);

  useEffect(() => {
    if (!scheduleOpen) return;
    const pointer = (event: PointerEvent) => {
      if (!scheduleBoxRef.current?.contains(event.target as Node)) setComposerOverlay(null);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setComposerOverlay(null);
        scheduleTriggerRef.current?.focus();
      }
    };
    document.addEventListener('pointerdown', pointer);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', pointer);
      document.removeEventListener('keydown', key);
    };
  }, [scheduleOpen]);

  useLayoutEffect(() => {
    if (!showEmptyStage || !composerOverlay) return;
    const stage = agentSpaceRef.current?.querySelector<HTMLElement>('.agent-empty-stage');
    if (!stage) return;
    const panelSelector =
      composerOverlay === 'pi'
        ? '.pi-access-panel'
        : composerOverlay === 'models'
          ? '.agent-model-panel'
          : composerOverlay === 'context'
            ? '.pi-context-panel'
            : composerOverlay === 'mention'
              ? '.pi-mention-panel'
              : '.pi-schedule-panel';
    const measure = () => {
      const panel = stage.querySelector<HTMLElement>(panelSelector);
      if (!panel) return;
      const stageTop = stage.getBoundingClientRect().top;
      const panelBottom = panel.getBoundingClientRect().bottom;
      const available = Math.max(96, Math.floor(panelBottom - stageTop - 8));
      stage.style.setProperty('--agent-empty-popover-max-height', `${available}px`);
    };
    measure();
    const resize = new ResizeObserver(measure);
    resize.observe(stage);
    const onScroll = () => measure();
    stage.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', measure);
    return () => {
      stage.style.removeProperty('--agent-empty-popover-max-height');
      resize.disconnect();
      stage.removeEventListener('scroll', onScroll);
      window.removeEventListener('resize', measure);
    };
  }, [composerOverlay, showEmptyStage]);

  useLayoutEffect(() => {
    const space = agentSpaceRef.current;
    if (!space) return;
    let previous: boolean | null = null;
    const update = () => {
      const compact = space.getBoundingClientRect().width <= 960;
      setCompactHistory(compact);
      // The same state controls a desktop rail and a narrow overlay. Closing
      // the overlay whenever the layout crosses the breakpoint prevents a
      // drawer opened at one width from unexpectedly staying open at another.
      if (previous !== null && previous !== compact) setHistoryOpen(false);
      else if (!compact) setHistoryOpen(false);
      previous = compact;
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(space);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!topMenuOpen) return;
    const pointer = (event: PointerEvent) => {
      if (!topMenuRef.current?.contains(event.target as Node)) setTopMenuOpen(false);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setTopMenuOpen(false);
        topMenuTriggerRef.current?.focus();
      }
    };
    document.addEventListener('pointerdown', pointer);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', pointer);
      document.removeEventListener('keydown', key);
    };
  }, [topMenuOpen]);

  useEffect(() => {
    const mq = window.matchMedia('(min-width: 1100px)');
    const sync = () => setWidePreview(mq.matches);
    sync();
    mq.addEventListener('change', sync);
    return () => mq.removeEventListener('change', sync);
  }, []);

  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (
        event.key !== 'Escape' ||
        topMenuOpen ||
        composerOverlay ||
        fullAccessConfirmOpen ||
        Boolean(renameTarget) ||
        Boolean(deleteTarget) ||
        Boolean(openArtifact)
      )
        return;
      if (historyOpen) {
        setHistoryOpen(false);
        return;
      }
      if (drawerOpen) setDrawerOpen(false);
    };
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, [
    topMenuOpen,
    composerOverlay,
    fullAccessConfirmOpen,
    renameTarget,
    deleteTarget,
    openArtifact,
    historyOpen,
    drawerOpen,
  ]);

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
  }, [activeId, demoMode, showLatest, showEmptyStage]);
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
        const pendingStopTurnId = stoppedPendingRef.current[convId];
        if (pendingStopTurnId) {
          const stoppedTurn =
            detail.turns.find((t) => t.id === pendingStopTurnId) ??
            [...detail.turns].reverse().find((t) => t.status.toLowerCase() === 'stopped');
          if (stoppedTurn?.user_text) {
            delete stoppedPendingRef.current[convId];
            setStoppedPrompts((prev) => ({ ...prev, [convId]: stoppedTurn.user_text }));
          }
        }
        const latestSummaryTurn = [...detail.turns]
          .reverse()
          .find((turn) => (turn.assistant_text || turn.user_text).trim());
        if (latestSummaryTurn) {
          const summary = (latestSummaryTurn.assistant_text || latestSummaryTurn.user_text)
            .replace(/\s+/g, ' ')
            .trim();
          if (summary) {
            setConversationPreviews((prev) =>
              prev[convId] === summary ? prev : { ...prev, [convId]: summary }
            );
          }
        }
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
    setTopMenuOpen(false);
    setComposerOverlay(null);
    setOpenArtifact(null);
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

  useEffect(() => {
    if (demoMode) {
      setPendingApprovals({});
      return;
    }
    let disposed = false;
    let unlistenApproval: (() => void) | null = null;
    let unlistenArtifact: (() => void) | null = null;
    onPiApproval((ev) => {
      if (disposed) return;
      if (ev.status === 'pending') {
        setPendingApprovals((prev) => ({
          ...prev,
          [ev.request.request_id]: ev.request,
        }));
      } else {
        setPendingApprovals((prev) => {
          if (!prev[ev.request_id]) return prev;
          const next = { ...prev };
          delete next[ev.request_id];
          return next;
        });
        setOpenArtifact((prev) =>
          prev && prev.approvalRequestId === ev.request_id
            ? ev.approved
              ? { ...prev, status: 'saved', approvalRequestId: undefined }
              : null
            : prev
        );
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlistenApproval = fn;
    });
    onPiArtifact((ev) => {
      if (disposed) return;
      const item: ArtifactItem = {
        id: ev.id,
        conversationId: ev.conversation_id,
        path: ev.path,
        title: ev.title || artifactTitleFromPath(ev.path),
        kind: ev.kind === 'edit' ? 'edit' : 'write',
        status: 'saved',
        oldText: ev.old_text ?? undefined,
        content: ev.content,
        updatedAtMs: ev.updated_at_ms,
      };
      setArtifactsByConversation((prev) => {
        const list = prev[ev.conversation_id] ?? [];
        const withoutSamePath = list.filter((x) => !x.path || x.path !== item.path);
        return { ...prev, [ev.conversation_id]: [item, ...withoutSamePath].slice(0, 20) };
      });
    }).then((fn) => {
      if (disposed) fn();
      else unlistenArtifact = fn;
    });
    return () => {
      disposed = true;
      unlistenApproval?.();
      unlistenArtifact?.();
    };
  }, [demoMode]);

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

  const handleTogglePin = async (conv: Conversation) => {
    const nextPinned = !conv.pinned_at_ms;
    try {
      await api.setAgentConversationPinned(conv.id, nextPinned);
      const list = await api.listAgentConversations();
      setConversations(list);
      onToast(
        nextPinned
          ? `已固定会话「${getConversationDisplayLabel(conv)}」`
          : `已取消固定「${getConversationDisplayLabel(conv)}」`
      );
    } catch (e) {
      onToast(String(e));
    }
  };

  const handleConfirmRename = async () => {
    if (!renameTarget) return;
    const title = renameDraft.trim();
    if (!title) return;
    setRenaming(true);
    try {
      await api.renameAgentConversation(renameTarget.id, title);
      const list = await api.listAgentConversations();
      setConversations(list);
      setRenameTarget(null);
      setRenameDraft('');
      onToast(`已重命名为「${title}」`);
    } catch (e) {
      onToast(String(e));
    } finally {
      setRenaming(false);
    }
  };

  const handleResolveApproval = async (request: PiApprovalRequest, approved: boolean) => {
    if (resolvingApprovalId) return;
    setResolvingApprovalId(request.request_id);
    try {
      await api.resolvePiApproval(request.request_id, approved);
      setPendingApprovals((prev) => {
        const next = { ...prev };
        delete next[request.request_id];
        return next;
      });
      setOpenArtifact((prev) =>
        prev && prev.approvalRequestId === request.request_id
          ? approved
            ? { ...prev, status: 'saved', approvalRequestId: undefined }
            : null
          : prev
      );
      onToast(approved ? '已允许本次操作' : '已暂缓执行该操作');
    } catch (e) {
      onToast(String(e));
    } finally {
      setResolvingApprovalId(null);
    }
  };

  const openArtifactPanel = useCallback((item: ArtifactItem, trigger?: HTMLElement | null) => {
    artifactTriggerRef.current = trigger ?? (document.activeElement as HTMLElement | null);
    setDrawerOpen(false);
    setHistoryOpen(false);
    setOpenArtifact(item);
  }, []);

  const closeArtifactPanel = useCallback(() => {
    setOpenArtifact(null);
    const trigger = artifactTriggerRef.current;
    artifactTriggerRef.current = null;
    if (trigger?.isConnected) {
      requestAnimationFrame(() => trigger.focus());
    }
  }, []);

  const openApprovalDiff = useCallback(
    (request: PiApprovalRequest, trigger?: HTMLElement | null) => {
      const item: ArtifactItem = {
        id: `apr_art_${request.request_id}`,
        conversationId: request.conversation_id,
        path: request.path ?? undefined,
        title: request.path ? artifactTitleFromPath(request.path) : request.title,
        kind: request.kind === 'edit' ? 'edit' : 'write',
        status: 'draft',
        oldText: request.old_text ?? undefined,
        content: request.new_text ?? '',
        updatedAtMs: request.created_at_ms,
        approvalRequestId: request.request_id,
      };
      openArtifactPanel(item, trigger);
    },
    [openArtifactPanel]
  );

  const handleToggleChecklist = useCallback(
    (artifactId: string, itemId: string, defaultChecked: boolean) => {
      if (!activeId) return;
      const scopeKey = `${activeId}:${artifactId}`;
      setArtifactChecklistState((prev) => {
        const cur = prev[scopeKey] ?? {};
        const currentVal = cur[itemId] !== undefined ? cur[itemId] : defaultChecked;
        return {
          ...prev,
          [scopeKey]: {
            ...cur,
            [itemId]: !currentVal,
          },
        };
      });
    },
    [activeId]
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
        setPiAccessByConversation((prev) => ({ ...prev, [convId!]: requestedAccess }));
        void refreshConversations();
      }
      persistDraft(convId);
      await pending.current.get(convId);
      setPiChoice({ conversation: convId, path: piPath, file: Boolean(piFile) });
      if (activeRef.current !== convId) return;
      const turn = await api.sendAgentTurn(convId, q, scope, scopeDirty, piPath, piAccess);
      setDismissedFor(convId, '');
      if (activeRef.current === convId) {
        ++loaded.current;
        showLatest();
        setLoading(false);
        setDraft('');
        setScopeDirty(false);
        setStoppedPrompts((prev) => {
          if (!prev[convId!]) return prev;
          const next = { ...prev };
          delete next[convId!];
          return next;
        });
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
      const retryFile = draftFile(turn.user_text);
      const useDirectory = Boolean(retryFile && piChoice?.path && !piChoice.file && pathWithin(retryFile, piChoice.path));
      const retryPath = retryFile && !useDirectory ? retryFile : (useDirectory ? piChoice?.path : piPath);
      const retryAccess = effectivePiAccess(requestedAccess, workspaceForPath(retryPath, piRegistry),
        retryFile ? !useDirectory : Boolean(piFile));
      const nextTurn = await api.retryAgentTurn(
        activeId,
        turn.id,
        turn.generation,
        scope,
        resume,
        retryPath,
        retryAccess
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
    const stopTurnId = activeStream?.turnId;
    const currentTurn = stopTurnId
      ? turns.find((t) => t.id === stopTurnId)
      : undefined;
    if (currentTurn?.user_text) {
      setStoppedPrompts((prev) => ({ ...prev, [activeId]: currentTurn.user_text }));
      delete stoppedPendingRef.current[activeId];
    } else if (stopTurnId) {
      stoppedPendingRef.current[activeId] = stopTurnId;
    } else {
      stoppedPendingRef.current[activeId] = '__latest__';
    }
    await api.stopAgentTurn(activeId);
    onToast('已中断处理，可将问题放回输入框继续调整');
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

  const pendingApprovalList = useMemo(
    () => Object.values(pendingApprovals),
    [pendingApprovals]
  );
  const pendingApprovalConversationIds = useMemo(
    () => new Set(pendingApprovalList.map((req) => req.conversation_id)),
    [pendingApprovalList]
  );
  const activePendingApprovals = useMemo(
    () =>
      activeId
        ? pendingApprovalList
            .filter((req) => req.conversation_id === activeId)
            .sort((a, b) => a.created_at_ms - b.created_at_ms)
        : [],
    [pendingApprovalList, activeId]
  );
  const activeArtifacts = useMemo(
    () => (activeId ? artifactsByConversation[activeId] ?? [] : []),
    [artifactsByConversation, activeId]
  );
  const busyConversationIds = useMemo(() => {
    const ids = new Set<string>(Object.keys(streams));
    for (const id of pendingApprovalConversationIds) ids.add(id);
    return ids;
  }, [streams, pendingApprovalConversationIds]);

  const activeConversations = useMemo(
    () => conversations.filter((c) => !c.archived_at_ms),
    [conversations]
  );
  const archivedConversations = useMemo(
    () => conversations.filter((c) => Boolean(c.archived_at_ms)),
    [conversations]
  );
  const filteredConversations = useMemo(() => {
    const base = listFilter === 'archived' ? archivedConversations : activeConversations;
    const q = sidebarQuery.trim().toLowerCase();
    if (!q) return base;
    return base.filter((conv) => {
      const label = getConversationDisplayLabel(conv).toLowerCase();
      const preview = (conversationPreviews[conv.id] ?? '').toLowerCase();
      const convDraft = (conv.draft ?? '').toLowerCase();
      return label.includes(q) || preview.includes(q) || convDraft.includes(q);
    });
  }, [
    listFilter,
    archivedConversations,
    activeConversations,
    sidebarQuery,
    getConversationDisplayLabel,
    conversationPreviews,
  ]);
  const visibleConversations = filteredConversations;
  const conversationGroups = useMemo(
    () =>
      listFilter === 'archived'
        ? groupConversationsByLocalDay(visibleConversations)
        : groupConversationsByLocalDay(visibleConversations, busyConversationIds),
    [listFilter, visibleConversations, busyConversationIds]
  );
  const activeConversation = useMemo(
    () => conversations.find((c) => c.id === activeId) ?? null,
    [conversations, activeId]
  );
  const activeConversationLabel = activeConversation
    ? getConversationDisplayLabel(activeConversation)
    : '新对话';
  const openInspector = useCallback(
    (tab: 'scope' | 'task' | 'evidence' | 'attachments' = 'scope') => {
      setHistoryOpen(false);
      setDrawerTab(tab);
      setDrawerOpen(true);
    },
    []
  );
  const toggleHistoryPane = useCallback(() => {
    setTopMenuOpen(false);
    if (!compactHistory) {
      setSidebarCollapsed((collapsed) => !collapsed);
      return;
    }
    setHistoryOpen((open) => {
      const next = !open;
      if (next) setDrawerOpen(false);
      return next;
    });
  }, [compactHistory]);
  const toggleInspector = useCallback(() => {
    setHistoryOpen(false);
    setDrawerOpen((open) => !open);
  }, []);
  const getConversationSummary = useCallback(
    (conv: Conversation) => {
      const waiting = pendingApprovalList.find((req) => req.conversation_id === conv.id);
      if (waiting) {
        return { tone: 'approval' as const, text: `等待你的确认：${waiting.title}` };
      }
      const stream = streams[conv.id];
      if (stream) {
        return { tone: 'running' as const, text: stream.progress.trim() || '正在处理…' };
      }
      const draftText = (conv.id === activeId ? draft : conv.draft || '').trim();
      if (draftText) {
        const cleaned = draftText.replace(/^草稿[:：]\s*/, '');
        return { tone: 'draft' as const, text: `草稿：${cleaned}` };
      }
      const cached = conversationPreviews[conv.id]?.trim();
      if (cached) return { tone: 'recent' as const, text: cached };
      const scopeParts: string[] = [];
      if (conv.scope?.source) scopeParts.push(sourceLabel(conv.scope.source));
      if (conv.scope?.session_id) scopeParts.push('指定会话');
      if (conv.scope?.start_at_ms || conv.scope?.end_at_ms) scopeParts.push('限定日期');
      if (scopeParts.length) {
        return { tone: 'recent' as const, text: `范围：${scopeParts.join(' · ')}` };
      }
      if (conv.archived_at_ms) {
        return { tone: 'recent' as const, text: '已归档 · 历史记录已保留' };
      }
      return { tone: 'recent' as const, text: '最近对话 · 已保存' };
    },
    [streams, pendingApprovalList, activeId, draft, conversationPreviews]
  );
  const mentionOpen = composerOverlay === 'mention' && Boolean(atMention);
  const mentionItems = useMemo(
    () =>
      mentionOpen && atMention
        ? buildAtMentionItems({
            query: atMention.query,
            sessions,
            displayName: (title) => maskName(title, demoMode),
            registry: piRegistry,
          })
        : [],
    [mentionOpen, atMention, sessions, demoMode, piRegistry]
  );

  useEffect(() => {
    if (composerOverlay !== 'mention') {
      setAtMention(null);
      setMentionIndex(0);
    }
  }, [composerOverlay]);

  useEffect(() => {
    setMentionIndex((prev) =>
      mentionItems.length === 0 ? 0 : Math.min(prev, mentionItems.length - 1)
    );
  }, [mentionItems.length]);

  const closeAtMention = useCallback(() => {
    setAtMention(null);
    setMentionIndex(0);
    setComposerOverlay((prev) => (prev === 'mention' ? null : prev));
  }, []);

  const syncAtMention = useCallback(
    (value: string, caret: number | null | undefined) => {
      if (
        composingRef.current ||
        sample ||
        sending ||
        Boolean(activeStream) ||
        Boolean(activeConversation?.archived_at_ms)
      ) {
        closeAtMention();
        return;
      }
      const pos = typeof caret === 'number' ? caret : value.length;
      const match = findAtMention(value, pos);
      if (!match) {
        setAtMention(null);
        setComposerOverlay((prev) => (prev === 'mention' ? null : prev));
        return;
      }
      setAtMention(match);
      setMentionIndex(0);
      setComposerOverlay('mention');
    },
    [sample, sending, activeStream, activeConversation?.archived_at_ms, closeAtMention]
  );

  const selectMentionItem = (item: AtMentionItem, viaKeyboard = false) => {
    const match = atMention;
    closeAtMention();
    if (match) {
      if (viaKeyboard) justSelectedMentionRef.current = Date.now();
      const { nextText, nextCaret } = stripAtMention(draft, match);
      const cleanText = viaKeyboard ? nextText.replace(/\r?\n$/, '') : nextText;
      handleDraftChange(cleanText);
      requestAnimationFrame(() => {
        const input = composerInputRef.current;
        if (input) {
          input.focus();
          const pos = Math.min(nextCaret, cleanText.length);
          input.setSelectionRange(pos, pos);
        }
      });
    }
    if (item.kind === 'session') {
      applyContextSelection({
        kind: 'session',
        source: item.source,
        sessionId: item.sessionId,
      });
      return;
    }
    if (item.kind === 'workspace') {
      applyContextSelection({ kind: 'workspace', path: item.path });
      return;
    }
    if (item.kind === 'time') {
      const range = contextTimeRange(item.preset);
      applyContextSelection({ kind: 'time', preset: item.preset, ...range });
      return;
    }
    void choosePi(item.kind === 'pick_directory').catch((e) => onToast(String(e)));
  };

  const dropEnabled =
    !demoMode &&
    !sample &&
    visible &&
    !sending &&
    !activeStream &&
    !activeConversation?.archived_at_ms;
  const dropState = useComposerDrop({
    targetRef: composerFieldRef,
    enabled: dropEnabled,
    identity: activeId ?? 'new',
    onSelect: (selection) => {
      applyContextSelection({ kind: selection.kind, path: selection.path });
    },
    onNotice: (msg) => onToast(msg),
  });

  const activeStoppedPrompt = activeId ? stoppedPrompts[activeId] : undefined;
  const composerNode = (
    <div className="agent-composer-inner">
      {activeStoppedPrompt && !activeStream && (
        <div role="status" className="agent-stopped-bar">
          <span>已中断处理，可继续调整后重新发送</span>
          <div>
            <button
              type="button"
              onClick={() => {
                handleDraftChange(activeStoppedPrompt);
                setStoppedPrompts((prev) => {
                  if (!activeId) return prev;
                  const next = { ...prev };
                  delete next[activeId];
                  return next;
                });
                requestAnimationFrame(() => composerInputRef.current?.focus());
              }}
            >
              放回输入框
            </button>
            <button
              type="button"
              aria-label="忽略提示"
              onClick={() => {
                if (!activeId) return;
                setStoppedPrompts((prev) => {
                  const next = { ...prev };
                  delete next[activeId];
                  return next;
                });
              }}
            >
              <X size={13} />
            </button>
          </div>
        </div>
      )}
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
      <div
        ref={composerFieldRef}
        className={`agent-field${dropState.active ? ' is-drop-active' : ''}`}
      >
        {dropState.active && (
          <div className="agent-drop-hint" role="status" aria-live="polite">
            {dropState.message}
          </div>
        )}
        <AtMentionMenu
          open={mentionOpen}
          query={atMention?.query ?? ''}
          items={mentionItems}
          activeIndex={mentionIndex}
          onHover={setMentionIndex}
          onSelect={selectMentionItem}
          onClose={closeAtMention}
        />
        {(scope.source || scope.session_id || scope.start_at_ms || scope.end_at_ms || piPath) && (
          <div className="pi-context-tags" aria-label="已选上下文">
            {(scope.source || scope.session_id) && (
              <span className="pi-context-tag">
                <MessagesSquare size={14} aria-hidden="true" />
                <span className="pi-context-tag-label">
                  {sourceLabel(scope.source)} ·{' '}
                  {scopeSessionObj
                    ? maskName(scopeSessionObj.title, demoMode)
                    : scope.session_id || '全部会话'}
                </span>
                <button
                  type="button"
                  aria-label="移除聊天会话上下文"
                  onClick={() => {
                    setScope((prev) => ({ ...prev, source: null, session_id: null }));
                    setScopeDirty(true);
                  }}
                >
                  <X size={13} />
                </button>
              </span>
            )}
            {(scope.start_at_ms || scope.end_at_ms) && (
              <span className="pi-context-tag">
                <Clock size={14} aria-hidden="true" />
                <span className="pi-context-tag-label">
                  {scope.start_at_ms ? formatDateKey(scope.start_at_ms) : '不限'} ~{' '}
                  {scope.end_at_ms ? formatDateKey(scope.end_at_ms) : '不限'}
                </span>
                <button
                  type="button"
                  aria-label="移除时间范围上下文"
                  onClick={() => {
                    setScope((prev) => ({
                      ...prev,
                      start_at_ms: null,
                      end_at_ms: null,
                    }));
                    setScopeDirty(true);
                  }}
                >
                  <X size={13} />
                </button>
              </span>
            )}
            {piPath && (
              <span className="pi-context-tag" title={piPath}>
                {piFile ? (
                  <FileText size={14} aria-hidden="true" />
                ) : (
                  <FolderOpen size={14} aria-hidden="true" />
                )}
                <span className="pi-context-tag-label">
                  {piFile ? '只读文件' : '目录'} · {piPath.split(/[\\/]/).filter(Boolean).at(-1) || piPath}
                </span>
                <button
                  type="button"
                  aria-label="移除文件或目录上下文"
                  onClick={clearPiContext}
                >
                  <X size={13} />
                </button>
              </span>
            )}
          </div>
        )}
        <textarea
          ref={composerInputRef}
          aria-label="向管家提问"
          aria-expanded={mentionOpen}
          aria-controls={mentionOpen ? 'pi-mention-panel' : undefined}
          disabled={loading || sending || !!activeConversation?.archived_at_ms}
          rows={1}
          value={draft}
          onCompositionStart={() => {
            composingRef.current = true;
          }}
          onCompositionEnd={(e) => {
            composingRef.current = false;
            syncAtMention(e.currentTarget.value, e.currentTarget.selectionStart);
          }}
          onChange={(e) => {
            const rawValue = e.target.value;
            const elapsed = Date.now() - justSelectedMentionRef.current;
            const nextValue =
              elapsed >= 0 && elapsed < 150 && (rawValue === '\n' || rawValue === '\r\n' || rawValue === `${draft}\n`)
                ? rawValue.replace(/\r?\n$/, '')
                : rawValue;
            handleDraftChange(nextValue);
            syncAtMention(nextValue, Math.min(e.target.selectionStart ?? nextValue.length, nextValue.length));
          }}
          onClick={(e) => {
            if (mentionOpen) syncAtMention(e.currentTarget.value, e.currentTarget.selectionStart);
          }}
          onKeyUp={(e) => {
            if (e.key === 'ArrowLeft' || e.key === 'ArrowRight' || e.key === 'Home' || e.key === 'End') {
              if (mentionOpen) syncAtMention(e.currentTarget.value, e.currentTarget.selectionStart);
            }
          }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
            if (mentionOpen) {
              if (e.key === 'Escape') {
                e.preventDefault();
                e.stopPropagation();
                closeAtMention();
                return;
              }
              if (mentionItems.length > 0) {
                if (e.key === 'ArrowDown') {
                  e.preventDefault();
                  e.stopPropagation();
                  setMentionIndex((idx) => (idx + 1) % mentionItems.length);
                  return;
                }
                if (e.key === 'ArrowUp') {
                  e.preventDefault();
                  e.stopPropagation();
                  setMentionIndex((idx) => (idx - 1 + mentionItems.length) % mentionItems.length);
                  return;
                }
                if ((e.key === 'Enter' && !e.shiftKey) || e.key === 'Tab') {
                  e.preventDefault();
                  e.stopPropagation();
                  selectMentionItem(mentionItems[mentionIndex] ?? mentionItems[0], true);
                  return;
                }
              }
            }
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
              ? '描述任务，管家将按所选权限访问资源'
              : turns.length
                ? '继续追问，输入 @ 引用上下文，或按 ↑ 取回上一条'
                : '交代一件事，输入 @ 引用聊天或文件…'
          }
          className="agent-input"
        />

        <div className="agent-tools">
          <div className="pi-composer-options">
            <ContextPicker
              disabled={sample || sending || !!activeStream}
              open={composerOverlay === 'context'}
              onOpenChange={onContextMenuOpenChange}
              sessions={sessions}
              demoMode={demoMode}
              selectedSession={
                scope.source && scope.session_id
                  ? { source: scope.source as SourceKind, id: scope.session_id }
                  : null
              }
              activePath={piPath}
              registry={piRegistry}
              onSelect={(selection) => applyContextSelection(selection)}
              onPickFile={() => void choosePi(false).catch((e) => onToast(String(e)))}
              onPickDirectory={() => void choosePi(true).catch((e) => onToast(String(e)))}
            />
            <PiAccessPanel
              path={piPath}
              file={Boolean(piFile)}
              access={piAccess}
              registry={piRegistry}
              savedAccess={savedWorkspace?.access}
              savedShell={savedWorkspace?.shell}
              disabled={sample || sending || !!activeStream}
              open={composerOverlay === 'pi'}
              onOpenChange={onPiMenuOpenChange}
              onPick={(directory) => void choosePi(directory).catch((e) => onToast(String(e)))}
              onSelect={(path) => {
                applyContextSelection({ kind: 'workspace', path });
              }}
              onClear={clearPiContext}
              onAccess={setRequestedAccess}
              onRequestFullAccess={() => setFullAccessConfirmOpen(true)}
            />
            <div className="pi-schedule" ref={scheduleBoxRef}>
              <button
                ref={scheduleTriggerRef}
                type="button"
                className="pi-schedule-trigger"
                title="定时任务"
                aria-expanded={scheduleOpen}
                aria-controls="pi-schedule-panel"
                onClick={() => setComposerOverlay(scheduleOpen ? null : 'schedule')}
              >
                <CalendarClock size={16} />
                <span>定时</span>
              </button>
              {scheduleOpen && (
                <div
                  id="pi-schedule-panel"
                  role="dialog"
                  aria-label="定时任务"
                  className="pi-schedule-panel"
                >
                  <strong>定时任务</strong>
                  <label>
                    运行周期
                    <select
                      aria-label="定时周期"
                      value={scheduleInterval}
                      onChange={(e) => setScheduleInterval(Number(e.target.value))}
                    >
                      <option value={3600}>每小时</option>
                      <option value={86400}>每天</option>
                      <option value={604800}>每周</option>
                    </select>
                  </label>
                  <button
                    type="button"
                    disabled={
                      !draft.trim() || scheduling || sample || model.blocked || !!activeStream
                    }
                    onClick={() => void scheduleDraft()}
                  >
                    保存当前问题
                  </button>
                </div>
              )}
            </div>
          </div>
          {model.controls}
          <div className="agent-send-wrap">
            {activeStream ? (
              <button
                type="button"
                className="agent-send-button is-stop"
                aria-label="停止生成"
                title="停止生成"
                onClick={() => void handleStop()}
              >
                <Square className="h-3.5 w-3.5" />
              </button>
            ) : (
              <button
                type="button"
                className="agent-send-button"
                aria-label="发送消息"
                title="发送消息"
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
              >
                <ArrowUp className="h-4 w-4" />
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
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
    <div
      ref={agentSpaceRef}
      className={`agent-space relative flex h-full w-full overflow-hidden bg-[var(--bg-canvas)]${openArtifact && widePreview ? ' artifact-open' : ''}`}
      data-sidebar-collapsed={sidebarCollapsed ? 'true' : 'false'}
    >
      {/* Left: Durable Conversation List */}
      {historyOpen && (
        <button
          type="button"
          aria-label="收起会话"
          className="history-mask"
          onClick={() => setHistoryOpen(false)}
        />
      )}
      <aside
        data-open={historyOpen}
        data-collapsed={sidebarCollapsed ? 'true' : 'false'}
        className="history-pane agent-conversation-sidebar flex w-[264px] shrink-0 flex-col border-r border-[var(--divider)] bg-[var(--bg-sidebar)]"
      >
        <div className="agent-sidebar-head">
          <div className="agent-sidebar-title">
            <MessagesSquare size={17} aria-hidden="true" />
            <div>
              <strong>管家会话</strong>
              <small>本地保存</small>
            </div>
          </div>
          <button
            type="button"
            className="agent-sidebar-collapse"
            title="收起会话列表"
            aria-label="收起会话列表"
            onClick={() => {
              setSidebarCollapsed(true);
              setHistoryOpen(false);
            }}
          >
            <PanelLeftClose size={16} />
          </button>
          <button
            type="button"
            className="agent-sidebar-close"
            title="关闭会话列表"
            aria-label="关闭会话列表"
            onClick={() => setHistoryOpen(false)}
          >
            <X size={16} />
          </button>
        </div>
        <div className="agent-sidebar-body">
          <button
            type="button"
            className="agent-new-conversation"
            onClick={() => void handleCreateNew()}
          >
            <Plus size={16} />
            <span>新对话</span>
          </button>
          <div className="agent-sidebar-search">
            <Search size={14} aria-hidden="true" />
            <input
              type="search"
              aria-label="搜索会话"
              value={sidebarQuery}
              onChange={(e) => setSidebarQuery(e.target.value)}
              placeholder="搜索会话、摘要或草稿…"
            />
            {sidebarQuery && (
              <button
                type="button"
                aria-label="清空搜索"
                onClick={() => setSidebarQuery('')}
              >
                <X size={13} />
              </button>
            )}
          </div>
          <div className="agent-conversation-filter" role="group" aria-label="会话筛选">
            <button
              type="button"
              aria-pressed={listFilter === 'active'}
              onClick={() => {
                setListFilter('active');
                if (activeConversation?.archived_at_ms) {
                  setActiveId(activeConversations[0]?.id ?? null);
                }
              }}
            >
              <span>进行中</span>
              <span className="agent-conversation-count">{activeConversations.length}</span>
            </button>
            <button
              type="button"
              aria-pressed={listFilter === 'archived'}
              onClick={() => {
                setListFilter('archived');
                if (activeConversation && !activeConversation.archived_at_ms) {
                  setActiveId(archivedConversations[0]?.id ?? null);
                }
              }}
            >
              <span>已归档</span>
              <span className="agent-conversation-count">{archivedConversations.length}</span>
            </button>
          </div>
        </div>
        <div className="agent-conversation-list">
          {conversationGroups.map((group) => (
            <section
              key={group.key}
              className="agent-conversation-group"
              aria-labelledby={`agent-conversation-group-${group.key}`}
            >
              <div
                className="agent-conversation-group-label"
                id={`agent-conversation-group-${group.key}`}
              >
                <span>{group.label}</span>
                <span className="agent-conversation-count">{group.items.length}</span>
              </div>
              <div className="agent-conversation-group-items">
                {group.items.map((conv) => {
                  const active = conv.id === activeId;
                  const isArchived = Boolean(conv.archived_at_ms);
                  const label = getConversationDisplayLabel(conv);
                  const summary = getConversationSummary(conv);
                  return (
                    <div
                      key={conv.id}
                      className={`agent-conversation-item ${active ? 'is-active' : ''}`}
                    >
                      <button
                        type="button"
                        aria-current={active ? 'page' : undefined}
                        className="agent-conversation-select"
                        onClick={() => {
                          setActiveId(conv.id);
                          if (conv.id === activeId) showLatest();
                          setHistoryOpen(false);
                          setDrawerOpen(false);
                        }}
                      >
                        <span className="agent-conversation-head">
                          <strong>{label}</strong>
                          <time
                            dateTime={new Date(conv.updated_at_ms).toISOString()}
                            title={formatDateTime(conv.updated_at_ms)}
                          >
                            {formatConversationTime(conv.updated_at_ms)}
                          </time>
                        </span>
                        <span
                          className="agent-conversation-summary"
                          data-tone={summary.tone}
                          title={summary.text}
                        >
                          {summary.tone === 'running' && (
                            <span
                              className="agent-running-dot animate-pulse"
                              aria-hidden="true"
                            />
                          )}
                          {summary.tone === 'approval' && (
                            <span
                              className="agent-approval-dot"
                              aria-hidden="true"
                            />
                          )}
                          <span>{summary.text}</span>
                        </span>
                      </button>
                      <div className="agent-conversation-actions">
                        <button
                          type="button"
                          title={conv.pinned_at_ms ? '取消固定' : '固定到顶部'}
                          aria-label={conv.pinned_at_ms ? '取消固定' : '固定到顶部'}
                          onClick={(e) => {
                            e.stopPropagation();
                            void handleTogglePin(conv);
                          }}
                        >
                          {conv.pinned_at_ms ? <PinOff size={14} /> : <Pin size={14} />}
                        </button>
                        <button
                          type="button"
                          title="重命名会话"
                          aria-label="重命名会话"
                          onClick={(e) => {
                            e.stopPropagation();
                            setRenameTarget(conv);
                            setRenameDraft(getConversationDisplayLabel(conv));
                          }}
                        >
                          <Pencil size={14} />
                        </button>
                        <button
                          type="button"
                          title={isArchived ? '恢复到进行中' : '归档会话'}
                          aria-label={isArchived ? '恢复到进行中' : '归档会话'}
                          onClick={(e) => {
                            e.stopPropagation();
                            void handleToggleArchive(conv);
                          }}
                        >
                          {isArchived ? <ArchiveRestore size={14} /> : <Archive size={14} />}
                        </button>
                        <button
                          type="button"
                          data-danger="true"
                          title="彻底删除会话"
                          aria-label="彻底删除会话"
                          onClick={(e) => {
                            e.stopPropagation();
                            setDeleteTarget(conv);
                          }}
                        >
                          <Trash2 size={14} />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </section>
          ))}
          {visibleConversations.length === 0 && (
            <div className="agent-conversation-empty">
              {sidebarQuery.trim()
                ? '没有找到匹配的会话'
                : listFilter === 'archived'
                  ? '暂无已归档会话'
                  : '发送第一条问题后，会话会保存在这里。'}
            </div>
          )}
        </div>
        <div className="agent-sidebar-footer">
          <Button
            variant={legacyRunsOpen ? 'secondary' : 'ghost'}
            size="xs"
            className="agent-legacy-runs w-full justify-start"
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
        <header className="agent-top">
          <button
            className="history-button"
            type="button"
            aria-label={compactHistory && historyOpen ? '收起会话列表' : '打开会话列表'}
            title={compactHistory && historyOpen ? '收起会话列表' : '打开会话列表'}
            aria-expanded={compactHistory ? historyOpen : !sidebarCollapsed}
            onClick={toggleHistoryPane}
          >
            <PanelLeftOpen size={18} />
          </button>
          <div className="agent-heading">
            <div className="agent-heading-copy">
              <strong className="agent-conversation-title" title={activeConversationLabel}>
                {activeConversationLabel}
              </strong>
              <button
                type="button"
                className="agent-scope-button"
                onClick={() => openInspector('scope')}
                title={`查询范围：${scopeSummaryText}`}
                aria-label={`查询范围：${scopeSummaryText}`}
              >
                <SlidersHorizontal size={14} aria-hidden="true" />
                <span>{scopeSummaryText}</span>
              </button>
            </div>
          </div>
          <div className="agent-top-actions">
            <button
              type="button"
              className={`agent-icon-button agent-inspector-button ${drawerOpen ? 'is-active' : ''}`}
              title="范围与证据"
              aria-label="范围与证据"
              aria-expanded={drawerOpen}
              onClick={toggleInspector}
            >
              <PanelRight size={17} />
              <span className="agent-action-label">范围与证据</span>
            </button>
            {(activeConversation || (onDetachAgent && !detached)) && (
              <div className="agent-more" ref={topMenuRef}>
                <button
                  ref={topMenuTriggerRef}
                  type="button"
                  className={`agent-icon-button agent-more-trigger ${topMenuOpen ? 'is-active' : ''}`}
                  title="更多会话操作"
                  aria-label="更多会话操作"
                  aria-haspopup="menu"
                  aria-expanded={topMenuOpen}
                  onClick={() => setTopMenuOpen((open) => !open)}
                >
                  <MoreHorizontal size={18} />
                </button>
                {topMenuOpen && (
                  <div className="agent-more-menu" role="menu" aria-label="会话操作">
                    {activeConversation && (
                      <>
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setTopMenuOpen(false);
                            void handleTogglePin(activeConversation);
                          }}
                        >
                          {activeConversation.pinned_at_ms ? (
                            <PinOff size={16} />
                          ) : (
                            <Pin size={16} />
                          )}
                          <span>
                            <strong>
                              {activeConversation.pinned_at_ms ? '取消固定' : '固定会话'}
                            </strong>
                            <small>
                              {activeConversation.pinned_at_ms
                                ? '恢复按日期分组显示'
                                : '置顶方便随时继续'}
                            </small>
                          </span>
                        </button>
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setTopMenuOpen(false);
                            setRenameTarget(activeConversation);
                            setRenameDraft(getConversationDisplayLabel(activeConversation));
                          }}
                        >
                          <Pencil size={16} />
                          <span>
                            <strong>重命名会话</strong>
                            <small>修改侧栏与标题显示</small>
                          </span>
                        </button>
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setTopMenuOpen(false);
                            void handleToggleArchive(activeConversation);
                          }}
                        >
                          {activeConversation.archived_at_ms ? (
                            <ArchiveRestore size={16} />
                          ) : (
                            <Archive size={16} />
                          )}
                          <span>
                            <strong>
                              {activeConversation.archived_at_ms ? '恢复会话' : '归档会话'}
                            </strong>
                            <small>
                              {activeConversation.archived_at_ms
                                ? '放回进行中列表'
                                : '保留问答与证据'}
                            </small>
                          </span>
                        </button>
                        <button
                          type="button"
                          role="menuitem"
                          data-danger="true"
                          onClick={() => {
                            setTopMenuOpen(false);
                            setDeleteTarget(activeConversation);
                          }}
                        >
                          <Trash2 size={16} />
                          <span>
                            <strong>删除会话</strong>
                            <small>彻底移除这段记录</small>
                          </span>
                        </button>
                      </>
                    )}
                    {onDetachAgent && !detached && (
                      <button
                        type="button"
                        role="menuitem"
                        onClick={() => {
                          setTopMenuOpen(false);
                          onDetachAgent(activeId ?? undefined);
                        }}
                      >
                        <ExternalLink size={16} />
                        <span>
                          <strong>在独立窗口打开</strong>
                          <small>继续当前会话</small>
                        </span>
                      </button>
                    )}
                  </div>
                )}
              </div>
            )}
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
                      openInspector('evidence');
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

        {/* Empty state puts the composer first; turns keep the composer docked below. */}
        {showEmptyStage ? (
          <div className="agent-empty-stage">
            <div className="agent-empty-inner">
              <div className="agent-empty-hero">
                <svg className="agent-landscape" viewBox="0 0 320 96" aria-hidden="true">
                  <circle fill="var(--accent-seal)" cx="205" cy="34" r="13" />
                  <g fill="currentColor">
                    <path
                      opacity=".13"
                      d="M0 75L32 64 41 65 85 41 93 43 119 32 166 59 192 43 223 58 260 44 320 75Z"
                    />
                    <path
                      opacity=".28"
                      d="M20 75L86 56 105 61 144 43 151 45 163 39 217 67 260 55 299 75Z"
                    />
                    <path opacity=".65" d="M28 76L76 67 92 60 114 62 155 76ZM155 76L198 67 210 69 240 59 289 76Z" />
                    <path d="M88 22q7 -2 12 3q5 -7 16 -6q-11 2 -15 10ZM125 13q6 0 8 2q4 -4 10 -4l-10 7Z" />
                    <path opacity=".5" d="M54 80h186l-92 2ZM106 86h95l-55 2Z" />
                  </g>
                </svg>
                <h1>今天，想整理些什么？</h1>
              </div>

              {(scopeSessionObj || previewMessages.length > 0) && (
                <div className="agent-empty-context">
                  {scopeSessionObj && (
                    <button
                      type="button"
                      className="agent-context-object"
                      onClick={() => openInspector('scope')}
                      title={`查看限定对象：${scopeSessionObj.title}`}
                    >
                      <MessagesSquare size={14} aria-hidden="true" />
                      <span>限定对象</span>
                      <strong>{scopeSessionObj.title}</strong>
                    </button>
                  )}
                  {previewMessages.length > 0 && (
                    <details className="agent-source-clues">
                      <summary>
                        <FileText size={14} aria-hidden="true" />
                        <span>原文线索</span>
                        <small>{previewMessages.length}</small>
                        <ChevronDown size={14} aria-hidden="true" />
                      </summary>
                      <div className="agent-source-clue-list">
                        {previewMessages.slice(-3).map((pm) => (
                          <button
                            key={pm.id}
                            type="button"
                            onClick={() => onJumpToMessage(pm.source, pm.session_id, pm.id)}
                          >
                            <span className="agent-source-meta">
                              <span>{pm.is_self ? '我' : pm.sender_name}</span>
                              <time>{formatDateTime(pm.timestamp_ms)}</time>
                            </span>
                            <span className="agent-source-copy">{pm.content}</span>
                          </button>
                        ))}
                      </div>
                    </details>
                  )}
                </div>
              )}

              {composerNode}

              <div className="agent-quick-actions">
                <div className="agent-quick-actions-label">快速开始</div>
                <div className="agent-quick-grid">
                  {AGENT_QUICK_STARTS.map((item) => {
                    const Icon = item.icon;
                    const needsPicker = item.pick !== undefined;
                    return (
                      <button
                        key={item.title}
                        type="button"
                        disabled={sample && needsPicker}
                        title={`${item.title}：${item.description}`}
                        onClick={() => {
                          if (item.pick !== undefined) {
                            void choosePi(item.pick)
                              .then((selected) => {
                                if (!selected) return;
                                handleDraftChange(item.prompt);
                                requestAnimationFrame(() => composerInputRef.current?.focus());
                              })
                              .catch((e) => onToast(String(e)));
                            return;
                          }
                          handleDraftChange(item.prompt);
                          requestAnimationFrame(() => composerInputRef.current?.focus());
                        }}
                      >
                        <Icon size={16} aria-hidden="true" />
                        <span>{item.title}</span>
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>
          </div>
        ) : (
          <>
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
                      {activePendingApprovals.length > 0 && isLatestTurn ? (
                        <PillBadge tone="warn">等待你的确认</PillBadge>
                      ) : (
                        <TurnStatusBadge status={isStreamingThis ? 'in_progress' : turn.status} />
                      )}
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
                              openInspector('evidence');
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
                      {assistantText && hasStructuredArtifact(assistantText) && (
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={(e) => {
                            if (!activeId) return;
                            openArtifactPanel(
                              buildArtifactFromTurn(
                                activeId,
                                turn.id,
                                turn.user_text,
                                assistantText,
                                turn.updated_at_ms
                              ),
                              e.currentTarget
                            );
                          }}
                        >
                          <FileText className="h-3 w-3" />
                          在工作区阅读
                        </Button>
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
                            <Button
                              variant="ghost"
                              size="xs"
                              onClick={() => {
                                handleDraftChange(turn.user_text);
                                requestAnimationFrame(() => composerInputRef.current?.focus());
                              }}
                            >
                              编辑重试
                            </Button>
                          </>
                        )}
                    </div>

                    {/* Smart follow-up chips on the latest completed turn */}
                    {isLatestTurn && !isStreamingThis && assistantText && (
                      <div className="mt-2.5 flex flex-wrap items-center gap-1.5 pt-1">
                        <span className="text-xs text-[var(--text-muted)]">继续追问：</span>
                        {(piPath ? [
                          '列出本次读取的文件和行号',
                          '核对结论中尚未确认的部分',
                          '根据结果提出修改建议，先不要修改文件',
                        ] : [
                          '把未解决事项按时间线整理成待办并附原话',
                          '只列出这段讨论涉及的所有文件、课件与链接',
                          '结合上述上下文帮我拟一段得体的回复草稿',
                        ]).map((chip) => (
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

            {activeArtifacts.length > 0 && (
              <div className="artifact-saved-strip" aria-label="本次会话生成的文件">
                <div className="artifact-saved-strip-label">会话成果</div>
                <div className="artifact-saved-list">
                  {activeArtifacts.map((art) => (
                    <button
                      key={art.id}
                      type="button"
                      className="artifact-saved-chip"
                      onClick={(e) => openArtifactPanel(art, e.currentTarget)}
                    >
                      <FileText size={14} aria-hidden="true" />
                      <span>{art.title}</span>
                      <small>{art.status === 'saved' ? '已保存' : '草稿'}</small>
                    </button>
                  ))}
                </div>
              </div>
            )}

            {activePendingApprovals.map((req) => (
              <PiApprovalCard
                key={req.request_id}
                request={req}
                busy={resolvingApprovalId === req.request_id}
                onApprove={(r) => void handleResolveApproval(r, true)}
                onDeny={(r) => void handleResolveApproval(r, false)}
                onPreview={(r) => openApprovalDiff(r)}
              />
            ))}
          </div>
        </div>

          <footer className="agent-composer">{composerNode}</footer>
          </>
        )}
      </section>

      {/* Right-side Artifact Workspace (2C): docked non-modal >=1100px, modal <1100px */}
      {openArtifact && (
        <ArtifactWorkspace
          artifact={openArtifact}
          modal={!widePreview}
          checkedIds={
            activeId ? artifactChecklistState[`${activeId}:${openArtifact.id}`] ?? {} : {}
          }
          pendingApproval={Boolean(
            openArtifact.approvalRequestId &&
              pendingApprovals[openArtifact.approvalRequestId]
          )}
          onToggleCheck={(itemId, defaultChecked) =>
            handleToggleChecklist(openArtifact.id, itemId, defaultChecked)
          }
          onClose={closeArtifactPanel}
          onQuote={(snippet) => {
            const next = draft.trim() ? `${draft.trimEnd()}\n${snippet}` : snippet;
            handleDraftChange(next);
            if (!widePreview) closeArtifactPanel();
            requestAnimationFrame(() => composerInputRef.current?.focus());
          }}
          onApprove={
            openArtifact.approvalRequestId &&
            pendingApprovals[openArtifact.approvalRequestId]
              ? () =>
                  void handleResolveApproval(
                    pendingApprovals[openArtifact.approvalRequestId!],
                    true
                  )
              : undefined
          }
          onDeny={
            openArtifact.approvalRequestId &&
            pendingApprovals[openArtifact.approvalRequestId]
              ? () =>
                  void handleResolveApproval(
                    pendingApprovals[openArtifact.approvalRequestId!],
                    false
                  )
              : undefined
          }
          onCopyNotice={() => onToast('已复制成果全文')}
        />
      )}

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
        open={fullAccessConfirmOpen}
        onClose={() => setFullAccessConfirmOpen(false)}
        title="启用完全访问？"
        subtitle="仅对当前会话生效；工作空间权限上限与隐私锁始终保留。"
        maxWidthClass="max-w-md"
        footer={
          <>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setFullAccessConfirmOpen(false)}
            >
              取消
            </Button>
            <Button
              variant="primary"
              size="sm"
              onClick={() => {
                setRequestedAccess(turnAccessForTier('full', true));
                setFullAccessConfirmOpen(false);
                onToast('当前会话已切换为完全访问（命令执行仍逐次确认）');
              }}
            >
              启用完全访问
            </Button>
          </>
        }
      >
        <div className="space-y-2 text-xs text-[var(--text-secondary)]">
          <p>
            开启后，在已授权目录内新建或修改文件将减少确认次数，便于连续完成多步任务。
          </p>
          <p className="text-[var(--text-muted)]">
            出于安全考虑，本机命令执行、外部 MCP 调用和隐私锁保护仍会逐次请求你的确认；若所选目录受已保存工作空间上限限制，系统将继续按更严格权限执行。
          </p>
        </div>
      </DialogModal>

      <DialogModal
        open={Boolean(renameTarget)}
        onClose={() => {
          if (!renaming) setRenameTarget(null);
        }}
        title="重命名管家会话"
        subtitle="仅修改导航标题，不影响对话与证据记录。"
        maxWidthClass="max-w-md"
        footer={
          <>
            <Button
              variant="secondary"
              size="sm"
              disabled={renaming}
              onClick={() => setRenameTarget(null)}
            >
              取消
            </Button>
            <Button
              variant="primary"
              size="sm"
              disabled={renaming || !renameDraft.trim()}
              onClick={() => void handleConfirmRename()}
            >
              {renaming ? '保存中…' : '保存名称'}
            </Button>
          </>
        }
      >
        <div className="space-y-2">
          <Input
            aria-label="会话名称"
            value={renameDraft}
            onChange={(e) => setRenameDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && renameDraft.trim() && !renaming) {
                e.preventDefault();
                void handleConfirmRename();
              }
            }}
            placeholder="输入新的会话名称"
          />
        </div>
      </DialogModal>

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
