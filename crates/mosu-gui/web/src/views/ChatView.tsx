import { ChatExportForm } from '@/components/ChatExportForm';
import { RoleInfo } from '@/components/ModelRoutes';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  ArrowDown,
  Download,
  PanelLeft,
  Bookmark,
  Calendar,
  CheckSquare,
  Copy,
  ExternalLink,
  FileText,
  FolderArchive,
  Image as ImageIcon,
  Info,
  MessageSquare,
  Orbit,
  Paperclip,
  Pin,
  Play,
  Search,
  Smile,
  Sparkles,
  Volume2,
  X,
} from 'lucide-react';
import type {
  AttachmentEntry,
  ChatMessage,
  MediaGalleryItem,
  Session,
  SourceKind,
} from '@/types/mosu';
import { api, buildBuiltinEmojiUrl, buildMediaUrl } from '@/lib/ipc';
import {
  formatBytes,
  formatCount,
  formatDateKey,
  formatDateTime,
  formatShortTime,
  parseDateStartMs,
} from '@/lib/format';
import { maskContent, maskName } from '@/lib/demo';
import { Button, DialogModal, Input, PillBadge, SourceBadge, SubTabs } from '@/components/ui';
import { AttachmentCopyDialog } from '@/components/AttachmentCopyDialog';
import { ContactAvatar } from '@/components/ContactAvatar';
import { MediaLightbox, type LightboxMediaItem } from '@/components/MediaLightbox';

const CHAT_PREFS_KEY = 'mosu.chat.prefs.v1';
function loadChatPrefs(): {
  sourceFilter?: 'all' | SourceKind;
  kindFilter?: 'all' | 'direct' | 'group' | 'pinned' | 'unread';
  replyStyle?: string;
} {
  try {
    const raw = window.localStorage.getItem(CHAT_PREFS_KEY);
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

export interface ChatJumpTarget {
  source: SourceKind;
  sessionId: string;
  messageId?: string;
  nonce: number;
}

const PAGE_SIZE = 200;

export function ChatView({
  sessions,
  demoMode,
  usingDemoFallback,
  jumpTarget,
  defaultExportDir,
  detached = false,
  drafts,
  onDraftsChange,
  onOpenSearchInSession,
  onAskAgentAboutSession,
  onClipMessage,
  onAbsorbMessage,
  onOpenLightbox,
  onDetachChat,
  onToast,
}: {
  sessions: Session[];
  demoMode: boolean;
  usingDemoFallback: boolean;
  jumpTarget: ChatJumpTarget | null;
  defaultExportDir: string;
  detached?: boolean;
  drafts: Record<string, string>;
  onDraftsChange: React.Dispatch<React.SetStateAction<Record<string, string>>>;
  onOpenSearchInSession: (source: SourceKind, sessionId: string) => void;
  onAskAgentAboutSession: (
    session: Session,
    previewMessages: ChatMessage[],
    seedMsg?: ChatMessage
  ) => void;
  onClipMessage: (msg: ChatMessage) => void;
  onAbsorbMessage?: (msg: ChatMessage) => void;
  onOpenLightbox: (url: string, title: string, meta: string) => void;
  onDetachChat?: (source: SourceKind, sessionId: string, messageId?: string) => void;
  onToast: (msg: string) => void;
}) {
  const initialPrefs = useMemo(loadChatPrefs, []);
  const [sourceFilter, setSourceFilter] = useState<'all' | SourceKind>(
    initialPrefs.sourceFilter ?? 'all'
  );
  const [kindFilter, setKindFilter] = useState<'all' | 'direct' | 'group' | 'pinned' | 'unread'>(
    initialPrefs.kindFilter ?? 'all'
  );
  const [sessionSearch, setSessionSearch] = useState('');
  const [selected, setSelected] = useState<{ source: SourceKind; id: string } | null>(null);

  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [totalMessages, setTotalMessages] = useState(0);
  const [loadingMsgs, setLoadingMsgs] = useState(false);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [highlightMsgId, setHighlightMsgId] = useState<string | null>(null);
  const [dateJump, setDateJump] = useState('');
  const [scrolledUp, setScrolledUp] = useState(false);
  const [newMsgsWhileUp, setNewMsgsWhileUp] = useState(0);

  // Right drawer
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [drawerTab, setDrawerTab] = useState<'details' | 'gallery' | 'attachments' | 'replies'>(
    'details'
  );
  const [sessionAttachments, setSessionAttachments] = useState<AttachmentEntry[]>([]);
  const [loadingAttachments, setLoadingAttachments] = useState(false);
  const [galleryItems, setGalleryItems] = useState<MediaGalleryItem[]>([]);
  const [loadingGallery, setLoadingGallery] = useState(false);
  const [galleryLightboxIdx, setGalleryLightboxIdx] = useState<number | null>(null);
  const [exportSession, setExportSession] = useState<Session | null>(null);
  const [copyDialogOpen, setCopyDialogOpen] = useState(false);

  // Composer & Reply suggestions
  const [historyOpen, setHistoryOpen] = useState(false);
  const draftKey = JSON.stringify([demoMode, selected?.source, selected?.id]);
  const draft = drafts[draftKey] ?? '';
  const setDraft = (value: string) => onDraftsChange((prev) => ({ ...prev, [draftKey]: value }));
  const replyGeneration = useRef(0);
  useEffect(() => {
    replyGeneration.current++;
    setReplySuggestions([]);
    setReplyError(null);
    setLoadingReplies(false);
    setHistoryOpen(false);
    setDrawerOpen(false);
  }, [draftKey]);
  const [replyStyle, setReplyStyle] = useState(initialPrefs.replyStyle ?? '自然');
  const [replySuggestions, setReplySuggestions] = useState<string[]>([]);
  const [loadingReplies, setLoadingReplies] = useState(false);
  const [replyError, setReplyError] = useState<string | null>(null);

  // Multi-select & Context menu
  const [selectMode, setSelectMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    msg: ChatMessage;
  } | null>(null);

  // Request generation guard to prevent stale async responses overwriting newer session
  const reqGenRef = useRef(0);
  const lastLiveKeyRef = useRef<string | null>(null);
  const sessionListRef = useRef<HTMLDivElement>(null);
  const msgListRef = useRef<HTMLDivElement>(null);
  const messageContentRef = useRef<HTMLDivElement>(null);
  const followLatest = useRef(true);

  const filteredSessions = useMemo(() => {
    const q = sessionSearch.trim().toLowerCase();
    return sessions.filter((s) => {
      if (sourceFilter !== 'all' && s.source !== sourceFilter) return false;
      if (kindFilter === 'direct' && s.kind !== 'direct') return false;
      if (kindFilter === 'group' && s.kind !== 'group') return false;
      if (kindFilter === 'pinned' && !s.is_pinned) return false;
      if (kindFilter === 'unread' && s.unread_count === 0) return false;
      if (!q) return true;
      const masked = maskName(s.title, demoMode).toLowerCase();
      return (
        masked.includes(q) ||
        s.title.toLowerCase().includes(q) ||
        s.id.toLowerCase().includes(q) ||
        (s.last_message_preview ?? '').toLowerCase().includes(q)
      );
    });
  }, [sessions, sourceFilter, kindFilter, sessionSearch, demoMode]);

  const activeSession = useMemo(
    () =>
      selected
        ? (sessions.find((s) => s.source === selected.source && s.id === selected.id) ?? null)
        : null,
    [sessions, selected]
  );

  const loadLatestPage = useCallback(
    async (source: SourceKind, sessionId: string) => {
      const gen = ++reqGenRef.current;
      setLoadingMsgs(true);
      setMessages([]);
      setHighlightMsgId(null);
      setSelectMode(false);
      setSelectedIds(new Set());
      try {
        const page = await api.loadSessionMessages(sessionId, source, 0, PAGE_SIZE, 'latest');
        if (gen !== reqGenRef.current) return;
        followLatest.current = true;
        setMessages(page.messages);
        setTotalMessages(page.total);
      } catch (e) {
        if (gen === reqGenRef.current) onToast(`加载消息失败：${String(e)}`);
      } finally {
        if (gen === reqGenRef.current) setLoadingMsgs(false);
      }
    },
    [onToast]
  );

  // Auto-select and load first session if none selected
  useEffect(() => {
    if (!selected && sessions.length > 0 && !jumpTarget) {
      const first = sessions[0];
      setSelected({ source: first.source, id: first.id });
      void loadLatestPage(first.source, first.id);
    }
  }, [sessions, selected, jumpTarget, loadLatestPage]);

  // Silently merge newly synced messages into the currently open conversation without
  // disturbing scroll position when reading older history.
  const activeLiveKey = activeSession
    ? `${activeSession.source}:${activeSession.id}:${activeSession.last_message_ts_ms ?? 0}:${activeSession.message_count}`
    : null;
  useEffect(() => {
    if (!selected || !activeSession || !activeLiveKey) return;
    const prevKey = lastLiveKeyRef.current;
    lastLiveKeyRef.current = activeLiveKey;
    if (!prevKey) return;
    const sameSession = prevKey.startsWith(`${activeSession.source}:${activeSession.id}:`);
    if (!sameSession || prevKey === activeLiveKey || highlightMsgId || loadingMsgs) return;

    const gen = reqGenRef.current;
    const el = msgListRef.current;
    const nearBottom = el ? el.scrollHeight - el.scrollTop - el.clientHeight < 140 : true;

    api
      .loadSessionMessages(selected.id, selected.source, 0, PAGE_SIZE, 'latest')
      .then((page) => {
        if (gen !== reqGenRef.current) return;
        setTotalMessages(page.total);
        setMessages((prev) => {
          if (prev.length === 0) return page.messages;
          const byId = new Map(prev.map((m) => [m.id, m]));
          let changed = false;
          for (const m of page.messages) {
            if (!byId.has(m.id)) {
              byId.set(m.id, m);
              changed = true;
            }
          }
          if (!changed) return prev;
          return Array.from(byId.values()).sort((a, b) => a.timestamp_ms - b.timestamp_ms);
        });
        if (nearBottom) {
          requestAnimationFrame(() => {
            if (msgListRef.current) {
              msgListRef.current.scrollTop = msgListRef.current.scrollHeight;
            }
          });
        } else {
          setNewMsgsWhileUp((c) => c + 1);
        }
      })
      .catch(() => {});
  }, [selected, activeSession, activeLiveKey, highlightMsgId, loadingMsgs]);

  // Persist user filter & reply style preferences across restarts
  useEffect(() => {
    try {
      window.localStorage.setItem(
        CHAT_PREFS_KEY,
        JSON.stringify({ sourceFilter, kindFilter, replyStyle })
      );
    } catch {
      // ignore storage errors
    }
  }, [sourceFilter, kindFilter, replyStyle]);

  // Keyboard shortcuts: Esc cascades closing overlays/menus/drawers/multi-select;
  // ArrowUp/ArrowDown navigate filtered sessions when not typing in an input.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (galleryLightboxIdx !== null) return; // handled by MediaLightbox
      if (e.key === 'Escape') {
        if (historyOpen) {
          setHistoryOpen(false);
          return;
        }
        if (contextMenu) {
          e.preventDefault();
          setContextMenu(null);
        } else if (drawerOpen) {
          e.preventDefault();
          setDrawerOpen(false);
        } else if (selectMode) {
          e.preventDefault();
          setSelectMode(false);
          setSelectedIds(new Set());
        }
        return;
      }
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
      if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && filteredSessions.length > 0) {
        e.preventDefault();
        const curIdx = selected
          ? filteredSessions.findIndex((s) => s.id === selected.id && s.source === selected.source)
          : -1;
        const delta = e.key === 'ArrowDown' ? 1 : -1;
        const nextIdx =
          curIdx < 0 ? 0 : Math.max(0, Math.min(filteredSessions.length - 1, curIdx + delta));
        const next = filteredSessions[nextIdx];
        if (next && (next.id !== selected?.id || next.source !== selected?.source)) {
          setSelected({ source: next.source, id: next.id });
          setReplySuggestions([]);
          setReplyError(null);
          void loadLatestPage(next.source, next.id);
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [
    historyOpen,
    galleryLightboxIdx,
    contextMenu,
    drawerOpen,
    selectMode,
    filteredSessions,
    selected,
    loadLatestPage,
  ]);

  const loadContextAround = useCallback(
    async (source: SourceKind, sessionId: string, messageId: string) => {
      const gen = ++reqGenRef.current;
      setLoadingMsgs(true);
      setMessages([]);
      setHighlightMsgId(null);
      setSelectMode(false);
      setSelectedIds(new Set());
      try {
        const page = await api.loadMessageContext(sessionId, source, messageId, 60, 60);
        if (gen !== reqGenRef.current) return;
        setMessages(page.messages);
        setTotalMessages(page.total);
        if (page.messages.some((m) => m.id === messageId)) setHighlightMsgId(messageId);
        else onToast('当前索引中没有找到这条原文。');
      } catch (e) {
        if (gen === reqGenRef.current) onToast(`定位原文失败：${String(e)}`);
      } finally {
        if (gen === reqGenRef.current) setLoadingMsgs(false);
      }
    },
    [onToast]
  );

  // Handle jump target from search / home / evidence / attachments
  useEffect(() => {
    if (!jumpTarget) return;
    setDrawerOpen(false);
    setHistoryOpen(false);
    setSelected({ source: jumpTarget.source, id: jumpTarget.sessionId });
    if (jumpTarget.messageId) {
      void loadContextAround(jumpTarget.source, jumpTarget.sessionId, jumpTarget.messageId);
    } else {
      void loadLatestPage(jumpTarget.source, jumpTarget.sessionId);
    }
  }, [jumpTarget, loadContextAround, loadLatestPage]);

  // Normal session click load
  const handleSelectSession = (sess: Session) => {
    setHistoryOpen(false);
    setSelected({ source: sess.source, id: sess.id });
    setReplySuggestions([]);
    setReplyError(null);
    void loadLatestPage(sess.source, sess.id);
  };

  // Load older page
  const handleLoadOlder = async () => {
    if (!selected || loadingOlder || messages.length >= totalMessages) return;
    const gen = reqGenRef.current;
    followLatest.current = false;
    setLoadingOlder(true);
    try {
      const page = await api.loadSessionMessages(
        selected.id,
        selected.source,
        messages.length,
        PAGE_SIZE,
        'older'
      );
      if (gen !== reqGenRef.current) return;
      const existingIds = new Set(messages.map((m) => m.id));
      const fresh = page.messages.filter((m) => !existingIds.has(m.id));
      setMessages((prev) => [...fresh, ...prev]);
      setTotalMessages(page.total);
    } catch (e) {
      onToast(`加载更早消息失败：${String(e)}`);
    } finally {
      setLoadingOlder(false);
    }
  };

  const handleDateJump = async (dateStr: string) => {
    setDateJump(dateStr);
    if (!selected || !dateStr) return;
    const startMs = parseDateStartMs(dateStr);
    if (startMs === null) return;
    const gen = ++reqGenRef.current;
    setLoadingMsgs(true);
    try {
      const page = await api.loadSessionDate(
        selected.id,
        selected.source,
        startMs,
        startMs + 86_400_000,
        200
      );
      if (gen !== reqGenRef.current) return;
      setMessages(page.messages);
      setTotalMessages(page.total);
      if (page.messages.length === 0) {
        onToast(`${dateStr} 当天在该会话中没有消息记录`);
      } else {
        setHighlightMsgId(page.messages[0].id);
      }
    } catch (e) {
      onToast(`按日期跳转失败：${String(e)}`);
    } finally {
      if (gen === reqGenRef.current) setLoadingMsgs(false);
    }
  };

  // Load session media gallery when drawer switches to gallery tab
  useEffect(() => {
    if (!drawerOpen || drawerTab !== 'gallery' || !selected) return;
    let cancelled = false;
    setLoadingGallery(true);
    api
      .loadSessionMediaGallery(selected.source, selected.id, 240)
      .then((items) => {
        if (!cancelled) setGalleryItems(items);
      })
      .catch((e) => {
        if (!cancelled) onToast(`加载媒体画廊失败：${String(e)}`);
      })
      .finally(() => {
        if (!cancelled) setLoadingGallery(false);
      });
    return () => {
      cancelled = true;
    };
  }, [drawerOpen, drawerTab, selected, onToast]);

  const galleryPlaylist: LightboxMediaItem[] = useMemo(
    () =>
      galleryItems.map((item) => ({
        url: buildMediaUrl(item.source, {
          kind: item.kind,
          md5: item.md5 ?? undefined,
          local_path: item.local_path ?? undefined,
        }),
        title: item.local_path || (item.kind === 'video' ? '聊天视频' : '聊天图片'),
        meta: `${item.is_self ? '我' : maskName(item.sender_name, demoMode)} · ${formatDateTime(item.timestamp_ms)}`,
        messageId: item.message_id,
        kind: item.kind === 'video' ? 'video' : item.kind === 'emoticon' ? 'emoticon' : 'image',
      })),
    [galleryItems, demoMode]
  );

  // Load session attachments when drawer switches to attachments tab
  useEffect(() => {
    if (!drawerOpen || drawerTab !== 'attachments' || !selected) return;
    let cancelled = false;
    setLoadingAttachments(true);
    api
      .queryAttachments(sessions, {
        source: selected.source,
        session_id: selected.id,
        limit: 200,
      })
      .then((res) => {
        if (!cancelled) setSessionAttachments(res.items);
      })
      .catch((e) => {
        if (!cancelled) onToast(`加载会话附件失败：${String(e)}`);
      })
      .finally(() => {
        if (!cancelled) setLoadingAttachments(false);
      });
    return () => {
      cancelled = true;
    };
  }, [drawerOpen, drawerTab, selected, sessions, onToast]);

  // Close context menu on outside click
  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    window.addEventListener('click', close);
    return () => window.removeEventListener('click', close);
  }, [contextMenu]);

  // Virtualizers
  const sessionVirtualizer = useVirtualizer({
    count: filteredSessions.length,
    getScrollElement: () => sessionListRef.current,
    estimateSize: () => 62,
    overscan: 8,
  });

  const messageVirtualizer = useVirtualizer({
    count: messages.length,
    getScrollElement: () => msgListRef.current,
    estimateSize: () => 78,
    overscan: 10,
  });

  // Sticker and image dimensions arrive after the initial virtual row estimates.
  const canFollow = messages.length > 0 && !highlightMsgId && !loadingMsgs && !loadingOlder;
  useLayoutEffect(() => {
    const list = msgListRef.current;
    const content = messageContentRef.current;
    if (!canFollow || !list || !content) return;
    const align = () => {
      if (followLatest.current && list.clientHeight) list.scrollTop = list.scrollHeight;
    };
    const resize = new ResizeObserver(align);
    resize.observe(content);
    resize.observe(list);
    align();
    return () => resize.disconnect();
  }, [canFollow, selected]);

  // Scroll highlighted message into view cleanly
  useEffect(() => {
    if (!highlightMsgId || messages.length === 0) return;
    const idx = messages.findIndex((m) => m.id === highlightMsgId);
    if (idx >= 0) {
      requestAnimationFrame(() => {
        messageVirtualizer.scrollToIndex(idx, { align: 'center' });
      });
    }
  }, [highlightMsgId, messages, messageVirtualizer]);

  const handleGenerateReplies = async (targetMsgId: string | null = null) => {
    if (!selected) return;
    setDrawerOpen(true);
    setDrawerTab('replies');
    const request = ++replyGeneration.current;
    setLoadingReplies(true);
    setReplyError(null);
    try {
      const list = await api.suggestReplies(selected.id, selected.source, targetMsgId, replyStyle);
      if (request === replyGeneration.current) setReplySuggestions(list);
    } catch (e) {
      if (request === replyGeneration.current) setReplyError(String(e));
    } finally {
      if (request === replyGeneration.current) setLoadingReplies(false);
    }
  };

  const copyTextSafe = async (raw: string) => {
    const out = maskContent(raw, demoMode);
    await navigator.clipboard.writeText(out);
    onToast(demoMode ? '已复制脱敏文本' : '已复制到剪贴板');
  };

  const handleBatchClip = () => {
    const chosen = messages.filter((m) => selectedIds.has(m.id));
    chosen.forEach((m) => onClipMessage(m));
    onToast(`已摘录 ${chosen.length} 条消息`);
    setSelectMode(false);
    setSelectedIds(new Set());
  };

  return (
    <div className="chat-space relative flex h-full w-full overflow-hidden bg-[var(--bg-canvas)]">
      {/* Left: Virtualized Session List */}
      {historyOpen && (
        <button
          aria-label="收起聊天列表"
          className="history-mask"
          onClick={() => setHistoryOpen(false)}
        />
      )}
      <aside
        data-open={historyOpen}
        className="history-pane flex w-[264px] lg:w-[288px] shrink-0 flex-col border-r border-[var(--divider-subtle)] bg-[var(--bg-sidebar)]/70"
      >
        <div className="space-y-2.5 border-b border-[var(--divider-subtle)] p-3">
          <div className="relative">
            <Search className="pointer-events-none absolute left-3 top-2.5 h-3.5 w-3.5 text-[var(--text-muted)]" />
            <input
              value={sessionSearch}
              onChange={(e) => setSessionSearch(e.target.value)}
              placeholder={`搜索 ${formatCount(sessions.length)} 个联系人或群聊…`}
              className="h-8 w-full rounded-full border border-[var(--divider)] bg-[var(--bg-card)] pl-8 pr-3 text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] transition-colors focus:border-[var(--accent-primary)] focus:outline-none"
            />
          </div>
          <div className="flex items-center justify-between gap-1.5">
            <div className="inline-flex flex-1 items-center gap-0.5 rounded-full border border-[var(--divider)] bg-[var(--bg-card-elevated)] p-0.5">
              {(['all', 'wechat', 'qqnt'] as const).map((src) => (
                <button
                  key={src}
                  type="button"
                  onClick={() => setSourceFilter(src)}
                  className={`flex-1 rounded-full py-1 text-[11px] font-medium transition-colors cursor-pointer ${
                    sourceFilter === src
                      ? 'bg-[var(--bg-card)] text-[var(--text-primary)] shadow-xs'
                      : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
                  }`}
                >
                  {src === 'all' ? '全部' : src === 'wechat' ? '微信' : 'QQ'}
                </button>
              ))}
            </div>
            <span className="shrink-0 font-mono-code text-[10px] tabular-nums-strict text-[var(--text-muted)]">
              {formatCount(filteredSessions.length)}
            </span>
          </div>
          <div className="flex flex-wrap gap-1">
            {(
              [
                ['all', '全部'],
                ['direct', '私聊'],
                ['group', '群聊'],
                ['pinned', '置顶'],
                ['unread', '未读'],
              ] as const
            ).map(([k, label]) => (
              <button
                key={k}
                type="button"
                onClick={() => setKindFilter(k)}
                className={`rounded-full px-2.5 py-0.5 text-[11px] font-medium transition-colors cursor-pointer ${
                  kindFilter === k
                    ? 'bg-[var(--accent-action)] text-white'
                    : 'bg-[var(--bg-card)]/80 text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        <div ref={sessionListRef} className="flex-1 overflow-y-auto px-2 py-2">
          {filteredSessions.length === 0 ? (
            <div className="p-6 text-center text-xs text-[var(--text-muted)]">没有匹配的会话</div>
          ) : (
            <div style={{ height: `${sessionVirtualizer.getTotalSize()}px`, position: 'relative' }}>
              {sessionVirtualizer.getVirtualItems().map((vRow) => {
                const sess = filteredSessions[vRow.index];
                const isSelected = selected?.id === sess.id && selected?.source === sess.source;
                const displayTitle = maskName(sess.title, demoMode);
                const isWechat = sess.source === 'wechat';
                return (
                  <button
                    key={`${sess.source}:${sess.id}`}
                    type="button"
                    onClick={() => handleSelectSession(sess)}
                    style={{
                      position: 'absolute',
                      top: 0,
                      left: 0,
                      width: '100%',
                      height: `${vRow.size - 4}px`,
                      transform: `translateY(${vRow.start}px)`,
                    }}
                    className={`flex items-center gap-2.5 rounded-xl px-2.5 text-left transition-[background-color,box-shadow] duration-150 cursor-pointer ${
                      isSelected
                        ? 'bg-[var(--bg-card)] shadow-xs ring-1 ring-[var(--accent-primary)]/28'
                        : 'hover:bg-[var(--bg-card)]/60'
                    }`}
                  >
                    <ContactAvatar
                      source={sess.source}
                      username={sess.id}
                      name={sess.title}
                      demoMode={demoMode}
                      tone={isWechat ? 'wechat' : 'qqnt'}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="flex min-w-0 items-center gap-1 truncate text-[13px] font-medium text-[var(--text-primary)]">
                          {sess.is_pinned && (
                            <Pin className="h-3 w-3 shrink-0 text-[var(--accent-primary)]" />
                          )}
                          <span className="truncate">{displayTitle}</span>
                        </span>
                        <span className="shrink-0 font-mono-code text-[10px] tabular-nums-strict text-[var(--text-muted)]">
                          {formatShortTime(sess.last_message_ts_ms)}
                        </span>
                      </div>
                      <div className="mt-0.5 flex items-center justify-between gap-2">
                        <span className="truncate text-[11px] text-[var(--text-muted)]">
                          {sess.last_message_preview
                            ? maskContent(sess.last_message_preview, demoMode)
                            : `${formatCount(sess.message_count)} 条消息`}
                        </span>
                        <span
                          className="shrink-0 text-[10px] font-medium"
                          style={{
                            color: isWechat ? 'var(--brand-wechat)' : 'var(--brand-qq)',
                          }}
                        >
                          {isWechat ? '微信' : 'QQ'}
                        </span>
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </aside>

      {/* Center: Message Timeline */}
      <section className="flex min-w-0 flex-1 flex-col bg-[var(--bg-canvas)]">
        {activeSession ? (
          <>
            {/* Sleek Integrated Conversation Bar */}
            <header className="chat-top flex h-12 shrink-0 items-center justify-between gap-2 border-b border-[var(--divider-subtle)] bg-[var(--bg-canvas)]/90 px-5 backdrop-blur-xs">
              <button
                type="button"
                className="history-button"
                aria-label="聊天列表"
                aria-expanded={historyOpen}
                onClick={() => {
                  setHistoryOpen(true);
                  setDrawerOpen(false);
                }}
              >
                <PanelLeft size={18} />
              </button>
              <div className="chat-name flex min-w-0 items-center gap-2.5">
                <ContactAvatar
                  source={activeSession.source}
                  username={activeSession.id}
                  name={activeSession.title}
                  demoMode={demoMode}
                  size="sm"
                  tone={activeSession.source === 'qqnt' ? 'qqnt' : 'wechat'}
                />
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <h2 className="truncate text-sm font-semibold text-[var(--text-primary)]">
                      {maskName(activeSession.title, demoMode)}
                    </h2>
                    <SourceBadge source={activeSession.source} compact />
                  </div>
                  <div className="text-[11px] tabular-nums-strict text-[var(--text-muted)]">
                    已载入 {formatCount(messages.length)} / {formatCount(totalMessages)} 条
                    {usingDemoFallback ? ' · 演示数据' : ''}
                  </div>
                </div>
              </div>

              <div className="chat-actions flex items-center gap-1.5">
                <div className="chat-date flex items-center gap-1">
                  <Calendar className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                  <input
                    type="date"
                    value={dateJump}
                    onChange={(e) => void handleDateJump(e.target.value)}
                    title="按日期跳转到当天消息"
                    className="h-7 rounded-md border border-[var(--divider)] bg-[var(--bg-input)] px-1.5 text-[11px] text-[var(--text-primary)]"
                  />
                </div>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => onOpenSearchInSession(activeSession.source, activeSession.id)}
                >
                  <Search className="h-3.5 w-3.5" />
                  查找
                </Button>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => onAskAgentAboutSession(activeSession, messages.slice(-5))}
                >
                  <Sparkles className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
                  问管家
                </Button>
                <Button
                  variant={selectMode ? 'primary' : 'ghost'}
                  size="xs"
                  onClick={() => {
                    setSelectMode((v) => !v);
                    setSelectedIds(new Set());
                  }}
                >
                  <CheckSquare className="h-3.5 w-3.5" />
                  多选
                </Button>
                <Button
                  variant="ghost"
                  size="xs"
                  title="导出本会话记录"
                  onClick={() => setExportSession(activeSession)}
                >
                  <Download className="h-3.5 w-3.5" />
                  导出
                </Button>
                <Button
                  variant={drawerOpen ? 'secondary' : 'ghost'}
                  size="xs"
                  onClick={() => setDrawerOpen((v) => !v)}
                >
                  <Info className="h-3.5 w-3.5" />
                  详情
                </Button>
                {onDetachChat && !detached && (
                  <Button
                    variant="ghost"
                    size="xs"
                    title="拆分为独立聊天窗口"
                    onClick={() =>
                      onDetachChat(
                        activeSession.source,
                        activeSession.id,
                        highlightMsgId ?? undefined
                      )
                    }
                  >
                    <ExternalLink className="h-3.5 w-3.5" />
                  </Button>
                )}
              </div>
            </header>

            {/* Batch selection bar */}
            {selectMode && (
              <div className="flex items-center justify-between border-b border-[var(--divider)] bg-[var(--surface-selected)]/60 px-4 py-2 text-xs">
                <span className="font-medium text-[var(--text-primary)]">
                  已勾选 {selectedIds.size} 条消息
                </span>
                <div className="flex items-center gap-2">
                  <Button
                    variant="primary"
                    size="xs"
                    disabled={selectedIds.size === 0}
                    onClick={handleBatchClip}
                  >
                    <Bookmark className="h-3.5 w-3.5" />
                    批量摘录
                  </Button>
                  <Button
                    variant="secondary"
                    size="xs"
                    onClick={() => setExportSession(activeSession)}
                  >
                    导出本会话
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => {
                      setSelectMode(false);
                      setSelectedIds(new Set());
                    }}
                  >
                    退出多选
                  </Button>
                </div>
              </div>
            )}

            {/* Virtualized Message Stream */}
            <div
              ref={msgListRef}
              onScroll={(e) => {
                const el = e.currentTarget;
                const distFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
                if (!loadingMsgs && !loadingOlder && el.clientHeight) {
                  followLatest.current = distFromBottom <= 32;
                }
                const isUp = distFromBottom > 240;
                setScrolledUp(isUp);
                if (!isUp && newMsgsWhileUp > 0) setNewMsgsWhileUp(0);
              }}
              className="relative flex-1 overflow-y-auto px-5 py-3"
            >
              {messages.length < totalMessages && (
                <div className="mb-3 flex justify-center">
                  <Button
                    variant="secondary"
                    size="xs"
                    disabled={loadingOlder}
                    onClick={() => void handleLoadOlder()}
                  >
                    {loadingOlder
                      ? '正在加载更早记录…'
                      : `加载更早消息（剩余 ${formatCount(totalMessages - messages.length)} 条）`}
                  </Button>
                </div>
              )}

              {loadingMsgs && messages.length === 0 ? (
                <div className="py-16 text-center text-xs text-[var(--text-muted)]">
                  正在读取会话记录…
                </div>
              ) : messages.length === 0 ? (
                <div className="py-16 text-center text-xs text-[var(--text-muted)]">
                  当前范围没有消息记录
                </div>
              ) : (
                <div
                  ref={messageContentRef}
                  style={{
                    height: messageVirtualizer.getTotalSize(),
                    position: 'relative',
                  }}
                >
                  {messageVirtualizer.getVirtualItems().map((vItem) => {
                    const msg = messages[vItem.index];
                    const prev = vItem.index > 0 ? messages[vItem.index - 1] : null;
                    const next =
                      vItem.index + 1 < messages.length ? messages[vItem.index + 1] : null;
                    const showDateDivider =
                      !prev || formatDateKey(prev.timestamp_ms) !== formatDateKey(msg.timestamp_ms);
                    const sameSenderPrev =
                      !showDateDivider &&
                      Boolean(prev) &&
                      prev!.kind !== 'system' &&
                      msg.kind !== 'system' &&
                      prev!.is_self === msg.is_self &&
                      (prev!.sender_id || prev!.sender_name) ===
                        (msg.sender_id || msg.sender_name) &&
                      Math.abs(msg.timestamp_ms - prev!.timestamp_ms) <= 180_000;
                    const sameSenderNext =
                      Boolean(next) &&
                      next!.kind !== 'system' &&
                      msg.kind !== 'system' &&
                      formatDateKey(next!.timestamp_ms) === formatDateKey(msg.timestamp_ms) &&
                      next!.is_self === msg.is_self &&
                      (next!.sender_id || next!.sender_name) ===
                        (msg.sender_id || msg.sender_name) &&
                      Math.abs(next!.timestamp_ms - msg.timestamp_ms) <= 180_000;
                    const isHighlighted = highlightMsgId === msg.id;

                    const bubbleRadiusClass = msg.is_self
                      ? sameSenderPrev && sameSenderNext
                        ? 'rounded-2xl rounded-r-md'
                        : sameSenderPrev
                          ? 'rounded-2xl rounded-tr-md'
                          : sameSenderNext
                            ? 'rounded-2xl rounded-br-md'
                            : 'rounded-2xl rounded-tr-sm'
                      : sameSenderPrev && sameSenderNext
                        ? 'rounded-2xl rounded-l-md'
                        : sameSenderPrev
                          ? 'rounded-2xl rounded-tl-md'
                          : sameSenderNext
                            ? 'rounded-2xl rounded-bl-md'
                            : 'rounded-2xl rounded-tl-sm';

                    return (
                      <div
                        key={msg.id}
                        data-index={vItem.index}
                        ref={messageVirtualizer.measureElement}
                        style={{
                          position: 'absolute',
                          top: 0,
                          left: 0,
                          width: '100%',
                          transform: `translateY(${vItem.start}px)`,
                        }}
                        className={sameSenderNext ? 'pb-1' : 'pb-3.5'}
                      >
                        {showDateDivider && (
                          <div className="my-3 flex items-center gap-3 px-4">
                            <span className="h-px flex-1 bg-[var(--divider-subtle)]" />
                            <span className="rounded-full border border-[var(--divider-subtle)] bg-[var(--bg-card)] px-3 py-0.5 font-mono-code text-[11px] tabular-nums-strict text-[var(--text-muted)]">
                              {formatDateKey(msg.timestamp_ms)}
                            </span>
                            <span className="h-px flex-1 bg-[var(--divider-subtle)]" />
                          </div>
                        )}

                        {msg.kind === 'system' ? (
                          <div className="py-1 text-center text-xs text-[var(--text-muted)]">
                            {maskContent(msg.content, demoMode)}
                          </div>
                        ) : (
                          <div
                            onContextMenu={(e) => {
                              e.preventDefault();
                              setContextMenu({ x: e.clientX, y: e.clientY, msg });
                            }}
                            className={`group flex items-start gap-2.5 ${
                              msg.is_self ? 'flex-row-reverse' : 'flex-row'
                            }`}
                          >
                            {selectMode && (
                              <input
                                type="checkbox"
                                checked={selectedIds.has(msg.id)}
                                onChange={() => {
                                  setSelectedIds((prevSet) => {
                                    const next = new Set(prevSet);
                                    if (next.has(msg.id)) next.delete(msg.id);
                                    else next.add(msg.id);
                                    return next;
                                  });
                                }}
                                className="mt-2 h-4 w-4 accent-[var(--accent-action)] cursor-pointer"
                              />
                            )}

                            {sameSenderPrev ? (
                              <div className="w-8 shrink-0" aria-hidden="true" />
                            ) : (
                              <ContactAvatar
                                source={msg.source}
                                username={msg.is_self ? null : msg.sender_id || activeSession.id}
                                name={msg.sender_name || activeSession.title}
                                demoMode={demoMode}
                                size="sm"
                                isSelf={msg.is_self}
                                tone={msg.source === 'qqnt' ? 'qqnt' : 'neutral'}
                              />
                            )}

                            <div
                              className={`message-stack flex w-full max-w-[74%] flex-col ${
                                msg.is_self ? 'items-end' : 'items-start'
                              }`}
                            >
                              {!sameSenderPrev && (
                                <div className="mb-1 flex items-center gap-2 text-[11px] text-[var(--text-muted)]">
                                  <span className="font-medium text-[var(--text-secondary)]">
                                    {msg.is_self ? '我' : maskName(msg.sender_name, demoMode)}
                                  </span>
                                  <span className="font-mono-code tabular-nums-strict">
                                    {formatDateTime(msg.timestamp_ms).slice(11)}
                                  </span>
                                </div>
                              )}

                              <div
                                className={`relative flex w-full ${msg.is_self ? 'justify-end' : ''}`}
                              >
                                <div
                                  className={`min-w-0 max-w-full px-3.5 py-2.5 text-[14px] leading-relaxed select-text ${bubbleRadiusClass} ${
                                    isHighlighted ? 'msg-highlight-pulse' : ''
                                  }`}
                                  style={{
                                    backgroundColor: msg.is_self
                                      ? 'var(--bubble-self)'
                                      : 'var(--bubble-other)',
                                    color: msg.is_self
                                      ? 'var(--bubble-self-text)'
                                      : 'var(--bubble-other-text)',
                                    border: msg.is_self
                                      ? '1px solid color-mix(in srgb, var(--accent-primary) 20%, transparent)'
                                      : '1px solid var(--divider-subtle)',
                                    boxShadow: 'var(--shadow-subtle)',
                                  }}
                                >
                                  <MessageBody
                                    msg={msg}
                                    demoMode={demoMode}
                                    onOpenLightbox={onOpenLightbox}
                                    onOpenExternal={async () => {
                                      if (!msg.media) return;
                                      try {
                                        const opened = await api.openMediaExternal(
                                          msg.source,
                                          msg.media,
                                          msg.media.local_path || msg.id
                                        );
                                        onToast(`已调用系统应用打开：${opened}`);
                                      } catch (e) {
                                        onToast(String(e));
                                      }
                                    }}
                                  />
                                </div>

                                {/* Hover quick toolbar */}
                                <div
                                  className={`pointer-events-none absolute -top-7 flex items-center gap-0.5 rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] p-0.5 opacity-0 shadow-sm transition-opacity group-hover:pointer-events-auto group-hover:opacity-100 ${
                                    msg.is_self ? 'right-0' : 'left-0'
                                  }`}
                                >
                                  <button
                                    type="button"
                                    title="复制正文"
                                    onClick={() => void copyTextSafe(msg.content)}
                                    className="rounded p-1 text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] cursor-pointer"
                                  >
                                    <Copy className="h-3 w-3" />
                                  </button>
                                  <button
                                    type="button"
                                    title="摘录到笔记"
                                    onClick={() => onClipMessage(msg)}
                                    className="rounded p-1 text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] cursor-pointer"
                                  >
                                    <Bookmark className="h-3 w-3" />
                                  </button>
                                  {onAbsorbMessage && !demoMode && (
                                    <button
                                      type="button"
                                      title="沉淀到外脑"
                                      onClick={() => onAbsorbMessage(msg)}
                                      className="rounded p-1 text-[var(--accent-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                                    >
                                      <Orbit className="h-3 w-3" />
                                    </button>
                                  )}
                                  <button
                                    type="button"
                                    title="从这条消息问管家"
                                    onClick={() =>
                                      onAskAgentAboutSession(
                                        activeSession,
                                        messages.slice(
                                          Math.max(0, vItem.index - 2),
                                          vItem.index + 1
                                        ),
                                        msg
                                      )
                                    }
                                    className="rounded p-1 text-[var(--accent-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                                  >
                                    <Sparkles className="h-3 w-3" />
                                  </button>
                                </div>
                              </div>
                            </div>
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}

              {/* Floating "Scroll to bottom / N new messages" pill */}
              {(scrolledUp || newMsgsWhileUp > 0) && messages.length > 0 && (
                <div className="sticky bottom-3 z-20 flex justify-end pointer-events-none">
                  <button
                    type="button"
                    onClick={() => {
                      setNewMsgsWhileUp(0);
                      setScrolledUp(false);
                      if (highlightMsgId && activeSession) {
                        void loadLatestPage(activeSession.source, activeSession.id);
                      } else if (msgListRef.current) {
                        msgListRef.current.scrollTo({
                          top: msgListRef.current.scrollHeight,
                          behavior: 'smooth',
                        });
                      }
                    }}
                    className="pointer-events-auto inline-flex items-center gap-1.5 rounded-full border border-[var(--accent-primary)]/35 bg-[var(--bg-card)]/95 px-3 py-1.5 text-xs font-medium text-[var(--accent-primary)] shadow-md backdrop-blur-xs transition-transform hover:scale-105 cursor-pointer"
                  >
                    <ArrowDown className="h-3.5 w-3.5" />
                    {newMsgsWhileUp > 0
                      ? `${newMsgsWhileUp} 条新消息`
                      : highlightMsgId
                        ? '回到最新消息'
                        : '回到底部'}
                  </button>
                </div>
              )}
            </div>

            {/* Floating Glass-Paper Draft Composer Island */}
            <footer className="chat-draft px-4 pb-3 pt-1">
              <div
                className="flex items-end gap-2.5 rounded-2xl border border-[var(--divider)] bg-[var(--bg-card)]/95 p-2.5 backdrop-blur-sm transition-colors focus-within:border-[var(--accent-primary)]"
                style={{ boxShadow: 'var(--shadow-elevated)' }}
              >
                <textarea
                  rows={2}
                  value={draft}
                  onChange={(e) => setDraft(e.target.value)}
                  aria-label="本地回复草稿"
                  placeholder="在此拟写回复。草稿只在当前窗口保留，不会发送。"
                  className="max-h-28 flex-1 resize-none bg-transparent px-2 py-1 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
                />
                <div className="flex shrink-0 items-center gap-1.5 pb-0.5">
                  <Button
                    variant="secondary"
                    size="xs"
                    onClick={() => void handleGenerateReplies(null)}
                  >
                    <Sparkles className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
                    回复建议
                  </Button>
                  <Button
                    variant="primary"
                    size="xs"
                    disabled={!draft.trim()}
                    onClick={() => void copyTextSafe(draft)}
                  >
                    <Copy className="h-3.5 w-3.5" />
                    复制草稿
                  </Button>
                </div>
              </div>
            </footer>
          </>
        ) : (
          <div className="flex flex-1 flex-col items-center justify-center gap-2 text-sm text-[var(--text-muted)]">
            <MessageSquare className="h-8 w-8 opacity-40" />
            <span>选择一个会话开始浏览</span>
            <button className="history-button" onClick={() => setHistoryOpen(true)}>
              聊天列表
            </button>
          </div>
        )}
      </section>

      {/* Right Collapsible Drawer: overlay on narrow screens, docked on >=1024px */}
      {drawerOpen && activeSession && (
        <aside className="chat-inspector absolute right-0 top-0 bottom-0 z-30 flex w-[310px] max-w-[85vw] shrink-0 flex-col border-l border-[var(--divider)] bg-[var(--bg-card)] shadow-xl lg:static lg:w-[320px] lg:shadow-none">
          <div className="flex items-center justify-between border-b border-[var(--divider)] px-3 py-2.5">
            <SubTabs
              value={drawerTab}
              onChange={setDrawerTab}
              tabs={[
                { id: 'details', label: '详情' },
                { id: 'gallery', label: '画廊', badge: galleryItems.length || undefined },
                { id: 'attachments', label: '附件', badge: sessionAttachments.length || undefined },
                { id: 'replies', label: '回复' },
              ]}
            />
            <button
              type="button"
              aria-label="关闭详情"
              onClick={() => setDrawerOpen(false)}
              className="rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>

          <div className="flex-1 overflow-y-auto p-3.5">
            {drawerTab === 'gallery' && (
              <div className="space-y-3">
                <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                  <span>共 {galleryItems.length} 项图片与视频</span>
                  <span>支持灯箱 ← / → 翻页</span>
                </div>
                {demoMode ? (
                  <div className="rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/60 p-4 text-center text-xs text-[var(--text-muted)]">
                    演示脱敏模式下已屏蔽真实媒体画廊缩略图。
                  </div>
                ) : loadingGallery ? (
                  <div className="py-10 text-center text-xs text-[var(--text-muted)]">
                    正在扫描会话图片与视频…
                  </div>
                ) : galleryItems.length === 0 ? (
                  <div className="py-10 text-center text-xs text-[var(--text-muted)]">
                    该会话暂无图片或视频记录
                  </div>
                ) : (
                  <div className="grid grid-cols-3 gap-1.5">
                    {galleryItems.map((item, idx) => {
                      const thumbUrl = galleryPlaylist[idx]?.url ?? '';
                      return (
                        <button
                          key={`${item.message_id}-${idx}`}
                          type="button"
                          title={`${item.is_self ? '我' : item.sender_name} · ${formatDateTime(item.timestamp_ms)}`}
                          onClick={() => setGalleryLightboxIdx(idx)}
                          className="group relative aspect-square overflow-hidden rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)] cursor-pointer"
                        >
                          {item.kind === 'video' ? (
                            <div className="flex h-full w-full flex-col items-center justify-center gap-1 bg-black/75 text-white/90">
                              <Play className="h-5 w-5" />
                              <span className="text-[10px]">视频</span>
                            </div>
                          ) : (
                            <GalleryThumb url={thumbUrl} />
                          )}
                          <span className="pointer-events-none absolute inset-x-0 bottom-0 truncate bg-gradient-to-t from-black/70 to-transparent px-1 py-0.5 font-mono-code text-[9px] text-white opacity-0 transition-opacity group-hover:opacity-100">
                            {formatShortTime(item.timestamp_ms)}
                          </span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            )}

            {drawerTab === 'details' && (
              <div className="space-y-3 text-xs">
                <div className="rounded-xl bg-[var(--bg-card-elevated)] p-3 space-y-1.5">
                  <div className="text-sm font-semibold text-[var(--text-primary)]">
                    {maskName(activeSession.title, demoMode)}
                  </div>
                  <div className="flex items-center gap-2">
                    <SourceBadge source={activeSession.source} compact />
                    <span className="text-[var(--text-muted)]">
                      {activeSession.kind === 'group' ? '群聊' : '私聊'}
                    </span>
                  </div>
                  <div className="font-mono-code pt-1 text-[11px] text-[var(--text-muted)] break-all">
                    ID: {demoMode ? '<脱敏会话ID>' : activeSession.id}
                  </div>
                </div>
                <div className="grid grid-cols-2 gap-2">
                  <div className="rounded-lg border border-[var(--divider)] p-2.5">
                    <div className="text-[var(--text-muted)]">总消息数</div>
                    <div className="mt-0.5 text-base font-semibold text-[var(--text-primary)]">
                      {formatCount(totalMessages)}
                    </div>
                  </div>
                  <div className="rounded-lg border border-[var(--divider)] p-2.5">
                    <div className="text-[var(--text-muted)]">最近活跃</div>
                    <div className="mt-0.5 font-mono-code text-[11px] text-[var(--text-primary)]">
                      {formatShortTime(activeSession.last_message_ts_ms) || '—'}
                    </div>
                  </div>
                </div>
                <div className="space-y-1.5 pt-2">
                  <Button
                    variant="secondary"
                    className="w-full justify-start"
                    onClick={() => onAskAgentAboutSession(activeSession, messages.slice(-5))}
                  >
                    <Sparkles className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
                    限定本会话问 IM 管家
                  </Button>
                  <Button
                    variant="secondary"
                    className="w-full justify-start"
                    onClick={() => setExportSession(activeSession)}
                  >
                    <FileText className="h-3.5 w-3.5" />
                    导出本会话记录
                  </Button>
                </div>
              </div>
            )}

            {drawerTab === 'attachments' && (
              <div className="space-y-3">
                <div className="flex items-center justify-between">
                  <span className="text-xs text-[var(--text-muted)]">
                    共 {sessionAttachments.length} 项附件/链接
                  </span>
                  <Button
                    variant="primary"
                    size="xs"
                    disabled={sessionAttachments.every((a) => a.status !== 'verified')}
                    onClick={() => setCopyDialogOpen(true)}
                  >
                    <FolderArchive className="h-3 w-3" />
                    整理复制
                  </Button>
                </div>
                {loadingAttachments ? (
                  <div className="py-8 text-center text-xs text-[var(--text-muted)]">
                    正在核对本地附件…
                  </div>
                ) : sessionAttachments.length === 0 ? (
                  <div className="py-8 text-center text-xs text-[var(--text-muted)]">
                    该会话暂无文件、图片或链接记录
                  </div>
                ) : (
                  <div className="space-y-2">
                    {sessionAttachments.map((item) => (
                      <div
                        key={item.entry_id}
                        className="rounded-lg border border-[var(--divider)] p-2.5 text-xs"
                      >
                        <div className="flex items-start justify-between gap-2">
                          <span className="truncate font-medium text-[var(--text-primary)]">
                            {maskContent(item.name, demoMode)}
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
                        <div className="mt-1 flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                          <span>
                            {item.is_self ? '我' : maskName(item.sender_name, demoMode)} ·{' '}
                            {formatShortTime(item.timestamp_ms)}
                          </span>
                          <button
                            type="button"
                            onClick={() =>
                              void loadContextAround(item.source, item.session_id, item.message_id)
                            }
                            className="text-[var(--accent-primary)] hover:underline cursor-pointer"
                          >
                            回原文
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {drawerTab === 'replies' && (
              <div className="space-y-3">
                <RoleInfo field="reply_model" />
                <div className="flex flex-wrap gap-1">
                  {['自然', '简短', '正式', '温暖', '像我'].map((st) => (
                    <button
                      key={st}
                      type="button"
                      onClick={() => setReplyStyle(st)}
                      className={`rounded-full px-2.5 py-1 text-xs cursor-pointer ${
                        replyStyle === st
                          ? 'bg-[var(--accent-action)] text-white'
                          : 'bg-[var(--bg-card-elevated)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                      }`}
                    >
                      {st}
                    </button>
                  ))}
                </div>
                <Button
                  variant="primary"
                  size="sm"
                  className="w-full"
                  disabled={loadingReplies}
                  onClick={() => void handleGenerateReplies(null)}
                >
                  {loadingReplies ? '正在按风格起草…' : '生成 3 条回复草稿'}
                </Button>
                {replyError && (
                  <div className="rounded-lg bg-[var(--status-err)]/10 p-2.5 text-xs text-[var(--status-err)]">
                    {replyError}
                  </div>
                )}
                <div className="space-y-2">
                  {replySuggestions.map((s, idx) => (
                    <button
                      key={idx}
                      type="button"
                      onClick={() => {
                        setDraft(s);
                        onToast('已填入下方草稿框');
                      }}
                      className="w-full rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/60 p-3 text-left text-xs leading-relaxed text-[var(--text-primary)] hover:border-[var(--accent-primary)] cursor-pointer"
                    >
                      <div>{maskContent(s, demoMode)}</div>
                      <div className="mt-1.5 text-[11px] font-medium text-[var(--accent-primary)]">
                        点击填入草稿 →
                      </div>
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>
        </aside>
      )}

      {/* Custom Right-click Context Menu */}
      {contextMenu && activeSession && (
        <div
          className="fixed z-50 w-44 overflow-hidden rounded-xl border border-[var(--divider)] bg-[var(--bg-card)] py-1 text-xs"
          style={{
            left: Math.min(contextMenu.x, window.innerWidth - 190),
            top: Math.min(contextMenu.y, window.innerHeight - 200),
            boxShadow: 'var(--shadow-popover)',
          }}
        >
          <button
            type="button"
            onClick={() => void copyTextSafe(contextMenu.msg.content)}
            className="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <Copy className="h-3.5 w-3.5 text-[var(--text-muted)]" />
            复制消息正文
          </button>
          <button
            type="button"
            onClick={() => onClipMessage(contextMenu.msg)}
            className="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <Bookmark className="h-3.5 w-3.5 text-[var(--text-muted)]" />
            摘录到个人笔记
          </button>
          {onAbsorbMessage && !demoMode && (
            <button
              type="button"
              onClick={() => onAbsorbMessage(contextMenu.msg)}
              className="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-[var(--surface-hover)] cursor-pointer"
            >
              <Orbit className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
              沉淀到外脑
            </button>
          )}
          <button
            type="button"
            onClick={() =>
              onAskAgentAboutSession(activeSession, [contextMenu.msg], contextMenu.msg)
            }
            className="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <Sparkles className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
            基于此条问管家
          </button>
          <button
            type="button"
            onClick={() => void handleGenerateReplies(contextMenu.msg.id)}
            className="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-[var(--surface-hover)] cursor-pointer"
          >
            <MessageSquare className="h-3.5 w-3.5 text-[var(--text-muted)]" />
            针对此条生成回复
          </button>
        </div>
      )}

      {exportSession && (
        <DialogModal
          open
          title="导出本会话记录"
          maxWidthClass="max-w-3xl"
          onClose={() => setExportSession(null)}
        >
          <ChatExportForm
            sessions={sessions}
            fixedSession={exportSession}
            demoMode={demoMode}
            defaultExportDir={defaultExportDir}
          />
        </DialogModal>
      )}

      <AttachmentCopyDialog
        open={copyDialogOpen}
        onClose={() => setCopyDialogOpen(false)}
        entries={sessionAttachments}
        defaultDir={defaultExportDir}
        onCopied={(r) => onToast(`已复制 ${r.copied_count} 个附件到 ${r.target_dir}`)}
      />

      {galleryLightboxIdx !== null && galleryPlaylist.length > 0 && activeSession && (
        <MediaLightbox
          url={galleryPlaylist[galleryLightboxIdx]?.url ?? null}
          items={galleryPlaylist}
          index={galleryLightboxIdx}
          onNavigate={setGalleryLightboxIdx}
          onJumpToOrigin={(item) => {
            setGalleryLightboxIdx(null);
            if (item.messageId) {
              void loadContextAround(activeSession.source, activeSession.id, item.messageId);
            }
          }}
          onClose={() => setGalleryLightboxIdx(null)}
        />
      )}
    </div>
  );
}

function GalleryThumb({ url }: { url: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) {
    return (
      <div className="flex h-full w-full items-center justify-center text-[var(--text-muted)]">
        <ImageIcon className="h-4 w-4 opacity-50" />
      </div>
    );
  }
  return (
    <img
      src={url}
      alt=""
      loading="lazy"
      decoding="async"
      onError={() => setFailed(true)}
      className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
    />
  );
}

function ChatSticker({
  msg,
  url,
  onOpen,
}: {
  msg: ChatMessage;
  url: string;
  onOpen: (url: string, title: string, meta: string) => void;
}) {
  const [status, setStatus] = useState<'image' | 'checking' | 'missing' | 'failed'>('image');
  const [attempt, setAttempt] = useState(0);
  const src = attempt ? url + '&retry=' + attempt : url;
  const cacheId =
    msg.source === 'wechat' && msg.media?.kind === 'emoticon' && !msg.media.local_path
      ? msg.media.md5
      : null;

  async function checkCache(retry: boolean) {
    setStatus('checking');
    if (cacheId) {
      const cached = await api.wechatStickerCached(cacheId, retry).catch(() => null);
      if (cached === false) {
        setStatus('missing');
        return;
      }
    }
    if (retry) setAttempt((n) => n + 1);
    setStatus(retry ? 'image' : 'failed');
  }

  if (status !== 'image') {
    const missing = status === 'missing';
    return (
      <div className="flex flex-wrap items-center gap-1.5 text-xs text-[var(--text-secondary)]">
        <Smile size={15} />
        <span>{status === 'checking' ? '正在检查表情…' : missing ? '本机未找到表情' : '表情加载失败'}</span>
        {status !== 'checking' && (
          <Button variant="ghost" size="xs" onClick={() => void checkCache(true)}>
            重试
          </Button>
        )}
        {missing && <p className="w-full text-[var(--text-muted)]">可在微信打开原消息后重试</p>}
      </div>
    );
  }

  return (
    <button
      type="button"
      className="block max-w-full cursor-zoom-in rounded-lg"
      aria-label="查看表情大图"
      onClick={() =>
        onOpen(
          src,
          '聊天表情',
          (msg.is_self ? '我' : msg.sender_name) + ' · ' + formatDateTime(msg.timestamp_ms)
        )
      }
    >
      <img
        src={src}
        alt="聊天表情"
        loading="lazy"
        decoding="async"
        className="block max-h-36 max-w-full w-32 object-contain"
        onError={() => void checkCache(false)}
      />
    </button>
  );
}

function MessageBody({
  msg,
  demoMode,
  onOpenLightbox,
  onOpenExternal,
}: {
  msg: ChatMessage;
  demoMode: boolean;
  onOpenLightbox: (url: string, title: string, meta: string) => void;
  onOpenExternal: () => void;
}) {
  const [imgFailed, setImgFailed] = useState(false);

  // Standalone stickers are media references, not inline [name] emoji tokens.
  if (msg.kind === 'emoticon') {
    if (demoMode) return <span>[表情]</span>;
    const media = msg.media;
    if (
      media &&
      (media.kind === 'emoticon' || media.kind === 'image' || media.kind === 'thumbnail') &&
      (media.md5 || media.local_path)
    ) {
      const url = buildMediaUrl(msg.source, media);
      return <ChatSticker key={url} msg={msg} url={url} onOpen={onOpenLightbox} />;
    }
    if (!msg.content || msg.content === '[表情]') {
      return <span className="text-xs text-[var(--text-muted)]">表情缺少文件信息</span>;
    }
  }

  if (msg.kind === 'image' && msg.media && !demoMode) {
    const url = buildMediaUrl(msg.source, msg.media);
    if (!imgFailed) {
      return (
        <div className="space-y-1">
          <img
            src={url}
            alt="聊天图片"
            loading="lazy"
            onError={() => setImgFailed(true)}
            onClick={() =>
              onOpenLightbox(
                url,
                msg.media?.local_path || '聊天图片',
                `${msg.is_self ? '我' : msg.sender_name} · ${formatDateTime(msg.timestamp_ms)}`
              )
            }
            className="max-h-64 max-w-full rounded-lg object-cover cursor-zoom-in"
          />
        </div>
      );
    }
    return (
      <div className="flex items-center gap-2 text-xs opacity-75">
        <Paperclip className="h-3.5 w-3.5" />
        <span>[图片未在本地缓存]</span>
      </div>
    );
  }

  if (msg.kind === 'voice' && msg.media && !demoMode) {
    const audioUrl = buildMediaUrl(msg.source, msg.media);
    return (
      <div className="space-y-1.5 w-56 max-w-full">
        <div className="flex items-center gap-1.5 text-xs font-medium">
          <Volume2 className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
          <span>语音消息</span>
        </div>
        <audio controls preload="none" src={audioUrl} className="h-8 w-full" />
        {msg.content && msg.content !== '[语音]' && (
          <div className="border-t border-black/8 pt-1 text-xs opacity-85">{msg.content}</div>
        )}
      </div>
    );
  }

  if (msg.kind === 'file') {
    const filename =
      msg.media?.local_path || msg.content.replace(/^\[文件\]\s*/, '') || '未命名文件';
    return (
      <div className="flex items-center gap-3 w-56 max-w-full">
        <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-[var(--accent-primary)]/14 text-[var(--accent-primary)]">
          <FileText className="h-4 w-4" />
        </div>
        <div className="min-w-0 flex-1">
          <div className="truncate text-[13px] font-medium">
            {maskContent(filename.split(/[\\/]/).pop() || filename, demoMode)}
          </div>
          <div className="text-[11px] opacity-70">{formatBytes(msg.media?.size_bytes)}</div>
        </div>
        {msg.media && !demoMode && (
          <Button variant="secondary" size="xs" onClick={onOpenExternal}>
            打开
          </Button>
        )}
      </div>
    );
  }

  const display = maskContent(msg.content, demoMode);
  if (msg.kind === 'quote' || display.startsWith('> ')) {
    const lines = display.split('\n');
    const quoteLines: string[] = [];
    const replyLines: string[] = [];
    let inQuote = true;
    for (const line of lines) {
      if (inQuote && (line.startsWith('>') || line.startsWith('「'))) {
        quoteLines.push(line.replace(/^>\s?/, ''));
      } else if (inQuote && line.trim() === '---') {
        inQuote = false;
      } else {
        inQuote = false;
        replyLines.push(line);
      }
    }
    if (quoteLines.length > 0 && replyLines.some((l) => l.trim().length > 0)) {
      return (
        <div className="space-y-1.5">
          <div className="rounded-lg border-l-2 border-[var(--accent-primary)]/60 bg-black/5 px-2.5 py-1.5 text-xs opacity-80 dark:bg-white/8">
            <RichTextWithEmojis text={quoteLines.join('\n')} demoMode={demoMode} />
          </div>
          <RichTextWithEmojis text={replyLines.join('\n').trim()} demoMode={demoMode} />
        </div>
      );
    }
  }
  return <RichTextWithEmojis text={display} demoMode={demoMode} />;
}

function RichTextWithEmojis({ text, demoMode }: { text: string; demoMode: boolean }) {
  const parts = text.split(/(\[[^\[\]\s]{1,8}\])/g);
  return (
    <div className="whitespace-pre-wrap break-words">
      {parts.map((part, idx) => {
        const match = /^\[([^\[\]\s]{1,8})\]$/.exec(part);
        if (match && match[1] !== '表情' && !demoMode) {
          return <InlineWeChatEmoji key={idx} name={match[1]} fallback={part} />;
        }
        return <span key={idx}>{part}</span>;
      })}
    </div>
  );
}

function InlineWeChatEmoji({ name, fallback }: { name: string; fallback: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <span>{fallback}</span>;
  return (
    <img
      src={buildBuiltinEmojiUrl(name)}
      alt={fallback}
      title={fallback}
      onError={() => setFailed(true)}
      className="mx-0.5 inline-block h-5 w-5 align-text-bottom"
    />
  );
}
