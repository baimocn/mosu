const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => [...document.querySelectorAll(selector)];

const icons = {
  panel: "M3 4h18v16H3z M9 4v16",
  plus: "M12 5v14M5 12h14",
  bulb: "M9 18h6M10 21h4M12 3a6 6 0 0 0-4 10.5c.6.5 1 1.2 1 2V17h6v-1.5c0-.8.4-1.5 1-2A6 6 0 0 0 12 3Z",
  hand: "M18 11V6a2 2 0 0 0-4 0v5M14 10V4a2 2 0 0 0-4 0v6M10 10.5V6a2 2 0 0 0-4 0v8M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.9-6-2.3l-3.6-3.6a2 2 0 0 1 2.8-2.8L6 15",
  chat: "M4 4h16v13H9l-5 4z M8 9h8M8 13h5",
  note: "M6 3h12v18H6z M9 8h6M9 12h6M9 16h4",
  check: "M5 12l4 4L19 6",
  run: "M4 12a8 8 0 1 0 8-8 M12 7v5l4 2",
  "shield-check": "M12 2l8 4v6q0 6-8 10-8-4-8-10V6z M9 12l2 2 4-5",
  "shield-alert": "M12 2l8 4v6q0 6-8 10-8-4-8-10V6z M12 8v5M12 16h.01",
  doc: "M5 3h9l5 5v13H5z M14 3v6h5 M9 13h6M9 17h4",
  moon: "M21 14A9 9 0 0 1 10 3a9 9 0 1 0 11 11",
  close: "M6 6l12 12M6 18L18 6",
  send: "M12 20V4M5 11l7-7 7 7",
  stop: "M7 7h10v10H7z",
  arrow: "M5 12h14M13 6l6 6-6 6",
  back: "M19 12H5M11 18l-6-6 6-6",
};

const iconSvg = (name) =>
  '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.7" aria-hidden="true"><path d="' +
  icons[name] +
  '"/></svg>';

$$("[data-icon]").forEach((button) => {
  button.insertAdjacentHTML("afterbegin", iconSvg(button.dataset.icon));
});

const narrow = matchMedia("(max-width: 850px)");
const sidebar = $("#sidebar");
const main = $("main");
const scrim = $("#scrim");
const menu = $("#menu");
const input = $("textarea");
const form = $("#task-form");
const addButton = $('[data-action="add"]');
const access = $('[data-action="access"]');
const submit = $('button[type="submit"]');
const feedback = $("#feedback");
const feedbackCopy = $("#feedback-copy");
const stopButton = $('[data-action="stop"]');
const tags = $("#tags");
const messages = $("#messages");
const title = $("#title");
const sceneStatus = $("#scene-status");
const previewDialog = $("#file-preview");
const previewStatus = $("#preview-status");
const widePreview = matchMedia("(min-width: 1100px)");
const fullAccessDialog = $("#full-access-dialog");
const paper = $("#paper");
const defaultPlaceholder = input.placeholder;

const titles = {
  new: "新对话",
  chat: "周末考察时间线",
  run: "核对时间线",
  ask: "确认文件修改",
  preview: "已更新文件",
  decline: "已暂停写入",
  notes: "读书摘记整理",
  week: "周会待办清单",
};

const subtitles = {
  new: "开始一段新的整理",
  chat: "今天 · 整理周末考察",
  run: "今天 · 核对时间线",
  ask: "今天 · 等待写入确认",
  preview: "今天 · 文件已更新",
  decline: "今天 · 已暂停写入",
  notes: "今天 · 读书摘记",
  week: "昨天 · 周会待办",
};

const validStates = new Set(Object.keys(titles));
const conversationForState = (value) => {
  if (value === "notes" || value === "week") return value;
  if (["chat", "run", "ask", "preview", "decline"].includes(value)) return "chat";
  return null;
};

const modes = {
  plan: { label: "计划模式", description: "编辑前先出计划。", icon: "bulb" },
  confirm: { label: "变更前确认", description: "改文件前先问我。", icon: "hand" },
  autonomous: { label: "自主模式", description: "有风险时询问。", icon: "shield-check" },
  full: { label: "完全访问", description: "减少确认次数。", icon: "shield-alert" },
};
const modeOrder = ["plan", "confirm", "autonomous", "full"];
const modeByConversation = { new: "confirm", chat: "confirm", notes: "confirm", week: "confirm" };

let state = "new";
let busy = false;
let pending = null;
let responseTimer = 0;
let feedbackTimer = 0;
let autoCreateTimer = 0;
let previewReturnFocus = null;
let previewConversation = null;
const requests = {};

const clearAutoCreate = () => {
  clearTimeout(autoCreateTimer);
  autoCreateTimer = 0;
};

const currentConversation = () => conversationForState(state) || "new";
const getCurrentMode = () => modeByConversation[currentConversation()] || "confirm";

const syncModeButton = () => {
  const modeKey = getCurrentMode();
  const config = modes[modeKey];
  access.dataset.icon = config.icon;
  access.dataset.mode = modeKey;
  access.querySelector("svg path")?.setAttribute("d", icons[config.icon]);
  access.lastChild.textContent = config.label;
  access.setAttribute("aria-label", "切换任务模式，当前" + config.label);
};

const setDrawer = (folded, moveFocus = false) => {
  document.body.classList.toggle("fold", folded);
  const isFolded = document.body.classList.contains("fold");
  main.inert = narrow.matches && !isFolded;
  sidebar.inert = narrow.matches && isFolded;
  scrim.setAttribute("aria-hidden", String(isFolded || !narrow.matches));
  $$('[data-action="toggle"]').forEach((button) => {
    button.setAttribute("aria-expanded", String(!isFolded));
    button.setAttribute("aria-label", isFolded ? "打开侧栏" : "收起侧栏");
  });

  if (!moveFocus) return;
  if (isFolded) {
    $('main [data-action="toggle"]')?.focus();
  } else {
    (sidebar.querySelector('[aria-current="page"]') || sidebar.querySelector(".new-chat"))?.focus();
  }
};

setDrawer(narrow.matches);
narrow.addEventListener("change", () => setDrawer(narrow.matches));

const syncTheme = () => {
  const dark = document.documentElement.classList.contains("dark");
  $$('[data-action="dark"]').forEach((button) => {
    button.setAttribute("aria-pressed", String(dark));
    button.setAttribute("aria-label", dark ? "切换浅色" : "切换深色");
  });
};

document.documentElement.classList.toggle("dark", matchMedia("(prefers-color-scheme: dark)").matches);
syncTheme();

const resizeInput = () => {
  input.style.height = "auto";
  const maxHeight = parseFloat(getComputedStyle(input).maxHeight);
  const nextHeight = Number.isFinite(maxHeight) ? Math.min(input.scrollHeight, maxHeight) : input.scrollHeight;
  input.style.height = nextHeight + "px";
  input.style.overflowY = Number.isFinite(maxHeight) && input.scrollHeight > maxHeight ? "auto" : "hidden";
};

const resetFeedback = () => {
  input.readOnly = false;
  input.placeholder = defaultPlaceholder;
  submit.disabled = false;
  form.removeAttribute("aria-busy");
  feedback.hidden = true;
  feedback.dataset.mode = "";
  stopButton.hidden = false;
};

const finishPending = () => {
  if (!busy || !pending) return;
  clearTimeout(responseTimer);
  const { text, from } = pending;
  pending = null;
  busy = false;
  responseTimer = 0;
  resetFeedback();
  if (from === "new") modeByConversation.chat = modeByConversation.new;
  const target = from === "notes" || from === "week" ? from : "chat";
  requests[target] = text;
  if (location.hash.slice(1) === target) render();
  else location.hash = target;
};

const interruptPending = (restoreInput) => {
  if (!busy) return;
  clearTimeout(responseTimer);
  const text = pending?.text || "";
  pending = null;
  busy = false;
  responseTimer = 0;
  resetFeedback();
  if (!restoreInput) return;
  input.value = text;
  resizeInput();
  input.focus();
  clearTimeout(feedbackTimer);
  feedback.dataset.mode = "stopped";
  feedbackCopy.textContent = "已中断，内容已放回输入框";
  stopButton.hidden = true;
  feedback.hidden = false;
  feedbackTimer = setTimeout(() => {
    feedback.hidden = true;
    feedback.dataset.mode = "";
  }, 1800);
};

const closeMenu = (restoreFocus = false) => {
  if (menu.hidden) return;
  const kind = menu.dataset.kind;
  menu.hidden = true;
  access.setAttribute("aria-expanded", "false");
  addButton.setAttribute("aria-expanded", "false");
  if (!restoreFocus) return;
  (kind === "access" ? access : addButton)?.focus();
};

const setCurrentMode = (modeKey) => {
  clearAutoCreate();
  modeByConversation[currentConversation()] = modeKey;
  syncModeButton();
  if (state === "ask") render();
};

const selectMode = (modeKey) => {
  clearAutoCreate();
  closeMenu(false);
  if (modeKey === "full" && getCurrentMode() !== "full") {
    fullAccessDialog.showModal();
    return;
  }
  setCurrentMode(modeKey);
  access.focus();
};

const openMenu = (kind) => {
  menu.dataset.kind = kind;
  menu.replaceChildren();
  menu.setAttribute("aria-label", kind === "access" ? "任务模式" : "添加资料");
  access.setAttribute("aria-expanded", String(kind === "access"));
  addButton.setAttribute("aria-expanded", String(kind === "add"));

  if (kind === "access") {
    const selected = getCurrentMode();
    modeOrder.forEach((modeKey, index) => {
      const config = modes[modeKey];
      const option = document.createElement("button");
      option.type = "button";
      option.className = "mode-option";
      option.dataset.mode = modeKey;
      option.setAttribute("role", "menuitemradio");
      option.setAttribute("aria-checked", String(modeKey === selected));
      option.innerHTML =
        '<span class="mode-icon" aria-hidden="true">' +
        iconSvg(config.icon) +
        '</span><span class="mode-copy"><strong>' +
        config.label +
        "</strong><small>" +
        config.description +
        '</small></span><span class="mode-check" aria-hidden="true">' +
        iconSvg("check") +
        "</span>";
      option.addEventListener("click", () => selectMode(modeKey));
      menu.append(option);
      if (index === 0) {
        const divider = document.createElement("div");
        divider.className = "mode-divider";
        divider.setAttribute("role", "separator");
        menu.append(divider);
      }
    });
    menu.hidden = false;
    (menu.querySelector('[aria-checked="true"]') || menu.firstElementChild)?.focus();
    return;
  }

  for (const label of ["考察群聊天记录", "周末考察笔记"]) {
    const option = document.createElement("button");
    option.type = "button";
    option.textContent = label;
    option.setAttribute("role", "menuitem");
    option.addEventListener("click", () => {
      closeMenu(false);
      tags.replaceChildren();
      const tag = document.createElement("button");
      tag.type = "button";
      tag.dataset.action = "remove";
      tag.textContent = label + " ×";
      tags.append(tag);
      input.focus();
    });
    menu.append(option);
  }

  menu.hidden = false;
  menu.firstElementChild?.focus();
};

const scheduleAutoCreate = () => {
  clearAutoCreate();
  autoCreateTimer = setTimeout(() => {
    if (state !== "ask" || !["autonomous", "full"].includes(getCurrentMode())) return;
    if (previewDialog.open || !menu.hidden) {
      scheduleAutoCreate();
      return;
    }
    location.hash = "preview";
  }, 900);
};

const updatePreviewStatus = () => {
  const saved = state === "preview";
  previewStatus.textContent = saved ? "已保存" : "草稿";
  previewDialog.dataset.status = saved ? "saved" : "draft";
};

const openPreview = (trigger) => {
  updatePreviewStatus();
  previewConversation = currentConversation();
  if (previewDialog.open) return;
  previewReturnFocus = trigger || document.activeElement;
  if (widePreview.matches) {
    main.classList.add("preview-open");
    previewDialog.show();
    if (previewReturnFocus?.isConnected && document.activeElement !== previewReturnFocus) {
      previewReturnFocus.focus();
    }
  } else {
    previewDialog.showModal();
  }
};

const closePreview = (restoreFocus = true) => {
  const trigger = previewReturnFocus;
  if (previewDialog.open) previewDialog.close();
  main.classList.remove("preview-open");
  previewConversation = null;
  previewReturnFocus = null;
  if (restoreFocus && trigger?.isConnected) trigger.focus();
};

const syncPreviewViewport = () => {
  if (!previewDialog.open) return;
  const trigger = previewReturnFocus;
  previewDialog.close();
  main.classList.toggle("preview-open", widePreview.matches);
  if (widePreview.matches) {
    previewDialog.show();
    if (trigger?.isConnected) trigger.focus();
  } else {
    previewDialog.showModal();
  }
  previewReturnFocus = trigger;
};

const render = () => {
  const previous = state;
  clearAutoCreate();
  const hash = location.hash.slice(1);
  state = validStates.has(hash) ? hash : "new";
  const activeConversation = conversationForState(state);
  const nextConversation = activeConversation || "new";

  if (previewDialog.open && (previewConversation !== nextConversation || !["ask", "preview"].includes(state))) {
    closePreview(false);
  } else if (previewDialog.open) {
    updatePreviewStatus();
  }

  document.body.classList.toggle("home", state === "new");
  document.body.dataset.scene = state;
  document.body.dataset.conversation = activeConversation || "";
  title.textContent = titles[state];
  syncModeButton();
  const modeKey = getCurrentMode();
  sceneStatus.textContent =
    state === "ask" && modeKey === "plan"
      ? "今天 · 计划预览，不写入"
      : state === "ask" && modeKey === "autonomous"
        ? "今天 · 低风险自动创建"
        : state === "ask" && modeKey === "full"
          ? "今天 · 原型内自动创建"
          : subtitles[state];

  $$(".conversation").forEach((button) => {
    if (button.dataset.go === activeConversation) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  });

  if (state === "decline") {
    messages.innerHTML =
      '<div class="reply"><p>没有写入文件。你可以继续调整行程。</p><p><button data-go="chat">回到对话</button></p></div>';
  } else {
    messages.innerHTML = window.scenes[state] || "";
  }

  const extra = requests[state];
  if (extra) {
    const user = document.createElement("div");
    user.className = "user";
    const paragraph = document.createElement("p");
    paragraph.textContent = extra;
    user.append(paragraph);
    messages.append(user);

    if (state === "chat") {
      const note = document.createElement("small");
      note.textContent = "示例仅演示周末考察流程，未调用模型。";
      messages.append(note);
    } else if (state === "notes" || state === "week") {
      const reply = document.createElement("div");
      reply.className = "reply";
      const paragraphReply = document.createElement("p");
      paragraphReply.textContent = "已收到，这条示例会保留在当前会话里。";
      reply.append(paragraphReply);
      messages.append(reply);
    }
  }

  if (state === "ask") {
    const confirmButton = messages.querySelector('[data-go="preview"].file');
    const askReply = messages.querySelector(".reply");
    const askLead = askReply?.querySelector("p");
    const askHint = askReply?.querySelector("p small");

    if (modeKey === "plan") {
      if (askLead) askLead.textContent = "计划模式已开启。这里只展示计划和文件预览，不会写入考察时间线.md。";
      if (askHint) askHint.textContent = "如需写入，请切换为「变更前确认」「自主模式」或「完全访问」。";
      if (confirmButton) {
        const note = document.createElement("p");
        note.className = "mode-note";
        note.textContent = "当前不会创建或修改文件。";
        confirmButton.replaceWith(note);
      }
    } else if (modeKey === "autonomous" || modeKey === "full") {
      const isFull = modeKey === "full";
      if (askLead) {
        askLead.textContent = isFull
          ? "完全访问已开启。本次示例将模拟自动创建考察时间线.md，无需再次确认。"
          : "自主模式已开启。本次为低风险示例，将模拟自动创建考察时间线.md。";
      }
      if (askHint) {
        askHint.textContent = isFull
          ? "完全访问仅在本原型生效 · 不会写入真实文件或更改权限"
          : "无需再次确认，不会写入真实文件。";
      }
      if (confirmButton) {
        const note = document.createElement("p");
        note.className = "mode-note";
        note.textContent = isFull ? "正在模拟自动创建，无需再次确认…" : "正在准备模拟自动创建…";
        confirmButton.replaceWith(note);
      }
      scheduleAutoCreate();
    }
  }

  if (state === "preview" && ["autonomous", "full"].includes(modeKey)) {
    const previewReply = messages.querySelector(".reply");
    if (previewReply) {
      const note = document.createElement("p");
      note.className = "mode-note";
      note.textContent =
        modeKey === "autonomous"
          ? "自主模式：本次低风险示例已模拟自动创建，不会写入真实文件。"
          : "完全访问仅在本原型生效：已模拟自动创建，未更改真实文件权限。";
      previewReply.append(note);
    }
  }

  messages.classList.remove("scene-enter");
  if (previous !== state) {
    void messages.offsetWidth;
    messages.classList.add("scene-enter");
  }

  requestAnimationFrame(() => {
    const scroll = $("#scroll");
    scroll.scrollTop = ["chat", "notes", "week"].includes(state) ? scroll.scrollHeight : 0;
  });

  if (narrow.matches && !document.body.classList.contains("fold")) {
    setDrawer(true, true);
  }
  syncTheme();
};

paper.innerHTML = `
  <article class="document">
    <header class="document-head">
      <p class="document-kicker">周末考察</p>
      <h1>周末老城考察时间线</h1>
      <p class="document-intro">两天行程按交通、停留与午饭节点整理，出发前可逐项核对携带清单。</p>
    </header>
    <section class="day-group" aria-labelledby="day-sat">
      <div class="day-head"><h2 id="day-sat">周六 · 老城步行</h2><small>5 个节点</small></div>
      <ol class="timeline-list">
        <li><time>08:30</time><div><strong>学校集合</strong><p>乘 17 路公交去南门街</p></div></li>
        <li><time>10:00</time><div><strong>南门街步行考察</strong><p>预留 90 分钟，沿途记录街巷与店面</p></div></li>
        <li><time>12:10</time><div><strong>附近午饭</strong><p>预留 40 分钟机动时间</p></div></li>
        <li><time>14:00</time><div><strong>钟楼记录与拍摄</strong><p>补拍立面细节与周边人流</p></div></li>
        <li><time>16:00</time><div><strong>自由补拍</strong><p>整理照片与当日笔记</p></div></li>
      </ol>
    </section>
    <section class="day-group" aria-labelledby="day-sun">
      <div class="day-head"><h2 id="day-sun">周日 · 河埠头</h2><small>4 个节点</small></div>
      <ol class="timeline-list">
        <li><time>09:30</time><div><strong>河埠头补拍</strong><p>补拍清晨光线与河岸细节</p></div></li>
        <li><time>12:00</time><div><strong>午饭与照片整理</strong><p>核对两天素材清单</p></div></li>
        <li><time>15:30</time><div><strong>集合清点器材</strong><p>检查相机、电池与随身物品</p></div></li>
        <li><time>16:30</time><div><strong>打车返校</strong><p>预计 17:20 到达学校</p></div></li>
      </ol>
    </section>
    <section class="packing" aria-labelledby="packing-title">
      <div class="day-head"><h2 id="packing-title">携带清单</h2><small id="pack-count">0 / 5 已勾选</small></div>
      <div class="packing-list">
        <label><input type="checkbox" data-pack="id"><span>学生证</span></label>
        <label><input type="checkbox" data-pack="camera"><span>相机</span></label>
        <label><input type="checkbox" data-pack="power"><span>充电宝</span></label>
        <label><input type="checkbox" data-pack="notebook"><span>笔记本</span></label>
        <label><input type="checkbox" data-pack="water"><span>饮用水</span></label>
      </div>
    </section>
  </article>
`;

const updatePackCount = () => {
  const inputs = [...paper.querySelectorAll("input[data-pack]")];
  const count = $("#pack-count");
  if (count) count.textContent = inputs.filter((input) => input.checked).length + " / " + inputs.length + " 已勾选";
};

paper.addEventListener("change", (event) => {
  if (event.target.matches("input[data-pack]")) updatePackCount();
});
updatePackCount();

fullAccessDialog.addEventListener("close", () => {
  if (state === "ask" && getCurrentMode() === "autonomous") scheduleAutoCreate();
  access.focus();
});
previewDialog.addEventListener("close", () => {
  if (!previewDialog.open) main.classList.remove("preview-open");
});
previewDialog.addEventListener("cancel", (event) => {
  event.preventDefault();
  closePreview(true);
});
widePreview.addEventListener("change", syncPreviewViewport);
window.addEventListener("hashchange", render);
render();

menu.addEventListener("keydown", (event) => {
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
  const items = [...menu.querySelectorAll('[role="menuitemradio"], [role="menuitem"]')];
  if (!items.length) return;
  event.preventDefault();
  event.stopPropagation();
  const currentIndex = items.indexOf(document.activeElement);
  let nextIndex = 0;
  if (event.key === "End") nextIndex = items.length - 1;
  else if (event.key === "Home" || currentIndex < 0) nextIndex = 0;
  else if (event.key === "ArrowDown") nextIndex = (currentIndex + 1) % items.length;
  else nextIndex = (currentIndex - 1 + items.length) % items.length;
  items[nextIndex].focus();
});

document.addEventListener("click", (event) => {
  const button = event.target.closest("button");
  if (button?.closest("#menu")) return;

  const menuWasOpen = !menu.hidden;
  const sameMenu = menu.dataset.kind === button?.dataset.action;
  if (!menu.hidden) closeMenu(false);
  if (!button) return;

  const { action, go } = button.dataset;

  if (action === "toggle") {
    setDrawer(!document.body.classList.contains("fold"), true);
    return;
  }
  if (action === "close-nav") {
    setDrawer(true, true);
    return;
  }
  if (action === "dark") {
    document.documentElement.classList.toggle("dark");
    syncTheme();
    return;
  }
  if (action === "close") {
    closePreview(true);
    return;
  }
  if (action === "close-full" || action === "cancel-full") {
    fullAccessDialog.close();
    return;
  }
  if (action === "confirm-full") {
    setCurrentMode("full");
    fullAccessDialog.close();
    return;
  }
  if (action === "remove") {
    tags.replaceChildren();
    return;
  }
  if (action === "stop") {
    interruptPending(true);
    return;
  }
  if (action === "access" || action === "add") {
    if (menuWasOpen && sameMenu) return;
    openMenu(action);
    return;
  }
  if (go === "diff") {
    openPreview(button);
    return;
  }
  if (go) {
    if (previewDialog.open) closePreview(false);
    clearAutoCreate();
    if (busy) interruptPending(false);
    if (location.hash.slice(1) === go) {
      render();
      if (go === "new") input.focus();
    } else {
      location.hash = go;
    }
  }
});

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  if (fullAccessDialog.open) {
    event.preventDefault();
    fullAccessDialog.close();
    return;
  }
  if (!menu.hidden) {
    event.preventDefault();
    closeMenu(true);
    return;
  }
  if (previewDialog.open) {
    event.preventDefault();
    closePreview(true);
    return;
  }
  if (busy) {
    event.preventDefault();
    interruptPending(true);
    return;
  }
  if (narrow.matches && !document.body.classList.contains("fold")) {
    setDrawer(true, true);
  }
});

input.addEventListener("input", resizeInput);
input.addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.shiftKey && !event.isComposing && event.keyCode !== 229) {
    event.preventDefault();
    form.requestSubmit();
  }
});

form.addEventListener("submit", (event) => {
  event.preventDefault();
  if (busy) return;
  const text = input.value.trim();
  if (!text) {
    input.focus();
    return;
  }

  clearTimeout(feedbackTimer);
  busy = true;
  pending = { text, from: state };
  input.value = "";
  resizeInput();
  input.readOnly = true;
  input.placeholder = "正在整理，可随时停止…";
  submit.disabled = true;
  form.setAttribute("aria-busy", "true");
  feedback.dataset.mode = "busy";
  feedbackCopy.textContent = "正在整理你的要求…";
  stopButton.hidden = false;
  feedback.hidden = false;
  responseTimer = setTimeout(finishPending, 900);
});

resizeInput();
