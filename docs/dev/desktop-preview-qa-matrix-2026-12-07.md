# Soxu Wave F3 桌面端验收截图矩阵（r5）

2026-12-07 于 Windows 11 Pro 26H2、Anode 0.11.4 后台 Session 4 采集，源码基线 `359e0c35da5cf7209db2835058ab86c0bfa8ae3a`。全部 PNG 为 `PrintWindow(PW_RENDERFULLCONTENT)` 客户区裁剪，96 DPI，sidecar 记录窗口几何、座席、PID、时刻与源码提交。

本轮共 **64** 张截图，每张都配同名 sidecar，`scripts/verify-evidence.ps1 -FailOnMissingSidecar -RequireInteractionChain` 退出 0。

### 矩阵 A：五视口 × 双主题与多场景夹具（14 张）

| 截图 | 字节 | SHA-256 | 交互与核对 |
| :--- | ---: | :--- | :--- |
| `a-empty-dark-1120x720.png` | 37402 | `09A6154DAFCF861D6252FD663019EE1C5F857A2D5F91A0947FC0C0640947C38C` | 加载黄金夹具 empty，采集深色 1280×720 与 1120×720 |
| `a-empty-dark-1280x720.png` | 37832 | `B15CA8CD74ADDC05CA61316B04B5272BAE299B7A255B51F67449C972BBC8FF77` | 加载黄金夹具 empty，采集深色 1280×720 与 1120×720 |
| `a-rich-dark-1120x720.png` | 57261 | `BFDD5F08FBFF14C13BD40019475343A7658B9875F8E41D2538E695CBE3D5D102` | 同一窗口切回深色，采集其余四视口 |
| `a-rich-dark-1280x720.png` | 54797 | `BA2B779430E58953907F31F3FE7784B9F871F833B39A856BE9C3DD75A5F23438` | rich 夹具首次引导关闭后校准客户区，采集纯黑深色 Markdown 与输入舱 |
| `a-rich-dark-800x480.png` | 28733 | `989FAA8A42129B44EFDCE3E935C1E1AE0F37954061227281A9EBE0F766E3B045` | 同一窗口切回深色，采集其余四视口 |
| `a-rich-dark-800x600.png` | 33829 | `AE87422BF5C5BD7574E2B46C563E0335A3E33E959B233CD7E4393D361ED63D16` | 同一窗口切回深色，采集其余四视口 |
| `a-rich-dark-960x640.png` | 41488 | `8FD662C28289A54B68F94D2E1D4B05219D1F85F63559F00DAC76092F8CEF5521` | 同一窗口切回深色，采集其余四视口 |
| `a-rich-light-1120x720.png` | 51980 | `9D36C45F558E95BE692B6429064CE7CD55843FFB6CEC91C01B4B26D9F79AB80E` | 同一窗口浅色态采集其余四视口 |
| `a-rich-light-1280x720.png` | 57619 | `9383E9D86F003F7ABA2C053736AA1283DE4C45D660C9057800C16F9DA2AC3F83` | 同一 PID 不改客户区，设置点击浅色后关闭，立即采样助手 Markdown 与输入舱 |
| `a-rich-light-800x480.png` | 29498 | `CACA8A2D49D61B6151CD3ECE4455599D649E1673751261A5C5F9170156AA8D88` | 同一窗口浅色态采集其余四视口 |
| `a-rich-light-800x600.png` | 33101 | `201D5ACCB8BE0A07590A3DEDBF6499024B72CFB2B2B00F28E775AD1ACA6C7C46` | 同一窗口浅色态采集其余四视口 |
| `a-rich-light-960x640.png` | 39461 | `1D8142A5AF679393C56E1CDC2E810A129017C15A71B7CFCF8191E08CD716C097` | 同一窗口浅色态采集其余四视口 |
| `a-stress-200-turns-dark-1120x720.png` | 46279 | `6AC117B0E7BA2AD4892B6928F499AE991BEE6ECE664A9C77D59E1AA843E505AC` | 加载黄金夹具 stress-200-turns，采集深色 1280×720 与 1120×720 |
| `a-stress-200-turns-dark-1280x720.png` | 46875 | `A15DC0B554E503DA2780E6B48FA3DB4ED20193D167E5BDC8280C53FBF9F184D4` | 加载黄金夹具 stress-200-turns，采集深色 1280×720 与 1120×720 |

### 矩阵 B：三语言 × 双主题（12 张）

| 截图 | 字节 | SHA-256 | 交互与核对 |
| :--- | ---: | :--- | :--- |
| `b-main-en-US-dark.png` | 55204 | `299E33437E5E0AA1068B22BD98FDAC5332FEC4BEE2826FDC6A4EEEF99A773F88` | 关闭设置后 en-US 与 dark 的主窗口，核对顶栏、时间线、右栏、状态栏文案 |
| `b-main-en-US-light.png` | 53816 | `5961040C5FCDA0EAC8DF8AE4F7F5176B2AA4AFA676B3FBC149CFC672C1660CDB` | 关闭设置后 en-US 与 light 的主窗口，核对顶栏、时间线、右栏、状态栏文案 |
| `b-main-zh-CN-dark.png` | 55364 | `CD645688EE97964F3D873C2D452C8EA7202B45D89AD82AA608FE9734B42282D2` | 关闭设置后 zh-CN 与 dark 的主窗口，核对顶栏、时间线、右栏、状态栏文案 |
| `b-main-zh-CN-light.png` | 53976 | `9FA7488DC5BAE5AD9038FFFC8C40BFABABE38DE09816B38942182AAC446F0FBB` | 关闭设置后 zh-CN 与 light 的主窗口，核对顶栏、时间线、右栏、状态栏文案 |
| `b-main-zh-TW-dark.png` | 55605 | `6C1E6D195836D445F7A323E4A05946A1B84E4A7D5D8D00C58B33610385E194F5` | 关闭设置后 zh-TW 与 dark 的主窗口，核对顶栏、时间线、右栏、状态栏文案 |
| `b-main-zh-TW-light.png` | 54218 | `1B9A48A30D6DFFBD54566ADD5D5714738FC29A38C8CF7ECA2CC09D4A1E969B5F` | 关闭设置后 zh-TW 与 light 的主窗口，核对顶栏、时间线、右栏、状态栏文案 |
| `b-settings-en-US-dark.png` | 53441 | `B8011F6B9CDCF35B4E1FF38BA81C2C47BE32D68E3FE866E95A6F68A75082A7A0` | 设置页切到 en-US 与 dark，核对分区按钮与分段标签（分区与分段控件文字仍为简体中文，本轮只核对布局不重叠与可访问角色） |
| `b-settings-en-US-light.png` | 51272 | `8CB1DDD773C21FA23FDA7F100E382E479E5C26DDADC16F98E83E04B20EDBF7EB` | 设置页切到 en-US 与 light，核对分区按钮与分段标签（分区与分段控件文字仍为简体中文，本轮只核对布局不重叠与可访问角色） |
| `b-settings-zh-CN-dark.png` | 51281 | `4C21E5BBE6BF7DA337B6D3B170C71D7E69D088C978C9FD8FD369D4F5F873CC61` | 设置页切到 zh-CN 与 dark，核对分区按钮与分段标签（分区与分段控件文字仍为简体中文，本轮只核对布局不重叠与可访问角色） |
| `b-settings-zh-CN-light.png` | 51375 | `186E33A7DC3D3A239CA5481A958CB85AC15842678B2493DF0E41B4ACC003869E` | 设置页切到 zh-CN 与 light，核对分区按钮与分段标签（分区与分段控件文字仍为简体中文，本轮只核对布局不重叠与可访问角色） |
| `b-settings-zh-TW-dark.png` | 53847 | `39A2D5B84AC69C044263D6895DADA27DDA114DB0E83861FE5F2882FD6D8FD140` | 设置页切到 zh-TW 与 dark，核对分区按钮与分段标签（分区与分段控件文字仍为简体中文，本轮只核对布局不重叠与可访问角色） |
| `b-settings-zh-TW-light.png` | 51657 | `F095191E9911F553A3EFD68EA86481646E92F240F56CC24462551BC541D99DC3` | 设置页切到 zh-TW 与 light，核对分区按钮与分段标签（分区与分段控件文字仍为简体中文，本轮只核对布局不重叠与可访问角色） |

### 矩阵 C：Popup / Modal 与关键交互（31 张）

| 截图 | 字节 | SHA-256 | 交互与核对 |
| :--- | ---: | :--- | :--- |
| `c-daemon-connected.png` | 46616 | `570581B31DE966B077B243FCB559AFB56632BC7FDA9A882BA774643848460890` | 连接隔离 daemon 后的工作台，核对状态栏在线态 |
| `c-diagnostics-probe.png` | 44725 | `0EA49945A1C3DF728B06B4547BD6571EB53CE164731BA0773AEE1665A42CAB06` | 设置在代理分区点击重新探测，核对环境诊断结果与降级提示 |
| `c-drawer-closed-800x600.png` | 23310 | `F27DACA808A94908E808834651B0ED22CD6F4F4A498B6FB6D78DF5DE3846F9DA` | Esc 关闭抽屉并还焦，核对抽屉已收起 |
| `c-drawer-left-800x480.png` | 28664 | `52E2B8534EC7E1941E11F91A01F3D52490820021A84E0B4235F4AB24E341F9C5` | 800×480 下 Ctrl+B 打开左侧抽屉，核对矮视口布局 |
| `c-drawer-left-800x600.png` | 20413 | `AD9730FC1AD4F51961D6B4C1396CF3833A2DF7750045B75671609C8E27E5CD47` | 800×600 下 Ctrl+B 打开左侧抽屉，核对遮罩与列表 |
| `c-modal-inbox.png` | 40388 | `50491EC5E78655D9146CEE54B112CE7694ECA3BB2877C6680A3773CE22534345` | 点击左栏收件箱，核对分诊抽屉分组与空态 |
| `c-modal-pairing.png` | 55898 | `B2198B41B73ADA36AF7CA53D75A30C37936808498CB4E225462851B3CEF955CB` | 设置移动遥控分区点击「打开配对弹窗」，核对二维码位、6 位码与设备列表 |
| `c-modal-schedules.png` | 55110 | `EB49662FFA51FBDC4214B4D1FADFFD7F56494E9F570202A41C3AB2DEEA3DE73A` | UIA invoke「定时任务」后画面无变化、自动化调度中心未打开（与 `c-tool-dock` 同画面，见观察项 3） |
| `c-onboarding-step1.png` | 45479 | `E0611C28A950DC13B0B6B5A8B4F441FE5B06962EB4EF67843760855145C06F8C` | 首次启动的引导第 1 步，核对遮罩、品牌与主次按钮。「引导可见时 `Ctrl+,`／`Ctrl+K` 被阻断」由 `p1-reverify.ps1` 第 12–19 行在 `8174b97` 基线执行并归档（`legacy-8174b97/p1-guard-ctrl-comma.png` 与同字节 UIA 快照，无「关闭设置」节点；`settingsCount -ne 0` 即 `throw`），本轮仅复采首屏静态帧，不重复断言拦截 |
| `c-palette-closed.png` | 55092 | `E60733850563AB6B324557DCAF93C96875469B43843079AF38C6EBCC947EEBB8` | 输入 `set` 后首次 `Esc` 只清空过滤词（面板输入框仍在，UIA 节点 22），第二次 `Esc` 才关闭：关闭态 UIA 面板输入框 0 个、节点 22→7，焦点落在「Soxu」窗口与「系统菜单栏」，未落回标题栏搜索触发器 |
| `c-palette-filter.png` | 46923 | `24B980CDF451F91217F8BA9317380D99BA2855C4B9B69EA866E6CCA7CE700D12` | 命令面板输入 `set` 后匹配数归零（面板显示「没有匹配结果」，未命中任何命令） |
| `c-palette-open.png` | 42366 | `FFE0309C016F6A29B014C0F97FCA9B029BF362A94FBF59342C8F885AA2C337B5` | Ctrl+K 打开命令面板，核对搜索框、分区与键位栏 |
| `c-permission-1.png` | 54797 | `BA2B779430E58953907F31F3FE7784B9F871F833B39A856BE9C3DD75A5F23438` | Alt+P 循环第 1 档权限，当前=执行权限：询问确认（Alt+P 循环） |
| `c-permission-2.png` | 54797 | `BA2B779430E58953907F31F3FE7784B9F871F833B39A856BE9C3DD75A5F23438` | Alt+P 循环第 2 档权限，当前=执行权限：询问确认（Alt+P 循环） |
| `c-permission-3.png` | 54797 | `BA2B779430E58953907F31F3FE7784B9F871F833B39A856BE9C3DD75A5F23438` | Alt+P 循环第 3 档权限，当前=执行权限：询问确认（Alt+P 循环） |
| `c-permission-4.png` | 54797 | `BA2B779430E58953907F31F3FE7784B9F871F833B39A856BE9C3DD75A5F23438` | Alt+P 循环第 4 档权限，当前=执行权限：询问确认（Alt+P 循环） |
| `c-permission-5.png` | 54797 | `BA2B779430E58953907F31F3FE7784B9F871F833B39A856BE9C3DD75A5F23438` | Alt+P 循环第 5 档权限，当前=执行权限：询问确认（Alt+P 循环） |
| `c-permission-6.png` | 54797 | `BA2B779430E58953907F31F3FE7784B9F871F833B39A856BE9C3DD75A5F23438` | Alt+P 循环第 6 档权限，当前=执行权限：询问确认（Alt+P 循环） |
| `c-rightpanel-artifacts.png` | 44898 | `B85D2DFAA8DFD6DE47A14765F7525B241053334A62625589F09368530F6AB663` | 右栏切换到「产物」页签 |
| `c-rightpanel-diff.png` | 46616 | `570581B31DE966B077B243FCB559AFB56632BC7FDA9A882BA774643848460890` | 右栏切换到「变更对比」页签 |
| `c-rightpanel-files.png` | 44055 | `E446EA9BF230210EF1802900A5EDBAA9311318C98736A8C3155110ADD8C22116` | 右栏切换到「工作区文件」页签 |
| `c-rightpanel-scripts.png` | 44094 | `566B8FD2DB2F8E406E596B7352FFFD85127DB8A62C6EAD86EA20F83795EEA181` | 右栏切换到「脚本」页签 |
| `c-rightpanel-terminal.png` | 42562 | `CCA8A841D7E1316B7A6E4EA72D05154EA6A6DB3D5778B0C464719D86BFE91E1A` | 右栏切换到「终端」页签 |
| `c-settings-agents.png` | 39521 | `4079D4DA03BEF6A9FE30740028909C0468E46A8BE7F335B849812AA054C4A5E8` | 设置中心切到「代理与路由器」分区 |
| `c-settings-appearance.png` | 46457 | `94B98D48FC84B8A06E324D11C7C5507C7E4B8392E9C7C5A80DE48949D77C4850` | 设置中心切到「外观与主题」分区 |
| `c-settings-fonts.png` | 45364 | `7CA918CD1E6A86FC19A5C3A98BBE335D5097969F5670DB50413893932C67B584` | 设置中心切到「字体与排版」分区 |
| `c-settings-remote.png` | 39281 | `A4DF1B5B8812F43959FE123F4C21A55834308819AB868692E6764F41C300078A` | 设置中心切到「移动遥控与配对」分区 |
| `c-settings-security.png` | 40693 | `E1BF6FF38E6D0D192C53259B8519442F6F0625DE9B783C4BA33F929C63BE547D` | 设置中心切到「安全与审批红线」分区 |
| `c-settings-shortcuts.png` | 47100 | `A8AC68BB42AAC3DAB14F94011DA9F4309C5C2A782A8A803AD21C787110682695` | 设置中心切到「快捷键与关于」分区 |
| `c-settings-workspace.png` | 43021 | `6511911B3DBB8DBC1C0A3EAE24E9FB160AA6430C8F6951A8E269215446317094` | 设置中心切到「工作区与 Git」分区 |
| `c-tool-dock.png` | 55110 | `EB49662FFA51FBDC4214B4D1FADFFD7F56494E9F570202A41C3AB2DEEA3DE73A` | 悬停标题栏工具坞，核对展开态图标与可访问名称 |

### 重复字节帧与确定性复现说明

除矩阵 F 的冷启动一致性（同场景两次独立冷启动，字节相同属预期正确证据）外，本轮 64 张截图还有 3 组字节完全相同，逐一说明，避免把同一帧当作独立交互证据：

| 同字节组 | SHA-256（前 8 位） | 成员 | 说明 |
| --- | --- | --- | --- |
| 权限档位循环 | `BA2B7794…` | `a-rich-dark-1280x720`、`c-permission-1` 至 `c-permission-6`（7 张） | 7 张字节相同。`c-permission-*` 的 sidecar 记为 `pid=13084 @ 20:23:34–20:24:00`，`a-rich-dark-1280x720` 记为 `pid=14052 @ 20:12:31`：不同进程、相隔 11 分钟却逐字节相同。本轮无法区分「同夹具确定性渲染」与「复用既有帧」，因此这 6 张 **不构成独立视觉证据**；权限档位不变的判定以 `logs/perm1.png`、`logs/perm4.png` 与 UIA 标签「执行权限：询问确认（Alt+P 循环）」为准（见观察项 4）。 |
| 右栏默认页签 | `570581B3…` | `c-daemon-connected`、`c-rightpanel-diff` | 右栏默认页签即「变更对比」，切到同一页签无视觉增量，状态栏在线态判定以同一帧的 UIA `守护进程已连接 · v0.1.0` 为准。 |
| 定时任务无响应 | `EB49662F…` | `c-modal-schedules`、`c-tool-dock` | 工具坞「定时任务」UIA invoke 后画面未变（见矩阵 C 该行与观察项 3）。 |

`c-palette-closed` 与 `c-palette-open` 此前曾字节相同（同帧复用，关闭态未被真实采集）；本轮已按 R1 意见在 Session 4 用既有 `359e0c3` 二进制补采真实关闭态，两张图现已分离（`FFE0309C…` 对 `E6073385…`）。

### 回归复验：Toast 右边界（3 张）

| 截图 | 字节 | SHA-256 | 交互与核对 |
| :--- | ---: | :--- | :--- |
| `p3-toast-800x480.png` | 30723 | `4A6CB14942ABFE7290C98A238D5C4570AB058B0CDDE21393E09A6A7228D1CAD4` | 800×480 下切换浅色后等待入场结束，采样偏好保存提示 |
| `p3-toast-dismissed.png` | 53510 | `95025E97B44E64A9A10C587FE22FF717D403F6F55B7CD20B44ED8E609742B0AD` | 点击提示右侧关闭图标后复核提示已消失 |
| `p3-toast-theme-settled-1280x720.png` | 57160 | `53886718BF3E97F3E03F079435A6635C7815B7A40CA087199FD85E94B32BFCD6` | 设置内点击纯净浅色，等待 700ms 越过入场，关闭设置后采样偏好保存提示 |

### 矩阵 F：共享预览包冷启动一致性（4 张）

| 截图 | 字节 | SHA-256 | 交互与核对 |
| :--- | ---: | :--- | :--- |
| `f-package-empty-cold1-1120x720.png` | 43711 | `B69EA0E0214F6BCFC5C8C79C190747DD33C536DDBDEE4B8C0A8BA101B35844DC` | 共享预览包 启动空态.cmd 第 1 次独立冷启动，PID=14228 |
| `f-package-empty-cold2-1120x720.png` | 43711 | `B69EA0E0214F6BCFC5C8C79C190747DD33C536DDBDEE4B8C0A8BA101B35844DC` | 共享预览包 启动空态.cmd 第 2 次独立冷启动，PID=5952 |
| `f-package-fixture-cold1-1120x720.png` | 52852 | `39A781ECA05EC5AB075C66E1D0AE26ABDBFEBCBC89EACF65C9D8874FB41F2840` | 共享预览包 启动预览.cmd 第 1 次独立冷启动，PID=41828 |
| `f-package-fixture-cold2-1120x720.png` | 52852 | `39A781ECA05EC5AB075C66E1D0AE26ABDBFEBCBC89EACF65C9D8874FB41F2840` | 共享预览包 启动预览.cmd 第 2 次独立冷启动，PID=31644 |
