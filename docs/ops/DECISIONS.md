# 决策索引

编号按原记录保留。先按主题确认有效范围，再展开对应决策。归档段仅保留取舍和验证证据。

| 决策 | 主题 | 有效范围 |
| --- | --- | --- |
| [ADR-001](decisions/architecture.md#adr-001) | 采用 GPUI 桌面端 + Rust 独立 Daemon + 内嵌响应式移动 Web/PWA（方案 1） | 桌面组件选型由 ADR-015 修订 |
| [ADR-002](decisions/architecture.md#adr-002) | 100% 复用本机已装原生 Agent CLI，暂不引入 ACP | 按记录范围适用 |
| [ADR-003](decisions/architecture.md#adr-003) | Magpie 深度自动发现与未安装环境零依赖降级 | 按记录范围适用 |
| [ADR-004](decisions/architecture.md#adr-004) | 插件系统前期仅预留扩展槽位 | 按记录范围适用 |
| [ADR-005](decisions/architecture.md#adr-005) | UI/UX 设计系统严格前置（M0.5）、对标 ChatGPT 纯黑主题与双端令牌同源 | 按记录范围适用 |
| [ADR-006](decisions/engineering.md#adr-006) | 全线采用最新稳定版工具链与 Git Emoji + 隐私拦截双重门禁 | 提交范围见 ADR-019 |
| [ADR-007](decisions/engineering.md#adr-007) | 主控只编排审查、Antigravity 延期与 Pi/Git 正交并行 | 历史波次归档，角色分工见 ADR-017 |
| [ADR-008](decisions/engineering.md#adr-008) | 主控自主经验收集与流程自优化闭环（Self-Evolving Orchestration） | 执行阈值见运维规范 |
| [ADR-009](decisions/engineering.md#adr-009) | 双仓解耦联动发版（soxu-releases）与分级抗压 CI 架构 | 按记录范围适用 |
| [ADR-010](decisions/engineering.md#adr-010) | Soxu 项目级关闭 `context-mode` 并采用语义索引 + 作用域节流治理上下文 | 按记录范围适用 |
| [ADR-011](decisions/engineering.md#adr-011) | 双仓工具链单一真相源、可区分缓存边界与按事件分组的并发治理（CI-D） | 主线并发策略由 ADR-019 修订 |
| [ADR-012](decisions/architecture.md#adr-012) | GPUI 依赖线采用 `gpui-pre =0.3.14` 改名包 + `gpui-component 0.11.0` | 保留 GPUI 依赖线，组件选型见 ADR-015 |
| [ADR-013](decisions/architecture.md#adr-013) | 进程树硬收敛分阶段落地，先以证明语义和 Windows Job Object 收口 | 按记录范围适用 |
| [ADR-014](decisions/architecture.md#adr-014) | Windows ConPTY 可取消读暂不接入产品，优先上游安全接口 | 按记录范围适用 |
| [ADR-015](decisions/architecture.md#adr-015) | GUI 重新设计与纯自研 GPUI 组件库（`crates/soxu-ui`）（2026-12-04） | 自研组件库 |
| [ADR-016](decisions/architecture.md#adr-016) | GUI 设计还原与工程防返工总重规划（2026-12-06） | 阶段计划按进度核对 |
| [ADR-017](decisions/engineering.md#adr-017) | 主导者监督与任务分工 | 保留分工，旧调度约束已撤销 |
| [ADR-018](decisions/engineering.md#adr-018) | G1→G2→G3 推进序列与受控设置边界（2026-12-17） | 保留设置边界，进度另查 |
| [ADR-019](decisions/engineering.md#adr-019) | Git Emoji 增量校验与 main push 逐次留证 | 按记录范围适用 |
| [ADR-020](decisions/architecture.md#adr-020) | 锁定 `gpui-pre =0.3.14` 落地四档表面材质、Windows 11 默认 `MicaAlt` 与 Framed Paper 纸面浮岛 | 材质映射、纸面几何与对比度守恒按记录范围适用 |
