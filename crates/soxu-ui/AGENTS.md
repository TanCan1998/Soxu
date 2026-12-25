# soxu-ui 组件库

- 只提供可复用原语，保持零业务依赖。公开模块以 [lib.rs](src/lib.rs) 为准。
- 禁用 `.unwrap()`、`.expect()` 和 `unsafe`。文本转换按交互技能检查 UTF-16 边界。
- 新增组件在 [Gallery](examples/gallery.rs) 展示，覆盖输入、状态变化与重绘。

## 按任务加载

- 写 GPUI 代码先读 [API 核验](../../.agents/skills/gpui-api-truth/SKILL.md)，按[组件交付流程](../../.agents/skills/gpui-component-workflow/SKILL.md)验证。
- 组件边界、Builder 或组合读[组件设计](../../.agents/skills/gpui-component-arch/SKILL.md)。
- 布局、缓存、浮层或动效读[布局与主题](../../.agents/skills/gpui-layout-theming/SKILL.md)及[视觉验收](../../.agents/skills/soxu-gui-visual-spec/SKILL.md)。设置和时间线也需视觉验收。
- 焦点、输入法、鼠标、快捷键或无障碍读[跨平台交互](../../.agents/skills/gpui-interaction-crossplatform/SKILL.md)。
