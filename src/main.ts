import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

type Hit = {
  id: string;
  title: string;
  subtitle: string;
  target: string;
  kind: string;
  source: string;
  score: number;
};

type Stats = {
  appCount: number;
  fileCount: number;
  scanning: boolean;
  hotkey: string;
  autostart: boolean;
  gameMode: boolean;
  tasksRunning: number;
};

type PreviewData = {
  title: string;
  subtitle: string;
  text: string;
};

type ShellResult = {
  code: number;
  stdout: string;
  stderr: string;
};

type ActionResult = {
  output: string;
  message: string;
};

type ParamView = {
  key: string;
  label: string;
  description: string;
  value: string;
};

type ActionForm = {
  id: string;
  title: string;
  description: string;
  positional: string | null;
  params: ParamView[];
};

type ImageItem = {
  name: string;
  path: string;
  size: number;
  modified: number;
};

type TaskInfo = {
  id: string;
  title: string;
  status: string;
  pid: number;
  started: number;
  ended: number;
  exitCode: number | null;
  log: string;
  tail: string;
  session: string;
};


type ActionItem = { id: string; label: string };

const q = document.querySelector<HTMLInputElement>("#q")!;
const bar = document.querySelector<HTMLElement>(".bar")!;
const list = document.querySelector<HTMLUListElement>("#list")!;
const empty = document.querySelector<HTMLParagraphElement>("#empty")!;
const foot = document.querySelector<HTMLElement>("#foot")!;
const badge = document.querySelector<HTMLElement>("#badge")!;
const shell = document.querySelector<HTMLElement>("#shell")!;
const previewEl = document.querySelector<HTMLElement>("#preview")!;
const previewHead = document.querySelector<HTMLElement>("#preview-head")!;
const previewBody = document.querySelector<HTMLElement>("#preview-body")!;
const outputEl = document.querySelector<HTMLElement>("#output")!;
const outputHead = document.querySelector<HTMLElement>("#output-head")!;
const outputBody = document.querySelector<HTMLElement>("#output-body")!;
const toastEl = document.querySelector<HTMLElement>("#toast")!;
const formEl = document.querySelector<HTMLElement>("#form")!;
const formTitle = document.querySelector<HTMLElement>("#form-title")!;
const formSub = document.querySelector<HTMLElement>("#form-sub")!;
const formFields = document.querySelector<HTMLElement>("#form-fields")!;
const cmdEl = document.querySelector<HTMLTextAreaElement>("#cmd")!;
const formRunBtn = document.querySelector<HTMLButtonElement>("#form-run")!;
const formCancelBtn = document.querySelector<HTMLButtonElement>("#form-cancel")!;
const formRegenBtn = document.querySelector<HTMLButtonElement>("#form-regen")!;
const formRevealBtn = document.querySelector<HTMLButtonElement>("#form-reveal")!;
const formStatus = document.querySelector<HTMLElement>("#form-status")!;
const formGallery = document.querySelector<HTMLElement>("#form-gallery")!;
const formGalleryHead = document.querySelector<HTMLElement>("#form-gallery-head")!;
const formImages = document.querySelector<HTMLElement>("#form-images")!;

let hits: Hit[] = [];
let selected = 0;
let seq = 0;
let stats: Stats = {
  appCount: 0,
  fileCount: 0,
  scanning: false,
  hotkey: "Alt+Space",
  autostart: false,
  gameMode: false,
  tasksRunning: 0,
};
let mode: "search" | "actions" | "output" | "form" | "tasks" = "search";
let actionItems: ActionItem[] = [];
let actionIndex = 0;
let previewOpen = false;
let previewSeq = 0;
let toastTimer: number | undefined;
let formActionId = "";
let formValues: Record<string, string> = {};
let cmdDirty = false;
let previewJob = 0;
let imageTimer: number | undefined;
let galleryDir = "";
let galleryStarted = 0;
const imageSeen = new Set<string>();
let taskRows: TaskInfo[] = [];
let taskIndex = 0;
let taskTimer: number | undefined;
let tasksLoading = false;

const COMMANDS: Array<{ cmd: string; label: string }> = [
  { cmd: "tasks", label: "查看后台任务" },
  { cmd: "middle on", label: "中键弹出：开启" },
  { cmd: "middle off", label: "中键弹出：关闭" },
  { cmd: "autostart on", label: "开机自启：开启" },
  { cmd: "autostart off", label: "开机自启：关闭" },
  { cmd: "reindex", label: "重建文件索引" },
  { cmd: "addroot", label: "添加索引目录…" },
  { cmd: "game on", label: "游戏模式：暂停热键" },
  { cmd: "game off", label: "游戏模式：恢复热键" },
  { cmd: "quit", label: "退出 gsh" },
];

const formatNumber = new Intl.NumberFormat("zh-CN");

function modeLabel(): string {
  const value = q.value;
  if (/^oc[:：\s]/i.test(value)) return "OC";
  if (value.startsWith("??")) return "WEB";
  if (value.startsWith(">")) return "CMD";
  if (value.startsWith("$")) return "SET";
  if (value.startsWith(":")) return "GSH";
  return "APP";
}

function hue(text: string): number {
  let value = 216;
  for (let i = 0; i < text.length; i += 1) {
    value = (value * 31 + text.charCodeAt(i)) % 360;
  }
  return value;
}

function firstChar(text: string): string {
  return Array.from(text)[0]?.toUpperCase() ?? "?";
}

function chipLabel(hit: Hit): string {
  if (hit.source === "pinned") return "固定";
  if (hit.source === "recent") return "最近";
  switch (hit.kind) {
    case "shell":
      return "命令";
    case "web":
      return "网页";
    case "setting":
      return "设置";
    case "opencode":
      return "OC";
    case "action":
      return "动作";
    case "music":
      return "音乐";
    case "clip":
      return "粘贴";
    case "clip-add":
      return "粘贴";
    case "clip-save":
      return "保存";
    case "music-add":
      return "音乐";
    case "agent":
      return "AI";
    case "url":
      return "网页";
    case "task":
      return "任务";
    case "copy":
      return "复制";
    case "param":
      return "参数";
    case "command":
      return "命令";
    case "dir":
      return "目录";
    case "file":
      return "文件";    case "hint":
      return "";
    default:
      return "应用";
  }
}

function rowFor(hit: Hit, isSelected: boolean, index: number): HTMLLIElement {
  const row = document.createElement("li");
  row.className = "row";
  row.setAttribute("role", "option");
  row.setAttribute("aria-selected", String(isSelected));
  row.dataset.index = String(index);

  const mark = document.createElement("span");
  mark.className = "badge";
  mark.style.setProperty("--h", String(hue(hit.title)));
  mark.textContent = hit.kind === "hint" ? "?" : firstChar(hit.title);

  const text = document.createElement("span");
  text.className = "text";
  const name = document.createElement("span");
  name.className = "name";
  name.textContent = hit.title;
  text.append(name);
  if (hit.subtitle) {
    const sub = document.createElement("span");
    sub.className = "sub";
    sub.textContent = hit.subtitle;
    text.append(sub);
  }

  row.append(mark, text);

  const label = chipLabel(hit);
  if (label) {
    const chip = document.createElement("span");
    chip.className = `chip ${hit.source === "pinned" || hit.source === "recent" ? hit.source : hit.kind}`;
    chip.textContent = label;
    row.append(chip);
  }

  return row;
}

function render(): void {
  badge.textContent = modeLabel();
  // 快速粘贴列表时自动展开右侧内容预览
  const clipMode = mode === "search" && /^(clip|粘贴|剪贴板|剪切板)(\s|$)/i.test(q.value.trim());
  previewOpen = clipMode ? true : previewOpen;
  if (mode === "output") {
    outputEl.hidden = false;
    list.hidden = true;
    empty.hidden = true;
    previewEl.hidden = true;
    formEl.hidden = true;
    renderFooter();
    return;
  }

  outputEl.hidden = true;

  if (mode === "form") {
    list.hidden = true;
    empty.hidden = true;
    previewEl.hidden = true;
    formEl.hidden = false;
    renderFooter();
    return;
  }

  if (mode === "tasks") {
    list.hidden = false;
    empty.hidden = false;
    previewEl.hidden = true;
    formEl.hidden = true;
    renderTasks();
    renderFooter();
    return;
  }

  formEl.hidden = true;

  if (mode === "actions") {
    previewEl.hidden = true;
    renderActions();
    renderFooter();
    return;
  }

  previewEl.hidden = !previewOpen;
  renderHits();
  renderFooter();
}

function renderHits(): void {
  const hasHits = hits.length > 0;
  list.hidden = !hasHits;
  empty.hidden = hasHits;
  const clipMode = hits.some((hit) => hit.kind === "clip" || hit.kind === "clip-save");
  previewEl.hidden = !(previewOpen || clipMode);
  if (clipMode) {
    formEl.hidden = true;
    void loadPreview();
  }

  if (!hasHits) {
    empty.textContent = stats.scanning
      ? "正在建立文件索引，先输入应用名试试…"
      : q.value.startsWith(":")
        ? "没有匹配的命令"
        : "没有匹配项";
  }

  const fragment = document.createDocumentFragment();
  hits.forEach((hit, index) => {
    fragment.append(rowFor(hit, index === selected, index));
  });
  list.replaceChildren(fragment);
}

function renderActions(): void {
  list.hidden = false;
  empty.hidden = true;

  const fragment = document.createDocumentFragment();
  actionItems.forEach((action, index) => {
    const row = document.createElement("li");
    row.className = "row";
    row.setAttribute("role", "option");
    row.setAttribute("aria-selected", String(index === actionIndex));

    const mark = document.createElement("span");
    mark.className = "badge";
    mark.style.setProperty("--h", "212");
    mark.textContent = "↵";

    const text = document.createElement("span");
    text.className = "text";
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = action.label;
    text.append(name);

    row.append(mark, text);
    fragment.append(row);
  });
  list.replaceChildren(fragment);
}

function renderFooter(): void {
  const files = stats.scanning
    ? "索引中…"
    : `${formatNumber.format(stats.fileCount)} 文件`;

  if (mode === "form") {
    foot.replaceChildren(
      span(`${stats.appCount} 应用 · ${files}`),
      hint("^↵", "运行"),
      hint("Esc", "返回"),
      Object.assign(span(stats.gameMode ? "热键已暂停" : stats.hotkey), {
        className: "hotkey",
      }),
    );
    return;
  }

  if (mode === "tasks") {
    foot.replaceChildren(
      span(`${taskRows.length} 个任务`),
      hint("↑↓", "选择"),
      hint("↵", "日志"),
      hint("t", "接管"),
      hint("Del", "停止 / 删除"),
      hint("Esc", "返回"),
      Object.assign(span(stats.gameMode ? "热键已暂停" : stats.hotkey), {
        className: "hotkey",
      }),
    );
    return;
  }

  foot.replaceChildren(
    span(`${stats.appCount} 应用 · ${files}`),
    hint("↑↓", "选择"),
    hint("↵", "打开"),
    hint("^↵", "目录"),
    hint("^K", "动作"),
    hint("Tab", "预览"),
    hint("Esc", "隐藏"),
    Object.assign(span(stats.gameMode ? "热键已暂停" : stats.hotkey), {
      className: "hotkey",
    }),
  );
}

function span(text: string): HTMLSpanElement {
  const element = document.createElement("span");
  element.textContent = text;
  return element;
}

function hint(key: string, label: string): HTMLSpanElement {
  const element = document.createElement("span");
  const keyElement = document.createElement("span");
  keyElement.className = "k";
  keyElement.textContent = key;
  element.append(keyElement, ` ${label}`);
  return element;
}

function scrollToSelected(): void {
  list.querySelector<HTMLElement>(`.row[data-index="${selected}"]`)?.scrollIntoView({
    block: "nearest",
  });
}

function move(delta: number): void {
  if (!hits.length) return;
  selected = (selected + delta + hits.length) % hits.length;
  render();
  scrollToSelected();
  if (previewOpen) void loadPreview();
}

async function loadStats(): Promise<void> {
  try {
    stats = await invoke<Stats>("stats");
    if (mode === "search") render();
  } catch (error) {
    console.error("[gsh] stats failed", error);
  }
}

async function run(): Promise<void> {
  if (mode !== "search") return;
  const query = q.value;

  if (query.startsWith(":")) {
    renderCommands(query);
    return;
  }

  const id = ++seq;
  try {
    const result = await invoke<Hit[]>("search_items", { query, limit: 60 });
    if (id !== seq || mode !== "search") return;
    hits = result;
    selected = 0;
    render();
    list.scrollTop = 0;
    if (previewOpen) void loadPreview();
  } catch (error) {
    console.error("[gsh] search failed", error);
  }
}

let frame = 0;
function schedule(): void {
  if (frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    void run();
  });
}

function renderCommands(query: string): void {
  const text = query.slice(1).trim();
  const lower = text.toLowerCase();

  if (lower.startsWith("addroot ")) {
    const path = text.slice("addroot".length).trim();
    hits = [
      {
        id: "cmd:addroot",
        title: `添加索引目录：${path}`,
        subtitle: "Enter 开始索引",
        target: `addroot ${path}`,
        kind: "command",
        source: "builtin",
        score: 0,
      },
    ];
  } else {
    hits = COMMANDS.filter(
      (item) => !lower || `${item.cmd} ${item.label}`.toLowerCase().includes(lower),
    ).map((item, index) => ({
      id: `cmd:${item.cmd}`,
      title: item.label,
      subtitle: `:${item.cmd}`,
      target: item.cmd,
      kind: "command",
      source: "builtin",
      score: index,
    }));
  }

  selected = 0;
  mode = "search";
  render();
  list.scrollTop = 0;
}

async function executeCommand(command: string): Promise<void> {
  if (command === "tasks") {
    openTasks();
    return;
  }
  if (command === "addroot") {
    q.value = ":addroot ";
    q.focus();
    renderCommands(q.value);
    toast("输入要索引的目录后回车");
    return;
  }

  try {
    const message = await invoke<string>("gsh_command", { command });
    if (command.trim().startsWith("quit")) return;
    toast(message);
    q.value = "";
    await loadStats();
    await run();
  } catch (error) {
    toast(String(error));
  }
}

function parseFlags(text: string): Map<string, string> {
  const tokens: string[] = [];
  let current = "";
  let quote = "";
  for (const ch of text) {
    if (quote) {
      if (ch === quote) quote = "";
      else current += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (/\s/.test(ch)) {
      if (current) {
        tokens.push(current);
        current = "";
      }
    } else {
      current += ch;
    }
  }
  if (current) tokens.push(current);

  const map = new Map<string, string>();
  for (let i = 0; i < tokens.length; i += 1) {
    const token = tokens[i];
    if (!token.startsWith("--")) continue;
    const body = token.slice(2);
    const eq = body.indexOf("=");
    if (eq >= 0) {
      map.set(body.slice(0, eq), body.slice(eq + 1));
      continue;
    }
    const values: string[] = [];
    while (i + 1 < tokens.length && !tokens[i + 1].startsWith("--")) {
      values.push(tokens[(i += 1)]);
    }
    map.set(body, values.join(" "));
  }
  return map;
}

async function openForm(id: string, args = "", focusKey = ""): Promise<void> {
  let meta: ActionForm | null = null;
  try {
    meta = await invoke<ActionForm | null>("action_form", { id });
  } catch (error) {
    toast(String(error));
    return;
  }
  if (!meta) {
    toast(`找不到动作：${id}`);
    return;
  }

  formActionId = meta.id;
  formValues = {};
  for (const param of meta.params) formValues[param.key] = param.value;
  for (const [key, value] of parseFlags(args)) formValues[key] = value;
  if (meta.positional && args.trim() && !args.includes("--")) {
    formValues[meta.positional] = args.trim();
  }

  formTitle.textContent = meta.title;
  formSub.textContent = meta.description;
  formFields.replaceChildren();

  meta.params.forEach((param, index) => {
    const field = document.createElement("label");
    field.className = "field";
    const caption = document.createElement("span");
    caption.className = "field-label";
    caption.textContent = param.label || param.key;
    const input = document.createElement("input");
    input.value = formValues[param.key] ?? "";
    input.placeholder = param.description;
    input.dataset.key = param.key;
    input.addEventListener("input", () => {
      formValues[param.key] = input.value;
      void refreshPreview();
    });
    field.append(caption, input);
    formFields.append(field);
    if (index === 0 && !focusKey) {
      window.setTimeout(() => input.focus(), 0);
    }
  });

  if (focusKey) {
    window.setTimeout(() => {
      formFields.querySelector<HTMLInputElement>(`input[data-key="${focusKey}"]`)?.focus();
    }, 0);
  }

  cmdDirty = false;
  formRegenBtn.hidden = true;
  formStatus.hidden = true;
  formStatus.textContent = "";
  formGallery.hidden = true;
  formImages.replaceChildren();
  imageSeen.clear();
  window.clearInterval(imageTimer);

  mode = "form";
  render();
  await refreshPreview();
}

async function refreshPreview(): Promise<void> {
  if (cmdDirty) return;
  const job = ++previewJob;
  try {
    const text = await invoke<string>("preview_action", {
      id: formActionId,
      values: formValues,
    });
    if (job !== previewJob || mode !== "form") return;
    cmdEl.value = text;
  } catch (error) {
    cmdEl.value = String(error);
  }
}

function closeForm(): void {
  window.clearInterval(imageTimer);
  mode = "search";
  formEl.hidden = true;
  render();
  q.focus();
}

async function runForm(): Promise<void> {
  if (mode !== "form") return;

  formStatus.hidden = false;
  formStatus.textContent = cmdDirty ? "正在终端里运行编辑后的命令…" : "执行中…";

  if (cmdDirty) {
    try {
      await invoke("run_terminal", { command: cmdEl.value });
      formStatus.textContent = "已在终端运行编辑后的命令";
    } catch (error) {
      formStatus.textContent = String(error);
      return;
    }
  } else {
    try {
      const result = await invoke<ActionResult>("run_action_values", {
        id: formActionId,
        values: formValues,
      });
      const text = [result.message, result.output].filter((part) => part && part.trim());
      formStatus.textContent = text.join("\n\n") || "完成";
    } catch (error) {
      formStatus.textContent = String(error);
    }
  }

  const dir = formValues["out"] || formValues["dir"] || "";
  if (dir) {
    startGallery(dir);
  } else {
    // 没有输出目录：运行完立刻回到初始状态
    reset();
  }
}

function startGallery(dir: string): void {
  galleryDir = dir;
  galleryStarted = Date.now();
  formGallery.hidden = false;
  formGalleryHead.textContent = `输出 · ${galleryDir}（生成完成后自动出现）`;
  window.clearInterval(imageTimer);
  void pollImages();
  imageTimer = window.setInterval(() => {
    if (mode !== "form" || Date.now() - galleryStarted > 20 * 60_000) {
      window.clearInterval(imageTimer);
      return;
    }
    void pollImages();
  }, 2500);
}

async function pollImages(): Promise<void> {
  if (!galleryDir) return;
  try {
    const items = await invoke<ImageItem[]>("list_images", { dir: galleryDir, limit: 18 });
    if (mode !== "form") return;
    for (const item of items) {
      if (imageSeen.has(item.path)) continue;
      imageSeen.add(item.path);
      void addImage(item);
    }
    if (items.length) {
      formGalleryHead.textContent = `输出 · ${galleryDir}（${items.length} 张）`;
    }
  } catch {
    // 输出目录可能还没创建
  }
}

async function addImage(item: ImageItem): Promise<void> {
  try {
    const data = await invoke<string>("image_data", { path: item.path });
    if (mode !== "form") return;
    const figure = document.createElement("figure");
    const img = document.createElement("img");
    img.src = data;
    img.alt = item.name;
    const caption = document.createElement("figcaption");
    caption.textContent = item.name;
    figure.append(img, caption);
    figure.title = "点击用默认看图程序打开";
    figure.addEventListener("click", () => {
      void invoke("open_hit", {
        target: item.path,
        title: item.name,
        action: "open",
        kind: "file",
      });
    });
    formImages.prepend(figure);
  } catch {
    // 图片过大或读取失败就跳过
  }
}

async function maybeForm(target: string): Promise<void> {
  const space = target.indexOf(" ");
  const id = space < 0 ? target : target.slice(0, space);
  const args = space < 0 ? "" : target.slice(space + 1).trim();
  try {
    const meta = await invoke<ActionForm | null>("action_form", { id });
    if (meta && meta.params.length > 0) {
      await openForm(meta.id, args);
      return;
    }
  } catch {
    // 走原来的直接执行
  }
  await executeAction(target);
}

function taskStatusLabel(status: string): string {
  switch (status) {
    case "running":
      return "运行中";
    case "done":
      return "完成";
    case "failed":
      return "失败";
    case "stopped":
      return "已停止";    case "waiting":
      return "等待输入";
    default:
      return status;
  }
}

function taskGlyph(status: string): string {
  switch (status) {
    case "running":
      return "●";
    case "done":
      return "✓";
    case "failed":
      return "✗";
    case "stopped":
      return "■";
    case "waiting":
      return "…";
    default:
      return "?";
  }
}

function renderTasks(): void {
  if (!taskRows.length) {
    list.replaceChildren();
    empty.hidden = false;
    empty.textContent = "还没有后台任务。用 ai: <任务> 启动一个，或稍后按 :tasks 刷新";
    return;
  }

  empty.hidden = true;
  const fragment = document.createDocumentFragment();
  taskRows.forEach((task, index) => {
    const row = document.createElement("li");
    row.className = "row";
    row.dataset.index = String(index);
    row.setAttribute("role", "option");
    row.setAttribute("aria-selected", String(index === taskIndex));

    const mark = document.createElement("span");
    mark.className = `badge task-${task.status}`;
    mark.textContent = taskGlyph(task.status);

    const text = document.createElement("span");
    text.className = "text";
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = task.title;
    const sub = document.createElement("span");
    sub.className = "sub";
    const elapsed = task.ended
      ? task.ended - task.started
      : Math.max(0, Math.floor(Date.now() / 1000) - task.started);
    const lastLine = task.tail.split("\n").filter((line) => line.trim()).slice(-1)[0] ?? "";
    sub.textContent = `${taskStatusLabel(task.status)} · ${elapsed}s${
      lastLine ? ` · ${lastLine.slice(0, 90)}` : ""
    }`;
    text.append(name, sub);
    row.append(mark, text);

    const chip = document.createElement("span");
    chip.className = "chip";
    chip.textContent = task.status === "waiting"
      ? "t 接管"
      : task.status === "running"
        ? "Del 停止"
        : "↵ 日志 · Del 删除";
    row.append(chip);

    fragment.append(row);
  });
  list.replaceChildren(fragment);
}

async function refreshTasks(): Promise<void> {
  if (tasksLoading) return;
  tasksLoading = true;
  try {
    const rows = await invoke<TaskInfo[]>("task_list");
    if (mode !== "tasks") return;
    taskRows = rows;
    if (taskIndex >= rows.length) taskIndex = Math.max(0, rows.length - 1);
    renderTasks();
  } catch {
    // 忽略
  } finally {
    tasksLoading = false;
  }
}

function openTasks(): void {
  mode = "tasks";
  taskIndex = 0;
  render();
  void refreshTasks();
  window.clearInterval(taskTimer);
  taskTimer = window.setInterval(() => {
    if (mode === "tasks") void refreshTasks();
    else window.clearInterval(taskTimer);
  }, 2000);
}

function closeTasks(): void {
  window.clearInterval(taskTimer);
  mode = "search";
  render();
  q.focus();
  void run();
}

async function activateTask(index = taskIndex): Promise<void> {
  const task = taskRows[index];
  if (!task) return;
  try {
    await invoke("open_hit", {
      target: task.log,
      title: task.title,
      action: "open",
      kind: "file",
    });
  } catch (error) {
    toast(String(error));
  }
}

async function attachTask(index = taskIndex): Promise<void> {
  const task = taskRows[index];
  if (!task) return;
  try {
    await invoke("task_attach", { id: task.id });
    toast("已在终端接管这个会话，可以直接回复");
  } catch (error) {
    toast(String(error));
  }
}

async function stopTask(index = taskIndex): Promise<void> {
  const task = taskRows[index];
  if (!task) return;
  // 已结束的任务：Del 删除记录（含磁盘日志）
  if (["done", "failed", "stopped"].includes(task.status)) {
    try {
      await invoke("task_forget", { id: task.id });
      toast("已删除任务记录");
      await refreshTasks();
    } catch (error) {
      toast(String(error));
    }
    return;
  }
  try {
    await invoke("task_stop", { id: task.id });
    toast("已停止任务");
    await refreshTasks();
  } catch (error) {
    toast(String(error));
  }
}

async function refreshClipList(): Promise<void> {
  const query = q.value.trim();
  if (!/^(clip|粘贴|剪贴板|剪切板)(\s|$)/i.test(query)) return;
  selected = 0;
  await run();
  list.scrollTop = 0;
}

async function executeAction(target: string): Promise<void> {
  const pending = invoke<ActionResult>("run_action", { target });
  reset();
  void pending
    .then((result) => {
      const text = [result.message, result.output]
        .filter((part) => part && part.trim())
        .join("\n\n");
      const first = text.split("\n").find((line) => line.trim());
      if (first) toast(first);
    })
    .catch((error) => toast(String(error)));
}

async function executeShell(command: string): Promise<void> {
  mode = "output";
  outputHead.textContent = `› ${command}`;
  outputBody.textContent = "执行中…";
  render();

  try {
    const result = await invoke<ShellResult>("run_shell", { command });
    const parts: string[] = [];
    if (result.stdout.trim()) parts.push(result.stdout.trimEnd());
    if (result.stderr.trim()) parts.push(`[stderr]\n${result.stderr.trimEnd()}`);
    parts.push(`[exit ${result.code}]`);
    outputBody.textContent = parts.join("\n\n");
    outputHead.textContent = `› ${command}    exit ${result.code}`;
    outputBody.scrollTop = 0;
  } catch (error) {
    outputBody.textContent = String(error);
  }
}

function closeOutput(): void {
  mode = "search";
  render();
  q.focus();
}

async function openHit(hit: Hit, action: string): Promise<void> {
  try {
    await invoke("open_hit", {
      target: hit.target,
      title: hit.title,
      action,
      kind: hit.kind,
    });
    if (action === "copy") toast("已复制");
  } catch (error) {
    toast(String(error));
  }
}

async function activate(index = selected): Promise<void> {
  const hit = hits[index];
  if (!hit || hit.kind === "hint") return;
  if (hit.kind === "copy") {
    await openHit(hit, "copy");
    return;
  }
  if (hit.kind === "param") {
    const [, actionId, key] = hit.id.split(":");
    const query = q.value.trim();
    const args = query.startsWith(actionId) ? query.slice(actionId.length).trim() : "";
    if (actionId) {
      await openForm(actionId, args, key);
    }
    return;
  }
  if (hit.kind === "music") {
    try {
      await invoke("music_play", { url: hit.target, title: hit.title });
      toast(`开始播放：${hit.title}`);
    } catch (error) {
      toast(String(error));
    }
    reset();
    return;
  }
  if (hit.kind === "music-add") {
    const [url, title] = hit.target.split("\n");
    try {
      const message = await invoke<string>("music_add", { url, title: title ?? "" });
      toast(message);
    } catch (error) {
      toast(String(error));
    }
    reset();
    return;
  }
  if (hit.kind === "clip-save") {
    try {
      const message = await invoke<string>("clip_current");
      toast(message);
      void refreshClipList();
    } catch (error) {
      toast(String(error));
    }
    return;
  }
  if (hit.kind === "clip") {
    try {
      const message = await invoke<string>("clip_copy", { id: hit.target });
      toast(message);
    } catch (error) {
      toast(String(error));
    }
    void invoke("hide_window");
    return;
  }
  if (hit.kind === "clip-add") {
    const [title, category, ...rest] = hit.target.split("\n");
    try {
      const message = await invoke<string>("clip_add", {
        title,
        category,
        value: rest.join("\n"),
      });
      toast(message);
    } catch (error) {
      toast(String(error));
    }
    reset();
    return;
  }
  if (hit.kind === "agent") {
    try {
      await invoke("agent_start", { prompt: hit.target });
      toast("已启动后台 Agent");
      openTasks();
    } catch (error) {
      toast(String(error));
    }
    return;
  }
  if (hit.kind === "shell") {
    await executeShell(hit.target);
    return;
  }
  if (hit.kind === "action") {
    await maybeForm(hit.target);
    return;
  }
  if (hit.kind === "command") {
    await executeCommand(hit.target);
    return;
  }
  await openHit(hit, "open");
}

function openActions(): void {
  const hit = hits[selected];
  if (!hit || hit.kind === "hint" || hit.kind === "command") return;

  actionItems = [];

  if (hit.kind === "shell") {
    actionItems.push({ id: "open", label: "执行命令" });
  } else if (hit.kind === "web") {
    actionItems.push({ id: "open", label: "在浏览器中搜索" });
  } else if (hit.kind === "setting") {
    actionItems.push({ id: "open", label: "打开设置页" });
  } else if (hit.kind === "clip") {
    actionItems.push({ id: "open", label: "复制到剪贴板" });
  } else if (hit.kind === "clip-save") {
    actionItems.push({ id: "open", label: "保存当前剪贴板" });
  } else {
    actionItems.push({ id: "open", label: "打开" });
    actionItems.push({ id: "reveal", label: "打开所在目录" });
    actionItems.push({ id: "copy", label: "复制路径" });
    if (/\.(exe|bat|cmd|msc|cpl)$/i.test(hit.target)) {
      actionItems.push({ id: "admin", label: "以管理员身份运行" });
    }
    actionItems.push({
      id: "pin",
      label: hit.source === "pinned" ? "取消固定" : "固定到顶部",
    });
  }

  mode = "actions";
  actionIndex = 0;
  render();
}

function closeActions(): void {
  mode = "search";
  render();
  q.focus();
}

async function runAction(): Promise<void> {
  const action = actionItems[actionIndex];
  const hit = hits[selected];
  if (!action || !hit) return;

  mode = "search";
  render();

  if (action.id === "open") {
    await activate();
    return;
  }
  if (action.id === "pin") {
    try {
      const pinned = await invoke<boolean>("toggle_pin", {
        target: hit.target,
        title: hit.title,
        kind: hit.kind,
      });
      toast(pinned ? "已固定到顶部" : "已取消固定");
      await run();
    } catch (error) {
      toast(String(error));
    }
    return;
  }
  await openHit(hit, action.id);
}

async function loadPreview(): Promise<void> {
  const hit = hits[selected];
  if (!hit) return;
  if (mode === "search" && hit.kind === "clip") {
    previewEl.hidden = false;
    const id = ++previewSeq;
    void invoke<string>("clip_preview", { id: hit.target })
      .then((text) => {
        if (id !== previewSeq) return;
        previewHead.textContent = "快速粘贴内容";
        previewBody.textContent = text;
        previewBody.scrollTop = 0;
      })
      .catch((error) => {
        previewBody.textContent = String(error);
      });
    return;
  }
  if (!previewOpen) return;

  const id = ++previewSeq;
  try {
    const data = await invoke<PreviewData>("preview_item", {
      target: hit.target,
      kind: hit.kind,
    });
    if (id !== previewSeq) return;
    previewHead.textContent = data.subtitle
      ? `${data.title} · ${data.subtitle}`
      : data.title;
    previewBody.textContent = data.text;
    previewBody.scrollTop = 0;
  } catch (error) {
    previewBody.textContent = String(error);
  }
}

function togglePreview(): void {
  previewOpen = !previewOpen;
  render();
  if (previewOpen) void loadPreview();
}

function toast(message: string): void {
  toastEl.textContent = message;
  toastEl.hidden = false;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    toastEl.hidden = true;
  }, 2600);
}

function reset(): void {
  q.value = "";
  hits = [];
  selected = 0;
  mode = "search";
  previewOpen = false;
  actionItems = [];
  outputEl.hidden = true;
  previewEl.hidden = true;
  formEl.hidden = true;
  window.clearInterval(imageTimer);
  cmdDirty = false;
  formValues = {};
  previewJob += 1;
  q.focus();
  shell.classList.remove("enter");
  void shell.offsetWidth;
  shell.classList.add("enter");
  void loadStats();
  void run();
}

formRunBtn.addEventListener("click", () => void runForm());
formCancelBtn.addEventListener("click", () => closeForm());
formRegenBtn.addEventListener("click", () => {
  cmdDirty = false;
  formRegenBtn.hidden = true;
  void refreshPreview();
});
formRevealBtn.addEventListener("click", () => {
  const dir = formValues["out"] || formValues["dir"] || "";
  if (!dir) {
    toast("这个动作没有输出目录参数");
    return;
  }
  void invoke("open_hit", { target: dir, title: dir, action: "open", kind: "dir" });
});
cmdEl.addEventListener("input", () => {
  cmdDirty = true;
  formRegenBtn.hidden = false;
});

document.addEventListener("mousedown", (event) => {
  const target = event.target as HTMLElement | null;
  // 窗口内外空白都不再关闭窗口：保持置顶，方便复制内容再粘回来。
  // 收起只靠 Esc / Alt+Space / 中键。
  void target;
});

// 按住顶栏空白处拖动窗口（输入框/按钮上不触发）
bar.addEventListener("mousedown", (event) => {
  if (event.button !== 0) return;
  const target = event.target as HTMLElement;
  if (target.closest("input, button, textarea, a, select")) return;
  void getCurrentWindow().startDragging();
});

// 中键拖拽（按住中键移动超过 6px）：窗口跟着光标走，相当于「把窗口拖到那儿」
let middleDrag = { active: false, startX: 0, startY: 0, moved: false };

list.addEventListener("mousedown", (event) => {
  if (event.button !== 1) return;
  middleDrag.active = true;
  middleDrag.startX = event.screenX;
  middleDrag.startY = event.screenY;
  middleDrag.moved = false;
});

window.addEventListener("mousemove", (event) => {
  if (!middleDrag.active) return;
  const dx = event.screenX - middleDrag.startX;
  const dy = event.screenY - middleDrag.startY;
  if (!middleDrag.moved && Math.abs(dx) < 6 && Math.abs(dy) < 6) return;
  if (!middleDrag.moved) {
    middleDrag.moved = true;
    void getCurrentWindow().startDragging();
  }
});

window.addEventListener("mouseup", (event) => {
  if (event.button === 1) middleDrag.active = false;
});

q.addEventListener("input", () => {
  if (mode !== "search") mode = "search";
  schedule();
});

list.addEventListener("click", (event) => {
  const row = (event.target as HTMLElement).closest<HTMLElement>(".row");
  if (!row) return;
  if (mode === "tasks") {
    const index = Array.from(list.children).indexOf(row);
    if (index >= 0) {
      taskIndex = index;
      void activateTask(index);
    }
    return;
  }
  if (mode === "actions") {
    const index = Array.from(list.children).indexOf(row);
    if (index >= 0) {
      actionIndex = index;
      void runAction();
    }
    return;
  }
  const index = Number(row.dataset.index ?? "-1");
  if (index >= 0) void activate(index);
});

document.addEventListener("keydown", (event) => {
  if (event.isComposing) return;

  if (event.altKey && event.code === "Space") {
    // 钩子通常会吞掉这个组合键；这里兜底处理"钩子没截到但 WebView 收到了"的情况
    event.preventDefault();
    void invoke("hide_window");
    return;
  }

  if (mode === "form") {
    if (event.key === "Escape") {
      event.preventDefault();
      closeForm();
    } else if (event.key === "Enter" && event.ctrlKey) {
      event.preventDefault();
      void runForm();
    }
    return;
  }

  if (mode === "tasks") {
    if (event.key === "Escape") {
      event.preventDefault();
      closeTasks();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      if (taskRows.length) {
        taskIndex = (taskIndex + 1) % taskRows.length;
        renderTasks();
      }
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      if (taskRows.length) {
        taskIndex = (taskIndex - 1 + taskRows.length) % taskRows.length;
        renderTasks();
      }
    } else if (event.key === "Enter") {
      event.preventDefault();
      void activateTask();
    } else if (event.key === "t" || event.key === "T") {
      event.preventDefault();
      void attachTask();
    } else if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      void stopTask();
    }
    return;
  }

  // 快速粘贴列表：↑↓ 或点选，回车复制，Del 删除
  if (mode === "search" && q.value.trim().toLowerCase().replace(/[：]/g, ":") in { clip: 1, 粘贴: 1, 剪切板: 1, 剪贴板: 1 }) {
    if (event.key === "Delete" || event.key === "Backspace") {
      const hit = hits[selected];
      if (hit?.kind === "clip") {
        event.preventDefault();
        void invoke("clip_remove", { id: hit.target })
          .then(() => {
            toast("已删除");
            void run();
          })
          .catch((error) => toast(String(error)));
        return;
      }
    }
  }

  if (mode === "output") {
    if (event.key === "Escape") {
      event.preventDefault();
      closeOutput();
    }
    return;
  }

  if (mode === "actions") {
    if (event.key === "Escape") {
      event.preventDefault();
      closeActions();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      actionIndex = (actionIndex + 1) % actionItems.length;
      render();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      actionIndex = (actionIndex - 1 + actionItems.length) % actionItems.length;
      render();
    } else if (event.key === "Enter" && !event.ctrlKey) {
      event.preventDefault();
      void runAction();
    }
    return;
  }

  if (event.ctrlKey && event.key.toLowerCase() === "k") {
    event.preventDefault();
    openActions();
    return;
  }

  switch (event.key) {
    case "ArrowDown":
      event.preventDefault();
      move(1);
      break;
    case "ArrowUp":
      event.preventDefault();
      move(-1);
      break;
    case "PageDown":
      event.preventDefault();
      move(8);
      break;
    case "PageUp":
      event.preventDefault();
      move(-8);
      break;
    case "Enter": {
      event.preventDefault();
      const hit = hits[selected];
      if (!hit) break;
      if (event.ctrlKey && event.shiftKey) {
        if (/\.(exe|bat|cmd|msc|cpl)$/i.test(hit.target)) void openHit(hit, "admin");
        else toast("该项目不支持提权运行");
      } else if (event.ctrlKey) {
        void openHit(hit, "reveal");
      } else {
        void activate();
      }
      break;
    }
    case "Tab":
    case "F1":
      event.preventDefault();
      togglePreview();
      break;
    case "Escape":
      event.preventDefault();
      if (previewOpen) {
        previewOpen = false;
        render();
      } else {
        void invoke("hide_window");
      }
      break;
    default:
      break;
  }
});

void listen("gsh://shown", () => {
  // 再次唤起时保留上次的页面和输入：不再 reset
  void loadStats();
  if (mode === "search") {
    if (!hits.length && !q.value.trim()) void run();
    q.focus();
    return;
  }
  const active = document.activeElement as HTMLElement | null;
  if (active && active !== document.body && active !== document.documentElement) {
    active.focus();
    return;
  }
  if (mode === "form") {
    formEl.setAttribute("tabindex", "-1");
    formEl.focus();
  }
});
void listen("gsh://index-start", () => {
  void loadStats();
});
void listen("gsh://index", () => {
  void loadStats();
  if (mode === "search") void run();
});

void (async () => {
  await loadStats();
  await run();
  q.focus();
})();
