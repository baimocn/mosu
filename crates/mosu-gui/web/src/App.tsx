import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  BarChart3,
  Bot,
  Database,
  Home,
  Lock,
  MessageSquare,
  Moon,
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
  type BootstrapStageEvent,
  onBootstrapStage,
  onFreshnessChanged,
  onIndexReloaded,
  onLiveSyncStatus,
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
import { InsightsView } from '@/views/InsightsView';
import { CompanionView, ReminderPanel } from '@/views/CompanionView';
import { DataView } from '@/views/DataView';
import { SettingsView } from '@/views/SettingsView';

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
  const [config, setConfig] = useState<GuiConfig | null>(null);
  const [liveSync, setLiveSync] = useState<LiveSyncStatus | null>(null);
  const [bootStage, setBootStage] = useState<BootstrapStageEvent>({
    stage: 'opening',
    label: '正在唤醒墨溯工作台…',
    progress: 14,
  });
  const [splashVisible, setSplashVisible] = useState(!initialWindow.windowKind);
  const [splashExiting, setSplashExiting] = useState(false);

  // Navigation state (remember last active workspace tab across restarts)
  const [activeTab, setActiveTab] = useState<PrimaryWorkspace>(() => {
    try {
      const saved = window.localStorage.getItem('mosu.activeTab.v1') as PrimaryWorkspace | null;
      if (
        saved &&
        ['home', 'chat', 'agent', 'insights', 'companion', 'data', 'settings'].includes(saved)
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
  const [exportSession, setExportSession] = useState<{
    source: SourceKind;
    id: string;
    title: string;
  } | null>(null);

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
    initialWindow.conversationId
      ? { conversationId: initialWindow.conversationId, nonce: 1 }
      : null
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

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 4200);
    return () => clearTimeout(t);
  }, [toast]);

  const loadBootstrap = useCallback(async () => {
    try {
      const payload = await api.bootstrap();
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
      // Guarantee a graceful minimum cadence (~520ms) so fast warm startups crossfade smoothly
      const elapsed = performance.now() - startedAt;
      const holdMs = Math.max(140, 520 - elapsed);
      window.setTimeout(() => {
        if (cancelled) return;
        setSplashExiting(true);
        window.setTimeout(() => {
          if (!cancelled) setSplashVisible(false);
        }, 430);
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
          setBoot((prev) =>
            prev ? { ...prev, snapshot: { ...prev.snapshot, freshness } } : prev
          );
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
      const draftText = seedMsg
        ? `围绕这条消息「${seedMsg.content.slice(0, 60)}」，结合前后文帮我整理来龙去脉并附原文。`
        : '整理这个会话最近讨论的事项，列出尚未解决的问题并附原文。';
      setActiveTab('agent');
      setAgentSeed({
        title: session.title,
        scope: { source: session.source, session_id: session.id },
        draft: draftText,
        previewMessages,
        nonce: Date.now(),
      });
    },
    []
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

  const defaultExportDir = `${ui.mosu_home}/exports`;

  // Detached Window Modes (4 core detached windows)
  if (initialWindow.windowKind === 'reminder') {
    return (
      <div className="h-screen w-screen overflow-hidden bg-[var(--bg-canvas)]">
        {ui.privacy_locked && (
          <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />
        )}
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
        {ui.privacy_locked && (
          <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />
        )}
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
        {ui.privacy_locked && (
          <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />
        )}
        <ChatView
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
          onAskAgentAboutSession={(sess) => {
            void api.openDetachedWindow({ kind: 'agent', title: `管家 · ${sess.title}` });
          }}
          onClipMessage={handleClipMessage}
          onOpenLightbox={(url, title, meta) => setLightbox({ url, title, meta })}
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
        {ui.privacy_locked && (
          <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />
        )}
        <AgentView
          detached
          sessions={boot.snapshot.sessions}
          demoMode={ui.demo_mode}
          defaultExportDir={defaultExportDir}
          seedRequest={agentSeed}
          onJumpToMessage={handleJumpToMessage}
          onToast={showToast}
        />
      </div>
    );
  }

  // Main Workbench Shell: 64px Deep Pine Green Rail + 52px Header + 6 Workspaces
  const nowSecs = Math.floor(Date.now() / 1000);
  const dueReminders = notebook.book.reminders.filter((r) => r.when <= nowSecs).length;

  const railItems: { id: PrimaryWorkspace; label: string; icon: React.ReactNode }[] = [
    { id: 'home', label: '总览', icon: <Home className="h-[18px] w-[18px]" /> },
    { id: 'chat', label: '聊天', icon: <MessageSquare className="h-[18px] w-[18px]" /> },
    { id: 'agent', label: '管家', icon: <Sparkles className="h-[18px] w-[18px]" /> },
    { id: 'insights', label: '洞察', icon: <BarChart3 className="h-[18px] w-[18px]" /> },
    { id: 'companion', label: '分身', icon: <Bot className="h-[18px] w-[18px]" /> },
    { id: 'data', label: '数据', icon: <Database className="h-[18px] w-[18px]" /> },
  ];

  const workspaceTitles: Record<PrimaryWorkspace, string> = {
    home: '总览首页',
    chat: '聊天与检索',
    agent: 'IM 管家',
    insights: '记忆与洞察',
    companion: '分身与提醒',
    data: '数据与附件',
    settings: '系统设置',
  };

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {splashVisible && <LaunchSplash stage={bootStage} exiting={splashExiting} />}
      {ui.privacy_locked && <PrivacyOverlay onUnlock={() => void api.togglePrivacyLock(false)} />}

      {/* Left 64px Deep Pine Green Navigation Rail */}
      <nav className="flex w-16 shrink-0 flex-col items-center bg-[var(--bg-rail)] py-3 text-[var(--text-on-rail)] select-none">
        <button
          type="button"
          onClick={() => setActiveTab('home')}
          title="墨溯 Mosu"
          className="mb-4 flex h-10 w-10 items-center justify-center rounded-xl transition-transform hover:scale-105 cursor-pointer"
        >
          <img src="/mosu-128.png" alt="Mosu" className="h-9 w-9 rounded-lg shadow-sm" />
        </button>

        <div className="flex flex-1 flex-col items-center gap-1.5 w-full px-1.5">
          {railItems.map((item) => {
            const active = activeTab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setActiveTab(item.id)}
                className="flex h-12 w-full flex-col items-center justify-center gap-0.5 rounded-xl text-[11px] transition-colors cursor-pointer"
                style={{
                  backgroundColor: active ? 'var(--rail-selected)' : 'transparent',
                  color: active ? 'var(--text-on-rail)' : 'var(--text-on-rail-muted)',
                }}
              >
                <span style={{ color: active ? 'var(--rail-accent)' : 'inherit' }}>
                  {item.icon}
                </span>
                <span>{item.label}</span>
              </button>
            );
          })}
        </div>

        <div className="flex w-full flex-col items-center gap-2 px-1.5 pt-2">
          <button
            type="button"
            onClick={() => setActiveTab('settings')}
            className="flex h-11 w-full flex-col items-center justify-center gap-0.5 rounded-xl text-[11px] transition-colors cursor-pointer"
            style={{
              backgroundColor: activeTab === 'settings' ? 'var(--rail-selected)' : 'transparent',
              color:
                activeTab === 'settings' ? 'var(--text-on-rail)' : 'var(--text-on-rail-muted)',
            }}
          >
            <Settings
              className="h-[18px] w-[18px]"
              style={{ color: activeTab === 'settings' ? 'var(--rail-accent)' : 'inherit' }}
            />
            <span>设置</span>
          </button>
          <div
            title="原始微信与 QQ NT 数据库严格只读"
            className="flex flex-col items-center gap-0.5 pt-1 text-[10px] text-[var(--text-on-rail-muted)] opacity-80"
          >
            <Shield className="h-3.5 w-3.5" />
            <span>只读</span>
          </div>
        </div>
      </nav>

      {/* Main Content Shell */}
      <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        {/* Top 52px Global Header */}
        <header className="flex h-[52px] shrink-0 items-center justify-between gap-3 border-b border-[var(--divider)] bg-[var(--bg-card)] px-5">
          <div className="flex min-w-0 items-center gap-2.5">
            <h1 className="font-serif-cjk text-lg font-semibold text-[var(--text-primary)]">
              {workspaceTitles[activeTab]}
            </h1>
            {ui.archive_error ? (
              <PillBadge tone="err">索引读取异常</PillBadge>
            ) : ui.using_demo_fallback ? (
              <PillBadge tone="warn">演示数据</PillBadge>
            ) : (
              <PillBadge tone="ok">本地索引</PillBadge>
            )}
            {liveSync && liveSync.state !== 'unconfigured' && (
              <button
                type="button"
                disabled={liveSync.state === 'syncing'}
                title={
                  liveSync.last_error
                    ? `最近实时同步异常：${liveSync.last_error}（点击重试）`
                    : liveSync.last_sync_at_ms
                      ? `微信 WAL 实时增量同步（每 ${liveSync.interval_secs}s 检查）· 上次更新 ${formatDateTime(liveSync.last_sync_at_ms)}（+${liveSync.last_new_messages} 消息 / +${liveSync.last_new_moments} 朋友圈，点击立即同步）`
                      : `微信 WAL 实时增量监听中（每 ${liveSync.interval_secs}s 检查变化，点击立即同步）`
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
                className={`hidden sm:inline-flex h-6 items-center gap-1.5 rounded-full border px-2.5 text-[11px] font-medium transition-colors cursor-pointer ${
                  liveSync.state === 'syncing'
                    ? 'border-[var(--accent-primary)]/40 bg-[var(--surface-selected)] text-[var(--accent-primary)]'
                    : liveSync.state === 'error'
                      ? 'border-[var(--status-err)]/40 bg-[var(--status-err)]/10 text-[var(--status-err)]'
                      : liveSync.state === 'paused'
                        ? 'border-[var(--divider)] bg-[var(--bg-card-elevated)] text-[var(--text-muted)]'
                        : 'border-[var(--status-ok)]/30 bg-[var(--status-ok)]/10 text-[var(--status-ok)] hover:bg-[var(--status-ok)]/15'
                }`}
              >
                {liveSync.state === 'syncing' ? (
                  <RefreshCw className="h-3 w-3 animate-spin" />
                ) : (
                  <span
                    className={`h-1.5 w-1.5 rounded-full ${
                      liveSync.state === 'watching'
                        ? 'bg-[var(--status-ok)] animate-pulse'
                        : liveSync.state === 'error'
                          ? 'bg-[var(--status-err)]'
                          : 'bg-[var(--text-muted)]'
                    }`}
                  />
                )}
                <span>
                  {liveSync.state === 'syncing'
                    ? '实时解密同步中…'
                    : liveSync.state === 'error'
                      ? '同步异常 · 重试'
                      : liveSync.state === 'paused'
                        ? '实时同步已暂停'
                        : 'WAL 实时监听'}
                </span>
              </button>
            )}
            {dueReminders > 0 && !ui.demo_mode && (
              <Button
                variant="primary"
                size="xs"
                onClick={() => handleNavigate('companion', 'reminders')}
              >
                {dueReminders} 项提醒到期
              </Button>
            )}
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => {
                setSearchInitSession(null);
                setSearchOpen(true);
              }}
              className="inline-flex h-8 items-center gap-2 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs text-[var(--text-secondary)] hover:border-[var(--accent-primary)] cursor-pointer"
            >
              <Search className="h-3.5 w-3.5 text-[var(--text-muted)]" />
              <span className="hidden sm:inline">全文检索</span>
              <kbd className="rounded bg-[var(--bg-card-elevated)] px-1.5 py-0.5 font-mono-code text-[10px] text-[var(--text-muted)]">
                Ctrl F
              </kbd>
            </button>

            <button
              type="button"
              onClick={() => setCmdOpen(true)}
              className="inline-flex h-8 items-center gap-2 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs text-[var(--text-secondary)] hover:border-[var(--accent-primary)] cursor-pointer"
            >
              <span className="hidden md:inline">切换工作区</span>
              <kbd className="rounded bg-[var(--bg-card-elevated)] px-1.5 py-0.5 font-mono-code text-[10px] text-[var(--text-muted)]">
                Ctrl K
              </kbd>
            </button>

            <Button
              variant="ghost"
              size="xs"
              title="一键遮挡全部窗口 (Ctrl+L)"
              onClick={() => void api.togglePrivacyLock(true)}
            >
              <Lock className="h-3.5 w-3.5" />
            </Button>

            <Button
              variant="ghost"
              size="xs"
              title="切换明暗主题"
              onClick={() => void api.setThemeMode(ui.theme === 'dark' ? 'light' : 'dark')}
            >
              {ui.theme === 'dark' ? (
                <Sun className="h-4 w-4" />
              ) : (
                <Moon className="h-4 w-4" />
              )}
            </Button>

            <button
              type="button"
              onClick={() => void api.setDemoMode(!ui.demo_mode)}
              className={`inline-flex h-8 items-center gap-1.5 rounded-full px-3 text-xs font-medium transition-colors cursor-pointer ${
                ui.demo_mode
                  ? 'bg-[var(--accent-action)] text-white'
                  : 'border border-[var(--divider)] bg-[var(--bg-card)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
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
        <main className="relative min-h-0 flex-1 overflow-hidden">
          {activeTab === 'home' && (
            <HomeView
              snapshot={boot.snapshot}
              ui={ui}
              onNavigate={handleNavigate}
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
              onOpenLightbox={(url, title, meta) => setLightbox({ url, title, meta })}
              onDetachChat={(src, sid, mid) =>
                void api.openDetachedWindow({
                  kind: 'chat',
                  source: src,
                  session_id: sid,
                  message_id: mid,
                })
              }
              onExportSession={(src, sid, title) => {
                setExportSession({ source: src, id: sid, title });
                setDataSub('export');
                setActiveTab('data');
              }}
              onToast={showToast}
            />
          )}

          {activeTab === 'agent' && (
            <AgentView
              sessions={boot.snapshot.sessions}
              demoMode={ui.demo_mode}
              defaultExportDir={defaultExportDir}
              seedRequest={agentSeed}
              onJumpToMessage={handleJumpToMessage}
              onAppendToDiary={async (text) => {
                const today = new Date().toISOString().slice(0, 10);
                const prev = notebook.book.notes[today] || '';
                const next = await api.saveDiaryNote(
                  today,
                  prev.trim() ? `${prev}\n\n${text}` : text
                );
                setNotebook(next);
                showToast(`已追加到 ${today} 日记`);
              }}
              onDetachAgent={(cid) =>
                void api.openDetachedWindow({
                  kind: 'agent',
                  conversation_id: cid,
                })
              }
              onToast={showToast}
            />
          )}

          {activeTab === 'insights' && (
            <InsightsView
              initialSubTab={insightsSub}
              initialReport={boot.snapshot.report}
              initialMoments={boot.snapshot.moments}
              sessions={boot.snapshot.sessions}
              notebook={notebook}
              theme={ui.theme}
              demoMode={ui.demo_mode}
              onNotebookUpdated={setNotebook}
              onJumpToMessage={handleJumpToMessage}
              onOpenLightbox={(url, title, meta) => setLightbox({ url, title, meta })}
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

          {activeTab === 'data' && (
            <DataView
              initialSubTab={dataSub}
              initialExportSession={exportSession}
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

          {activeTab === 'settings' && (
            <SettingsView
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
          )}

          {/* Global Toast */}
          {toast && (
            <div
              className="fixed bottom-5 right-5 z-40 flex max-w-md items-center gap-2.5 rounded-xl border border-[var(--divider)] bg-[var(--bg-hero)] px-4 py-2.5 text-xs text-[var(--text-on-hero)]"
              style={{ boxShadow: 'var(--shadow-popover)' }}
            >
              <span className="flex-1 break-words">{toast}</span>
              <button
                type="button"
                onClick={() => setToast(null)}
                className="opacity-70 hover:opacity-100 cursor-pointer"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          )}
        </main>
      </div>

      {/* Overlays */}
      <CommandPalette
        open={cmdOpen}
        onClose={() => setCmdOpen(false)}
        theme={ui.theme}
        demoMode={ui.demo_mode}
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
