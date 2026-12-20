// SPDX-License-Identifier: AGPL-3.0-only
import { chartURL, details, getText } from "./source.mjs";

const el = id => document.getElementById(id);
const view = el("viewport"), strip = el("strip"), panel = el("panel");
const address = el("address"), position = el("position"), bar = el("measure");
const modes = document.querySelectorAll("[data-mode]");
const params = new URLSearchParams(location.search);
const fragment = new URLSearchParams(location.hash.slice(1));
const option = key => fragment.get(key) ?? params.get(key);
const clamp = (n, min, max) => Math.min(Math.max(n, min), max);
const tileSize = 4;
let mode = ["judge", "early"].includes(option("mode")) ? option("mode") : "normal";
let divisions = option("divisions") !== "0";
let current, retry, timer, drag;
el("divisions").checked = divisions;

function notify(message) {
  const box = el("notice");
  box.textContent = message;
  box.hidden = false;
  clearTimeout(timer);
  timer = setTimeout(() => box.hidden = true, 3200);
}

function loadState(title, detail = "", failed = false) {
  el("message").hidden = false;
  el("spinner").hidden = failed;
  el("recovery").hidden = !failed;
  el("status").textContent = title;
  el("detail").textContent = detail;
}

// One worker per input. Closing it also frees its Wasm heap and cancels
// stale work when a second link is opened or a new file is dropped.
class Renderer {
  worker = new Worker(new URL("./draw.js", import.meta.url), { type: "module" });
  pending = new Map();
  serial = 0;
  constructor() {
    this.worker.onmessage = ({ data }) => {
      const job = this.pending.get(data.id);
      if (!job) return;
      clearTimeout(job.timeout);
      this.pending.delete(data.id);
      if (data.error) job.reject(new Error(data.error));
      else job.resolve(data.info ?? data.bytes);
    };
    this.worker.onerror = () => this.close("绘图程序加载失败，请刷新页面重试。");
  }
  send(operation, extra = {}) {
    const id = ++this.serial;
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => this.close("绘图超时，请检查文件或重试。"), 45000);
      this.pending.set(id, { resolve, reject, timeout });
      this.worker.postMessage({ id, operation, mode, divisions, ...extra });
    });
  }
  close(reason = "已取消") {
    this.worker.terminate();
    for (const job of this.pending.values()) {
      clearTimeout(job.timeout);
      job.reject(new Error(reason));
    }
    this.pending.clear();
  }
}

function discard(sheet) {
  sheet.abort.abort();
  sheet.renderer?.close();
  clearTiles(sheet);
}

function clearTiles(sheet) {
  sheet.revision++;
  for (const image of sheet.tiles.values()) URL.revokeObjectURL(image.src);
  sheet.tiles.clear();
  strip.classList.remove("target");
  strip.replaceChildren();
}

function pageTitle(title) {
  el("title").textContent = title;
  el("title").title = title;
  document.title = title + " · C2S 谱面预览";
}

function describe(sheet, text) {
  const { bpms, duration, measures } = sheet.info;
  const { diff, label } = details(text, sheet.filename);
  pageTitle(sheet.title);
  el("level").hidden = !label;
  el("level").textContent = label;
  el("level").dataset.diff = diff || "";
  const bpm = v => Number(v.toFixed(2));
  const low = bpm(Math.min(...bpms)), high = bpm(Math.max(...bpms));
  el("bpm").textContent = (low === high ? low : low + "–" + high) + " BPM";
  const seconds = Math.round(duration);
  el("duration").textContent = Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
  el("measures").textContent = Math.max(measures.length, 1) + " 小节";
  el("raw").hidden = !sheet.url;
  if (sheet.url) el("raw").href = sheet.url;
  else el("raw").removeAttribute("href");
  el("info").hidden = false;
  bar.max = Math.max(0, measures.length - 1);
  el("last").textContent = "/ " + bar.max;
  el("download").disabled = false;
  el("share").disabled = !sheet.url;
  el("share").title = sheet.url ? "复制当前预览链接" : "本地文件仅在本机打开";
}

function failure(sheet, error) {
  if (sheet !== current) return;
  discard(sheet);
  current = null;
  pageTitle("无法打开谱面");
  el("download").disabled = el("share").disabled = el("info").hidden = el("level").hidden = true;
  let detail = error.message || String(error);
  if (error.name === "TypeError" && /fetch|network|load failed/i.test(detail)) {
    detail = "请检查网络与链接。若来源不允许跨域读取（CORS），可以下载后打开本地文件。";
  }
  if (/missing initial BPM|empty chart|numeric field/i.test(detail)) {
    detail = "文件没有有效的 BPM 或音符，请确认链接返回的是 C2S 文本。";
  }
  loadState("载入失败", detail, true);
}

async function load(source, title = "", start = 0) {
  if (current) discard(current);
  retry = () => load(source, title, start);
  const sheet = current = {
    abort: new AbortController(), tiles: new Map(), revision: 0, scale: 1,
    busy: false,
  };
  loadState("正在读取谱面…");
  pageTitle("载入中");
  el("info").hidden = el("level").hidden = el("notice").hidden = true;
  el("download").disabled = el("share").disabled = true;
  const timeout = setTimeout(() => sheet.abort.abort(), 25000);
  try {
    if (typeof source === "string") {
      address.value = source === example ? "" : source;
      sheet.url = chartURL(source, location.origin);
      const leaf = sheet.url.pathname.split("/").pop();
      try { sheet.filename = decodeURIComponent(leaf); } catch { sheet.filename = leaf; }
    } else {
      sheet.filename = source.name;
      address.value = "";
    }
    sheet.title = title.trim().slice(0, 140) || sheet.filename.replace(/\.c2s$/i, "") || "C2S";
    const text = await getText(sheet.url ?? source, sheet.abort.signal);
    if (sheet !== current) return;
    clearTimeout(timeout);
    loadState("正在绘制谱面…");
    sheet.renderer = new Renderer();
    sheet.info = await sheet.renderer.send("load", { text });
    if (sheet !== current) return;
    describe(sheet, text);
    resize(1, start);
  } catch (e) {
    failure(sheet, e.name === "AbortError" ? new Error("读取超时，请检查网络或使用本地文件。") : e);
  } finally {
    clearTimeout(timeout);
  }
}

function resize(scale = current?.scale, start) {
  const s = current;
  if (!s?.info || !view.clientHeight) return;
  const x = s.width ? view.scrollLeft / s.width : 0;
  const y = s.height ? (view.scrollTop + view.clientHeight / 2) / s.height : 0.5;
  s.scale = clamp(Math.round(scale * 10) / 10, 1, 4);
  s.height = view.clientHeight * s.scale;
  s.width = s.height / s.info.height * s.info.width;
  strip.style.width = s.width * s.info.starts.length + "px";
  strip.style.height = s.height + "px";
  view.scrollLeft = x * s.width;
  view.scrollTop = y * s.height - view.clientHeight / 2;
  el("fit").textContent = Math.round(s.scale * 100) + "%";
  el("minus").disabled = s.scale === 1;
  el("plus").disabled = s.scale === 4;
  if (start !== undefined) jump(start, Number(start) > 0);
  else update();
}

function jump(value, mark = true) {
  if (!current?.info) return;
  const measure = clamp(Math.floor(Number(value)) || 0, 0, Number(bar.max));
  const column = current.info.measures[measure] || 0;
  const count = current.info.starts.length;
  view.scrollLeft = column * current.width;
  if (mark) {
    strip.style.setProperty("--target-x", (column / count * 100) + "%");
    strip.style.setProperty("--target-width", (100 / count) + "%");
    strip.classList.remove("target");
    void strip.offsetWidth;
    strip.classList.add("target");
    current.focus = { measure, left: view.scrollLeft };
  }
  update();
}

function update() {
  const s = current;
  if (!s?.info || !s.width) return;
  const max = Math.max(0, view.scrollWidth - view.clientWidth);
  const left = clamp(view.scrollLeft, 0, max);
  el("prev").disabled = left <= 0.5;
  el("next").disabled = left >= max - 0.5;
  position.disabled = !max;
  position.value = max ? Math.round(1000 * left / max) : 0;
  position.style.setProperty("--progress", position.value / 10 + "%");
  const first = Math.floor((left + 0.6) / s.width);
  let m = s.info.measures.findIndex(column => column >= first);
  if (m < 0) m = Number(bar.max);
  if (s.focus && Math.abs(s.focus.left - left) > 1) s.focus = null;
  if (s.focus) m = s.focus.measure;
  s.at = m;
  if (document.activeElement !== bar) bar.value = m;
  paint(s, first, Math.ceil((left + view.clientWidth) / s.width));
}

// Render visible columns first, then one strip on either side. Keep a
// bounded cache so a long chart never needs one huge decoded image.
async function paint(s, first, end) {
  if (s.busy) return;
  const count = s.info.starts.length;
  const a = Math.floor(first / tileSize) * tileSize;
  const b = Math.min(count, end);
  for (const [index, image] of s.tiles) {
    if (index < a - 2 * tileSize || index >= b + 2 * tileSize) {
      URL.revokeObjectURL(image.src);
      image.remove();
      s.tiles.delete(index);
    }
  }
  const queue = [];
  for (let i = a; i < b; i += tileSize) queue.push(i);
  queue.push(Math.ceil(b / tileSize) * tileSize, a - tileSize);
  const start = queue.find(i => i >= 0 && i < count && !s.tiles.has(i));
  if (start === undefined) return;
  const revision = s.revision;
  s.busy = true;
  try {
    const end = Math.min(count, start + tileSize);
    const bytes = await s.renderer.send("strip", { start, end });
    if (current !== s || revision !== s.revision) return;
    const image = new Image();
    image.alt = `谱面第 ${start + 1} 至 ${end} 列`;
    image.style.left = start / count * 100 + "%";
    image.style.width = (end - start) / count * 100 + "%";
    image.src = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
    s.tiles.set(start, image);
    await image.decode();
    if (current !== s || revision !== s.revision) return;
    strip.append(image);
    el("message").hidden = true;
  } catch (error) {
    if (revision === s.revision) failure(s, error);
  } finally {
    s.busy = false;
    if (current === s) update();
  }
}

function redraw() {
  for (const button of modes) button.setAttribute("aria-pressed", String(button.dataset.mode === mode));
  if (!current?.info) return;
  clearTiles(current);
  update();
}

function step(direction) {
  if (!current?.info) return;
  const width = current.width;
  const columns = Math.max(1, Math.floor(view.clientWidth / width));
  view.scrollLeft += direction * width * columns;
  update();
}

function shareURL(s) {
  const url = new URL(location.pathname, location.origin);
  const options = new URLSearchParams({ url: s.url.href, title: s.title });
  if (s.at > 0) options.set("m", s.at);
  if (mode !== "normal") options.set("mode", mode);
  if (!divisions) options.set("divisions", "0");
  url.hash = options.toString();
  return url.href;
}

el("share").onclick = async () => {
  if (!current?.url) return;
  const link = shareURL(current);
  try {
    await navigator.clipboard.writeText(link);
    notify("已复制当前预览链接");
  } catch {
    window.prompt("复制当前预览链接", link);
  }
};

el("download").onclick = async () => {
  const s = current;
  if (!s?.info) return;
  el("download").disabled = true;
  const snapshot = mode;
  notify("正在生成整谱 PNG…");
  try {
    const bytes = await s.renderer.send("save");
    if (current !== s) return;
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
    link.download = (s.filename.replace(/\.c2s$/i, "").replace(/[^\p{L}\p{N}_.-]/gu, "_") || "chart") + (snapshot === "normal" ? "" : "-" + snapshot) + ".png";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
    notify("整谱 PNG 已生成");
  } catch (error) {
    if (current === s) notify("无法生成整谱 PNG，" + error.message);
  } finally {
    if (current === s) el("download").disabled = false;
  }
};

address.onfocus = () => address.select();
el("source").onsubmit = event => {
  event.preventDefault();
  const url = address.value.trim();
  if (!url) return;
  const initial = new URL(location.pathname, location.origin);
  initial.hash = new URLSearchParams({ url }).toString();
  history.replaceState(null, "", initial);
  load(url);
};
function openFile(file) {
  if (!file) return;
  history.replaceState(null, "", location.pathname);
  load(file);
}
el("open").onclick = () => el("file").click();
el("file").onchange = event => {
  openFile(event.target.files[0]);
  event.target.value = "";
};
el("retry").onclick = () => retry();
window.ondragover = event => {
  if (!event.dataTransfer.types.includes("Files")) return;
  event.preventDefault();
  el("drop").hidden = false;
};
window.ondragleave = event => {
  if (!event.relatedTarget) el("drop").hidden = true;
};
window.ondrop = event => {
  event.preventDefault();
  el("drop").hidden = true;
  openFile(event.dataTransfer.files[0]);
};

el("minus").onclick = () => resize(current?.scale - 0.2);
el("plus").onclick = () => resize(current?.scale + 0.2);
el("fit").onclick = () => resize(1);
el("prev").onclick = () => step(-1);
el("next").onclick = () => step(1);
el("divisions").onchange = event => { divisions = event.target.checked; redraw(); };
for (const button of modes) {
  button.onclick = () => {
    if (mode !== button.dataset.mode) {
      mode = button.dataset.mode;
      redraw();
    }
  };
}
el("full").onclick = async () => {
  if (document.fullscreenElement) await document.exitFullscreen();
  else if (!panel.requestFullscreen || panel.classList.contains("fill")) panel.classList.toggle("fill");
  else {
    try { await panel.requestFullscreen(); }
    catch { panel.classList.add("fill"); }
  }
};
el("jump").onsubmit = e => { e.preventDefault(); bar.blur(); jump(bar.value); };
bar.onfocus = () => bar.select();
position.oninput = () => view.scrollLeft = (view.scrollWidth - view.clientWidth) * position.value / 1000;
view.onscroll = update;
new ResizeObserver(() => resize()).observe(view);
view.onpointerdown = e => {
  if (e.pointerType !== "mouse" || e.button !== 0) return;
  drag = { x: e.clientX + view.scrollLeft, y: e.clientY + view.scrollTop };
  view.setPointerCapture(e.pointerId);
  view.classList.add("grabbing");
};
view.onpointermove = e => {
  if (!drag || !view.hasPointerCapture(e.pointerId)) return;
  view.scrollLeft = drag.x - e.clientX;
  view.scrollTop = drag.y - e.clientY;
};
view.onlostpointercapture = () => {
  drag = null;
  view.classList.remove("grabbing");
};
view.addEventListener("wheel", e => {
  if (!current?.info || e.ctrlKey || e.metaKey || e.deltaX || view.scrollHeight > view.clientHeight + 1) return;
  if (view.scrollWidth <= view.clientWidth) return;
  e.preventDefault();
  view.scrollLeft += e.deltaY * (e.deltaMode === 1 ? 24 : e.deltaMode === 2 ? view.clientWidth : 1);
}, { passive: false });
window.onkeydown = e => {
  if (e.ctrlKey || e.metaKey || e.altKey || e.target.matches("input")) return;
  const action = {
    ArrowLeft: "prev", ArrowRight: "next", "-": "minus", "+": "plus",
    "=": "plus", "0": "fit", f: "full", F: "full",
  }[e.key];
  if (action && typeof action === "string") {
    e.preventDefault();
    el(action).click();
  } else if (e.key === "Escape") panel.classList.remove("fill");
};

redraw();
const source = option("url");
const example = new URL("./example.c2s", location.href).href;
load(source || example,
     source ? (option("title") || "") : "示例谱面", option("m") || 0);
