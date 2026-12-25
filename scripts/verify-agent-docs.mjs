import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { posix as path } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const moduleBudget = { lines: 30, bytes: 2400 };
const docsBudget = { lines: 45, bytes: 3600 };
const budgets = new Map([
  ["AGENTS.md", { lines: 65, bytes: 6000 }],
  ["crates/soxu-ui/AGENTS.md", moduleBudget],
  ["crates/soxu-desktop/AGENTS.md", moduleBudget],
  ["apps/mobile-web/AGENTS.md", moduleBudget],
  ["docs/AGENTS.md", docsBudget],
  ["docs/ops/AGENTS.md", docsBudget],
  ["docs/ops/HANDOFF.md", { lines: 40, bytes: 4000 }],
  ["docs/ops/PROGRESS.md", { lines: 80, bytes: 10000 }],
  ["docs/ops/DECISIONS.md", { lines: 55, bytes: 6000 }],
  ["docs/ops/LESSONS.md", { lines: 45, bytes: 6000 }],
]);

function git(...args) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 });
}

const files = new Set(
  git("ls-files", "-z", "--cached", "--others", "--exclude-standard")
    .split("\0")
    .filter(Boolean),
);
for (const deleted of git("ls-files", "--deleted", "-z").split("\0")) files.delete(deleted);
const targets = new Set(files);
const documents = new Map();
const errors = [];
let links = 0;

function parseDocument(source) {
  const headings = new Set();
  const references = [];
  let fence = "";
  for (const [index, line] of source.split("\n").entries()) {
    if (fence) {
      if (line.trim().startsWith(fence) && /^(\x60+|~+)$/.test(line.trim())) fence = "";
      continue;
    }
    const marker = line.match(/^\s*(\x60{3,}|~{3,})/);
    if (marker) {
      fence = marker[1];
      continue;
    }
    const heading = line.match(/^#{1,6}\s+(.+)/);
    if (heading) {
      const base = heading[1].trim().toLowerCase()
        .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
        .replace(/[^\p{L}\p{N}\p{M}_ -]/gu, "")
        .replaceAll(" ", "-");
      let slug = base;
      let suffix = 0;
      while (headings.has(slug)) slug = base + "-" + ++suffix;
      headings.add(slug);
    }
    const prose = line.replace(/(\x60+).*?\1/g, "");
    const destinations = /\]\(\s*(?:<([^>]+)>|((?:[^\s()]|\([^()]*\))+))|^\s{0,3}\[[^\]]+\]:\s+(?:<([^>]+)>|(\S+))/g;
    for (const match of prose.matchAll(destinations)) {
      const target = match.slice(1).find(Boolean);
      if (!/^(?:[a-z][\w+.-]*:|\/\/)/i.test(target)) {
        references.push({ target, line: index + 1 });
      }
    }
  }
  return { source, headings, references, edges: new Set() };
}

for (const file of files) {
  for (let dir = path.dirname(file); dir !== "."; dir = path.dirname(dir)) targets.add(dir);
  if (!file.endsWith(".md")) continue;
  const source = readFileSync(path.join(root, file), "utf8");
  if (path.basename(file) === "CLAUDE.md" && !files.has(path.join(path.dirname(file), "AGENTS.md"))) {
    errors.push(file + " 缺少同目录 AGENTS.md");
  }
  documents.set(file, parseDocument(source));
  if (path.basename(file) === "AGENTS.md" && !budgets.has(file)) {
    errors.push(file + " 未登记预算");
  }
}

function managedBlock(body) {
  const markers = [...body.matchAll(/^<!-- aoci:(begin|end) -->\r?$/gm)];
  if (markers.length !== 2 || markers[0][1] !== "begin" || markers[1][1] !== "end") {
    throw new Error("根指令 AOCI 托管标记缺失、重复或顺序错误");
  }
  return body.slice(markers[0].index, markers[1].index + markers[1][0].length);
}

for (const [file, budget] of budgets) {
  let body = documents.get(file)?.source;
  if (!body?.trim()) {
    errors.push(file + " 缺失或为空");
    continue;
  }
  if (file === "AGENTS.md") {
    const managed = managedBlock(body);
    if (managed !== managedBlock(git("show", "HEAD:AGENTS.md"))) {
      errors.push("AOCI 托管区与 HEAD 不一致");
    }
    body = body.replace(managed, "").replace(/\n$/, "");
    console.log("根手写区 %d 字节，托管区 %d 字节（不含末尾换行）", Buffer.byteLength(body), Buffer.byteLength(managed));
  }
  body = body.replaceAll("\r\n", "\n");
  const lines = body.replace(/\n$/, "").split("\n").length;
  const bytes = Buffer.byteLength(body);
  if (lines > budget.lines || bytes > budget.bytes) {
    errors.push(file + " 超出预算，实测 " + lines + " 行、" + bytes + " 字节");
  }
  if (file === "docs/ops/LESSONS.md" && (body.match(/^\| \[L-\d+\]/gm) ?? []).length > 25) {
    errors.push(file + " 活跃经验超过 25 条");
  }
  if (path.basename(file) === "AGENTS.md") {
    const bridge = path.join(path.dirname(file), "CLAUDE.md");
    const entry = documents.get(bridge);
    if (!entry || !/^@AGENTS\.md\r?\n?$/.test(entry.source)) {
      errors.push(bridge + " 必须单行导入 @AGENTS.md");
    } else {
      entry.edges.add(file);
    }
  }
}

for (const [file, document] of documents) {
  for (const { target, line } of document.references) {
    links++;
    const location = file + ":" + line + " " + target;
    let destination;
    let fragment;
    try {
      const [raw, anchor = ""] = target.split(/#(.*)/s);
      destination = decodeURIComponent(raw.split("?")[0]);
      fragment = decodeURIComponent(anchor);
    } catch {
      errors.push(location + " URL 编码无效");
      continue;
    }
    const resolved = destination
      ? path.join(path.dirname(file), destination).replace(/\/$/, "")
      : file;
    if (!targets.has(resolved) || destination.startsWith("/") || destination.includes("\\")) {
      errors.push(location + " 本地目标缺失或路径错误");
      continue;
    }
    const linked = documents.get(resolved);
    if (/^L\d+(?:C\d+)?(?:-L?\d+)?$/i.test(fragment)) {
      errors.push(location + " 请改用稳定标题");
    } else if (fragment && linked && !linked.headings.has(fragment)) {
      errors.push(location + " 未找到标题锚点");
    }
    if (linked && file !== resolved) document.edges.add(resolved);
  }
}

const visiting = new Set();
const visited = new Set();
function visit(file) {
  if (visiting.has(file)) {
    const chain = [...visiting];
    errors.push("循环引用 " + [...chain.slice(chain.indexOf(file)), file].join(" → "));
    return;
  }
  if (visited.has(file)) return;
  visiting.add(file);
  for (const child of documents.get(file).edges) visit(child);
  visiting.delete(file);
  visited.add(file);
}

if (documents.has("AGENTS.md")) visit("AGENTS.md");
for (const file of documents.keys()) {
  if (["AGENTS.md", "SKILL.md"].includes(path.basename(file)) && !visited.has(file)) {
    errors.push("根指令无法路由到 " + file);
  }
}
for (const file of documents.keys()) visit(file);

console.log("文档 %d 份，相对引用 %d 处，问题 %d 项", documents.size, links, errors.length);
for (const error of errors) console.error(error);
if (errors.length) process.exitCode = 1;
