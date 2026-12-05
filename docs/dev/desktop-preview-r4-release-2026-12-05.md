# Soxu r4 本地程序预览交付

本地预览证据，不是正式发布资产。包内 Windows x64 桌面程序来自 `3d8c80cd34d0447295133b48ee7f187e0e457cab`，与 [真机验收](desktop-preview-qa-r4-2026-12-05.md) 使用的临时运行副本 SHA-256 一致。

| 交付项 | 共享本地路径 | 字节 |
| --- | --- | ---: |
| 预览目录 | `F:/workplace/Paseo/work/Soxu/target/preview-evidence/package-20261205-r4/` | `13` 项清单文件及 `manifest.json` |
| 一键预览 ZIP | `F:/workplace/Paseo/work/Soxu/target/preview-evidence/soxu-gpui-preview-20261205-r4.zip` | 7,520,534 |

ZIP 的 SHA-256 为 `00D3ABBF45C3E981A0C1A0BE7F6B45240693E026C995CB91BB2CCF6FB2477A63`。交付目录和 ZIP 均保存在共享本地证据目录。

## 启动方式

- 解压后双击 `启动预览.cmd`。程序从同目录读取 `session-preview.json`，进入静态非空夹具。
- 双击 `启动空态.cmd` 则打开空工作台并尝试连接 `127.0.0.1:18699`。没有隔离 daemon 时显示未连接。
- 包内含桌面程序、静态夹具、说明、两个入口、冷启动证据及清单。真机测试使用的 daemon、数据库和含本机工作区路径的联机证据留在验收临时目录。

## 冷启动复现

在 Anode Session 4 下以 96 DPI、1120×720 客户区运行包的启动脚本。每次从同内容的临时包副本启动，确认旧进程已退出、`18699` 无监听。每个场景的两张 PNG 经字节比较和 SHA-256 核对均一致。

| 场景 | 独立 PID | 单张 PNG 字节数 | 两次共用 SHA-256 |
| --- | --- | ---: | --- |
| 静态夹具 | 37108、32576 | 42,566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` |
| 空态 | 59108、28288 | 37,897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` |

## 文件核对

`manifest.json` 记录每项相对路径、字节数及 SHA-256。重新读取共享交付目录与 ZIP 的全部成员，清单 13/13 项逐文件匹配，ZIP CRC 全部通过，成员集合与目录一致。清单文件本身也与 ZIP 内字节一致，散列单独列出。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| `manifest.json` | 2523 | `2289BEDCF5C2E2A2E926F570C75D59457581A040109819890090E5453BC2E6A8` |
| `evidence/package-empty-cold1-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` |
| `evidence/package-empty-cold1-1120x720.txt` | 391 | `6813C813220E5FC3963B41958E454A0AE436783A2DB5D6CC66428204942A18C7` |
| `evidence/package-empty-cold2-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` |
| `evidence/package-empty-cold2-1120x720.txt` | 391 | `A54C5A7A3AB102F99A4CC0582F876A7BF86B181C130787FDF6F84A23F2C74C93` |
| `evidence/package-fixture-cold1-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` |
| `evidence/package-fixture-cold1-1120x720.txt` | 391 | `F1949A120A7056C52ADB6EF4065D661E69F984194C879A7DD05006F6EBB01266` |
| `evidence/package-fixture-cold2-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` |
| `evidence/package-fixture-cold2-1120x720.txt` | 391 | `1A2E44E9A44E78F87499EA05CD304ADD933A9C5778E21F16AC9B016998FD8F6D` |
| `README.md` | 832 | `C02CF3A5A1EFD2C6420FFAA5455C9258C522D2827FC45D4D083D333B89B99145` |
| `session-preview.json` | 2192 | `67B742927D1AB0FE614B3128C0B874BFBC30A4EA872D788130B18FBFDF25E648` |
| `soxu-desktop-preview.exe` | 21561856 | `490C7702FEB2A0E54B59C877C784720B28CB9CC809D1D9276918A9A991438754` |
| `启动空态.cmd` | 138 | `2025F0079058C9E03535D7FA0709322BAB5599FB789F68F32EC9EEFE69C35F64` |
| `启动预览.cmd` | 184 | `9179A305BE3804D87C2EE4F5B5A15DE30E6ADAF18CDD430480A585183F489691` |
