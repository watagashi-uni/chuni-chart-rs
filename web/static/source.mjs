// SPDX-License-Identifier: AGPL-3.0-only
export const maxBytes = 20 * 1024 * 1024;

export function chartURL(input, origin) {
  let url;
  try {
    url = new URL(input.trim());
  } catch {
    throw new Error("请粘贴完整的 HTTPS 链接。");
  }
  if (url.username || url.password || (url.protocol !== "https:" && !(url.protocol === "http:" && url.origin === origin))) {
    throw new Error("仅支持不含账号密码的 HTTPS 链接。");
  }
  if (url.hostname === "github.com" || url.hostname === "www.github.com") {
    const match = url.pathname.match(/^\/([^/]+\/[^/]+)\/(?:blob|raw)\/(.+\/.+)$/);
    if (!match) throw new Error("请打开 GitHub 中的 C2S 文件，再复制它的地址。");
    url = new URL("https://raw.githubusercontent.com/" + match[1] + "/" + match[2]);
  }
  url.hash = "";
  return url;
}

export async function getText(source, signal) {
  const message = "文件超过 20 MiB，请换一份较小的 C2S。";
  if (source instanceof Blob) {
    if (source.size > maxBytes) throw new Error(message);
    return source.text();
  }
  const response = await fetch(source, { signal, credentials: "omit", referrerPolicy: "no-referrer" });
  if (!response.ok) throw new Error(`下载失败（HTTP ${response.status}），请检查文件是否公开、地址是否正确。`);
  if (Number(response.headers.get("Content-Length")) > maxBytes) {
    await response.body?.cancel();
    throw new Error(message);
  }
  if (!response.body) throw new Error("该链接返回了空文件。");
  const reader = response.body.getReader();
  let size = 0, text = "";
  const decoder = new TextDecoder();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if ((size += value.byteLength) > maxBytes) {
      await reader.cancel();
      throw new Error(message);
    }
    text += decoder.decode(value, { stream: true });
  }
  return text + decoder.decode();
}

export function details(text, filename) {
  const diff = filename.match(/_(easy|normal|hard|expert|master|append)\.c2s$/i)?.[1]?.toUpperCase();
  const value = Number(text.match(/^LEVEL[ \t]+(\d+(?:\.\d+)?)/m)?.[1]);
  const level = Number.isFinite(value) && value > 0 ? "Lv. " + value : "";
  return { diff, label: [diff, level].filter(Boolean).join("  ") };
}
