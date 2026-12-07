# Soxu r5 本地程序预览交付

本地预览证据，不是正式发布资产。包内 Windows x64 桌面程序来自 `359e0c35da5cf7209db2835058ab86c0bfa8ae3a`，与本轮[真机验收](desktop-preview-qa-r5-2026-12-07.md)使用的临时运行副本 SHA-256 一致，均为 `8FC34B03A49DA270FCC9E268173C8864CCA93D95DAF35A40329DDBE7D899056F`。

| 交付项 | 共享本地路径 | 字节 |
| --- | --- | ---: |
| 预览目录 | `target/preview-evidence/package-20261207-r5/`（17 个成员，含 `manifest.json`） | 8,466,295（ZIP） |
| 一键预览 ZIP | `target/preview-evidence/soxu-gpui-preview-20261207-r5.zip` | 8,466,295 |

ZIP 的 SHA-256 为 `2202B55360D0F9D476F4293FABE10A4D5F74E6C996508755A9CFFB8F542CB80A`，17 个成员 CRC 全部通过，成员集合与目录一致。

## 启动方式

- 解压后双击 `启动预览.cmd`。程序从同目录读取 `session-preview.json`，进入富内容黄金夹具。
- 双击 `启动压测预览.cmd` 加载 `session-stress-200.json`，用于 200 轮历史与导航轨预览。
- 双击 `启动空态.cmd` 打开空工作台并尝试连接 `127.0.0.1:18699`；本地无守护进程时显示未连接。
- 三个入口都把本机应用数据隔离到 `%TEMP%/soxu-preview-r5/appdata`，可用 `SOXU_PREVIEW_APPDATA` 覆写。`session-empty.json` 为可选空态夹具。
- 包内更有桌面程序、三个夹具、说明、清单与 `evidence/` 冷启动采样；真机测试用的隔离 daemon、数据库与联机证据留在验收临时目录，不入包。

## 冷启动复现

在 Anode Session 4 下以 96 DPI、1120×720 客户区运行共享目录中的启动脚本。两个入口各两次独立启动，四个 PID 互不相同（`启动预览.cmd`：41828、31644；`启动空态.cmd`：5952、14228）。每次启动前确认旧进程已退出、`18699` 无监听，启动脚本等待子程序退出后返回 0。

| 场景 | 独立 PID | 单张 PNG 字节数 | 两次共用 SHA-256 |
| --- | --- | ---: | --- |
| 静态夹具 | 41828、31644 | 52,852 | `39A781ECA05EC5AB075C66E1D0AE26ABDBFEBCBC89EACF65C9D8874FB41F2840` |
| 空态 | 5952、14228 | 43,711 | `B69EA0E0214F6BCFC5C8C79C190747DD33C536DDBDEE4B8C0A8BA101B35844DC` |

两次冷启动都在跳过首次引导后把焦点移出输入舱再取图，避免光标闪烁引入像素差异；同场景两张 PNG 既逐字节一致，也与 `evidence/` 中同名文件一致。

## 文件核对

`manifest.json` 记录每项相对路径、字节数与 SHA-256。重新读取共享交付目录与 ZIP 全部成员，清单 16/16 项逐文件匹配，ZIP CRC 全部通过，成员集合与目录一致；清单文件本身也与 ZIP 内字节一致，散列单独列出。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| `README.md` | 701 | `74BB5A5D7FF0F6CF24F3ED1DEC5D76361D0DF6AD786AE1286BE462E99292D850` |
| `evidence/f-package-empty-cold1-1120x720.png` | 43711 | `B69EA0E0214F6BCFC5C8C79C190747DD33C536DDBDEE4B8C0A8BA101B35844DC` |
| `evidence/f-package-empty-cold1-1120x720.txt` | 419 | `6207FBB3E78EF8F75D37EA7FA2D38AFABFB55FE2F5A383A931211E165714F656` |
| `evidence/f-package-empty-cold2-1120x720.png` | 43711 | `B69EA0E0214F6BCFC5C8C79C190747DD33C536DDBDEE4B8C0A8BA101B35844DC` |
| `evidence/f-package-empty-cold2-1120x720.txt` | 417 | `B1A93DCC8DB5473E8D3549B2129ED84D0689109075FC556536973FE3B4B7816F` |
| `evidence/f-package-fixture-cold1-1120x720.png` | 52852 | `39A781ECA05EC5AB075C66E1D0AE26ABDBFEBCBC89EACF65C9D8874FB41F2840` |
| `evidence/f-package-fixture-cold1-1120x720.txt` | 419 | `FE879096A51D997B221E13E8F9DDC30EF7AB738298B2869CAB9FE7B424AA19FD` |
| `evidence/f-package-fixture-cold2-1120x720.png` | 52852 | `39A781ECA05EC5AB075C66E1D0AE26ABDBFEBCBC89EACF65C9D8874FB41F2840` |
| `evidence/f-package-fixture-cold2-1120x720.txt` | 419 | `8AD1638809BFC6BFE691595449CC20F478194C3D223750735462804C91D90FE7` |
| `session-empty.json` | 48 | `CC4E3599DA6FE0DE14A4884AA83960F91A73787F5A4AE0B17F63D11989DBFB3B` |
| `session-preview.json` | 3812 | `69CA825217FC8090134EE5048E4090D5B6D7D39658A5AE97148F2B29D717FB32` |
| `session-stress-200.json` | 92609 | `9E9489FF20F05F1F802796C71B3D0143381FB9FADCABCAE7AC2CB2574D75947C` |
| `soxu-desktop-preview.exe` | 24496128 | `8FC34B03A49DA270FCC9E268173C8864CCA93D95DAF35A40329DDBE7D899056F` |
| `启动压测预览.cmd` | 349 | `F380909BCCA7604B72AF13511D8A9BC497403504DE0A998F0605CEB81511E64D` |
| `启动空态.cmd` | 300 | `33B98A53D7B9F9084D2949A1FD2AFDA5D495C24C935AA833BF366D1DFB1943D1` |
| `启动预览.cmd` | 346 | `86C318CC30B3E7F77449AE03E6B99E38BFC44408F9CF68E304C559107D6ED419` |
| `manifest.json` | 2805 | `0F90F5B5B006B6C937C7FFA13AAAFEE2DFF141027F99264267ED0C46A160CC33` |

以上校验由打包脚本在写入 ZIP 后重新打开归档逐成员比对完成，任一成员字节或散列不符即中止，不产出 ZIP。