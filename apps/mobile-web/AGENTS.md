# 移动 Web 与预览

在本目录按 [package.json](package.json) 执行命令。修改 UI 先读[移动规范](../../design-system/soxu/pages/05-mobile-remote-pwa.md)和涉及的其他页面。

| 场景 | 命令 |
| --- | --- |
| 锁定安装、类型检查 | `pnpm install --frozen-lockfile`、`pnpm run check` |
| Daemon 内嵌资源 | `pnpm run build` 生成 `dist/` |
| 单文件桌面预览 | `pnpm run build:preview` 生成 `dist-preview/` 预览内容 |

重建当前服务实际使用的产物，按[桌面预览](../../docs/dev/desktop-preview.md)检查入口。预览构建可能重写 [preview.html](../../design-system/soxu/preview.html)，开工前记录已有变更，只处理本次产生的差异。设计系统更新需在授权范围内单独交付。
