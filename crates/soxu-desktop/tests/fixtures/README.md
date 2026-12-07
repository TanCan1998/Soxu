# 版本化黄金夹具集（Soxu #360 / Wave F）

本目录是桌面端 GPUI 会话预览的**唯一**夹具来源。`soxu-desktop --preview-fixture <path>`
只读取这里（或显式指定的外部路径），渲染进程不做任何 I/O 之外的副作用。

## 1. 契约

夹具是**版本化 JSON**，字段集由 `crates/soxu-desktop/src/preview.rs` 的
`FixtureFile`（`#[serde(deny_unknown_fields)]`）锁定。当前支持 `"version": 1`。

| 字段 | 必填 | 说明 |
| :--- | :---: | :--- |
| `version` | 是 | 仅接受 `1`；其它值在加载时报「不支持夹具版本」 |
| `turns[]` | 是 | `id` / `index` / `prompt_preview` / `first_row`，可选 `needs_input`、`checkpoint` |
| `rows[]` | 是 | `id` / `kind` / `title`，可选 `subtitle`、`body_lines`、`expanded`、`tone` |
| `live_steps` | 否 | `LiveSteps` 折叠态单行文案 |
| `pins` | 否 | `live_turn` / `selected_turn`，必须指向已存在的轮次 |

行类别 `kind`：`user_message`、`assistant_message`、`tool_card`、`approval_gate`、
`ask_question`、`checkpoint`、`live_steps`。
视觉语义 `tone`：`neutral`（默认）、`running`、`needs_input`、`danger`、`handoff`。

加载期强制不变量：轮次与行 id 各自唯一、`first_row` 必须落入 `rows` 范围、
`turns` 按 `first_row` 严格递增、`pins` 不得悬空。任一违反都返回带文件名的可读错误。

**场景身份只由文件名表达**。JSON 内不设 `scenario`/`name` 字段——顶层未知字段会被
`deny_unknown_fields` 直接拒绝（见 `invalid/unknown-field.json`）。

## 2. 正向场景

| 文件 | 轮次 / 行 | 覆盖点 |
| :--- | ---: | :--- |
| `empty.json` | 0 / 0 | 空态：无轮次、无行、无实时步骤、无折叠摘要 |
| `rich.json` | 5 / 10 | 富内容全要素：7 类行 × 5 种 tone、展开与折叠、多行副标题、长正文、URL 与组合 emoji、待审批与检查点轮次、双 pins |
| `stress-200-turns.json` | 200 / 400 | 压测：200 轮全部落在默认 `max_turns = 500` 与 8 MiB 字节预算内，轮次顶端偏移严格递增 |
| `retention-overflow-520-turns.json` | 520 / 520 | 溢出：触发默认条数预算裁剪，折叠摘要行置顶、最新一轮与待审批轮永不丢弃 |

`stress-200-turns.json` 与 `retention-overflow-520-turns.json` 由一次性脚本按固定种子
（纯序号推导，无随机）生成，格式为「每行一个紧凑对象」，便于 `git diff` 只显示变化的行。
修改生成规则后必须同时更新 `tests/golden_fixtures.rs` 中的期望值。

## 3. 负向场景（`invalid/`）

| 文件 | 期望拒绝原因 |
| :--- | :--- |
| `version-2.json` | 版本不受支持 |
| `duplicate-turn-id.json` | 轮次 id 重复 |
| `duplicate-row-id.json` | 行 id 重复 |
| `first-row-out-of-range.json` | `first_row` 越界 |
| `turns-not-ascending.json` | `turns` 未按 `first_row` 严格递增 |
| `pin-unknown-turn.json` | `pins` 指向不存在的轮次 |
| `unknown-field.json` | 顶层未知字段（`deny_unknown_fields`） |
| `malformed.json` | 非合法 JSON |

## 4. 回归入口

```powershell
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo test -p soxu-desktop --locked --jobs 2 --test golden_fixtures --test preview_fixture -- --test-threads=1"
```

`tests/golden_fixtures.rs::every_fixture_file_is_registered_in_a_scenario_list` 会遍历
本目录：**新增夹具必须在测试清单中登记期望不变量，否则该测试失败**。
