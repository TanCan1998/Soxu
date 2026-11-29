/**
 * 最小 CDP（Chrome DevTools Protocol）客户端：WebSocket 帧手写 + 事件分发（Issue #264）。
 *
 * 与 `desktop-preview-verify.mjs` / `viewport-matrix.mjs` 里的那两份实现的关系：
 * 那两份是「只发命令、忽略事件」的一次性脚本内联版本；真实 Daemon 验收需要**接收**
 * CDP 事件（`Network.webSocketFrameReceived`、`Network.responseReceived` 等）来证明
 * 握手与事件真的过线，因此这里抽出一个带头事件分发的可复用客户端。
 * 已有脚本保持原样不动，避免回归 #247 的既有证据口径。
 *
 * 零新增依赖：只用 Node 内置 net/http/crypto。
 */

import { randomBytes } from "node:crypto";
import { accessSync } from "node:fs";
import { get as httpGet } from "node:http";
import { connect } from "node:net";

export const BROWSER_CANDIDATES = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
  "/usr/bin/microsoft-edge",
  "/usr/bin/microsoft-edge-stable",
  "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
];

/** 解析浏览器可执行文件：显式路径必须存在，否则返回 null（不做 exit，由调用方决定降级方式）。 */
export function findBrowserExecutable(explicit) {
  const isExecutable = (p) => {
    try {
      accessSync(p);
      return true;
    } catch {
      return false;
    }
  };
  if (explicit) return isExecutable(explicit) ? explicit : null;
  return BROWSER_CANDIDATES.find(isExecutable) ?? null;
}

/** 进程存活探测（`signal 0` 只探测不传递）。 */
export function isProcessAlive(pid) {
  if (!pid) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** 轮询直到 `probe()` 返回真值；超时返回 null（不抛异常，交由调用方判定）。 */
export async function waitFor(probe, { timeoutMs = 10000, intervalMs = 150, label = "条件" } = {}) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const value = await probe();
    if (value) return value;
    await sleep(intervalMs);
  }
  throw new Error(`等待超时（${timeoutMs}ms）：${label}`);
}

export function httpJson(url, timeoutMs = 3000) {
  return new Promise((resolve, reject) => {
    const req = httpGet(url, { timeout: timeoutMs, family: 0 }, (resp) => {
      let body = "";
      resp.on("data", (chunk) => (body += chunk));
      resp.on("end", () => {
        try {
          resolve(JSON.parse(body));
        } catch {
          resolve({ __raw: body.slice(0, 40) });
        }
      });
    });
    req.on("timeout", () => req.destroy(new Error("timeout")));
    req.on("error", reject);
  });
}

/** 最小 WebSocket 客户端（客户端帧必须 MASK；CDP 只发文本帧）。 */
export class MinimalWs {
  constructor(socket) {
    this.socket = socket;
    this.buffer = Buffer.alloc(0);
    this.waiters = [];
    socket.on("data", (chunk) => {
      this.buffer = Buffer.concat([this.buffer, chunk]);
      this.drain();
    });
  }

  drain() {
    while (this.waiters.length > 0) {
      const frame = this.readFrame();
      if (!frame) return;
      this.waiters.shift()(frame);
    }
  }

  readFrame() {
    const buf = this.buffer;
    if (buf.length < 2) return null;
    const opcode = buf[0] & 0x0f;
    let len = buf[1] & 0x7f;
    let offset = 2;
    if (len === 126) {
      if (buf.length < 4) return null;
      len = buf.readUInt16BE(2);
      offset = 4;
    } else if (len === 127) {
      if (buf.length < 10) return null;
      len = Number(buf.readBigUInt64BE(2));
      offset = 10;
    }
    if (buf.length < offset + len) return null;
    const payload = buf.subarray(offset, offset + len);
    this.buffer = buf.subarray(offset + len);
    if (opcode === 0x8) return { opcode, text: null };
    if (opcode === 0x9) {
      this.sendRaw(Buffer.from(payload), 0x8a);
      return this.readFrame();
    }
    return { opcode, text: payload.toString("utf8") };
  }

  sendRaw(payload, firstByte = 0x81) {
    const mask = randomBytes(4);
    const len = payload.length;
    let header;
    if (len < 126) {
      header = Buffer.from([firstByte, 0x80 | len]);
    } else if (len < 65536) {
      header = Buffer.alloc(4);
      header[0] = firstByte;
      header[1] = 0x80 | 126;
      header.writeUInt16BE(len, 2);
    } else {
      header = Buffer.alloc(10);
      header[0] = firstByte;
      header[1] = 0x80 | 127;
      header.writeBigUInt64BE(BigInt(len), 2);
    }
    const masked = Buffer.from(payload);
    for (let i = 0; i < masked.length; i += 1) masked[i] ^= mask[i % 4];
    this.socket.write(Buffer.concat([header, mask, masked]));
  }

  sendText(text) {
    this.sendRaw(Buffer.from(text, "utf8"));
  }

  nextMessage() {
    return new Promise((resolve) => {
      this.waiters.push(resolve);
      this.drain();
    });
  }
}

export async function openWs(wsUrl) {
  const url = new URL(wsUrl);
  const socket = connect({ host: url.hostname, port: Number(url.port) }, () => {
    const key = randomBytes(16).toString("base64");
    socket.write(
      `GET ${url.pathname}${url.search} HTTP/1.1\r\n` +
        `Host: ${url.hostname}:${url.port}\r\n` +
        `Upgrade: websocket\r\nConnection: Upgrade\r\n` +
        `Sec-WebSocket-Key: ${key}\r\nSec-WebSocket-Version: 13\r\n\r\n`,
    );
  });
  let ws = null;
  await new Promise((resolve, reject) => {
    let header = Buffer.alloc(0);
    const onData = (chunk) => {
      header = Buffer.concat([header, chunk]);
      if (header.includes("\r\n\r\n")) {
        socket.off("data", onData);
        if (!header.toString("latin1").startsWith("HTTP/1.1 101")) {
          reject(new Error("WebSocket 握手失败"));
          return;
        }
        const rest = header.subarray(header.indexOf("\r\n\r\n") + 4);
        ws = new MinimalWs(socket);
        if (rest.length > 0) ws.buffer = Buffer.from(rest);
        resolve(ws);
      }
    };
    socket.on("data", onData);
    socket.on("error", reject);
  });
  return ws;
}

/** 带事件分发的 CDP 会话。 */
export class CdpClient {
  constructor(ws) {
    this.ws = ws;
    this.nextId = 0;
    this.pending = new Map();
    this.listeners = new Set();
    this.connectionError = null;
    this.loopDone = this.loop();
  }

  static async attach(webSocketDebuggerUrl) {
    const ws = await openWs(webSocketDebuggerUrl);
    return new CdpClient(ws);
  }

  async loop() {
    for (;;) {
      const message = await this.ws.nextMessage();
      if (message.text === null) {
        this.fail(new Error("CDP 连接已关闭"));
        return;
      }
      let parsed;
      try {
        parsed = JSON.parse(message.text);
      } catch {
        continue;
      }
      if (typeof parsed.id === "number") {
        const pending = this.pending.get(parsed.id);
        if (!pending) continue;
        this.pending.delete(parsed.id);
        if (parsed.error) pending.reject(new Error(`${pending.method}: ${parsed.error.message}`));
        else pending.resolve(parsed.result ?? {});
        continue;
      }
      for (const listener of this.listeners) {
        try {
          listener(parsed);
        } catch {
          // 事件处理器异常不得中断 CDP 读循环
        }
      }
    }
  }

  fail(error) {
    this.connectionError = error;
    for (const pending of this.pending.values()) pending.reject(error);
    this.pending.clear();
  }

  on(listener) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  call(method, params = {}) {
    if (this.connectionError) return Promise.reject(this.connectionError);
    this.nextId += 1;
    const id = this.nextId;
    this.ws.sendText(JSON.stringify({ id, method, params }));
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject, method });
    });
  }

  /** `Runtime.evaluate` 的便捷封装：页面异常直接抛出，避免把 undefined 当成结果。 */
  async evaluate(expression) {
    const { result, exceptionDetails } = await this.call("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
      userGesture: true,
    });
    if (exceptionDetails) {
      throw new Error(
        `页面脚本异常: ${exceptionDetails.text} ${exceptionDetails.exception?.description ?? ""}`,
      );
    }
    return result.value;
  }

  /** CDP 真实鼠标左键点击（产生 pointerdown/mousedown/focus/click 完整序列）。 */
  async clickAt(x, y) {
    const base = { x, y, button: "left", buttons: 1, clickCount: 1, pointerType: "mouse" };
    await this.call("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x,
      y,
      button: "none",
      buttons: 0,
      pointerType: "mouse",
    });
    await this.call("Input.dispatchMouseEvent", { type: "mousePressed", ...base });
    await this.call("Input.dispatchMouseEvent", { type: "mouseReleased", ...base, buttons: 0 });
  }

  /** 取元素可点击中心点并真实点击；元素不存在或尺寸为零时抛错。 */
  async clickElement(expression) {
    const point = await this.evaluate(`(() => {
      const el = ${expression};
      if (!el) throw new Error('目标元素不存在');
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) throw new Error('目标元素尺寸为零');
      const x = Math.round(r.x + r.width / 2);
      const y = Math.round(r.y + r.height / 2);
      const hit = document.elementFromPoint(x, y);
      return {
        x, y,
        tag: el.tagName,
        text: (el.textContent || '').trim().slice(0, 24),
        hit: hit ? (hit === el || el.contains(hit) || hit.contains(el)) : false,
      };
    })()`);
    await this.clickAt(point.x, point.y);
    return point;
  }

  close() {
    this.ws.socket.destroy?.();
  }
}
