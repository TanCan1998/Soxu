import { createContext, createElement, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

// 三语真相源：design-system/soxu/i18n/*.json 由 scripts/sync-i18n.mjs 编译生成本文件。
// 严禁手工修改 `i18n.generated.ts`；改词条请改 JSON 后重跑 `--write`。
import {
  EN_US_MESSAGES,
  ZH_CN_MESSAGES,
  ZH_TW_MESSAGES,
} from "./i18n.generated";

/**
 * Soxu 可扩展国际化注册中心：
 * - `zh-CN` 作为类型推导与兜底回退基准词典；
 * - 内置 `zh-CN`（简体中文）、`zh-TW`（繁體中文）与 `en-US`（English）；
 * - 暴露 `registerLocalePack` 允许外部模块、插件或按需懒加载语言包动态注册与覆盖词条，无需改动调用方组件。
 */

export type I18nKey = keyof typeof ZH_CN_MESSAGES;
export type BuiltinLocaleId = "zh-CN" | "zh-TW" | "en-US";
export type LocaleId = BuiltinLocaleId | (string & {});

export interface LocalePack {
  id: string;
  label: string;
  nativeNote?: string;
  dir?: "ltr" | "rtl";
  messages: Partial<Record<I18nKey, string>>;
}

const localeRegistry = new Map<string, LocalePack>([
  ["zh-CN", { id: "zh-CN", label: "简体中文", nativeNote: "默认基准", dir: "ltr", messages: ZH_CN_MESSAGES }],
  ["zh-TW", { id: "zh-TW", label: "繁體中文", nativeNote: "Traditional Chinese", dir: "ltr", messages: ZH_TW_MESSAGES }],
  ["en-US", { id: "en-US", label: "English", nativeNote: "United States", dir: "ltr", messages: EN_US_MESSAGES }],
]);

const registryListeners = new Set<() => void>();

/**
 * 动态注册或增量合并语言包；未来新增日文、韩文或社区语言时无需修改核心组件逻辑。
 */
export function registerLocalePack(pack: LocalePack): void {
  const existing = localeRegistry.get(pack.id);
  localeRegistry.set(pack.id, {
    id: pack.id,
    label: pack.label,
    nativeNote: pack.nativeNote ?? existing?.nativeNote,
    dir: pack.dir ?? existing?.dir ?? "ltr",
    messages: { ...(existing?.messages ?? {}), ...pack.messages },
  });
  registryListeners.forEach((cb) => cb());
}

export function listLocalePacks(): LocalePack[] {
  return Array.from(localeRegistry.values());
}

export function getLocalePack(locale: string): LocalePack {
  return localeRegistry.get(locale) ?? localeRegistry.get("zh-CN")!;
}

export function translate(locale: string, key: I18nKey, params?: Record<string, string | number>): string {
  const pack = getLocalePack(locale);
  const template = pack.messages[key] ?? ZH_CN_MESSAGES[key];
  if (!params) return template;
  return template.replace(/\{([a-zA-Z0-9_]+)\}/g, (_, token) =>
    params[token] !== undefined ? String(params[token]) : `{${token}}`,
  );
}

interface I18nContextValue {
  locale: string;
  dir: "ltr" | "rtl";
  locales: LocalePack[];
  t: (key: I18nKey, params?: Record<string, string | number>) => string;
}

const I18nContext = createContext<I18nContextValue>({
  locale: "zh-CN",
  dir: "ltr",
  locales: listLocalePacks(),
  t: (key, params) => translate("zh-CN", key, params),
});

export function I18nProvider({ locale, children }: { locale: string; children: ReactNode }) {
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    const bump = () => setRevision((r) => r + 1);
    registryListeners.add(bump);
    return () => {
      registryListeners.delete(bump);
    };
  }, []);

  const value = useMemo<I18nContextValue>(() => {
    void revision;
    const pack = getLocalePack(locale);
    return {
      locale: pack.id,
      dir: pack.dir ?? "ltr",
      locales: listLocalePacks(),
      t: (key, params) => translate(pack.id, key, params),
    };
  }, [locale, revision]);

  return createElement(I18nContext.Provider, { value }, children);
}

export function useI18n(): I18nContextValue {
  return useContext(I18nContext);
}
