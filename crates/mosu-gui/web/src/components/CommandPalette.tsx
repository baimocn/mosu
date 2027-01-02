import { useEffect, useMemo, useState } from 'react';
import {
  BarChart3,
  BookOpen,
  Bot,
  Compass,
  Database,
  ExternalLink,
  FolderArchive,
  Home,
  Lock,
  MessageSquare,
  Moon,
  Search,
  Settings,
  ShieldAlert,
  Sparkles,
  Sun,
} from 'lucide-react';
import type { PrimaryWorkspace } from '@/types/mosu';

export interface CommandAction {
  id: string;
  label: string;
  hint: string;
  keywords: string;
  icon: React.ReactNode;
  run: () => void;
}

export function CommandPalette({
  open,
  onClose,
  theme,
  demoMode,
  mindloopOnline = false,
  onNavigate,
  onOpenSearch,
  onToggleTheme,
  onToggleDemo,
  onToggleLock,
  onOpenWindow,
}: {
  open: boolean;
  onClose: () => void;
  theme: 'light' | 'dark';
  demoMode: boolean;
  mindloopOnline?: boolean;
  onNavigate: (tab: PrimaryWorkspace, sub?: string) => void;
  onOpenSearch: () => void;
  onToggleTheme: () => void;
  onToggleDemo: () => void;
  onToggleLock: () => void;
  onOpenWindow: (kind: 'chat' | 'agent' | 'reminder') => void;
}) {
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);

  const actions = useMemo<CommandAction[]>(
    () => [
      {
        id: 'home',
        label: '总览首页',
        hint: '回忆、索引新鲜度与最近会话',
        keywords: 'home 首页 总览 回忆 新鲜度',
        icon: <Home className="h-4 w-4" />,
        run: () => onNavigate('home'),
      },
      {
        id: 'chat',
        label: '聊天与检索',
        hint: '微信与 QQ NT 双源会话浏览、回复建议与媒体',
        keywords: 'chat browse 聊天 会话 消息',
        icon: <MessageSquare className="h-4 w-4" />,
        run: () => onNavigate('chat'),
      },
      {
        id: 'search',
        label: '全库检索 (Ctrl+F)',
        hint: '跨平台 FTS5 毫秒全文检索并定位原消息',
        keywords: 'search 检索 搜索 查找 原文',
        icon: <Search className="h-4 w-4" />,
        run: () => onOpenSearch(),
      },
      {
        id: 'agent',
        label: 'IM 管家',
        hint: '多轮追问、任务步骤、证据原文与附件清单',
        keywords: 'agent 管家 ai 追问 证据',
        icon: <Sparkles className="h-4 w-4" />,
        run: () => onNavigate('agent'),
      },
      {
        id: 'insights-analytics',
        label: '记忆与洞察 · 数据分析与年度回顾',
        hint: 'ECharts 交互图表、时段分布、高频词与 HTML 年报',
        keywords: 'analytics 分析 统计 年度报告 图表',
        icon: <BarChart3 className="h-4 w-4" />,
        run: () => onNavigate('insights', 'analytics'),
      },
      {
        id: 'insights-moments',
        label: '记忆与洞察 · 朋友圈档案',
        hint: '浏览互动点赞评论并导出 Markdown',
        keywords: 'moments 朋友圈 动态',
        icon: <BookOpen className="h-4 w-4" />,
        run: () => onNavigate('insights', 'moments'),
      },
      {
        id: 'insights-diary',
        label: '记忆与洞察 · 日记与摘录',
        hint: '按日回顾聊天、保存摘录、导出 SVG 海报',
        keywords: 'diary 日记 摘录 笔记 svg',
        icon: <BookOpen className="h-4 w-4" />,
        run: () => onNavigate('insights', 'diary'),
      },
      {
        id: 'companion-bot',
        label: '分身与提醒 · 风格画像与沙盒',
        hint: '生成个人风格画像并多轮模拟对话检查',
        keywords: 'bot 分身 沙盒 画像 克隆',
        icon: <Bot className="h-4 w-4" />,
        run: () => onNavigate('companion', 'sandbox'),
      },
      {
        id: 'companion-channel',
        label: '分身与提醒 · 个人微信与消息通道',
        hint: '查看个人微信独立通道状态与暂停控制',
        keywords: 'channel 通道 微信 自动回复',
        icon: <Bot className="h-4 w-4" />,
        run: () => onNavigate('companion', 'channels'),
      },
      {
        id: 'companion-reminders',
        label: '分身与提醒 · 桌面小憩与提醒',
        hint: '管理一次/每天/每年本地提醒与置顶提醒窗',
        keywords: 'reminder 提醒 桌宠 小猫',
        icon: <Bot className="h-4 w-4" />,
        run: () => onNavigate('companion', 'reminders'),
      },
      ...(mindloopOnline
        ? [
            {
              id: 'outer-today',
              label: '外脑中枢 · 今日中枢',
              hint: '最新一屏简报、待办、研究缺口与随时碎碎念',
              keywords: 'outer mindloop today 外脑 今日 简报 待办',
              icon: <Compass className="h-4 w-4" />,
              run: () => onNavigate('outer', 'today'),
            },
            {
              id: 'outer-gigs',
              label: '外脑中枢 · 闲鱼与 QQ 接单台',
              hint: '三总闸开关、买家多轮会话、底价锁与对外规则',
              keywords: 'gigs xianyu qq 接单 闲鱼 收入',
              icon: <Compass className="h-4 w-4" />,
              run: () => onNavigate('outer', 'gigs'),
            },
            {
              id: 'outer-mail',
              label: '外脑中枢 · QQ 邮箱与 PPT 工坊',
              hint: '重要邮件阅读、一键保洁与可编辑 PPT 预览',
              keywords: 'mail ppt 邮箱 邮件 幻灯片',
              icon: <Compass className="h-4 w-4" />,
              run: () => onNavigate('outer', 'mail'),
            },
            {
              id: 'outer-mind',
              label: '外脑中枢 · 第二个我 (Mind Core)',
              hint: '生命年轮、实体隔离、行为节律图与墨溯吸收箱',
              keywords: 'mind core 第二个我 年轮 认知 吸收',
              icon: <Compass className="h-4 w-4" />,
              run: () => onNavigate('outer', 'mind'),
            },
          ]
        : []),
      {
        id: 'data-sync',
        label: '数据与附件 · 双源同步与索引新鲜度',
        hint: '微信 / QQ NT 接入、增量同步、新鲜度体检与全量重建',
        keywords: 'data sync 数据 同步 新鲜度 重建',
        icon: <Database className="h-4 w-4" />,
        run: () => onNavigate('data', 'sync'),
      },
      {
        id: 'data-attachments',
        label: '数据与附件 · 按会话附件整理中心',
        hint: '核对本地文件、同名消歧、预览并安全复制到目录',
        keywords: 'attachments 附件 课件 文件 整理 复制',
        icon: <FolderArchive className="h-4 w-4" />,
        run: () => onNavigate('data', 'attachments'),
      },
      {
        id: 'data-export',
        label: '数据与附件 · 聊天导出与只读 SQL',
        hint: '按会话/日期增量导出 HTML/JSON/CSV/TXT 与 SQL 沙盒',
        keywords: 'export sql 导出 沙盒',
        icon: <Database className="h-4 w-4" />,
        run: () => onNavigate('data', 'export'),
      },
      {
        id: 'data-mcp',
        label: '数据与附件 · MCP 配置与提示词模板',
        hint: '只读 MCP stdio 配置与可编辑 Markdown 模板库',
        keywords: 'mcp skills 模板 提示词',
        icon: <Database className="h-4 w-4" />,
        run: () => onNavigate('data', 'mcp'),
      },
      {
        id: 'settings',
        label: '系统设置',
        hint: '模型接入、任务分配、外观托盘与隐私',
        keywords: 'settings 设置 模型 主题 托盘',
        icon: <Settings className="h-4 w-4" />,
        run: () => onNavigate('settings'),
      },
      {
        id: 'win-chat',
        label: '拆分独立聊天窗',
        hint: '在独立桌面窗口浏览双源聊天',
        keywords: 'window chat 独立窗口 聊天窗',
        icon: <ExternalLink className="h-4 w-4" />,
        run: () => onOpenWindow('chat'),
      },
      {
        id: 'win-agent',
        label: '拆分独立 IM 管家窗',
        hint: '在独立桌面窗口连续追问与核对证据',
        keywords: 'window agent 独立窗口 管家窗',
        icon: <ExternalLink className="h-4 w-4" />,
        run: () => onOpenWindow('agent'),
      },
      {
        id: 'win-reminder',
        label: '打开置顶小憩提醒窗',
        hint: '可常驻桌面顶层的提醒浮窗',
        keywords: 'window reminder 提醒窗 置顶',
        icon: <ExternalLink className="h-4 w-4" />,
        run: () => onOpenWindow('reminder'),
      },
      {
        id: 'theme',
        label: theme === 'dark' ? '切换为浅色纸面主题' : '切换为深色墨绿主题',
        hint: '全窗口同步切换外观',
        keywords: 'theme dark light 主题 深色 浅色',
        icon: theme === 'dark' ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />,
        run: onToggleTheme,
      },
      {
        id: 'demo',
        label: demoMode ? '关闭演示脱敏显示' : '开启演示脱敏显示',
        hint: '共享屏幕前隐藏姓名、正文、路径与媒体',
        keywords: 'demo mask 脱敏 隐私 演示',
        icon: <ShieldAlert className="h-4 w-4" />,
        run: onToggleDemo,
      },
      {
        id: 'lock',
        label: '一键隐私遮挡全部窗口 (Ctrl+L)',
        hint: '立即遮罩所有已打开的 Mosu 窗口',
        keywords: 'lock 遮挡 锁屏 隐私',
        icon: <Lock className="h-4 w-4" />,
        run: onToggleLock,
      },
    ],
    [theme, demoMode, mindloopOnline, onNavigate, onOpenSearch, onToggleTheme, onToggleDemo, onToggleLock, onOpenWindow]
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return actions;
    return actions.filter(
      (a) =>
        a.label.toLowerCase().includes(q) ||
        a.hint.toLowerCase().includes(q) ||
        a.keywords.toLowerCase().includes(q)
    );
  }, [actions, query]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query, open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        setActiveIndex((i) => Math.min(i + 1, Math.max(0, filtered.length - 1)));
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        setActiveIndex((i) => Math.max(i - 1, 0));
      } else if (e.key === 'Enter' && filtered[activeIndex]) {
        e.preventDefault();
        filtered[activeIndex].run();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, filtered, activeIndex, onClose]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/40 pt-[12vh] px-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-lg overflow-hidden rounded-xl border border-[var(--divider)] bg-[var(--bg-card)]"
        style={{ boxShadow: 'var(--shadow-popover)' }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2.5 border-b border-[var(--divider)] px-4 py-3">
          <Search className="h-4 w-4 text-[var(--accent-primary)]" />
          <input
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="跳转到工作区、子页面或执行命令…"
            className="w-full bg-transparent text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
          />
          <kbd className="rounded border border-[var(--divider)] bg-[var(--bg-card-elevated)] px-1.5 py-0.5 text-[10px] text-[var(--text-muted)]">
            ESC
          </kbd>
        </div>
        <div className="max-h-[55vh] overflow-y-auto p-1.5">
          {filtered.map((item, idx) => (
            <button
              key={item.id}
              type="button"
              onMouseEnter={() => setActiveIndex(idx)}
              onClick={() => {
                item.run();
                onClose();
              }}
              className={`flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left transition-colors cursor-pointer ${
                idx === activeIndex
                  ? 'bg-[var(--surface-selected)] text-[var(--text-primary)]'
                  : 'text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
              }`}
            >
              <span className="text-[var(--accent-primary)]">{item.icon}</span>
              <div className="min-w-0 flex-1">
                <div className="text-[13px] font-medium text-[var(--text-primary)]">
                  {item.label}
                </div>
                <div className="truncate text-[11px] text-[var(--text-muted)]">{item.hint}</div>
              </div>
            </button>
          ))}
          {filtered.length === 0 && (
            <div className="py-8 text-center text-xs text-[var(--text-muted)]">
              没有匹配的命令或页面
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
