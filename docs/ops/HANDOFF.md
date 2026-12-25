# 主导者交接

## 接手

1. 确认当前仓库根、角色与授权，读[协作技能](../../.agents/skills/agent-coordination/SKILL.md)。
2. 依次核对[当前进度](PROGRESS.md)、[决策索引](DECISIONS.md)、[工程标准](CODE_STANDARDS.md)和[活跃经验](LESSONS.md)。只展开与任务有关的决策、证据和明细。
3. 从仓库根盘点，核实当前宿主的活动任务和日志。按工作树、分支、Issue、PR 头提交定位可接续任务。

```powershell
git status -sb
git worktree list
gh issue list --limit 20 --json number,title,milestone,assignees
gh pr list --json number,title,headRefName,state
```

## 移交

- 长任务留在对应隔离工作树，记录进度、阻塞、下一步和验证范围。主检出保持干净，避免重复开工。
- 完成 Issue、合入 PR 或切换里程碑时同步更新当前阶段、在途工作树与 PR、下一步队列。发生取舍、复盘或晋升时按运维规范更新台账。
- 版本化指令、技能、进度和认知资产可跨宿主共享。构建目录归各检出。Claude、Codex、AGY 等宿主的私有配置、会话状态和凭据分别隔离。
- 稳定后按根托管区办理认知收尾。交接只传允许的收据身份、待处理写入与恢复状态。
