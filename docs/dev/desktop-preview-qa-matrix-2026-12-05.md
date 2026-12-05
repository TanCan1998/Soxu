# Soxu #309 四视口与交互证据矩阵

首次全量验收证据来自 `3d8c80cd34d0447295133b48ee7f187e0e457cab`，R1 增量截图的源码身份另列。两轮均使用 Anode Session 4、96 DPI。截图与 sidecar 在 `%TEMP%/soxu-qa-309-r4/shots/`。目录内的工作区及 ConPTY 帧保存在本机，报告仅引用文件名和哈希。完整验收口径见 [r4 真机验收](desktop-preview-qa-r4-2026-12-05.md)。

## 四视口 × 四模式

单元格为截图文件名，不含 `.png`。隔离连接列使用真实已登记工作区，另有 `f1-down`、`f1-up` 的同窗口断线重连配对证据。

| 客户区 | 无 daemon | 隔离 daemon 空项目 | 静态非空夹具 | 隔离 daemon 真实工作区 |
| --- | --- | --- | --- | --- |
| 1280×720 | `matrix-nodaemon-1280x720` | `matrix-empty-1280x720` | `matrix-fixture-1280x720` | `matrix-connected-1280x720` |
| 1120×720 | `matrix-nodaemon-1120x720` | `matrix-empty-1120x720` | `matrix-fixture-1120x720` | `matrix-connected-1120x720` |
| 800×600 | `matrix-nodaemon-800x600` | `matrix-empty-800x600` | `matrix-fixture-800x600` | `matrix-connected-800x600` |
| 800×480 | `matrix-nodaemon-800x480` | `matrix-empty-800x480` | `matrix-fixture-800x480` | `matrix-connected-800x480` |

## 交互记录

| 控件 / 路径 | 鼠标或原生 UIA | 键盘 | 状态证据 |
| --- | --- | --- | --- |
| 左栏开关 / 遮罩 | `seat(36,23)` 打开，`seat(690,320)` 点击遮罩关闭 | `Ctrl+B` 打开，`Esc` 关闭并还焦 | `f2-left-*`、`f2-scrim-*`、`f2-escape-*`、`f2-widen-*` |
| 设置中心 | 在分区列表进入「快捷键与关于」 | `Ctrl+,` 开设置，`Esc` 关闭 | `f3-appearance`、`f3-settings-shortcuts-*`、`f3-settings-closed-*` |
| 快捷键录制 / 恢复默认 | 通过 UIA Invoke 激活录制与恢复 | 扫描码 `Ctrl+Shift+K` | `f3-shortcut-*` 覆盖默认、录制、已录入和复位 |
| Diff、Files、Scripts 页签与过滤框 | UIA Select 页签，点击对应输入框 | Unicode 真实文本输入 `src/中文`，连续两次 `Esc` | `f4-{diff,files,scripts}-*` 覆盖初始空值、输入、清除、还焦 |
| 工作区登记 | 「打开工作区…」→ 原生选择器 → 「选择工作区目录」 | 本轮通过 UIA 设置原生字段 | `live-picker-result` 成功 Toast、项目与工作区 1/1 |
| 终端页签与正文 | UIA Select 终端，点击正文 `seat(1098,420)` | 真实扫描码命令、回车、`Tab`、`Ctrl+L`、`Esc` | `f5-guide` 说明无工作区、`f5-open` 运行中、`f5-command` 回显、`f5-tab` 补全、`f5-clear` 清屏、`f5-escape` 还焦 |
| 右栏刷新 | 点击 `seat(1212,112)` | 本轮未单独复跑键盘激活 | `f6-offline-after` 离线 Toast；`f6-online-loading` 加载及在途 1；`f6-online-settled` Diff 恢复及在途 0 |

## 截图证据的脚本原始表

首次验收执行 `pwsh -NoProfile -File scripts/verify-evidence.ps1 -EvidenceDir "$env:TEMP/soxu-qa-309-r4" -FailOnMissingSidecar`，退出 `0`，原有 79 张 PNG 均有同名 sidecar。以下表格直接摘自首次脚本输出。

| 截图 | 字节 | SHA-256 | frames |
| :--- | ---: | :--- | :--- |
| `f1-down.png` | 39901 | `7C8400C8C48632B0E56DEAC1D167CD75B127736AD6DCC14A0633FD2365D5BB89` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=18699 断线，红色提示可见 / result=已采集 |
| `f1-up.png` | 38334 | `8D2EF7B791A528881811B8AC98F8F1D622CE8AD09EFF799005630A0CB27EDF74` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=18699 自动重连，核对红色提示是否清除 / result=已采集 |
| `f2-escape-800x480.png` | 20507 | `35E643ABD4CACA69E97AC0D1D696912536B7A724208ED94C3354D65C814C394C` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Esc 关闭并还焦 / result=已采集 |
| `f2-escape-800x600.png` | 22754 | `0F1713225A3B4884D2AD97EB2D101E436DD20D2308E4F112029D1719640FAE5B` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Esc 关闭并还焦 / result=已采集 |
| `f2-left-click-800x480.png` | 13483 | `032F4CD474142439EAAD44FEFC3F9E0ABB28F588B444B46E5AD6CB9612E7E231` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=点击 seat(36,23) 打开左抽屉 / result=已采集 |
| `f2-left-click-800x600.png` | 14874 | `33BEBC4B93156AD09D3D1668D7926BF9114D3735898285DF8FADD0EF0D4E305A` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=点击 seat(36,23) 打开左抽屉 / result=已采集 |
| `f2-left-key-800x480.png` | 13483 | `032F4CD474142439EAAD44FEFC3F9E0ABB28F588B444B46E5AD6CB9612E7E231` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Ctrl+B 打开左抽屉 / result=已采集 |
| `f2-left-key-800x600.png` | 14874 | `33BEBC4B93156AD09D3D1668D7926BF9114D3735898285DF8FADD0EF0D4E305A` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Ctrl+B 打开左抽屉 / result=已采集 |
| `f2-left-ready-800x480.png` | 20046 | `2760C7D16A2644E743FF57F42E12DA9177FD109A44D171CCC94B0D0B68B7FF6A` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=左抽屉初态收起 / result=已采集 |
| `f2-left-ready-800x600.png` | 22293 | `F9D0655B44C8EF7C5B44930641D6F5C884F4C38B7C18514866B4304768BEF998` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=左抽屉初态收起 / result=已采集 |
| `f2-scrim-800x480.png` | 20046 | `2760C7D16A2644E743FF57F42E12DA9177FD109A44D171CCC94B0D0B68B7FF6A` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=点击遮罩 seat(690,320) 关闭左抽屉 / result=已采集 |
| `f2-scrim-800x600.png` | 22293 | `F9D0655B44C8EF7C5B44930641D6F5C884F4C38B7C18514866B4304768BEF998` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=点击遮罩 seat(690,320) 关闭左抽屉 / result=已采集 |
| `f2-widen-1120x720.png` | 43011 | `DABEEE2E07F17B9BBA7195904C858305C0DAD0AE4F4308C76E1226FBEE90DAFA` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=左抽屉展开后拓宽，复核阅读列左缘 / result=已采集 |
| `f2-widen-1280x720.png` | 43643 | `9FB134864838721D02B9BAB802B3B3C8E2D08C05260506544AE538154ED2CA0B` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=左抽屉展开后拓宽，复核阅读列左缘 / result=已采集 |
| `f3-appearance.png` | 38853 | `4B5EAACE40CF08CA7F057EDF22E6D4D004A54EF1523A05DDD60649D3DBE1C9B4` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Ctrl+, 打开设置，外观键值排版 / result=已采集 |
| `f3-settings-closed-1280x720.png` | 38875 | `46BDC63EE9FB2C41F820FCBFF94E751266060E0E5ACACA85645F0CBA255A9ED1` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Escape 关闭设置并还焦 / result=已采集 |
| `f3-settings-shortcuts-1280x720.png` | 37001 | `BBEDEEBD84CD628366D4A1923E342836AE71BAFC737E3FC18323751ED323B9CF` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=设置 → 快捷键与关于，键值行两列对齐 / result=已采集 |
| `f3-shortcut-recorded-1280x720.png` | 37200 | `D307F57EF8EB2C5417F5428DC53361C872958FD33ACF11C24E01AD1F44178EA0` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=按下 Ctrl+Shift+K 完成录制 / result=已采集 |
| `f3-shortcut-recording-1280x720.png` | 37477 | `43A05CA376A6932F9287AF0B1F89C35BF6DB5C4315272C5C02F55BEE4974C2B5` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=点击录制胶囊后进入录制态 / result=已采集 |
| `f3-shortcut-reset-1280x720.png` | 37005 | `D8B403453D65B058B304FD944F96795809F60B9555B941EF5AB7821AC5CBB433` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=点击恢复默认回到 Ctrl+K / result=已采集 |
| `f4-diff-clear.png` | 38197 | `B5DBE7282281F3D1656081C6F28E066EFE4432673CF711461C35429E85D80B1F` | method=Anode seat keyboard Esc + PrintWindow 窗口尺寸建图与客户区裁剪 / request_id=n/a / behavior=第一次 Esc 清空过滤值，保留过滤框焦点 / result=已核对 |
| `f4-diff-default.png` | 38167 | `E4B058EAC664F1B5AA401552BB58A8EC85EB0E6BC49CC39F3B3F88FBE2E32BB1` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=首次切入页签，确认过滤值为空 / result=已采集 |
| `f4-diff-focus-return.png` | 36656 | `E997B745ED01D5AE6CC4EB0C17CB43368FACC22BD98A599F1B52221FC571DAF4` | method=Anode seat keyboard Esc + PrintWindow 窗口尺寸建图与客户区裁剪 / request_id=n/a / behavior=连续两次 Esc 清空值并将焦点还给工作区检视器 / result=已核对 |
| `f4-diff-typing.png` | 37730 | `3557498500E71A13DDE70097C9B4CAA29A52828767E006C47C46463EEE90020F` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实输入 src/中文 / result=已采集 |
| `f4-files-clear.png` | 34216 | `E72CEFCB30F9F6BA471BD73771F5F032769D7A384F42D4BFF2F485D00E61AFEA` | method=Anode seat keyboard Esc + PrintWindow 窗口尺寸建图与客户区裁剪 / request_id=n/a / behavior=第一次 Esc 清空过滤值，保留过滤框焦点 / result=已核对 |
| `f4-files-default.png` | 34135 | `E70335A7372E1DAC16E8CF7348B26341D924CB637799BDB5317EB5483B9A6F0A` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=首次切入页签，确认过滤值为空 / result=已采集 |
| `f4-files-focus-return.png` | 31994 | `ED97C6F9CD94B13B9E92E0517EA33A75DF3D6C3862E8D0E2C4D2474DC837BA4D` | method=Anode seat keyboard Esc + PrintWindow 窗口尺寸建图与客户区裁剪 / request_id=n/a / behavior=连续两次 Esc 清空值并将焦点还给工作区检视器 / result=已核对 |
| `f4-files-typing.png` | 33419 | `17CAF31FD1CECA04CE6DAE60B32CCBF3A1FB7004104D420E772E028AA026F1F8` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实输入 src/中文 / result=已采集 |
| `f4-focus-geometry-1280x720.png` | 38407 | `2368C71A6D4AD7F4E0A7D061E74FC493A9B840F1BD4A6D6A7104961BCDFCC4DA` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=工作区与窗口尺寸校准 / result=已采集 |
| `f4-geometry-1280x720.png` | 38407 | `2368C71A6D4AD7F4E0A7D061E74FC493A9B840F1BD4A6D6A7104961BCDFCC4DA` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=工作区与窗口尺寸校准 / result=已采集 |
| `f4-scripts-clear.png` | 38096 | `47F006BB42A808DB4A017470270E132047B584C0298029BA27426A6E8326D55B` | method=Anode seat keyboard Esc + PrintWindow 窗口尺寸建图与客户区裁剪 / request_id=n/a / behavior=第一次 Esc 清空过滤值，保留过滤框焦点 / result=已核对 |
| `f4-scripts-default.png` | 38043 | `E5261BDCAEAA30D9DABF9264669566478B80068ADC672E137482594ACAE6B217` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=首次切入页签，确认过滤值为空 / result=已采集 |
| `f4-scripts-focus-return.png` | 36001 | `22D7CE1E79E94738204E34729677DC084CB63833CD12CF7D5527CB821EE16CC5` | method=Anode seat keyboard Esc + PrintWindow 窗口尺寸建图与客户区裁剪 / request_id=n/a / behavior=连续两次 Esc 清空值并将焦点还给工作区检视器 / result=已核对 |
| `f4-scripts-typing.png` | 37553 | `9F37F43EC218CE0008A6BF44F4B8C46CCF6FE48794C3AD967A5397150863E967` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实输入 src/中文 / result=已采集 |
| `f5-clear.png` | 34991 | `4E7B3585684B22923E3F223A3F0E3EC8EC0442D40773ACC1D221B6344F625A10` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Ctrl+L 清除本地缓冲 / result=已采集 |
| `f5-command.png` | 40580 | `0F20515BFCFBF569925F97E5B5086249C0549474EFF05CD88637D669356503E9` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实扫描码输入 echo r4，回车后检验回显及新提示符 / result=已采集 |
| `f5-escape.png` | 34401 | `993D09191B9762C08AEA59FE8C88155CBF641256FA5C727E9BD88D4761CBD780` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Esc 将焦点还给检视器根 / result=已采集 |
| `f5-guide.png` | 34495 | `63EF93D959A69A7287BDB2A6D9D35CD6819533D3F5415176E5703FFE07A4073B` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=未选工作区时终端显示中文引导 / result=已采集 |
| `f5-open.png` | 40334 | `75DF1CA50670274B14CADDE5577BF503166116DA4DF822824CA2428306E4A070` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=选择终端页签，真实 ConPTY / result=已采集 |
| `f5-origin-1280x720.png` | 38407 | `2368C71A6D4AD7F4E0A7D061E74FC493A9B840F1BD4A6D6A7104961BCDFCC4DA` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=在隔离 daemon 中复用刚登记的临时工作区 / result=已采集 |
| `f5-tab.png` | 40998 | `A047007BA43CBBB912FC9B79B7B6210091B75E7A3D167A8AFD6D85CBC7B13F51` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实扫描码输入 get-chi 后 Tab 补全 / result=已采集 |
| `f6-offline-after.png` | 41186 | `E61302B2FE8230415BF77D2549FE54FDFD7BA8E4F949E4B4B70C63B136775122` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=点击右栏刷新 seat(1212,112)，记录离线反馈 / result=已采集 |
| `f6-offline-before-1280x720.png` | 38512 | `7D8B4B6CE776B78B6FA0C6EAA968DABA83EA75A48EE821A4B3D58DC771ECA11F` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=18699 无监听，点击前基线 / result=已采集 |
| `f6-online-before.png` | 38167 | `E4B058EAC664F1B5AA401552BB58A8EC85EB0E6BC49CC39F3B3F88FBE2E32BB1` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=已选工作区，变更已显示 / result=已采集 |
| `f6-online-geometry-1280x720.png` | 38407 | `2368C71A6D4AD7F4E0A7D061E74FC493A9B840F1BD4A6D6A7104961BCDFCC4DA` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=恢复联网并校准客户区 / result=已采集 |
| `f6-online-loading.png` | 36862 | `40B57C8F95530BD85C28C574536300B2308633B60381F3A07D260C647874FFC8` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=受控延迟：隔离 daemon 暂停处理，点击右栏刷新 / result=已采集 |
| `f6-online-settled.png` | 38224 | `1873D8508028D6A8C7C9A3C82893D14177C0B1C5997A87C5329B7E45E38AEC78` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=隔离 daemon 恢复处理，检查加载态和请求计数归零 / result=已采集 |
| `frames-normal-before-1280x720.png` | 43198 | `16C7D6D69945B5A1DFA52CED4D2441AEF703A3737F5C78ACE09840931E2434D2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=夹具启动后的采样窗口 / result=已采集 |
| `frames-normal-input.png` | 23924 | `6490098B3A66366908E5C48C6DAD6249D8468B6609F59BD35AB82BF426653D81` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=连续输入结束 / result=已采集 |
| `frames-normal-resize-800x600.png` | 22293 | `F9D0655B44C8EF7C5B44930641D6F5C884F4C38B7C18514866B4304768BEF998` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=侧栏测试后切到 800×600 / result=已采集 |
| `frames-reduced-before-1280x720.png` | 43198 | `16C7D6D69945B5A1DFA52CED4D2441AEF703A3737F5C78ACE09840931E2434D2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=夹具启动后的采样窗口 / result=已采集 |
| `frames-reduced-confirmed.png` | 36868 | `30EA3C9A1F85E44B7B3296F358902EA7F0CAC244B8DAB3F72FAB8B681A77489F` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=设置内核对减弱动效已开启 / result=已采集 |
| `frames-reduced-input.png` | 23924 | `6490098B3A66366908E5C48C6DAD6249D8468B6609F59BD35AB82BF426653D81` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=连续输入结束 / result=已采集 |
| `frames-reduced-resize-800x600.png` | 22742 | `7C8006D7BF7C22F7C7D6BD8C45BEC44FF3BCB96D354B1DC0E84E14CF28FC75D7` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=侧栏测试后切到 800×600 / result=已采集 |
| `live-initial-1280x720.png` | 38334 | `8D2EF7B791A528881811B8AC98F8F1D622CE8AD09EFF799005630A0CB27EDF74` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实连接及屏幕校准 / result=已采集 |
| `live-picker-result.png` | 41934 | `3DEE3E0F32EC0B0DE6750B35BD60BB965EF8FB5B8511030D9E341E8DBEE726B7` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=原生选择器确认后实际桌面状态 / result=已采集 |
| `live-registered-geometry-1280x720.png` | 38407 | `2368C71A6D4AD7F4E0A7D061E74FC493A9B840F1BD4A6D6A7104961BCDFCC4DA` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实连接及屏幕校准 / result=已采集 |
| `live-start-1280x720.png` | 38407 | `2368C71A6D4AD7F4E0A7D061E74FC493A9B840F1BD4A6D6A7104961BCDFCC4DA` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=在隔离 daemon 中复用刚登记的临时工作区 / result=已采集 |
| `live-wide-1280x720.png` | 38167 | `E4B058EAC664F1B5AA401552BB58A8EC85EB0E6BC49CC39F3B3F88FBE2E32BB1` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=返回宽布局 / result=已采集 |
| `matrix-connected-1120x720.png` | 37748 | `D5395FED0A418B6CA88DCB29C1ADCAAC39C18607DD78096072291F6123B0B735` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实已登记工作区与 daemon 连接，含未提交变更 / result=已采集 |
| `matrix-connected-1280x720.png` | 38167 | `E4B058EAC664F1B5AA401552BB58A8EC85EB0E6BC49CC39F3B3F88FBE2E32BB1` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实已登记工作区与 daemon 连接，含未提交变更 / result=已采集 |
| `matrix-connected-800x480.png` | 17845 | `5891DE76450DA88C892A073FB5E7764AB49A57DF990D7E6F93D4C5F78FA1F4D5` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实已登记工作区与 daemon 连接，含未提交变更 / result=已采集 |
| `matrix-connected-800x600.png` | 18248 | `E3C2ECA5654CB157C36364E06E4C7714699F2BE8FE8787A06D2EB2C1255611EE` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=真实已登记工作区与 daemon 连接，含未提交变更 / result=已采集 |
| `matrix-empty-1120x720.png` | 37813 | `6FEACACF7AF70FF3CAB0979FED5C000960512AB5008125EC001B3DEC3677382E` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=隔离 daemon 18699 已连接，项目和工作区均为零 / result=已采集 |
| `matrix-empty-1280x720.png` | 38334 | `8D2EF7B791A528881811B8AC98F8F1D622CE8AD09EFF799005630A0CB27EDF74` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=隔离 daemon 18699 已连接，项目和工作区均为零 / result=已采集 |
| `matrix-empty-800x480.png` | 17846 | `5C5716E63DD99B5EEAFFDBEFF3D8E66E9750BB706FFA278309B173ADABB44CAC` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=隔离 daemon 18699 已连接，项目和工作区均为零 / result=已采集 |
| `matrix-empty-800x600.png` | 18248 | `FB53584F7302BF78E3EE24A1D5B6098DB44AA42E45A69EC2E8A9E9CF6A155736` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=隔离 daemon 18699 已连接，项目和工作区均为零 / result=已采集 |
| `matrix-fixture-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=非空静态夹具，关闭网络 / result=已采集 |
| `matrix-fixture-1280x720.png` | 43198 | `16C7D6D69945B5A1DFA52CED4D2441AEF703A3737F5C78ACE09840931E2434D2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=非空静态夹具，关闭网络 / result=已采集 |
| `matrix-fixture-800x480.png` | 20046 | `2760C7D16A2644E743FF57F42E12DA9177FD109A44D171CCC94B0D0B68B7FF6A` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=非空静态夹具，关闭网络 / result=已采集 |
| `matrix-fixture-800x600.png` | 22293 | `F9D0655B44C8EF7C5B44930641D6F5C884F4C38B7C18514866B4304768BEF998` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=非空静态夹具，关闭网络 / result=已采集 |
| `matrix-nodaemon-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=18699 无监听，展示未连接态 / result=已采集 |
| `matrix-nodaemon-1280x720.png` | 38519 | `7438DFA620B1835A74B56E670D839C6D199F0068D1B3E48D1BB6B241993FCE47` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=18699 无监听，展示未连接态 / result=已采集 |
| `matrix-nodaemon-800x480.png` | 19324 | `31822D5F4BB38B6CF334DD1145845D6FD6D8CA871F6FFE7B2C86FA460AED892D` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=18699 无监听，展示未连接态 / result=已采集 |
| `matrix-nodaemon-800x600.png` | 19742 | `CF81C6CF064C79A66BEE2C1FDA0B7C33030F915B1911181DF8DE56B048C11AFC` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=18699 无监听，展示未连接态 / result=已采集 |
| `package-empty-cold1-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动空态.cmd 冷启动 1；无 daemon / result=已采集 |
| `package-empty-cold2-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动空态.cmd 冷启动 2；无 daemon / result=已采集 |
| `package-fixture-cold1-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动预览.cmd 冷启动 1；无 daemon / result=已采集 |
| `package-fixture-cold2-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动预览.cmd 冷启动 2；无 daemon / result=已采集 |

## R1 增量对比与冷启动

以下 13 张均来自 `73370550fe23b935849109ae9bfc368752a6b361`。其中 9 张记录左抽屉焦点和右抽屉断点，4 张记录共享目录冷启动。保留的 79 张首次验收帧仍绑定其原源码。R1 复跑同一截图核对脚本，92 张 PNG 与 92 个 sidecar 全部通过，退出 0。

| 截图 | 字节 | SHA-256 | frames |
| :--- | ---: | :--- | :--- |
| `r1-left-closed-800x600.png` | 22293 | `F9D0655B44C8EF7C5B44930641D6F5C884F4C38B7C18514866B4304768BEF998` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=800×600 左抽屉初态 / result=已采集 |
| `r1-left-escape.png` | 22754 | `0F1713225A3B4884D2AD97EB2D101E436DD20D2308E4F112029D1719640FAE5B` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=Esc 还焦至原左栏开关 / result=已采集 |
| `r1-left-open.png` | 14874 | `33BEBC4B93156AD09D3D1668D7926BF9114D3735898285DF8FADD0EF0D4E305A` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=正常动效左抽屉展开稳定后 / result=已采集 |
| `r1-left-shift-tab.png` | 14874 | `33BEBC4B93156AD09D3D1668D7926BF9114D3735898285DF8FADD0EF0D4E305A` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=连续 6 次 Shift+Tab 后焦点仍在左抽屉 / result=已采集 |
| `r1-left-tab.png` | 14874 | `33BEBC4B93156AD09D3D1668D7926BF9114D3735898285DF8FADD0EF0D4E305A` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=连续 6 次 Tab 后焦点仍在左抽屉 / result=已采集 |
| `r1-package-empty-cold1-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动空态.cmd 冷启动 1，运行共享 r4 目录中的程序 / result=已采集 |
| `r1-package-empty-cold2-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动空态.cmd 冷启动 2，运行共享 r4 目录中的程序 / result=已采集 |
| `r1-package-fixture-cold1-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动预览.cmd 冷启动 1，运行共享 r4 目录中的程序 / result=已采集 |
| `r1-package-fixture-cold2-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动预览.cmd 冷启动 2，运行共享 r4 目录中的程序 / result=已采集 |
| `r1-right-narrow-1119x720.png` | 32876 | `2E3123B9C0ED3B98065FE68166665185BA5B95423F6D8F7042F75A5796CA6B44` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=缩回 1119px 后保持抽屉关闭 / result=已采集 |
| `r1-right-open.png` | 33627 | `D3B24247E9F692BDCC9C667C83CA9E92918ADD193980AD857E890DA7B651EB38` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=1119px Ctrl+J 后右抽屉覆盖 / result=已采集 |
| `r1-right-ready-1119x720.png` | 32902 | `31AB504081FBFBE8207444DF7D2A6EB973302A309DD16A4541DC0908096B87ED` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=1119px 右栏未并排 / result=已采集 |
| `r1-right-widen-1120x720.png` | 40547 | `F31CE06EBAEA194DC77E8F0D7416305C6C46FDD4A76295F79083E4AD66C6E053` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=到 1120px 后转为并排，覆盖层移除 / result=已采集 |

## R2 增量对比与冷启动

以下 7 张来自 `56935eb607b7be90257a38daa1f30c28c8f6e501`：3 张记录退场终态与还焦后的遍历，4 张记录共享目录冷启动。前两轮帧保留各自源码身份。累计 95 张 PNG 与 95 个 sidecar 全部通过，退出 0。Anode 单次按键延迟大于 220ms 退场窗口，因此退场中帧的键盘隔离以 GPUI 虚拟时钟测试为准，不用截图冒充。

| 截图 | 字节 | SHA-256 | frames |
| :--- | ---: | :--- | :--- |
| `r2-exit-closed-800x600.png` | 22293 | `F9D0655B44C8EF7C5B44930641D6F5C884F4C38B7C18514866B4304768BEF998` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=800×600 正常动效初始态 / result=已采集 |
| `r2-exit-restored.png` | 22754 | `0F1713225A3B4884D2AD97EB2D101E436DD20D2308E4F112029D1719640FAE5B` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=退场结束，焦点已还给左栏开关 / result=已采集 |
| `r2-exit-tab.png` | 22520 | `F452EFF9412C65EC51665FFFC469B0082DD485290B5B15A91031E272CFB2BB29` | method=Anode seat + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=退场后 Tab 恢复标题栏遍历 / result=已采集 |
| `r2-package-empty-cold1-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动空态.cmd 冷启动 1，运行共享 r4 目录中的程序 / result=已采集 |
| `r2-package-empty-cold2-1120x720.png` | 37897 | `FA870628B95C6CDA20F156C4BFF254F00DAE15C825DD3978211A8F9C712AF0E3` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动空态.cmd 冷启动 2，运行共享 r4 目录中的程序 / result=已采集 |
| `r2-package-fixture-cold1-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动预览.cmd 冷启动 1，运行共享 r4 目录中的程序 / result=已采集 |
| `r2-package-fixture-cold2-1120x720.png` | 42566 | `3850A80AD7C4273907194653E4617F0C084AA3B8B17AC6DBBF1DECAC733082E2` | method=Anode seat resize + PrintWindow(PW_RENDERFULLCONTENT) 窗口尺寸建图 + ClientToScreen 裁剪 / request_id=n/a / behavior=启动预览.cmd 冷启动 2，运行共享 r4 目录中的程序 / result=已采集 |
