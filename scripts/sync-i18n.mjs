#!/usr/bin/env node
/**
 * Soxu 三语同源 i18n 生成与防漂移门禁脚本
 *
 * 唯一真相源：`design-system/soxu/i18n/{zh-CN,zh-TW,en-US}.json`
 * 编译产物：
 *   1. `apps/mobile-web/src/lib/i18n.generated.ts`（移动端 Web/PWA）
 *   2. `crates/soxu-desktop/src/i18n_generated.rs`（GPUI 桌面端强类型 `MsgKey`）
 *
 * 校验（两种模式都执行）：
 *   - 三语键集合 100% 对齐，不允许缺键 / 多键；
 *   - 每个键在三种语言中的 `{name}` 占位符集合与顺序完全一致；
 *   - 值必须为非空字符串。
 *
 * 用法：
 *   node scripts/sync-i18n.mjs --write
 *   node scripts/sync-i18n.mjs --check
 */

import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");
const i18nDir = path.join(repoRoot, "design-system", "soxu", "i18n");
const mobileTsPath = path.join(repoRoot, "apps", "mobile-web", "src", "lib", "i18n.generated.ts");
const rustPath = path.join(repoRoot, "crates", "soxu-desktop", "src", "i18n_generated.rs");

const LOCALES = ["zh-CN", "zh-TW", "en-US"];
const PRIMARY_LOCALE = "zh-CN";
const mode = process.argv.includes("--check") ? "check" : "write";
const PLACEHOLDER = /\{([a-zA-Z0-9_]+)\}/g;

function fail(message) {
  console.error(`[i18n:${mode}] ${message}`);
  process.exit(1);
}

function readLocale(locale) {
  const file = path.join(i18nDir, `${locale}.json`);
  if (!fs.existsSync(file)) fail(`缺失真相源文件: design-system/soxu/i18n/${locale}.json`);
  let parsed;
  try {
    parsed = JSON.parse(fs.readFileSync(file, "utf8"));
  } catch (error) {
    fail(`解析 ${locale}.json 失败: ${error.message}`);
  }
  if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
    fail(`${locale}.json 顶层必须是对象`);
  }
  return parsed;
}

function placeholdersOf(value) {
  return [...value.matchAll(PLACEHOLDER)].map((m) => m[1]);
}

const tables = {};
for (const locale of LOCALES) tables[locale] = readLocale(locale);

// ---- 1. 键集合与占位符完备性校验 ----
const primaryKeys = Object.keys(tables[PRIMARY_LOCALE]);
if (primaryKeys.length === 0) fail("zh-CN.json 为空，至少需要一条文案");

for (const locale of LOCALES) {
  const keys = Object.keys(tables[locale]);
  const missing = primaryKeys.filter((k) => !(k in tables[locale]));
  const extra = keys.filter((k) => !(k in tables[PRIMARY_LOCALE]));
  if (missing.length > 0 || extra.length > 0) {
    fail(
      `${locale} 键集合与 ${PRIMARY_LOCALE} 不一致：缺失 [${missing.join(", ")}]；多出 [${extra.join(", ")}]`,
    );
  }
}

for (const key of primaryKeys) {
  if (!/^[a-z0-9]+(\.[a-z0-9_]+)+$/i.test(key)) {
    fail(`非法键名 "${key}"：必须为 aaa.bbb 形式的命名空间键`);
  }
  const reference = placeholdersOf(tables[PRIMARY_LOCALE][key]);
  for (const locale of LOCALES) {
    const value = tables[locale][key];
    if (typeof value !== "string" || value.trim() === "") {
      fail(`${locale} 的 "${key}" 必须为非空字符串`);
    }
    const current = placeholdersOf(value);
    if (current.join(",") !== reference.join(",")) {
      fail(
        `${locale} 的 "${key}" 占位符不一致：期望 [${reference.join(", ")}]，实际 [${current.join(", ")}]`,
      );
    }
  }
}

// ---- 2. 生成移动端 TS ----
const orderedKeys = primaryKeys;

function tsString(value) {
  return JSON.stringify(value);
}

function emitTsTable(locale) {
  const rows = orderedKeys.map((key) => `  ${tsString(key)}: ${tsString(tables[locale][key])},`);
  return [`export const ${tsConstName(locale)} = {`, ...rows, "} as const;"];
}

function tsConstName(locale) {
  return `${locale.replace("-", "_").toUpperCase()}_MESSAGES`;
}

function buildTsDocument() {
  const lines = [
    "/* ==========================================================================",
    " * GENERATED FROM design-system/soxu/i18n/*.json — DO NOT EDIT DIRECTLY.",
    " * Run `node scripts/sync-i18n.mjs --write` to regenerate.",
    " * ========================================================================== */",
    "",
    ...emitTsTable(PRIMARY_LOCALE),
    "",
    "export type GeneratedI18nKey = keyof typeof ZH_CN_MESSAGES;",
    "",
    `export const I18N_LOCALES = [${LOCALES.map(tsString).join(", ")}] as const;`,
    "export type GeneratedLocaleId = (typeof I18N_LOCALES)[number];",
    "",
    "export const I18N_KEYS: readonly GeneratedI18nKey[] = [",
    ...orderedKeys.map((key) => `  ${tsString(key)},`),
    "];",
    "",
  ];

  for (const locale of LOCALES) {
    if (locale === PRIMARY_LOCALE) continue;
    const rows = orderedKeys.map((key) => `  ${tsString(key)}: ${tsString(tables[locale][key])},`);
    lines.push(`export const ${tsConstName(locale)}: Record<GeneratedI18nKey, string> = {`);
    lines.push(...rows);
    lines.push("};");
    lines.push("");
  }
  return lines.join("\n");
}

// ---- 3. 生成桌面端 Rust ----
function rustString(value) {
  return `"${value.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}

function pascalCase(key) {
  return key
    .split(/[._]/)
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("");
}

function byteOrder(a, b) {
  return Buffer.compare(Buffer.from(a, "utf8"), Buffer.from(b, "utf8"));
}

function buildRustDocument() {
  const keys = orderedKeys;
  const variants = keys.map((key) => pascalCase(key));
  const seen = new Set();
  for (const variant of variants) {
    if (seen.has(variant)) fail(`键名转 PascalCase 后冲突: ${variant}`);
    seen.add(variant);
  }

  const lines = [
    "//! GENERATED FROM `design-system/soxu/i18n/*.json` — DO NOT EDIT DIRECTLY.",
    "//!",
    "//! 重新生成：`node scripts/sync-i18n.mjs --write`",
    "//! 漂移校验：`node scripts/sync-i18n.mjs --check`",
    "",
    "/// 内置三语 locale 列表（顺序即真相源声明顺序）。",
    `pub const LOCALES: [&str; ${LOCALES.length}] = [${LOCALES.map(rustString).join(", ")}];`,
    "",
    "/// 强类型文案键：每个键一个变体，`as_str` 返回真相源中的原始 key。",
    "#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]",
    "pub enum MsgKey {",
    ...variants.map((variant) => `    ${variant},`),
    "}",
    "",
    "impl MsgKey {",
    `    /// 全部键（顺序与真相源一致），供完备性单测遍历。`,
    `    pub const ALL: [MsgKey; ${keys.length}] = [`,
    ...variants.map((variant) => `        MsgKey::${variant},`),
    "    ];",
    "",
    "    /// 原始 key 字符串。",
    "    pub fn as_str(&self) -> &'static str {",
    "        match self {",
    ...variants.map((variant, i) => `            MsgKey::${variant} => ${rustString(keys[i])},`),
    "        }",
    "    }",
    "",
    "    /// 由原始 key 反解枚举；未知 key 返回 `None`（旧调用方与动态 key 的安全入口）。",
    "    pub fn from_key(key: &str) -> Option<Self> {",
    "        SORTED_KEYS",
    "            .binary_search_by(|probe| probe.0.cmp(key))",
    "            .ok()",
    "            .and_then(|index| SORTED_KEYS.get(index))",
    "            .map(|entry| entry.1)",
    "    }",
    "}",
    "",
  ];

  const sorted = keys
    .map((key, index) => ({ key, variant: variants[index] }))
    .sort((a, b) => byteOrder(a.key, b.key));

  lines.push(
    `/// 按 key 的 UTF-8 字节序排序的键表，供 \`from_key\` 二分查找（禁止手改顺序）。`,
    `pub const SORTED_KEYS: [(&str, MsgKey); ${sorted.length}] = [`,
    ...sorted.map((entry) => `    (${rustString(entry.key)}, MsgKey::${entry.variant}),`),
    "];",
    "",
  );

  for (const locale of LOCALES) {
    const constName = `${locale.replace("-", "_").toUpperCase()}_MESSAGES`;
    const rows = sorted.map((entry) => `    (${rustString(entry.key)}, ${rustString(tables[locale][entry.key])}),`);
    lines.push(
      `/// ${locale} 文案表（按 key 的 UTF-8 字节序排序）。`,
      `pub const ${constName}: [(&str, &str); ${rows.length}] = [`,
      ...rows,
      "];",
      "",
    );
  }

  lines.push(
    "/// 取某 locale 的排序文案表；未知 locale 返回 `None`。",
    "pub fn messages(locale: &str) -> Option<&'static [(&'static str, &'static str)]> {",
    "    match locale {",
    ...LOCALES.map(
      (locale) =>
        `        ${rustString(locale)} => Some(&${locale.replace("-", "_").toUpperCase()}_MESSAGES),`,
    ),
    "        _ => None,",
    "    }",
    "}",
    "",
    "/// 强类型查词：locale 未注册或 key 缺失时返回 `None`（不 panic、不猜测）。",
    "pub fn lookup(locale: &str, key: MsgKey) -> Option<&'static str> {",
    "    lookup_str(locale, key.as_str())",
    "}",
    "",
    "/// 动态 key 查词：旧 `I18n::t(&str)` 与插件注册语言包共用入口。",
    "pub fn lookup_str(locale: &str, key: &str) -> Option<&'static str> {",
    "    let table = messages(locale)?;",
    "    table",
    "        .binary_search_by(|probe| probe.0.cmp(key))",
    "        .ok()",
    "        .and_then(|index| table.get(index))",
    "        .map(|entry| entry.1)",
    "}",
    "",
  );

  return lines.join("\n");
}

const targets = [
  { name: "apps/mobile-web/src/lib/i18n.generated.ts", path: mobileTsPath, content: buildTsDocument() },
  { name: "crates/soxu-desktop/src/i18n_generated.rs", path: rustPath, content: formatRustSource(buildRustDocument()) },
];

function relativeToRepo(filePath) {
  return path.relative(repoRoot, filePath).replace(/\\/g, "/");
}

// 生成物必须与 `cargo fmt` 结果逐字节一致，否则 `cargo fmt` 会被判为漂移。
// 统一交给 rustfmt 定型；rustfmt 不可用时保留原文，由 --check 明确报错。
function formatRustSource(content) {
  try {
    return execFileSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
      input: content,
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
    });
  } catch (error) {
    console.warn(`[i18n:${mode}] rustfmt 不可用，生成内容按原文写出：${error.message}`);
    return content;
  }
}

if (mode === "check") {
  let drifted = false;
  for (const target of targets) {
    if (!fs.existsSync(target.path)) {
      console.error(`[i18n:check] 缺失生成文件: ${target.name}`);
      drifted = true;
      continue;
    }
    const actual = fs.readFileSync(target.path, "utf8");
    if (actual !== target.content) {
      console.error(
        `[i18n:check] 检测到三语文案漂移: ${target.name}，请运行 node scripts/sync-i18n.mjs --write`,
      );
      drifted = true;
    }
  }
  if (drifted) process.exit(1);
  console.log(
    `[i18n:check] ${LOCALES.length} 语 × ${orderedKeys.length} 键完全对齐，移动端 TS 与桌面端 Rust 无漂移。`,
  );
  process.exit(0);
}

for (const target of targets) {
  const previous = fs.existsSync(target.path) ? fs.readFileSync(target.path, "utf8") : null;
  if (previous === target.content) {
    console.log(`[i18n:write] 无变化 ${target.name}`);
    continue;
  }
  fs.mkdirSync(path.dirname(target.path), { recursive: true });
  fs.writeFileSync(target.path, target.content, "utf8");
  console.log(`[i18n:write] 已生成 ${target.name}`);
}
console.log(`[i18n:write] ${LOCALES.length} 语 × ${orderedKeys.length} 键同源产出完成。`);
