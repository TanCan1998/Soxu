import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DEFAULT_PREFERENCES,
  loadPreferences,
  mergeRemoteKeybindings,
  normalizeKeybindings,
  normalizePreferences,
  savePreferences,
  toggleThemeWithTransition,
  updatePreferencesPatch,
} from "../src/lib/preferences.ts";

const valid = { "a.open": "ctrl+o", "m.search": "ctrl+shift+f" };
const mixed = { ...valid, invalid: 123, nested: {}, list: [], missing: null, flag: true };

for (const [label, input, expected] of [
  ["null", null, {}],
  ["array", [], {}],
  ["number", 123, {}],
  ["non-plain object", new Date(0), {}],
  ["mixed values", mixed, valid],
  ["valid mapping", valid, valid],
]) {
  test(`keybindings normalize ${label}`, () => {
    assert.deepEqual(normalizeKeybindings(input), expected);
    const normalized = normalizePreferences({ themeMode: "light", keybindings: input });
    assert.deepEqual(normalized.keybindings, expected);
    assert.equal(normalized.themeMode, "light");
    assert.notEqual(normalized.keybindings, DEFAULT_PREFERENCES.keybindings);
  });
}

test("keybindings load and save sanitize actual local storage", () => {
  let raw;
  // 使用内存 localStorage 夹具，不接触真实浏览器或用户文件。
  const previous = Object.getOwnPropertyDescriptor(globalThis, "window");
  Object.defineProperty(globalThis, "window", {
    configurable: true,
    value: { localStorage: { getItem: () => raw, setItem: (_key, value) => { raw = value; } } },
  });
  try {
    for (const [input, expected] of [[null, {}], [[], {}], [123, {}], [mixed, valid], [valid, valid]]) {
      raw = JSON.stringify({ themeMode: "light", keybindings: input });
      const loaded = loadPreferences();
      assert.deepEqual(loaded.keybindings, expected);
      assert.equal(loaded.themeMode, "light");
      savePreferences({ ...loaded, keybindings: input });
      assert.deepEqual(JSON.parse(raw).keybindings, expected);
    }
    raw = JSON.stringify({ themeMode: "light" });
    assert.deepEqual(loadPreferences().keybindings, {});
    raw = "{";
    assert.deepEqual(loadPreferences().keybindings, {});
    assert.deepEqual(DEFAULT_PREFERENCES.keybindings, {});
  } finally {
    if (previous) Object.defineProperty(globalThis, "window", previous);
    else Reflect.deleteProperty(globalThis, "window");
  }
});

test("remote snapshot merge preserves local settings and distinguishes missing and empty", () => {
  const current = normalizePreferences({ themeMode: "light", locale: "en-US", keybindings: valid });
  assert.equal(mergeRemoteKeybindings(current, { themeMode: "dark" }), current);
  for (const [input, expected] of [[null, {}], [[], {}], [123, {}], [mixed, valid], [valid, valid], [{}, {}]]) {
    const merged = mergeRemoteKeybindings(current, { themeMode: "dark", keybindings: input });
    assert.deepEqual(merged.keybindings, expected);
    assert.equal(merged.themeMode, "light");
    assert.equal(merged.locale, "en-US");
  }
  assert.deepEqual(current.keybindings, valid);
});

test("delayed theme transition preserves newly synced remote keybindings", (t) => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, "document");
  let finishTransition;
  Object.defineProperty(globalThis, "document", {
    configurable: true,
    value: {
      documentElement: {},
      startViewTransition: (update) => { finishTransition = update; },
    },
  });
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, "document", previous);
    else Reflect.deleteProperty(globalThis, "document");
  });

  let current = normalizePreferences({ themeMode: "dark", keybindings: valid });
  const setPrefs = (update) => { current = update(current); };
  updatePreferencesPatch(setPrefs, { themeMode: "light" }, (commit) => {
    toggleThemeWithTransition(null, false, commit);
  });
  assert.equal(current.themeMode, "dark");
  assert.equal(typeof finishTransition, "function");

  // 过渡回调挂起期间，先提交远端同步与一次普通的本地偏好更新。
  const remoteKeybindings = { "a.open": "alt+o", "panel.toggle": "alt+p" };
  setPrefs((prev) => mergeRemoteKeybindings(prev, { keybindings: remoteKeybindings }));
  updatePreferencesPatch(setPrefs, { density: "comfortable" });
  assert.deepEqual(current.keybindings, remoteKeybindings);
  finishTransition();
  assert.equal(current.themeMode, "light");
  assert.equal(current.density, "comfortable");
  assert.deepEqual(current.keybindings, remoteKeybindings);
});
