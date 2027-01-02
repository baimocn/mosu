import { useDiaryWorkspace } from '@/lib/useDiaryWorkspace';
import { useMindLoopProbe, type MindLoopSubTab } from '@/lib/mindloop';
import { AbsorbDialog } from '@/views/mindloop/AbsorbDialog';
import { ModelRoutes } from '@/components/ModelRoutes';
import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from 'react';
import { motion } from 'motion/react';
import { SPRING_SNAPPY } from '@/components/motion-kit/motion-primitives/springs';
import {
  BarChart3,
  Bot,
  Command,
  Compass,
  Database,
  Home,
  Lock,
  MessageSquare,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  RefreshCw,
  Search,
  Settings,
  Shield,
  Sparkles,
  Sun,
  X,
} from 'lucide-react';
import type {
  BootstrapPayload,
  ChatMessage,
  GlobalUiState,
  GuiConfig,
  LiveSyncStatus,
  NotebookLoadResult,
  PrimaryWorkspace,
  Session,
  SourceKind,
} from '@/types/mosu';
import {
  api,
  exportDirectory,
  type BootstrapStageEvent,
  onBootstrapStage,
  onFreshnessChanged,
  onIndexReloaded,
  onLiveSyncStatus,
  onConfigChanged,
  onNotebookChanged,
  onSessionsUpdated,
  onTrayMinimized,
  onUiStateChanged,
  onWindowNavigate,
} from '@/lib/ipc';
import { formatDateTime, parseDateEndMs, parseDateStartMs } from '@/lib/format';
import { Button, PillBadge } from '@/components/ui';
import { LaunchSplash } from '@/components/LaunchSplash';
import { PrivacyOverlay } from '@/components/PrivacyOverlay';
import { CommandPalette } from '@/components/CommandPalette';
import { MediaLightbox } from '@/components/MediaLightbox';
import { SearchModal } from '@/components/SearchModal';
import { HomeView } from '@/views/HomeView';
import { ChatView, type ChatJumpTarget } from '@/views/ChatView';
import { AgentView, type AgentSeedRequest } from '@/views/AgentView';

import { CompanionView, ReminderPanel } from '@/views/CompanionView';
import { DataView } from '@/views/DataView';
import { SettingsView } from '@/views/SettingsView';

const InsightsView = lazy(() =>
  import('@/views/InsightsView').then((m) => ({ default: m.InsightsView }))
);
const MindLoopView = lazy(() =>
  import('@/views/mindloop/MindLoopView').then((m) => ({ default: m.MindLoopView }))
);

function parseWindowMode() {
  const params = new URLSearchParams(window.location.search);
  return {
    windowKind: params.get('window') as 'chat' | 'agent' | 'media' | 'reminder' | null,
    source: (params.get('source') as SourceKind | null) ?? null,
    sessionId: params.get('sessionId'),
    messageId: params.get('messageId'),
    conversationId: params.get('conversationId'),
    mediaUrl: params.get('mediaUrl'),
    mediaMeta: params.get('mediaMeta'),
  };
}

function mapStartTab(raw?: string | null): { tab: PrimaryWorkspace; sub?: string } {
  switch (raw?.toLowerCase()) {
    case 'browse':
    case 'chat':
      return { tab: 'chat' };
    case 'agent':
      return { tab: 'agent' };
    case 'analytics':
      return { tab: 'insights', sub: 'analytics' };
    case 'moments':
      return { tab: 'insights', sub: 'moments' };
    case 'diary':
      return { tab: 'insights', sub: 'diary' };
    case 'bot':
      return { tab: 'companion', sub: 'sandbox' };
    case 'companion':
      return { tab: 'companion', sub: 'reminders' };
    case 'data':
      return { tab: 'data', sub: 'sync' };
    case 'attachments':
      return { tab: 'data', sub: 'attachments' };
    case 'export':
      return { tab: 'data', sub: 'export' };
    case 'mcp':
      return { tab: 'data', sub: 'mcp' };
    case 'outer':
    case 'mindloop':
      return { tab: 'outer', sub: 'today' };
    case 'settings':
      return { tab: 'settings' };
    default:
      return { tab: 'home' };
  }
}

export function App() {
  const initialWindow = useMemo(parseWindowMode, []);
  const [boot, setBoot] = useState<BootstrapPayload | null>(null);
  const [bootError, setBootError] = useState<string | null>(null);
  const [ui, setUi] = useState<GlobalUiState | null>(null);
  const [notebook, setNotebook] = useState<NotebookLoadResult | null>(null);
  const diaryWorkspace = useDiaryWorkspace(notebook?.path);
  const [config, setConfig] = useState<GuiConfig | null>(null);
  const [liveSync, setLiveSync] = useState<LiveSyncStatus | null>(null);
  const [bootStage, setBootStage] = useState<BootstrapStageEvent>({
    stage: 'opening',
    label: '正在唤醒墨溯工作台…',
    progress: 14,
  });
  const [splashVisible, setSplashVisible] = useState(!initialWindow.windowKind);
  const [splashExiting, setSplashExiting] = useState(false);
  const [preferRail, setRailCollapsed] = useState<boolean>(() => {
    try {
      const saved = window.localStorage.getItem('mosu.railCollapsed.v1');
      if (saved === '1') return true;
      if (saved === '0') return false;
      return true;
    } catch {
      return false;
    }
  });

  useEffect(() => {
    try {
      window.localStorage.setItem('mosu.railCollapsed.v1', preferRail ? '1' : '0');
    } catch {
      // ignore
    }
  }, [preferRail]);
  const [narrow, setNarrow] = useState(() => window.innerWidth < 1080);
  useEffect(() => {
    const resize = () => setNarrow(window.innerWidth < 1080);
    window.addEventListener('resize', resize);
    return () => window.removeEventListener('resize', resize);
  }, []);
  const railCollapsed = narrow || preferRail;

  // Navigation state (remember last active workspace tab across restarts)
  const [activeTab, setActiveTab] = useState<PrimaryWorkspace>(() => {
    try {
      const saved = window.localStorage.getItem('mosu.activeTab.v1') as PrimaryWorkspace | null;
      if (
        saved &&
        ['home', 'chat', 'agent', 'insights', 'companion', 'outer', 'data', 'settings'].includes(saved)
      ) {
        return saved;
      }
    } catch {
      // ignore
    }
    return 'home';
  });
  const [insightsSub, setInsightsSub] = useState<'analytics' | 'duo' | 'moments' | 'diary'>(
    'analytics'
  );
  const [companionSub, setCompanionSub] = useState<'sandbox' | 'channels' | 'reminders'>('sandbox');
  const [dataSub, setDataSub] = useState<'sync' | 'attachments' | 'export' | 'mcp'>('sync');
  const [outerSub, setOuterSub] = useState<MindLoopSubTab>('today');
  const [absorbDraft, setAbsorbDraft] = useState<{
    sourceKey: string;
    sourceKind: 'diary_draft' | 'memory_candidate' | 'chat_excerpt';
    title: string;
    content: string;
  } | null>(null);
  const mindloop = useMindLoopProbe();
  useEffect(() => {
    if (activeTab === 'outer' && !mindloop.checking && !mindloop.status.online) {
      setActiveTab('home');
    }
  }, [activeTab, mindloop.checking, mindloop.status.online]);

  // Keep in-progress agent work alive while inspecting sources or editing settings.
  const [visitedAgent, setVisitedAgent] = useState(false);
  const [returnToAgent, setReturnToAgent] = useState(false);
  const [showModels, setShowModels] = useState(0);
  const [chatDrafts, setChatDrafts] = useState<Record<string, string>>({});
  useEffect(() => {
    if (activeTab === 'agent') setVisitedAgent(true);
    if (activeTab !== 'chat' && activeTab !== 'settings' && activeTab !== 'data')
      setReturnToAgent(false);
  }, [activeTab]);
  const openModelSettings = useCallback(() => {
    setShowModels((n) => n + 1);
    setActiveTab('settings');
  }, []);

  // Cross-workspace deep links
  const [chatJump, setChatJump] = useState<ChatJumpTarget | null>(
    initialWindow.source && initialWindow.sessionId
      ? {
          source: initialWindow.source,
          sessionId: initialWindow.sessionId,
          messageId: initialWindow.messageId ?? undefined,
          nonce: 1,
        }
      : null
  );
  const [agentSeed, setAgentSeed] = useState<AgentSeedRequest | null>(
    initialWindow.conversationId ? { conversationId: initialWindow.conversationId, nonce: 1 } : null
  );

  // Modals & detached media state
  const [cmdOpen, setCmdOpen] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchInitSession, setSearchInitSession] = useState<{
    source: SourceKind;
    id: string;
  } | null>(null);
  const [lightbox, setLightbox] = useState<{ url: string; title: string; meta: string } | null>(
    initialWindow.mediaUrl
      ? {
          url: initialWindow.mediaUrl,
          title: '图片与媒体查看',
          meta: initialWindow.mediaMeta ?? '',
        }
      : null
  );
  const [toast, setToast] = useState<string | null>(null);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  const handleAbsorbMessage = useCallback(
    (msg: ChatMessage) => {
      if (!msg.content?.trim()) {
        showToast('该消息无文本正文可沉淀');
        return;
      }
      setAbsorbDraft({
        sourceKey: `chat_excerpt:${msg.source}:${msg.session_id}:${msg.id}`,
        sourceKind: 'chat_excerpt',
        title: `聊天摘录 · ${msg.sender_name || msg.source}`,
        content: msg.content,
      });
    },
    [showToast]
  );

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 4200);
    return () => clearTimeout(t);
  }, [toast]);

  const loadBootstrap = useCallback(async () => {
    try {
      const payload = await api.bootstrap();
      setBootError(null);
      setBoot(payload);
      setUi(payload.ui);
      setNotebook(payload.notebook);
      setConfig(payload.config);
      if (payload.ui.start_tab && !initialWindow.windowKind) {
        const mapped = mapStartTab(payload.ui.start_tab);
        setActiveTab(mapped.tab);
        if (mapped.tab === 'insights' && mapped.sub) {
          setInsightsSub(mapped.sub as 'analytics' | 'duo' | 'moments' | 'diary');
        }
        if (mapped.tab === 'companion' && mapped.sub) {
          setCompanionSub(mapped.sub as 'sandbox' | 'channels' | 'reminders');
        }
        if (mapped.tab === 'data' && mapped.sub) {
          setDataSub(mapped.sub as 'sync' | 'attachments' | 'export' | 'mcp');
        }
      }
    } catch (e) {
      setBootError(String(e));
    }
  }, [initialWindow.windowKind]);

  useEffect(() => {
    // Hand off seamlessly from index.html pre-mount curtain to React LaunchSplash
    const curtain = document.getElementById('mosu-boot-curtain');
    if (curtain) {
      curtain.style.opacity = '0';
      window.setTimeout(() => curtain.remove(), 220);
    }

    let unlistenStage: (() => void) | null = null;
    onBootstrapStage((st) => setBootStage(st)).then((u) => {
      unlistenStage = u;
    });

    const startedAt = performance.now();
    let cancelled = false;
    void loadBootstrap().then(() => {
      if (cancelled) return;
      setBootStage({ stage: 'ready', label: '墨韵已备，进入工作台', progress: 100 });
      if (initialWindow.windowKind) {
        setSplashVisible(false);
        return;
      }
      // Hand over as soon as the first snapshot is usable.
      const elapsed = performance.now() - startedAt;
      const holdMs = Math.max(0, 120 - elapsed);
      window.setTimeout(() => {
        if (cancelled) return;
        setSplashExiting(true);
        window.setTimeout(() => {
          if (!cancelled) setSplashVisible(false);
        }, 180);
      }, holdMs);
    });

    api
      .getLiveSyncStatus()
      .then((st) => setLiveSync(st))
      .catch(() => {});

    return () => {
      cancelled = true;
      unlistenStage?.();
    };
  }, [loadBootstrap, initialWindow.windowKind]);

  // Persist last active workspace tab across restarts (main window only)
  useEffect(() => {
    if (initialWindow.windowKind) return;
    try {
      window.localStorage.setItem('mosu.activeTab.v1', activeTab);
    } catch {
      // ignore
    }
  }, [activeTab, initialWindow.windowKind]);

  // Apply theme class to document root
  useEffect(() => {
    const isDark = ui?.theme === 'dark';
    document.documentElement.classList.toggle('dark', isDark);
  }, [ui?.theme]);

  // Cross-window Tauri event subscriptions
  useEffect(() => {
    const unlisteners: (() => void)[] = [];
    onUiStateChanged((nextUi) => setUi(nextUi)).then((u) => unlisteners.push(u));
    onConfigChanged(() => {
      api
        .getConfig()
        .then(setConfig)
        .catch((e) => showToast(String(e)));
    }).then((u) => unlisteners.push(u));
    onNotebookChanged((nextNb) => setNotebook(nextNb)).then((u) => unlisteners.push(u));
    onTrayMinimized(({ first_time }) => {
      if (first_time) {
        showToast('墨溯已最小化到系统托盘，置顶提醒窗保持运行（可在设置中修改）');
      }
    }).then((u) => unlisteners.push(u));
    onFreshnessChanged(() => {
      api
        .getSourceFreshness()
        .then((freshness) => {
          setBoot((prev) => (prev ? { ...prev, snapshot: { ...prev.snapshot, freshness } } : prev));
        })
        .catch(() => {});
    }).then((u) => unlisteners.push(u));
    onLiveSyncStatus((st) => setLiveSync(st)).then((u) => unlisteners.push(u));
    onSessionsUpdated((update) => {
      setBoot((prev) =>
        prev
          ? {
              ...prev,
              snapshot: {
                ...prev.snapshot,
                sessions: update.sessions,
                freshness: update.freshness,
                moments: update.moments ?? prev.snapshot.moments,
              },
            }
          : prev
      );
    }).then((u) => unlisteners.push(u));
    onIndexReloaded(() => {
      api
        .bootstrap()
        .then((payload) => {
          setBoot(payload);
          setUi(payload.ui);
        })
        .catch(() => {});
    }).then((u) => unlisteners.push(u));
    onWindowNavigate((req) => {
      if (req.kind === 'settings') {
        openModelSettings();
        return;
      }
      if (req.kind === 'data') {
        setDataSub('sync');
        setActiveTab('data');
        return;
      }
      if (req.kind === 'chat' && req.source && req.session_id) {
        setChatJump({
          source: req.source,
          sessionId: req.session_id,
          messageId: req.message_id,
          nonce: Date.now(),
        });
      } else if (req.kind === 'agent' && req.conversation_id) {
        setAgentSeed({ conversationId: req.conversation_id, nonce: Date.now() });
      } else if (req.kind === 'media' && req.media_url) {
        setLightbox({
          url: req.media_url,
          title: req.title || '图片预览',
          meta: req.media_meta || '',
        });
      }
    }).then((u) => unlisteners.push(u));

    return () => {
      unlisteners.forEach((u) => u());
    };
  }, [showToast]);

  // Prevent any rendered <a> http(s) link from hijacking the Tauri WebView; open in system browser.
  useEffect(() => {
    const onLinkClick = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      const anchor = target?.closest('a[href]') as HTMLAnchorElement | null;
      if (!anchor) return;
      const href = anchor.getAttribute('href')?.trim() ?? '';
      if (href.startsWith('http://') || href.startsWith('https://')) {
        e.preventDefault();
        e.stopPropagation();
        void api.openExternalUrl(href).catch((err) => showToast(String(err)));
      }
    };
    document.addEventListener('click', onLinkClick, true);
    return () => document.removeEventListener('click', onLinkClick, true);
  }, [showToast]);

  // Global keyboard shortcuts (Ctrl/Cmd + K / F / L)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (!mod) return;
      const k = e.key.toLowerCase();
      if (k === 'l') {
        e.preventDefault();
        void api.togglePrivacyLock();
      } else if (k === 'k' && !initialWindow.windowKind) {
        e.preventDefault();
        setCmdOpen((v) => !v);
      } else if (k === 'f' && (!initialWindow.windowKind || initialWindow.windowKind === 'chat')) {
        e.preventDefault();
        setSearchInitSession(null);
        setSearchOpen(true);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [initialWindow.windowKind]);

  const handleNavigate = useCallback((tab: PrimaryWorkspace, sub?: string) => {
    setActiveTab(tab);
    if (tab === 'insights' && sub) {
      setInsightsSub(sub as 'analytics' | 'duo' | 'moments' | 'diary');
    }
    if (tab === 'companion' && sub) setCompanionSub(sub as 'sandbox' | 'channels' | 'reminders');
    if (tab === 'outer' && sub) setOuterSub(sub as MindLoopSubTab);
    if (tab === 'data' && sub) setDataSub(sub as 'sync' | 'attachments' | 'export' | 'mcp');
  }, []);

  const handleJumpToMessage = useCallback(
    (source: SourceKind, sessionId: string, messageId: string) => {
      if (initialWindow.windowKind && initialWindow.windowKind !== 'chat') {
        void api.openDetachedWindow({
          kind: 'chat',
          source,
          session_id: sessionId,
          message_id: messageId,
        });
        return;
      }
      setActiveTab('chat');
      setChatJump({ source, sessionId, messageId, nonce: Date.now() });
    },
    [initialWindow.windowKind]
  );

  const handleClipMessage = useCallback(
    async (msg: ChatMessage) => {
      try {
        const next = await api.addClip({
          source: msg.source,
          session: msg.session_id,
          id: msg.id,
          at: msg.timestamp_ms,
          who: msg.is_self ? '我' : msg.sender_name,
          body: msg.content,
        });
        setNotebook(next);
        showToast('已摘录到个人笔记');
      } catch (e) {
        showToast(String(e));
      }
    },
    [showToast]
  );

  const handleAskAgentAboutSession = useCallback(
    (session: Session, previewMessages: ChatMessage[], seedMsg?: ChatMessage) => {
      if (ui?.demo_mode) {
        showToast('关闭脱敏后可带入会话。');
        return;
      }
      const draftText = seedMsg
        ? `围绕这条消息「${seedMsg.content.slice(0, 60)}」，结合前后文帮我整理来龙去脉并附原文。`
        : '整理这个会话最近讨论的事项，列出尚未解决的问题并附原文。';
      if (initialWindow.windowKind === 'chat') {
        void api
          .createAgentConversation(
            session.title,
            { source: session.source, session_id: session.id },
            draftText
          )
          .then((c) => api.openDetachedWindow({ kind: 'agent', conversation_id: c.id }))
          .catch((e) => showToast(String(e)));
        return;
      }
      setActiveTab('agent');
      setAgentSeed({
        title: session.title,
        scope: { source: session.source, session_id: session.id },
        draft: draftText,
        previewMessages,
        nonce: Date.now(),
      });
    },
    [ui?.demo_mode, initialWindow.windowKind, showToast]
  );

  if (bootError) {
    return (
      <div className="flex h-screen flex-col items-center justify-center gap-3 p-6 text-center">
        <h2 className="font-serif-cjk text-lg font-semibold text-[var(--status-err)]">
          启动墨溯工作台失败
        </h2>
        <p className="max-w-lg text-xs text-[var(--text-secondary)]">{bootError}</p>
        <Button variant="primary" onClick={() => void loadBootstrap()}>
          重试
        </Button>
      </div>
    );
  }

  if (!boot || !ui || !notebook || !config) {
    if (initialWindow.windowKind) {
      return (
        <div className="flex h-screen flex-col items-center justify-center gap-3 bg-[var(--bg-canvas)]">
          <img src="/mosu-128.png" alt="Mosu" className="h-11 w-11 rounded-xl animate-pulse" />
          <span className="text-xs text-[var(--text-muted)]">正在打开窗口…</span>
        </div>
      );
    }
    return <LaunchSplash stage={bootStage} exiting={false} />;
  }

  const defaultExportDir = exportDirectory(config, ui.mosu_home);

  const notice =
    toast && !ui.privacy_locked ? (
      <div className="window-notice" role="status">
        {toast}
        <button aria-label="关闭提示" onClick={() => setToast(null)}>
          <X size={16} />
        </button>
      </div>
    ) : null;
  // Detached Window Modes (4 core detached windows)
  if (initialWindow.windowKind === 'reminder') {
    return (
      <div className="h-screen w-screen overflow-hidden bg-[var(--bg-canvas)]">
        {notice}
        {ui.privacy_locked && <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />}
        <ReminderPanel
          compact
          notebook={notebook}
          onNotebookUpdated={setNotebook}
          onToast={showToast}
        />
      </div>
    );
  }

  if (initialWindow.windowKind === 'media') {
    return (
      <div className="h-screen w-screen overflow-hidden">
        {notice}
        {ui.privacy_locked && <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />}
        <MediaLightbox
          detached
          url={lightbox?.url ?? initialWindow.mediaUrl}
          title={lightbox?.title ?? '图片与媒体查看'}
          meta={lightbox?.meta ?? initialWindow.mediaMeta ?? ''}
        />
      </div>
    );
  }

  if (initialWindow.windowKind === 'chat') {
    return (
      <div className="h-screen w-screen overflow-hidden">
        {notice}
        {ui.privacy_locked && <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />}
        <ModelRoutes llm={config.llm} hidden={ui.demo_mode}>
          {' '}
          <ChatView
            drafts={chatDrafts}
            onDraftsChange={setChatDrafts}
            detached
            sessions={boot.snapshot.sessions}
            demoMode={ui.demo_mode}
            usingDemoFallback={ui.using_demo_fallback}
            jumpTarget={chatJump}
            defaultExportDir={defaultExportDir}
            onOpenSearchInSession={(src, sid) => {
              setSearchInitSession({ source: src, id: sid });
              setSearchOpen(true);
            }}
            onAskAgentAboutSession={handleAskAgentAboutSession}
            onClipMessage={handleClipMessage}
            onAbsorbMessage={mindloop.status.online ? handleAbsorbMessage : undefined}
            onOpenLightbox={(url, title, meta) => setLightbox({ url, title, meta })}
            onToast={showToast}
          />
        </ModelRoutes>
        <AbsorbDialog
          open={Boolean(absorbDraft)}
          sourceKey={absorbDraft?.sourceKey ?? ''}
          sourceKind={absorbDraft?.sourceKind ?? 'chat_excerpt'}
          initialTitle={absorbDraft?.title ?? ''}
          initialContent={absorbDraft?.content ?? ''}
          onClose={() => setAbsorbDraft(null)}
          onAbsorbed={() => setAbsorbDraft(null)}
          onToast={showToast}
        />
        <SearchModal
          open={searchOpen}
          onClose={() => setSearchOpen(false)}
          sessions={boot.snapshot.sessions}
          demoMode={ui.demo_mode}
          initialSession={searchInitSession}
          onJumpToMessage={handleJumpToMessage}
        />
        <MediaLightbox
          url={lightbox?.url ?? null}
          title={lightbox?.title}
          meta={lightbox?.meta}
          onClose={() => setLightbox(null)}
          onDetach={() => {
            if (lightbox) {
              void api.openDetachedWindow({
                kind: 'media',
                title: lightbox.title,
                media_url: lightbox.url,
                media_meta: lightbox.meta,
              });
              setLightbox(null);
            }
          }}
        />
      </div>
    );
  }

  if (initialWindow.windowKind === 'agent') {
    return (
      <div className="h-screen w-screen overflow-hidden">
        {notice}
        {ui.privacy_locked && <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />}
        <ModelRoutes llm={config.llm} hidden={ui.demo_mode}>
          {' '}
          <AgentView
            detached
            sessions={boot.snapshot.sessions}
            demoMode={ui.demo_mode}
            defaultExportDir={defaultExportDir}
            seedRequest={agentSeed}
            config={config}
            sample={ui.using_demo_fallback}
            onConfigUpdated={(cfg, state) => {
              setConfig(cfg);
              if (state) setUi(state);
            }}
            onOpenModelSettings={() =>
              void api.openDetachedWindow({ kind: 'settings' }).catch((e) => showToast(String(e)))
            }
            onOpenData={() =>
              void api.openDetachedWindow({ kind: 'data' }).catch((e) => showToast(String(e)))
            }
            onJumpToMessage={handleJumpToMessage}
            onToast={showToast}
          />
        </ModelRoutes>
      </div>
    );
  }

  // Main Workbench Shell: Arc/Craft Floating Xuan-Paper Sheet inside Deep Pine-Smoke Frame
  const nowSecs = Math.floor(Date.now() / 1000);
  const dueReminders = notebook.book.reminders.filter((r) => r.when <= nowSecs).length;
  const totalSessionsCount = boot.snapshot.sessions.length;

  const navGroups: {
    heading: string;
    items: {
      id: PrimaryWorkspace;
      label: string;
      icon: React.ReactNode;
      badge?: string | number;
      sealDot?: boolean;
    }[];
  }[] = [
    {
      heading: '核心工作',
      items: [
        { id: 'home', label: '概览', icon: <Home className="h-4 w-4 shrink-0" /> },
        {
          id: 'chat',
          label: '聊天档案',
          icon: <MessageSquare className="h-4 w-4 shrink-0" />,
          badge: totalSessionsCount > 0 ? totalSessionsCount : undefined,
        },
        { id: 'agent', label: 'IM 管家', icon: <Sparkles className="h-4 w-4 shrink-0" /> },
      ],
    },
    {
      heading: '工具',
      items: [
        { id: 'insights', label: '记忆洞察', icon: <BarChart3 className="h-4 w-4 shrink-0" /> },
        {
          id: 'companion',
          label: '分身提醒',
          icon: <Bot className="h-4 w-4 shrink-0" />,
          badge: dueReminders > 0 && !ui.demo_mode ? dueReminders : undefined,
          sealDot: dueReminders > 0 && !ui.demo_mode,
        },
        ...(mindloop.status.online
          ? [
              {
                id: 'outer' as PrimaryWorkspace,
                label: '外脑中枢',
                icon: <Compass className="h-4 w-4 shrink-0" />,
              },
            ]
          : []),
      ],
    },
    {
      heading: '管理',
      items: [
        { id: 'data', label: '数据与附件', icon: <Database className="h-4 w-4 shrink-0" /> },
        { id: 'settings', label: '系统设置', icon: <Settings className="h-4 w-4 shrink-0" /> },
      ],
    },
  ];

  const workspaceTitles: Record<PrimaryWorkspace, string> = {
    home: '概览',
    chat: '聊天档案',
    agent: 'IM 管家',
    insights: '记忆洞察',
    companion: '分身与提醒',
    outer: '外脑中枢',
    data: '数据与附件',
    settings: '系统设置',
  };

  return (
    <div className="mosu-shell-frame flex h-screen w-screen overflow-hidden text-[var(--text-primary)]">
      {splashVisible && <LaunchSplash stage={bootStage} exiting={splashExiting} />}
      {ui.privacy_locked && <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />}

      {/* Left Collapsible Pine-Smoke Studio Sidebar (216px expanded / 64px collapsed) */}
      <nav
        aria-label="主工作区导航"
        className={`workspace-nav flex shrink-0 flex-col py-3 text-[var(--text-on-rail)] transition-[width] duration-200 select-none ${
          railCollapsed ? 'compact px-2' : 'w-48 px-3'
        }`}
      >
        {/* Brand Masthead + Collapse Button */}
        <div
          className={`mb-3 flex items-center ${
            railCollapsed ? 'flex-col gap-2' : 'justify-between px-1'
          }`}
        >
          <button
            type="button"
            onClick={() => setActiveTab('home')}
            title="墨溯 Mosu · 返回概览"
            aria-label="墨溯 Mosu 返回概览"
            className="flex items-center gap-2.5 rounded-xl text-left transition-opacity hover:opacity-90 cursor-pointer"
          >
            <img
              src="/mosu-128.png"
              alt="墨溯 Mosu"
              className="h-9 w-9 shrink-0 rounded-xl shadow-sm ring-1 ring-white/15"
            />
            {!railCollapsed && (
              <div className="min-w-0">
                <div className="flex items-center gap-1.5">
                  <span className="font-serif-cjk text-[15px] font-semibold tracking-wider text-[var(--text-on-rail)]">
                    墨溯
                  </span>
                  <span className="rounded bg-white/10 px-1 py-0.5 font-mono-code text-[9px] tracking-widest text-[var(--rail-accent)]">
                    MOSU
                  </span>
                </div>
                <div className="text-[10px] text-[var(--text-on-rail-muted)]">消息与档案</div>
              </div>
            )}
          </button>
          <button
            type="button"
            disabled={narrow}
            hidden={narrow}
            onClick={() => setRailCollapsed((v) => !v)}
            title={railCollapsed ? '展开侧栏' : '收起侧栏'}
            aria-label={railCollapsed ? '展开侧栏' : '收起侧栏'}
            className="flex h-7 w-7 items-center justify-center rounded-lg text-[var(--text-on-rail-muted)] transition-colors hover:bg-[var(--rail-hover)] hover:text-[var(--text-on-rail)] cursor-pointer"
          >
            {railCollapsed ? (
              <PanelLeftOpen className="h-4 w-4" />
            ) : (
              <PanelLeftClose className="h-4 w-4" />
            )}
          </button>
        </div>

        {/* Integrated Command Palette Trigger */}
        <button
          type="button"
          onClick={() => setCmdOpen(true)}
          title="快捷命令与工作区跳转 (Ctrl+K)"
          className={`mb-4 flex h-8 items-center rounded-lg border border-white/10 bg-white/6 text-xs text-[var(--text-on-rail-muted)] transition-colors hover:border-white/20 hover:bg-white/10 hover:text-[var(--text-on-rail)] cursor-pointer ${
            railCollapsed ? 'justify-center px-0' : 'justify-between px-2.5'
          }`}
        >
          <span className="flex items-center gap-2">
            <Command className="h-3.5 w-3.5 shrink-0 text-[var(--rail-accent)]" />
            {!railCollapsed && <span>快捷命令…</span>}
          </span>
          {!railCollapsed && (
            <kbd className="rounded bg-black/25 px-1.5 py-0.5 font-mono-code text-[10px] text-[var(--text-on-rail-muted)]">
              Ctrl K
            </kbd>
          )}
        </button>

        {/* Grouped Navigation Items */}
        <div className="workspace-links min-h-0 flex-1 space-y-4 overflow-y-auto">
          {navGroups.map((group) => (
            <div key={group.heading} className="space-y-1">
              {!railCollapsed && (
                <div className="px-2.5 pb-0.5 text-[10px] font-medium tracking-wider text-[var(--text-on-rail-muted)] opacity-65">
                  {group.heading}
                </div>
              )}
              {group.items.map((item) => {
                const active = activeTab === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    aria-current={active ? 'page' : undefined}
                    title={item.label}
                    aria-label={item.label}
                    data-workspace={item.id}
                    onClick={() => setActiveTab(item.id)}
                    className={`relative flex w-full items-center rounded-xl text-[13px] font-medium transition-colors duration-150 hover:bg-[var(--rail-hover)] cursor-pointer ${
                      railCollapsed
                        ? 'h-10 justify-center px-0'
                        : 'h-9 justify-between gap-2 px-2.5'
                    }`}
                    style={{
                      color: active ? 'var(--text-on-rail)' : 'var(--text-on-rail-muted)',
                    }}
                  >
                    {active && (
                      <motion.span
                        layoutId="mosu-rail-active"
                        transition={SPRING_SNAPPY}
                        className="absolute inset-0 rounded-xl bg-[var(--rail-selected)] ring-1 ring-white/12"
                      />
                    )}
                    {active && (
                      <motion.span
                        layoutId="mosu-rail-bar"
                        transition={SPRING_SNAPPY}
                        className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-[var(--rail-accent)]"
                      />
                    )}
                    <span className="workspace-caption relative z-10 flex items-center gap-2.5 truncate">
                      <span style={{ color: active ? 'var(--rail-accent)' : 'inherit' }}>
                        {item.icon}
                      </span>
                      <span className="truncate">
                        {railCollapsed
                          ? (
                              {
                                home: '概览',
                                chat: '聊天',
                                agent: '管家',
                                insights: '洞察',
                                companion: '分身',
                                outer: '外脑',
                                data: '数据',
                                settings: '设置',
                              } as const
                            )[item.id]
                          : item.label}
                      </span>
                    </span>
                    {!railCollapsed && item.badge !== undefined && (
                      <span
                        className={`relative z-10 rounded-full px-1.5 py-0.5 font-mono-code text-[10px] tabular-nums-strict ${
                          item.sealDot
                            ? 'bg-[var(--accent-seal)] text-white'
                            : 'bg-white/10 text-[var(--text-on-rail-muted)]'
                        }`}
                      >
                        {item.badge}
                      </span>
                    )}
                  </button>
                );
              })}
            </div>
          ))}
        </div>

        {/* Bottom Dock: Live WAL Sync + Read-Only Trust Seal */}
        <div className="mt-3 space-y-2 border-t border-white/10 pt-3">
          {liveSync && liveSync.state !== 'unconfigured' && (
            <button
              type="button"
              disabled={liveSync.state === 'syncing'}
              title={
                liveSync.last_error
                  ? `最近实时同步异常：${liveSync.last_error}（点击重试）`
                  : liveSync.last_sync_at_ms
                    ? `微信 WAL 增量监听（每 ${liveSync.interval_secs}s）· 上次同步 ${formatDateTime(liveSync.last_sync_at_ms)}（点击立即同步）`
                    : `微信 WAL 实时增量监听中（点击立即同步）`
              }
              onClick={async () => {
                try {
                  const next = await api.triggerLiveSyncNow();
                  setLiveSync(next);
                  showToast(
                    `增量同步完成：+${next.last_new_messages} 消息 · +${next.last_new_moments} 朋友圈${
                      next.last_archived_media > 0
                        ? ` · 固化 ${next.last_archived_media} 项媒体`
                        : ''
                    }`
                  );
                } catch (e) {
                  showToast(String(e));
                }
              }}
              className={`flex w-full items-center rounded-xl border border-white/10 bg-white/5 text-[11px] text-[var(--text-on-rail)] transition-colors hover:bg-white/10 cursor-pointer ${
                railCollapsed ? 'h-9 justify-center px-0' : 'justify-between gap-2 px-2.5 py-2'
              }`}
            >
              <span className="flex items-center gap-2 truncate">
                {liveSync.state === 'syncing' ? (
                  <RefreshCw className="h-3.5 w-3.5 shrink-0 animate-spin text-[var(--rail-accent)]" />
                ) : (
                  <span
                    className={`h-2 w-2 shrink-0 rounded-full ${
                      liveSync.state === 'watching'
                        ? 'bg-[var(--rail-accent)] animate-pulse'
                        : liveSync.state === 'error'
                          ? 'bg-[var(--accent-seal)]'
                          : 'bg-white/40'
                    }`}
                  />
                )}
                {!railCollapsed && (
                  <span className="truncate">
                    {liveSync.state === 'syncing'
                      ? '增量解密中…'
                      : liveSync.state === 'error'
                        ? '同步异常 · 重试'
                        : liveSync.state === 'paused'
                          ? '实时同步已暂停'
                          : 'WAL 实时监听中'}
                  </span>
                )}
              </span>
              {!railCollapsed && <RefreshCw className="h-3 w-3 shrink-0 opacity-60" />}
            </button>
          )}

          <div
            title="原始微信与 QQ NT 数据库严格只读，绝不写回或注入客户端"
            className={`flex items-center text-[10px] text-[var(--text-on-rail-muted)] opacity-80 ${
              railCollapsed ? 'justify-center py-1' : 'gap-2 px-2 py-1'
            }`}
          >
            <Shield className="h-3.5 w-3.5 shrink-0 text-[var(--rail-accent)]" />
            {!railCollapsed && <span className="truncate">本地档案 · 只读</span>}
          </div>
        </div>
      </nav>

      {/* Right Inset Floating Xuan-Paper Workspace Sheet */}
      <div className="workspace-sheet flex min-w-0 min-h-0 flex-1">
        <div className="mosu-floating-sheet flex min-w-0 flex-1 flex-col overflow-hidden ">
          {/* Minimal Unified Top Bar blended into the floating canvas */}
          <header
            className="workspace-header flex shrink-0 items-center justify-between gap-3 border-b px-5"
            style={{ backgroundColor: 'var(--surface-header)' }}
          >
            <div className="flex min-w-0 items-center gap-2.5">
              <h1 className="font-serif-cjk truncate text-lg font-semibold tracking-tight text-[var(--text-primary)]">
                {workspaceTitles[activeTab]}
              </h1>
              {returnToAgent && ['settings', 'chat', 'data'].includes(activeTab) ? (
                <button className="back-agent" onClick={() => setActiveTab('agent')}>
                  返回管家
                </button>
              ) : ui.archive_error ? (
                <PillBadge tone="err">索引异常</PillBadge>
              ) : ui.using_demo_fallback ? (
                <PillBadge tone="warn">演示数据</PillBadge>
              ) : null}
              {dueReminders > 0 && !ui.demo_mode && (
                <button
                  type="button"
                  onClick={() => handleNavigate('companion', 'reminders')}
                  className="mosu-seal-chip inline-flex h-6 items-center gap-1 rounded-full px-2.5 text-[11px] font-medium transition-opacity hover:opacity-85 cursor-pointer"
                >
                  <span className="h-1.5 w-1.5 rounded-full bg-[var(--accent-seal)]" />
                  <span>{dueReminders} 项提醒到期</span>
                </button>
              )}
            </div>

            <div className="flex items-center gap-1.5">
              <button
                type="button"
                aria-label="搜索聊天记录"
                onClick={() => {
                  setSearchInitSession(null);
                  setSearchOpen(true);
                }}
                className="workspace-search inline-flex h-8 items-center gap-2 rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] px-3 text-xs text-[var(--text-secondary)] transition-colors hover:border-[var(--accent-primary)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                <Search className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                <span className="hidden sm:inline">搜索聊天记录</span>
                <kbd className="rounded-full bg-[var(--bg-card-elevated)] px-1.5 py-0.5 font-mono-code text-[10px] text-[var(--text-muted)]">
                  Ctrl F
                </kbd>
              </button>

              <Button
                variant="ghost"
                size="sm"
                className="w-8 rounded-full px-0"
                aria-label="一键遮挡全部窗口"
                title="一键遮挡全部窗口 (Ctrl+L)"
                onClick={() => void api.togglePrivacyLock(true)}
              >
                <Lock className="h-3.5 w-3.5" />
              </Button>

              <Button
                variant="ghost"
                size="sm"
                className="w-8 rounded-full px-0"
                aria-label="切换明暗主题"
                title="切换明暗主题"
                onClick={() => void api.setThemeMode(ui.theme === 'dark' ? 'light' : 'dark')}
              >
                {ui.theme === 'dark' ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
              </Button>

              <button
                type="button"
                onClick={() => void api.setDemoMode(!ui.demo_mode)}
                className={`inline-flex h-8 items-center gap-1.5 rounded-full px-3 text-xs font-medium transition-colors cursor-pointer ${
                  ui.demo_mode
                    ? 'bg-[var(--accent-action)] text-white hover:bg-[var(--accent-action-hover)]'
                    : 'border border-[var(--divider)] bg-[var(--bg-card)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
                }`}
              >
                <span
                  className={`h-1.5 w-1.5 rounded-full ${
                    ui.demo_mode ? 'bg-white' : 'bg-[var(--text-muted)]'
                  }`}
                />
                {ui.demo_mode ? '脱敏开启' : '原样显示'}
              </button>
            </div>
          </header>

          {/* Active Workspace Surface */}
          <ModelRoutes llm={config.llm} hidden={ui.demo_mode}>
            <main className="relative min-h-0 flex-1 overflow-hidden">
              {activeTab === 'home' && (
                <HomeView
                  snapshot={boot.snapshot}
                  ui={ui}
                  mindloopOnline={mindloop.status.online}
                  onNavigate={handleNavigate}
                  onOpenOuter={(sub) => {
                    if (sub) setOuterSub(sub);
                    setActiveTab('outer');
                  }}
                  onOpenSearch={() => {
                    setSearchInitSession(null);
                    setSearchOpen(true);
                  }}
                  onOpenSession={(src, sid) => {
                    setActiveTab('chat');
                    setChatJump({ source: src, sessionId: sid, nonce: Date.now() });
                  }}
                  onJumpToMessage={handleJumpToMessage}
                  onClipMessage={handleClipMessage}
                  onToggleDemo={() => void api.setDemoMode(!ui.demo_mode)}
                />
              )}

              {activeTab === 'chat' && (
                <ChatView
                  drafts={chatDrafts}
                  onDraftsChange={setChatDrafts}
                  sessions={boot.snapshot.sessions}
                  demoMode={ui.demo_mode}
                  usingDemoFallback={ui.using_demo_fallback}
                  jumpTarget={chatJump}
                  defaultExportDir={defaultExportDir}
                  onOpenSearchInSession={(src, sid) => {
                    setSearchInitSession({ source: src, id: sid });
                    setSearchOpen(true);
                  }}
                  onAskAgentAboutSession={handleAskAgentAboutSession}
                  onClipMessage={handleClipMessage}
                  onAbsorbMessage={mindloop.status.online ? handleAbsorbMessage : undefined}
                  onOpenLightbox={(url, title, meta) => setLightbox({ url, title, meta })}
                  onDetachChat={(src, sid, mid) =>
                    void api.openDetachedWindow({
                      kind: 'chat',
                      source: src,
                      session_id: sid,
                      message_id: mid,
                    })
                  }
                  onToast={showToast}
                />
              )}

              {(activeTab === 'agent' || visitedAgent) && (
                <div className="h-full" hidden={activeTab !== 'agent'}>
                  <AgentView
                    visible={activeTab === 'agent'}
                    sample={ui.using_demo_fallback}
                    onOpenData={() => {
                      setReturnToAgent(true);
                      setDataSub('sync');
                      setActiveTab('data');
                    }}
                    sessions={boot.snapshot.sessions}
                    demoMode={ui.demo_mode}
                    defaultExportDir={defaultExportDir}
                    seedRequest={agentSeed}
                    config={config}
                    onConfigUpdated={(cfg, nextUi) => {
                      setConfig(cfg);
                      if (nextUi) setUi(nextUi);
                    }}
                    onOpenModelSettings={() => {
                      setReturnToAgent(true);
                      openModelSettings();
                    }}
                    onJumpToMessage={(...args) => {
                      setReturnToAgent(true);
                      handleJumpToMessage(...args);
                    }}
                    onAppendToDiary={async (text, date) => {
                      try {
                        const next = await api.appendDiaryNote(date, text);
                        setNotebook(next);
                        showToast(`已追加到 ${date} 日记`);
                      } catch (e) {
                        showToast(String(e));
                      }
                    }}
                    onDetachAgent={(cid) =>
                      void api.openDetachedWindow({
                        kind: 'agent',
                        conversation_id: cid,
                      })
                    }
                    onToast={showToast}
                  />
                </div>
              )}

              {activeTab === 'insights' && (
                <Suspense
                  fallback={
                    <div role="status" className="p-6">
                      正在载入分析工具…
                    </div>
                  }
                >
                  <InsightsView
                    initialSubTab={insightsSub}
                    diaryWorkspace={diaryWorkspace}
                    onSubTab={setInsightsSub}
                    initialReport={boot.snapshot.report}
                    initialMoments={boot.snapshot.moments}
                    sessions={boot.snapshot.sessions}
                    notebook={notebook}
                    theme={ui.theme}
                    demoMode={ui.demo_mode}
                    onNotebookUpdated={setNotebook}
                    onJumpToMessage={handleJumpToMessage}
                    onOpenLightbox={(url, title, meta) =>
                      setLightbox({ url, title: title ?? 'PPT 预览', meta: meta ?? '' })
                    }
                    onAbsorbToMindLoop={mindloop.status.online ? setAbsorbDraft : undefined}
                    onAskAgentForDay={(date) => {
                      setActiveTab('agent');
                      setAgentSeed({
                        title: `${date} 当日回顾`,
                        scope: {
                          start_at_ms: parseDateStartMs(date),
                          end_at_ms: parseDateEndMs(date),
                        },
                        draft: `请梳理 ${date} 这一天的重要聊天线索与待办事项，按主题归类并附原文依据。`,
                        nonce: Date.now(),
                      });
                    }}
                    onToast={showToast}
                  />
                </Suspense>
              )}

              {activeTab === 'companion' && (
                <CompanionView
                  initialSubTab={companionSub}
                  sessions={boot.snapshot.sessions}
                  notebook={notebook}
                  demoMode={ui.demo_mode}
                  onNotebookUpdated={setNotebook}
                  onOpenReminderWindow={() =>
                    void api.openDetachedWindow({ kind: 'reminder', title: '桌面小憩 · 提醒' })
                  }
                  onToast={showToast}
                />
              )}

              {activeTab === 'outer' && mindloop.status.online && (
                <Suspense
                  fallback={
                    <div role="status" className="p-6 text-sm text-[var(--text-muted)]">
                      正在载入外脑工作区…
                    </div>
                  }
                >
                  <MindLoopView
                    status={mindloop.status}
                    subTab={outerSub}
                    onSubTabChange={setOuterSub}
                    onRecheck={() => void mindloop.refresh()}
                    checking={mindloop.checking}
                    theme={ui.theme}
                    onOpenLightbox={(url, title, meta) =>
                      setLightbox({ url, title: title ?? 'PPT 预览', meta: meta ?? '' })
                    }
                    onToast={showToast}
                  />
                </Suspense>
              )}

              {activeTab === 'data' && (
                <DataView
                  initialSubTab={dataSub}
                  freshness={boot.snapshot.freshness}
                  sessions={boot.snapshot.sessions}
                  config={config}
                  notebook={notebook}
                  demoMode={ui.demo_mode}
                  defaultExportDir={defaultExportDir}
                  onReloadSnapshot={async () => {
                    const refreshed = await api.reloadSnapshot();
                    setBoot(refreshed);
                    setUi(refreshed.ui);
                    setNotebook(refreshed.notebook);
                    setConfig(refreshed.config);
                  }}
                  onConfigUpdated={setConfig}
                  onNotebookUpdated={setNotebook}
                  onJumpToMessage={handleJumpToMessage}
                  onUseTemplateInAgent={(name, body) => {
                    setActiveTab('agent');
                    setAgentSeed({ title: name, draft: body, nonce: Date.now() });
                  }}
                  onToast={showToast}
                />
              )}

              <div hidden={activeTab !== 'settings'} className="h-full">
                <SettingsView
                  visible={activeTab === 'settings' && !ui.privacy_locked}
                  showModels={showModels}
                  ui={ui}
                  config={config}
                  onConfigUpdated={(cfg, nextUi) => {
                    setConfig(cfg);
                    if (nextUi) setUi(nextUi);
                  }}
                  onThemeChange={(theme) => void api.setThemeMode(theme)}
                  onDemoChange={(enabled) => void api.setDemoMode(enabled)}
                  onToggleLock={() => void api.togglePrivacyLock(true)}
                  onToast={showToast}
                />
              </div>

              {notice}
            </main>
          </ModelRoutes>
        </div>
      </div>

      {/* Overlays */}
      <CommandPalette
        open={cmdOpen}
        onClose={() => setCmdOpen(false)}
        theme={ui.theme}
        demoMode={ui.demo_mode}
        mindloopOnline={mindloop.status.online}
        onNavigate={handleNavigate}
        onOpenSearch={() => {
          setSearchInitSession(null);
          setSearchOpen(true);
        }}
        onToggleTheme={() => void api.setThemeMode(ui.theme === 'dark' ? 'light' : 'dark')}
        onToggleDemo={() => void api.setDemoMode(!ui.demo_mode)}
        onToggleLock={() => void api.togglePrivacyLock(true)}
        onOpenWindow={(kind) => void api.openDetachedWindow({ kind })}
      />

      <SearchModal
        open={searchOpen}
        onClose={() => setSearchOpen(false)}
        sessions={boot.snapshot.sessions}
        demoMode={ui.demo_mode}
        initialSession={searchInitSession}
        onJumpToMessage={handleJumpToMessage}
      />

      <AbsorbDialog
        open={Boolean(absorbDraft)}
        sourceKey={absorbDraft?.sourceKey ?? ''}
        sourceKind={absorbDraft?.sourceKind ?? 'chat_excerpt'}
        initialTitle={absorbDraft?.title ?? ''}
        initialContent={absorbDraft?.content ?? ''}
        onClose={() => setAbsorbDraft(null)}
        onAbsorbed={() => setAbsorbDraft(null)}
        onToast={showToast}
      />

      <MediaLightbox
        url={lightbox?.url ?? null}
        title={lightbox?.title}
        meta={lightbox?.meta}
        onClose={() => setLightbox(null)}
        onDetach={() => {
          if (lightbox) {
            void api.openDetachedWindow({
              kind: 'media',
              title: lightbox.title,
              media_url: lightbox.url,
              media_meta: lightbox.meta,
            });
            setLightbox(null);
          }
        }}
      />
    </div>
  );
}

export default App;
