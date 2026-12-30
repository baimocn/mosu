# Mosu 设计契约（DESIGN.md · 宣纸松烟 v2）

本文件是 **墨溯 Mosu** 桌面工作台的单一设计真相源（Single Source of Truth），所有前端样式、组件、动效与视觉验收必须以此为准。实现中的样式变量集中定义于 [`crates/mosu-gui/web/src/styles/design-tokens.css`](crates/mosu-gui/web/src/styles/design-tokens.css)，严禁在业务组件中散落硬编码色值或脱离刻度的魔法数字。

---

## 1. Design System 与设计体系（S3 · Workspace 效率工作台）

- **产品定位**：本地优先的个人记忆仪器与 IM 档案工作台（微信 + QQ NT + 朋友圈 + 只读 AI 管家）。
- **核心视觉方向**：**「宣纸松烟 · 东方现代档案风」** —— 与 V2「砚池飞鸿」应用图标同频共振：温润宣纸画布、深松烟装订轨、矿物松青主强调色、极克制的朱砂印章点缀，配以编辑级中文衬线标题与高密度功能布局。
- **锁定官方设计体系组合（S3）**：
  - **主结构：Microsoft Fluent 2** —— 负责桌面外壳分层（Stroke-first 描边优先于重阴影）、控件高度梯度（`28px / 32px / 36px`）、键盘双环聚焦（`:focus-visible`）与 4px 基础对齐网格。
  - **辅助规范：Atlassian Design System** —— 负责全局 8px 空间节律（`--space-*`）、容器 `gap` 归属原则（父容器决定元素间距，子元素不自带外边距）、语义状态色阶与高密度数据表格规范。
- **严禁混搭与反 AI 模板味准则**：
  - 禁止无需求背景的紫蓝渐变、霓虹重发光、三列对称磨砂图标卡片堆砌、拿 Emoji 充当 UI 图标、无节制满屏入场动画，以及在每个标题上方堆砌装饰性药丸徽章。
  - 同一视觉分区内**最多 1 个主实心 CTA**（松青色），其余按钮使用描边次级按钮或幽灵按钮；删除/破坏性动作仅在对应上下文呈朱砂红。

### 应用图标（V2 · 砚池飞鸿）

- 主图标为 **「砚池飞鸿」**：深松烟砚池底色上浮现温润宣纸折翼飞鸿与松青云纹，采用圆角矩形（Squircle）轮廓，兼顾 16px 托盘/任务栏辨识度与 512px 启动画面的精致质感。
- 源文件与多尺寸资产位于 `crates/mosu-gui/assets/`（`mosu.svg`、`mosu-{16,32,48,64,128,256,512}.png`、`mosu.ico`），前端启动屏与主导航统一复用 `public/mosu-128.png` 与 `public/mosu.svg`。

---

## 2. Color & Surface 色彩与表面策略

采用 **60% 宣纸底面 / 30% 松烟装订轨与暖竹侧栏 / 10% 松青交互强调（+ 极微量朱砂印章点缀）** 比例；所有正文与背景对比度严格满足 **WCAG 2.1 AA（`≥ 4.5:1`）**，大标题与主文字达到 **AAA（`≥ 7:1`）**。

### 浅色主题（宣纸松烟 · Light）

| 语义角色 | CSS Token | 色值 | 用途与对比度约束 |
| --- | --- | --- | --- |
| 主画布 | `--bg-canvas` | `#F5F2EA` | 温润宣纸工作区底色（与主文字对比度 `14.3:1`） |
| 退后侧栏 | `--bg-sidebar` | `#EDE9DE` | 会话列表、历史记录等上下文侧栏底色 |
| 装订导航轨 | `--bg-rail` | `#122620` | 68px 左侧深松烟装订轨，稳定收束工作区边界 |
| 导航轨悬停 / 选中 | `--rail-hover` / `--rail-selected` | `#1C362D` / `#234439` | 导航项交互态背景 |
| 导航轨文字 / 弱文字 | `--text-on-rail` / `--text-on-rail-muted` | `#F3F0E6` / `#9CB4A8` | 深松烟底上的宣白文字 |
| 导航轨亮强调 | `--rail-accent` | `#7ADBB5` | 左侧激活指示条与深底亮松青读数 |
| 首页封面 / 封面字 | `--bg-hero` / `--text-on-hero` | `#15332A` / `#F6F2E7` | 编辑级记忆封面与深底高反差文字 |
| 纸面卡片 | `--bg-card` | `#FCFBF7` | 独立任务面板（宣白微暖，配 `1px` 细描边） |
| 抬升表面 / 浅底 | `--bg-card-elevated` | `#F0ECE0` | 分段控件底槽、代码/引用底色、次级区块 |
| 输入表面 | `--bg-input` | `#FDFCF9` | 表单输入框、检索框、下拉选择器 |
| 悬停 / 选中态 | `--surface-hover` / `--surface-selected` | `#EAE4D6` / `#DFECE4` | 列表行悬停与当前激活态 |
| 主文字 / 次文字 / 弱文字 | `--text-primary` / `--text-secondary` / `--text-muted` | `#17221E` / `#475A52` / `#5F7068` | 正文、副标题、时间戳（最低对比度 `≥ 4.8:1`） |
| 主强调 / 主动作 | `--accent-primary` / `--accent-action` | `#176B52` / `#176B52` | 矿物松青主强调与唯一主 CTA（悬停 `#115541`） |
| 朱砂印章点缀 | `--accent-seal` | `#C64B38` | 极克制点缀：未读标记、只读印章、关键提示徽标 |
| 平台来源色 | `--brand-wechat` / `--brand-qq` | `#176B52` / `#186B8C` | 严格只用于来源身份标识，不与状态色混用 |
| 语义状态色 | `--status-ok` / `--status-warn` / `--status-err` | `#176B52` / `#9E5A0E` / `#B8383D` | 成功、提醒、错误/破坏性操作 |
| 结构分隔线 | `--divider` / `--divider-subtle` | `#DDD7C8` / `#E8E2D4` | Fluent 2 Stroke-first 细描边 |
| 聊天消息气泡 | `--bubble-self` / `--bubble-other` | `#DCF1E5` / `#FCFBF7` | 本人浅松青宣纸、他人净宣白 |

### 深色主题（松烟夜砚 · Dark）

| 语义角色 | CSS Token | 色值 |
| --- | --- | --- |
| 画布 / 侧栏 / 导航轨 | `--bg-canvas` / `--bg-sidebar` / `--bg-rail` | `#0D1411` / `#121C18` / `#080E0C` |
| 纸面卡片 / 抬升 / 输入 | `--bg-card` / `--bg-card-elevated` / `--bg-input` | `#16221D` / `#1E2E27` / `#192721` |
| 悬停 / 选中 / 分隔线 | `--surface-hover` / `--surface-selected` / `--divider` | `#21332B` / `#193C2E` / `#2A3B33` |
| 主文字 / 次文字 / 弱文字 | `--text-primary` / `--text-secondary` / `--text-muted` | `#ECECE4` / `#B8C7BE` / `#8FA59A` |
| 主强调 / 动作 / 朱砂 | `--accent-primary` / `--accent-action` / `--accent-seal` | `#5FD0A4` / `#167A5A` / `#E06B58` |
| 微信 / QQ NT | `--brand-wechat` / `--brand-qq` | `#5FD0A4` / `#5CBCE0` |
| 聊天消息气泡 | `--bubble-self` / `--bubble-other` | `#1A5E42` / `#1C2A24` |

---

## 3. Typography 字体与信息排版

- **字体栈**：
  - 正文无衬线（`--font-sans`）：`"Noto Sans CJK SC", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", system-ui, sans-serif`
  - 编辑衬线（`--font-serif`）：`"Noto Serif CJK SC", "Source Han Serif SC", "Songti SC", "SimSun", Georgia, serif`（仅用于品牌名、页面主标题、首页引用、关键 KPI 与报告主标题）
  - 代码与路径（`--font-mono`）：`"JetBrains Mono", "Fira Code", "Cascadia Mono", ui-monospace, monospace`
- **字号阶梯与行高**：
  - `--text-xs`: `12px` / `1.4`（元数据、表头、徽标、辅助说明；禁止正文低于 `12px`）
  - `--text-sm`: `13px`–`14px` / `1.55`（正文、按钮、输入、列表）
  - `--text-md`: `16px` / `1.45`（小节标题、强调正文）
  - `--text-lg`: `20px` / `1.35`（页面分区标题）
  - `--text-xl`: `28px` / `1.25`（报告主标题、首页大引言）
  - `--text-kpi`: `32px` / `1.1`（关键归档读数）
- **排版铁律**：
  - 所有数字读数、表格计数、时间戳、倒计时强制开启 `font-variant-numeric: tabular-nums`。
  - AI 管家正文与长文阅读区限制阅读行宽（`max-w-[68ch]`），保证长段扫描舒适。
  - 中文正文不做全大写、宽字距（仅极少数印章/品牌标题例外）或装饰性斜体。

---

## 4. Spacing & Grid 间距、栅格与断点

- **基础刻度（严格 4px / 8px 步进，零魔法数字）**：
  - `--space-1`: `4px` | `--space-2`: `8px` | `--space-3`: `12px` | `--space-4`: `16px` | `--space-5`: `20px` | `--space-6`: `24px` | `--space-8`: `32px` | `--space-10`: `40px` | `--space-12`: `48px`
- **间距归属原则**：父容器通过 `gap` 控制子元素间距，子元素不私自堆叠外边距。
- **桌面外壳与响应式断点**：
  - 左侧装订轨：`68px`（固定，窄屏保持可用）
  - 顶栏高度：`52px`（单行对齐，含标题、来源/同步态、主检索、主题与隐私开关）
  - 上下文侧栏：`264px`–`304px`（窗口过窄时自动折叠为抽屉或紧凑堆叠）
  - 验收视口基线：桌面 `1440 × 900`、平板/竖屏 `834 × 1194`、最小窗口 `720 × 520`（全视口零横向溢出）。

---

## 5. Radius & Elevation 圆角与海拔层级

遵循 **同心圆角递减规律**（外层容器圆角 ≥ 内层圆角 + 内边距差）与 **Fluent 2 描边优先** 策略：

| 层级 | Token | 值 | 使用场景 |
| --- | --- | --- | --- |
| 微圆角 | `--radius-xs` | `4px` | 内联代码、极小状态标 |
| 小圆角 | `--radius-sm` | `6px` | 来源徽章、快捷键标签、表格内小按钮 |
| 控件圆角 | `--radius-md` | `8px` | 按钮、输入框、分段 Tab 项、气泡附件 |
| 卡片圆角 | `--radius-lg` | `12px` | 工作区卡片、消息气泡、悬浮面板 |
| 封面/弹窗圆角 | `--radius-xl` | `16px` | 首页主封面、模态对话框、命令面板 |
| 胶囊 | `--radius-pill` | `9999px` | 状态药丸、滚动条、浮动回底按钮 |

- **海拔体系（Elevation）**：
  - Level 0（画布）：`--bg-canvas` 无阴影。
  - Level 1（卡片）：`--bg-card` + `1px solid var(--divider)` + 极轻纸面投影 `--shadow-subtle`。
  - Level 2（交互浮层/回底胶囊）：`--shadow-elevated`。
  - Level 3（弹窗/命令面板/灯箱）：`--shadow-popover` + `backdrop-blur`。

---

## 6. Motion & Component Sizing 控件尺寸与克制动效预算

### 控件尺寸契约（同排严格等高）

- `xs`: `28px`（`h-7`，表格内操作、紧凑筛选）
- `sm`: `32px`（`h-8`，工作区默认按钮、输入框、选择器高度）
- `md`: `36px`（`h-9`，主操作 CTA、独立表单）

### 动效体系与预算（接入 `ui-craft` `motion-kit`）

- 遵循 **物理真实、可中断、每屏不超过 3 处有意义动效** 原则，全局包裹 `<MotionConfig reducedMotion="user">` 并配备 `@media (prefers-reduced-motion: reduce)` 兜底。
- **四条黄金缓动曲线**（定义于 `design-tokens.css` 与 `src/components/motion-kit/bezier-easing`）：
  - `--ease-standard`: `cubic-bezier(0.2, 0, 0, 1)`（常规位移动效 `200ms`）
  - `--ease-enter`: `cubic-bezier(0.16, 1, 0.3, 1)`（面板/浮层展开 `240ms`）
  - `--ease-exit`: `cubic-bezier(0.4, 0, 1, 1)`（收起退出 `160ms`）
  - `--ease-micro`: `cubic-bezier(0.22, 1, 0.36, 1)`（按钮按压、开关与微反馈 `140ms`）
- **允许使用的标志性微交互**：
  1. 左侧装订轨与 `SubTabs` 共享指示器平滑滑动（`motion` `layoutId` + `SPRING_SNAPPY`）。
  2. 首页核心档案读数的等宽平滑数字滚动（`RollingMetric`，`tabular-nums`）。
  3. 态变复制按钮（`CopyActionButton`：复制 → 确认态平滑图标形变）。
  4. 按钮微压反馈（`active:scale-[0.98]`）与可中断消息高亮脉冲。
- **禁止**：整屏卡片逐个弹跳入场、用虚假动画掩盖真实同步延迟、`transition: all`。

---

## 7. Visual QA 视觉与工程验收门禁

每次界面重构或发布前，必须依次通过以下门禁：

1. **静态设计门禁**：`python3 check_design.py crates/mosu-gui/web --preset workspace` 必须返回 **0 ERROR**，且全部 WARN 均经人工确认清零。
2. **代码与编译门禁**：`pnpm run typecheck && pnpm run build`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全部通过。
3. **真机多视口视觉闭环（严格使用 `MOSU_DEMO=1` + 隔离临时目录，零真实隐私入镜）**：
   - 桌面浅色 `1440 × 900`（首页 Bento、聊天、AI 管家、洞察/朋友圈、数据中心）
   - 桌面深色 `1440 × 900`（首页、聊天）
   - 平板 `834 × 1194` 与最小窗口 `720 × 520`
   - 逐帧核查：零横向溢出、零破图、零文字截断遮挡、对比度清晰、左扫描轴稳定对齐、单主 CTA 明确。
4. **安全导航护栏**：主 WebView 严禁被外部 `http(s)://` 或 `localhost` 链接劫持；所有外部链接一律交由系统默认浏览器打开。
