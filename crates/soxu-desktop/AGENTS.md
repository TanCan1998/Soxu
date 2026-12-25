# soxu-desktop 桌面宿主

- 业务状态留在宿主。通过 [运行依赖](Cargo.toml) 使用 soxu-ui、core 和 protocol，保持依赖单向，避免把测试依赖引入生产。
- 交互控件接到真实处理函数与协议能力。按[审核模板](../../docs/ops/REVIEW-TEMPLATE.md)核对禁用原因与失败路径。
- 标题栏和浮层共用平台 inset，覆盖 0、78 与多种宽度。审批取焦由壳层统一守卫，核实焦点后才标记成功。

## 按任务加载

- 写 GPUI 代码先读 [API 核验](../../.agents/skills/gpui-api-truth/SKILL.md)，按[组件交付流程](../../.agents/skills/gpui-component-workflow/SKILL.md)验证。
- 组件边界、Builder 或组合读[组件设计](../../.agents/skills/gpui-component-arch/SKILL.md)。
- 布局、缓存、浮层或动效读[布局与主题](../../.agents/skills/gpui-layout-theming/SKILL.md)及[视觉验收](../../.agents/skills/soxu-gui-visual-spec/SKILL.md)。设置和时间线也需视觉验收。
- 焦点、输入法、鼠标、快捷键或无障碍读[跨平台交互](../../.agents/skills/gpui-interaction-crossplatform/SKILL.md)。
