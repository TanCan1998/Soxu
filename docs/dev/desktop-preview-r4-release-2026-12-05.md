# Soxu r4 本地程序预览交付

本地预览证据，不是正式发布资产。包内 Windows x64 桌面程序来自 `56935eb607b7be90257a38daa1f30c28c8f6e501`，与 [真机验收](desktop-preview-qa-r4-2026-12-05.md) 使用的临时运行副本 SHA-256 一致。

| 交付项 | 共享本地路径 | 字节 |
| --- | --- | ---: |
| 预览目录 | `F:/workplace/Paseo/work/Soxu/target/preview-evidence/package-20261205-r4/` | `13` 项清单文件及 `manifest.json` |
| 一键预览 ZIP | `F:/workplace/Paseo/work/Soxu/target/preview-evidence/soxu-gpui-preview-20261205-r4.zip` | 7,523,386 |

ZIP 的 SHA-256 为 `BD5F06879FCE9D9C894E479C7238BF30D061FA13DE5A70E4E5624F36DA38CC2E`。交付目录和 ZIP 均保存在共享本地证据目录。

## 启动方式

- 解压后双击 `启动预览.cmd`。程序从同目录读取 `session-preview.json`，进入静态非空夹具。
- 双击 `启动空态.cmd` 则打开空工作台并尝试连接 `127.0.0.1:18699`。没有隔离 daemon 时显示未连接。
- 包内含桌面程序、静态夹具、说明、两个入口、冷启动证据及清单。真机测试使用的 daemon、数据库和含本机工作区路径的联机证据留在验收临时目录。

## 冷启动复现

在 Anode Session 4 下以 96 DPI、1120×720 客户区运行包的启动脚本。R1／R2 都从共享交付目录运行两种入口，各两次独立启动。启动脚本等待子程序退出，每次均确认旧进程已结束、`18699` 无监听。每个场景的两张 PNG 经字节比较和 SHA-256 核对均一致，也与首次验收对应场景的 PNG 一致。

| 场景 | 独立 PID | 单张 PNG 字节数 | 两次共用 SHA-256 |
| --- | --- | ---: | --- |
| 静态夹具 | 68260、53928 | 42,566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` |
| 空态 | 5408、26276 | 37,897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` |

## 文件核对

`manifest.json` 记录每项相对路径、字节数及 SHA-256。重新读取共享交付目录与 ZIP 的全部成员，清单 13/13 项逐文件匹配，ZIP CRC 全部通过，成员集合与目录一致。清单文件本身也与 ZIP 内字节一致，散列单独列出。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| `manifest.json` | 2523 | `4475A2F79DF75E9391B64D39779E871C28E0ECFDFF99EAE7A95555FE1D6A7798` |
| `README.md` | 841 | `EC9757A6AF875275B6DE644888809064B92A85F34DED64A8555D557AF52C6948` |
| `session-preview.json` | 2192 | `67B742927D1AB0FE614B3128C0B874BFBC30A4EA872D788130B18FBFDF25E648` |
| `soxu-desktop-preview.exe` | 21597184 | `B9B78AE0F0BDBF7832E9FC0943A4F77D387B2B032E1010A7FC715397E5C7E67F` |
| `启动空态.cmd` | 144 | `892ED9B757B4B48C09B70BCA1F2C961E2520463DC839FE16761A6BA60B45E189` |
| `启动预览.cmd` | 190 | `3E1AA3AE33BB330C48F17B98F87CF72C7FE0489CC10895636E64B505B7323F13` |
| `evidence/package-empty-cold1-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` |
| `evidence/package-empty-cold1-1120x720.txt` | 414 | `425636B81CBDA996F2D4BFF3C2EC0459B79CAEC9DE8344DF60DBB1F290046962` |
| `evidence/package-empty-cold2-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` |
| `evidence/package-empty-cold2-1120x720.txt` | 415 | `8E6CC328E1A7AE2A1D2A253BBF72EE36C40051B74DA2E1499501D965FBD41C6E` |
| `evidence/package-fixture-cold1-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` |
| `evidence/package-fixture-cold1-1120x720.txt` | 415 | `275AC46BE836AAB45610DDB889E98C97794760235C961DCD0BBF85854A45133F` |
| `evidence/package-fixture-cold2-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` |
| `evidence/package-fixture-cold2-1120x720.txt` | 415 | `8D4922F5DF54CC32F03B29E0E9998079DDF0D43C4DFFE0D74656894E63563E1B` |
