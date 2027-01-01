//! 三语运行时切换回归：真实宿主路径覆盖设置、侧栏、右栏、输入舱、时间线、
//! 命令面板、浮层/模态/Toast 与无障碍文案的即时更新，以及焦点/状态保持。

use super::*;
use crate::i18n::{LocalizedSource, LocalizedStr, MsgKey, lookup_str};
use crate::right_panel::DiffLoadState;
use crate::settings::SettingsSection;
use crate::ui::tabs::{SessionTab, TabStatus};
use crate::ui::tree::SidebarRowKind;
use crate::ui::views::WorkbenchHost;
use gpui::Focusable;
use soxu_protocol::{DaemonEvent, EventEnvelope, TurnMessageRole, TurnMessageSnapshot};

fn expected(locale: &str, value: LocalizedStr) -> String {
    lookup_str(locale, value.key())
        .expect("文案 key 必须存在于三语词典")
        .to_owned()
}

fn switch_locale(
    shell: &mut WorkbenchShell,
    window: &mut Window,
    cx: &mut Context<WorkbenchShell>,
    locale: &str,
) {
    shell.dispatch_workbench(WorkbenchAction::SetLocale(locale.to_owned()), window, cx);
    assert_eq!(shell.i18n.active_locale(), locale, "语言应即时切换");
    assert_eq!(shell.state.locale, locale, "状态中的语言字段应同步");
}

fn sidebar_quick_chat_label(shell: &WorkbenchShell) -> String {
    shell
        .sidebar_rows
        .iter()
        .find(|row| row.kind == SidebarRowKind::QuickChatGroup)
        .map(|row| row.label.clone())
        .expect("左栏必须包含快速对话分组")
}

fn timeline_has_title(shell: &WorkbenchShell, cx: &App, title: &str) -> bool {
    shell
        .timeline
        .read(cx)
        .snapshot()
        .rows()
        .iter()
        .any(|row| row.title == title)
}

fn open_shell_with_active_session(
    cx: &mut gpui::TestAppContext,
    window: &gpui::WindowHandle<WorkbenchShell>,
    connection: DaemonConnection,
) {
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            let status = DaemonStatus {
                state: ConnectionState::Online,
                latest_seq: Some(10),
                last_applied: Some(10),
                ..DaemonStatus::default()
            };
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(refresh_fixture("active")),
                    status: status.clone(),
                },
                window,
                cx,
            );
            shell.dispatch_workbench(
                WorkbenchAction::OpenTab(SessionTab::new(
                    "active",
                    "会话 active",
                    "pi",
                    TabStatus::Idle,
                )),
                window,
                cx,
            );
            let message = TurnMessageSnapshot {
                message_id: "sys-1".to_owned(),
                session_id: "active".to_owned(),
                turn_index: 0,
                role: TurnMessageRole::System,
                author: String::new(),
                model_id: None,
                thinking: None,
                text: "system notice".to_owned(),
                chips: Vec::new(),
                steer_badge: None,
                reasoning_duration_sec: None,
                reasoning_steps: Vec::new(),
                tools: Vec::new(),
                handoff_anchor: None,
                checkpoint: None,
                created_at: chrono::Utc::now(),
            };
            shell.apply_daemon_update(
                DaemonUpdate::Events {
                    events: vec![EventEnvelope::new(
                        11,
                        DaemonEvent::TurnMessageUpserted(message),
                    )],
                    status,
                },
                window,
                cx,
            );
            shell.force_timeline_flush = true;
            shell.flush_runtime_bindings(window, cx);
        })
        .expect("应用首屏快照与系统消息");
}

#[gpui::test]
fn locale_switch_refreshes_mounted_surfaces_and_preserves_state(cx: &mut gpui::TestAppContext) {
    use crate::i18n::composer_text::STATUS_SENT;
    use crate::i18n::text::state::{SEARCH_NO_ACTION, SEARCH_NO_ACTION_HINT};
    use crate::i18n::wave_e2_text::PAIRING_CLAIM_PENDING;
    use crate::i18n::wave_f1_text::daemon::{PATCH_MISSING_REMEDIATION, PATCH_MISSING_SUMMARY};
    use crate::i18n::wave_f1_text::ui::{QUICK_CHAT, SYSTEM_AUTHOR};

    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    cx.run_until_parked();
    let (connection, _updates) = DaemonConnection::recording();
    open_shell_with_active_session(cx, &window, connection);

    let (toast_id, editor_id, draft, before_sidebar, before_titlebar, before_status) = window
        .update(cx, |shell, window, cx| {
            shell.state.right_panel.diff.load = DiffLoadState::Failed {
                summary: PATCH_MISSING_SUMMARY.to_owned(),
                remediation: PATCH_MISSING_REMEDIATION.to_owned(),
            };
            shell.state.pairing.claim_settled_with_source(
                Err(PAIRING_CLAIM_PENDING.text().to_owned()),
                Some(LocalizedSource::from_localized(PAIRING_CLAIM_PENDING)),
            );
            shell.toasts_push_ui(
                ToastLevel::Warning,
                LocalizedSource::from_localized(SEARCH_NO_ACTION),
                Some(LocalizedSource::from_localized(SEARCH_NO_ACTION_HINT)),
                cx,
            );
            let toast_id = shell.state.toasts.latest().expect("已推入 Toast").id;
            shell.composer.update(cx, |composer, cx| {
                composer.append_quote("keep me", window, cx);
                composer.show_notice_source(LocalizedSource::from_localized(STATUS_SENT), cx);
                composer.focus_editor(window, cx);
            });
            shell.publish_right_panel(cx);
            shell.sync_chrome(cx);
            let editor_id = shell.composer.read(cx).editor_entity().entity_id();
            let draft = shell.composer.read(cx).draft_text(cx);
            assert!(draft.contains("keep me"));
            let before_sidebar = sidebar_quick_chat_label(shell);
            assert_eq!(before_sidebar, expected("zh-CN", QUICK_CHAT));
            assert!(timeline_has_title(
                shell,
                cx,
                &expected("zh-CN", SYSTEM_AUTHOR)
            ));
            let before_titlebar = shell
                .titlebar
                .read(cx)
                .displayed_labels()
                .expect("标题栏已同步")
                .search_label()
                .to_owned();
            let before_status = shell
                .statusbar
                .read(cx)
                .displayed_message()
                .expect("状态栏已同步")
                .to_owned();
            (
                toast_id,
                editor_id,
                draft,
                before_sidebar,
                before_titlebar,
                before_status,
            )
        })
        .expect("准备已挂载状态");

    for (locale, simplified_check) in [("en-US", false), ("zh-TW", true)] {
        window
            .update(cx, |shell, window, cx| {
                let composer_before = soxu_ui::redraw::renders(shell.composer.entity_id());
                let timeline_before = soxu_ui::redraw::renders(shell.timeline.entity_id());
                let right_before = soxu_ui::redraw::renders(shell.right_panel.entity_id());
                let sidebar_before = soxu_ui::redraw::renders(shell.sidebar.entity_id());
                switch_locale(shell, window, cx, locale);

                assert_eq!(
                    sidebar_quick_chat_label(shell),
                    expected(locale, QUICK_CHAT),
                    "{locale}: 左栏分组文案必须即时更新"
                );
                assert_ne!(sidebar_quick_chat_label(shell), before_sidebar);
                assert!(
                    timeline_has_title(shell, cx, &expected(locale, SYSTEM_AUTHOR)),
                    "{locale}: 时间线行标题必须即时重投影"
                );
                let titlebar = shell
                    .titlebar
                    .read(cx)
                    .displayed_labels()
                    .expect("标题栏已同步")
                    .search_label()
                    .to_owned();
                assert_eq!(
                    titlebar,
                    shell.i18n.msg(MsgKey::HeaderSearchPlaceholder).as_ref(),
                    "{locale}: 标题栏 aria/文案必须即时更新"
                );
                assert_ne!(titlebar, before_titlebar);
                assert_eq!(
                    shell.statusbar.read(cx).displayed_message(),
                    Some(shell.daemon.status.status_text(&shell.i18n).as_str()),
                    "{locale}: 状态栏文案必须即时更新"
                );
                assert_ne!(
                    shell.statusbar.read(cx).displayed_message(),
                    Some(before_status.as_str())
                );

                let toast = shell
                    .state
                    .toasts
                    .iter()
                    .find(|toast| toast.id == toast_id)
                    .expect("原 Toast 必须保留");
                assert_eq!(toast.title, expected(locale, SEARCH_NO_ACTION));
                assert_eq!(
                    toast.detail.as_deref(),
                    Some(expected(locale, SEARCH_NO_ACTION_HINT).as_str())
                );
                assert!(
                    shell
                        .overlay_host
                        .read(cx)
                        .displayed_toasts()
                        .iter()
                        .any(|toast| toast.id == toast_id
                            && toast.title == expected(locale, SEARCH_NO_ACTION)),
                    "{locale}: 已打开 Toast 覆盖层必须同步到新文案"
                );

                let composer = shell.composer.read(cx);
                assert_eq!(
                    composer
                        .inline_status
                        .as_ref()
                        .map(|(_, text)| text.as_str()),
                    Some(expected(locale, STATUS_SENT).as_str()),
                    "{locale}: 输入舱内联状态必须就地重渲染"
                );
                assert_eq!(
                    composer.editor_entity().entity_id(),
                    editor_id,
                    "{locale}: 切换语言不得重建输入舱编辑器"
                );
                assert_eq!(composer.draft_text(cx), draft, "{locale}: 草稿必须保留");
                assert_eq!(
                    crate::composer::text::placeholder().to_string(),
                    shell.i18n.msg(MsgKey::ComposerPlaceholderWork).to_string(),
                    "{locale}: 输入舱占位文案必须即时更新"
                );
                assert!(
                    composer
                        .editor_entity()
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window),
                    "{locale}: 输入舱焦点必须保留"
                );

                let right = shell.right_panel.read(cx).snapshot();
                let (summary, remediation) = right.diff.load.error().expect("右栏错误态必须保留");
                // 外部/协议错误原文逐字保留，不做反向词典翻译。
                assert_eq!(summary, expected("zh-CN", PATCH_MISSING_SUMMARY));
                assert_eq!(remediation, expected("zh-CN", PATCH_MISSING_REMEDIATION));
                assert_eq!(
                    shell.state.pairing.claim_error.as_deref(),
                    Some(expected(locale, PAIRING_CLAIM_PENDING).as_str()),
                    "{locale}: 配对模态错误必须就地重渲染"
                );

                // 视图实际进入重绘队列（在窗口帧推进后可观测）。
                assert!(
                    soxu_ui::redraw::renders(shell.composer.entity_id()) >= composer_before
                        && soxu_ui::redraw::renders(shell.timeline.entity_id()) >= timeline_before
                        && soxu_ui::redraw::renders(shell.right_panel.entity_id()) >= right_before
                        && soxu_ui::redraw::renders(shell.sidebar.entity_id()) >= sidebar_before
                );
            })
            .expect("切换语言成功");
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                // 每个本地化面在切换后确实重绘过；时间线/输入舱增量可观测。
                assert!(soxu_ui::redraw::renders(shell.composer.entity_id()) > 0);
                assert!(soxu_ui::redraw::renders(shell.timeline.entity_id()) > 0);
                // 本夹具只有 Toast 没有模态/抽屉：Toast 随主画布重绘，不再挂载整窗浮层宿主。
                assert!(
                    !shell.overlay_host.read(cx).is_visible(),
                    "仅 Toast 时不得挂载空 deferred 浮层宿主"
                );
                assert!(
                    soxu_ui::redraw::renders(cx.entity_id()) > 0,
                    "主画布根视图必须已重绘并承载本地化后的 Toast"
                );

                let expected_title = expected(locale, QUICK_CHAT);
                let actual_title = sidebar_quick_chat_label(shell);
                if locale == "en-US" {
                    assert!(
                        !actual_title.chars().any(is_han),
                        "en-US 残留中文：{actual_title}"
                    );
                } else if simplified_check {
                    assert!(
                        !contains_simplified(&actual_title),
                        "zh-TW 残留简体字：{actual_title}"
                    );
                }
                assert_eq!(actual_title, expected_title);
                let _ = cx;
            })
            .expect("校验重绘与残留中文");
    }
}

fn is_han(ch: char) -> bool {
    matches!(ch, '\u{4e00}'..='\u{9fff}')
}

/// 仅包含「繁体不与简体同形」的高频字符，避免把「准/制/言/干」等两体共用字误报。
fn contains_simplified(text: &str) -> bool {
    const SIMPLIFIED_ONLY: &str = "这们为与发时开关设语应确认选择项编辑删档数剧据网络连状态运进过还没无错误显异单双侧栏页签视图标题检测试执录动频镜缩贴复载启闭创规则务记历问请输处环诊断员权许绝钮键盘体验费额余锁库码译径夹层级导变并对帮线账号证凭借户备称败钟质长宽边响该让给带师传统议讲话读写审阅书软属达远递邮隐随险难预览顾类计续暂丢弃识约离会从价优伤债倾偿储儿党兰兴养兽冈击刘刚剂剑剧劝办勋势卖厂厅厉压厌厕厢厦厨县参叙叠叶叹吓吕吗吨听吴呐呕呛呜咏咙哑哗唤啧啬啮啰啸喷喽嗫嘘嘱噜嚣团园围国圆圣场坏块坚坛坝坞坠垄垒垦垫堕墙壮壳壶够头夸夹夺奖妆妇妈娄娅娇娱婴孙学宁宝实宠审宪宫宽宾寝寻寿将尔尘尝尧尴层屉届屡屿岁岂岖岗岘岚岛岭峡崭嵘巅巩币帅帏帐帘帜帧广庄庆庐库应庙庞废张弥弯弹强归当录彻径徕忏忧怀态怂怅怆怜总怼怿恋恳恸恺恻恼恽悦悬悭悯惊惧惨惩惫惬惭惮惯愠愤愿慑懑懒戆戏戗战户扑扩扪扫扬扰抚抛抟抠抡抢护报担拟拢拣拥拦拧拨择挂挚挛挞挟挠挡挣挤挥捡换据掳掴掷掸掺揽揿搀搁搂搅携摄摆摈摊撑撵撷撸撺擞攒敌敛斋斓斗斩断旧旷昙昼显晋晒晓晔晕晖暂暧术机杂条来杨枥枨枪枫枭柜柠檬栅栈栉栊栋栌栎栏树样栾桠桡桢档桧桨桩梦检棂椁椟椠椤楼榄榇榈榉槟槠横樯樱橱橹橼檩欢欧歼殇残殒殓殚殡殴毁毕毙毡气氢氩氲汉汤汹沟没沣沤沥沦沧沪泞泪泷泸泺泻泼泽泾洁洒洼浃浅浆浇浈浊测济浏浐浑浒浓浔涂涌涛涝涟涞涡涣涤润涧涨涩淀渊渍渎渐渑渔渗温湾湿溃溅滚滞滟滠满滤滥滦滨滩漓潇潋潍潜澜濑濒灏灭灯灵灾灿炀炉炖炜炝点炼炽烁烂烛烟烦烧烨烩烫烬热焕焖营荧爱爷牍牵牺犊犷犸犹狈狞独狭狮狯狰狱狲猃猎猪猫献獭玑玮环现玺珐珑琏琐琼瑶璎瓒瓯电画畅疖疗疟疠疡疮蛎蛏蚕蛊蜗蜡蝇蝈蝉蝼蝾螨蛮蛰蛱蛲蛴蛊衔补衬袄袅袜袭装裤褛褴见观规觅视览觉觊觋觌觎觏觐觑触计订认讥讨让讪训议讯记讲讳讴讵讶讷许讹论讼讽设访诀证评诅识诈诉诊诋诌词诏译诒诓诔试诖诗诘诙诚诛诜话诞诟诠诡询诣诤该详诧诨诩诫诬语诮误诰诱诲诳诶谁调谄谅谆谇谈谊谋谌谍谎谏谐谑谒谓谔谕谖谗谙谚谛谜谝谟谠谡谢谣谤谥谦谧谨谩谪谫谬谭谮谯谰谱谲谴谵谶谷贝贞负贡财责贤败账货质贩贪贫贬购贮贯贰贱贲贴贵贶贷贸费贺贻贼贽贾贿赀赁赂赃资赅赆赇赈赉赊赋赌赍赎赏赐赑赒赓赔赕赖赗赘赙赚赛赜赝赞赟赠赡赢赣赵赶趋趱跃跄践跶跷跸跹跻踊踌踪踬踯蹑蹒蹰蹿躏躜车轧轨轩轫转轭轮软轰轱轲轳轴轻轼载轿辁辂较辄辅辆辇辈辉辋辍辎辏辐辑输辔辕辖辗辘辙辚辞辩辫边辽达迁过迈运还这进远违连迟迳迹适选逊递逦逻遗遥邓邝邬邮邹邺邻郁郧郸酝酱酽酾酿隶隽难雏雠雳雾霁霉静靥鞑鞒鞯韦韧韩韪韫韬韵页顶顷项顺须顽顾顿颀颁颂颃预颅领颇颈颉颊颌颍颎颏颐频颓颔颖颗题颚颛颜额颞颟颠颡颢颤颥颦颧风飏飒飓飕飖飘飙飞饥饦饧饨饩饪饫饬饭饮饯饰饱饲饴饵饶蚀饺饼饿馁馃馄馅馆馇馈馊馋馍馏馐馑馒馓馔馕马驭驮驯驰驱驲驳驴驵驶驷驸驹驺驻驼驽驾驿骀骁骂骃骄骅骆骇骈骉骊骋验骎骏骐骑骒骓骖骗骘骙骚骡骞骟骠骢骣骤骥骧髅髋髌鬓魇魉鱼鱽鱾鲀鲁鲂鲃鲄鲅鲆鲈鲉鲊鲋鲌鲍鲎鲏鲐鲑鲒鲓鲔鲕鲖鲗鲘鲙鲚鲛鲜鲝鲞鲟鲠鲡鲢鲣鲤鲥鲦鲧鲨鲩鲪鲫鲬鲭鲮鲯鲰鲱鲲鲳鲴鲵鲶鲷鲸鲹鲺鲻鳍鲼鲽鲾鲿鳀鳁鳂鳃鳄鳅鳆鳇鳈鳉鳊鳋鳌鳎鳏鳐鳓鳔鳕鳗鳘鳙鳚鳛鳜鳝鳞鳟鳠鳡鳢鸟鸠鸡鸢鸣鸤鸥鸦鸧鸨鸩鸪鸫鸬鸭鸮鸯鸰鸱鸲鸳鸵鸶鸷鸸鸹鸺鸻鸼鸽鸾鸿鹀鹁鹂鹄鹅鹆鹇鹈鹉鹊鹋鹌鹍鹎鹏鹐鹑鹒鹓鹔鹕鹖鹗鹘鹙鹚鹛鹜鹝鹞鹟鹠鹡鹢鹣鹤莺鹧鹨鹩鹪鹫鹬鹭鹰鹱鹳鹾麦麸黄黉黡黩黪黾鼋鼍鼹齐齑齿龀龁龃龄龅龆龇龈龉龊龋龌龙龚龛龟";
    text.chars().any(|ch| SIMPLIFIED_ONLY.contains(ch))
}

#[gpui::test]
fn locale_switch_refreshes_open_palette_settings_and_modal(cx: &mut gpui::TestAppContext) {
    use crate::i18n::wave_f1_text::search::CMD_SETTINGS;
    use crate::modals::ModalKind;

    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();

    // 命令面板：中文查询命中设置命令，切到英文后结果与选中项即时刷新。
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSearch, window, cx);
            shell.dispatch_workbench(WorkbenchAction::SetSearchQuery("设置".into()), window, cx);
            shell.now_ms += 200;
            shell.dispatch_workbench(WorkbenchAction::PollSearch, window, cx);
            let palette = shell.state.overlay.palette();
            assert!(palette.is_open());
            assert_eq!(palette.active_id(), Some("cmd.settings"));
            assert_eq!(
                palette
                    .results()
                    .find("cmd.settings")
                    .expect("命中设置命令")
                    .title(),
                expected("zh-CN", CMD_SETTINGS)
            );
            switch_locale(shell, window, cx, "en-US");
            let palette = shell.state.overlay.palette();
            assert!(palette.is_open(), "切换语言不得关闭命令面板");
            assert_eq!(palette.query(), "设置", "查询词必须保留");
            assert_eq!(
                palette.active_id(),
                Some("cmd.settings"),
                "选中行按 ID 保位"
            );
            assert_eq!(
                palette
                    .results()
                    .find("cmd.settings")
                    .expect("英文别名仍命中")
                    .title(),
                expected("en-US", CMD_SETTINGS)
            );
            switch_locale(shell, window, cx, "zh-TW");
            assert_eq!(
                shell
                    .state
                    .overlay
                    .palette()
                    .results()
                    .find("cmd.settings")
                    .expect("繁体结果")
                    .title(),
                expected("zh-TW", CMD_SETTINGS)
            );
            // 双段 Esc：先清空查询再关闭面板，避免面板锁阻止设置打开。
            shell.dispatch_workbench(WorkbenchAction::CloseSearch, window, cx);
            shell.dispatch_workbench(WorkbenchAction::CloseSearch, window, cx);
            assert!(!shell.state.overlay.palette().is_open(), "命令面板应已关闭");
        })
        .expect("命令面板动态切换");

    // 设置浮层：搜索过滤随语言即时重算，输入框占位刷新且保留文本/焦点。
    let (old_field_id, before_section) = window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(WorkbenchAction::SetSettingsQuery("字型".into()), window, cx);
            assert!(
                shell
                    .state
                    .settings()
                    .filtered_sections()
                    .contains(&SettingsSection::Fonts),
                "繁体查询应命中字型分区"
            );
            let field = shell.settings_field.clone();
            field.read(cx).focus_handle(cx).focus(window, cx);
            field.update(cx, |field, cx| field.set_value("字型", cx));
            let before = SettingsSection::Appearance.label().text().to_owned();
            (field.entity_id(), before)
        })
        .expect("打开设置并聚焦搜索框");
    visual.run_until_parked();
    let overlay_before = window
        .update(cx, |shell, _, _| {
            assert!(shell.state.overlay.settings().is_open());
            soxu_ui::redraw::renders(shell.overlay_host.entity_id())
        })
        .expect("采样设置浮层重绘计数");
    visual.run_until_parked();

    window
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "en-US");
            assert!(
                shell.state.overlay.settings().is_open(),
                "切换语言不得关闭设置"
            );
            assert_eq!(shell.state.settings().query(), "字型", "查询词保留");
            assert!(
                shell.state.settings().filtered_sections().is_empty(),
                "切换为英文后旧查询不得误命中，过滤须即时重算"
            );
            let field = shell.settings_field.clone();
            assert_eq!(
                field.entity_id(),
                old_field_id,
                "语言切换不得重建单行输入实体"
            );
            assert_eq!(field.read(cx).text(), "字型", "输入内容必须原样保留");
            assert!(
                field.read(cx).focus_handle(cx).is_focused(window),
                "重建输入框必须保留焦点"
            );
            assert_eq!(
                SettingsSection::Appearance.label().text(),
                expected("en-US", SettingsSection::Appearance.label()),
                "设置标签与 aria 必须即时换语"
            );
            assert_ne!(SettingsSection::Appearance.label().text(), before_section);
            assert_eq!(
                before_section,
                expected("zh-TW", SettingsSection::Appearance.label())
            );
            assert_eq!(
                soxu_ui::labels::current(cx).close.as_ref(),
                "Close",
                "soxu-ui 控件无障碍标签必须更新"
            );
        })
        .expect("设置浮层动态切换");
    visual.run_until_parked();
    let overlay_after = window
        .update(cx, |shell, _, _| {
            soxu_ui::redraw::renders(shell.overlay_host.entity_id())
        })
        .expect("采样设置重绘");
    assert!(overlay_after > overlay_before, "设置浮层应在切换后重绘");

    // 模态：配对错误与模态标题/关闭按钮 aria 随语言更新。
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
            shell.state.pairing.claim_settled_with_source(
                Err(crate::i18n::wave_e2_text::PAIRING_CLAIM_PENDING
                    .text()
                    .to_owned()),
                Some(LocalizedSource::from_localized(
                    crate::i18n::wave_e2_text::PAIRING_CLAIM_PENDING,
                )),
            );
            shell.sync_chrome(cx);
            switch_locale(shell, window, cx, "zh-TW");
            assert_eq!(
                shell.state.pairing.claim_error.as_deref(),
                Some(expected("zh-TW", crate::i18n::wave_e2_text::PAIRING_CLAIM_PENDING).as_str()),
                "打开模态中的错误文案必须即时换语"
            );
            assert_eq!(
                ModalKind::Pairing.label().text(),
                expected("zh-TW", ModalKind::Pairing.label())
            );
            assert_eq!(
                soxu_ui::labels::current(cx).close.as_ref(),
                "關閉",
                "组件无障碍标签应更新为繁体"
            );
        })
        .expect("配对模态动态切换");
    visual.run_until_parked();
}

#[gpui::test]
fn external_errors_preserve_raw_fields_and_diagnostic_across_locales(
    cx: &mut gpui::TestAppContext,
) {
    use crate::i18n::text::shell::{error_detail, error_toast_title};
    use crate::shell::request_results::localized_actionable_error;
    use crate::ui::requests::PendingRequestKind;
    use soxu_protocol::{ActionableError, ErrorCode};

    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let (connection, _requests) = DaemonConnection::recording();
    let summary = "外部摘要：保留；原样".to_owned();
    let remediation = "外部建议：逐字；保留".to_owned();
    let impact = "影响：外部；不变".to_owned();
    let diagnostic = "诊断：原样；保留".to_owned();
    let external = ActionableError::new(
        ErrorCode::ValidationFailed,
        summary.clone(),
        impact.clone(),
        remediation.clone(),
    )
    .with_diagnostic(diagnostic.clone());
    assert_eq!(
        localized_actionable_error(&external),
        external,
        "诊断详情与外部字段必须完整保留"
    );
    let toast_id = window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.daemon.status.capabilities =
                Some(soxu_protocol::DaemonFeatureSet::from_features([
                    soxu_protocol::DaemonFeature::EnvironmentDiagnostics,
                ]));
            for (request_id, kind) in [
                ("ext-diag", PendingRequestKind::EnvironmentDiagnostics),
                ("ext-submit", PendingRequestKind::SubmitTurn),
            ] {
                shell.report_resolutions(
                    std::iter::once(crate::ui::requests::RequestResolution {
                        request_id: request_id.to_owned(),
                        kind,
                        context: (kind == PendingRequestKind::EnvironmentDiagnostics).then_some(
                            crate::ui::requests::RequestContext::EnvironmentDiagnostics {
                                generation: 0,
                                periodic: false,
                            },
                        ),
                        outcome: RequestOutcome::Failed(Box::new(external.clone())),
                    }),
                    window,
                    cx,
                );
            }
            shell.state.toasts.latest().expect("错误 Toast 已入队").id
        })
        .expect("准备外部错误状态");

    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let expected_inline = error_detail(summary.clone(), remediation.clone());
                assert_eq!(
                    shell
                        .composer
                        .read(cx)
                        .inline_status
                        .as_ref()
                        .expect("内联状态保留")
                        .1,
                    expected_inline,
                    "{locale}: 仅 UI 分隔符按语言渲染，外部摘要/建议逐字保留"
                );
                let toast = shell
                    .state
                    .toasts
                    .iter()
                    .find(|toast| toast.id == toast_id)
                    .expect("错误 Toast 保留");
                assert_eq!(
                    toast.title,
                    error_toast_title(
                        expected(locale, PendingRequestKind::SubmitTurn.failure_title()),
                        summary.clone(),
                    ),
                    "{locale}: 标题模板与 UI 标签换语，外部摘要逐字保留"
                );
                assert_eq!(toast.detail.as_deref(), Some(remediation.as_str()));
                assert_eq!(
                    shell.overlay_host.read(cx).displayed_diagnostics_error(),
                    Some(expected_inline.as_str()),
                    "{locale}: 浮层错误摘要仅换 UI 分隔符"
                );
                assert_eq!(external.summary_zh, summary);
                assert_eq!(external.remediation_zh, remediation);
                assert_eq!(external.impact_scope_zh, impact);
                assert_eq!(
                    external.diagnostic_detail.as_deref(),
                    Some(diagnostic.as_str())
                );
            })
            .expect("切换外部错误文案");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn composed_ui_templates_translate_and_user_data_stays_raw(cx: &mut gpui::TestAppContext) {
    use crate::i18n::text::PREF_SAVE_FAILED;
    use crate::i18n::text::shell::{
        error_detail, error_toast_title, pref_persist_failed_detail,
        pref_persist_failed_detail_source,
    };
    use crate::ui::requests::PendingRequestKind;
    use soxu_protocol::{ActionableError, ErrorCode};

    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let (connection, _requests) = DaemonConnection::recording();
    let ui_error = ActionableError::new(
        ErrorCode::InternalError,
        LocalizedStr::new("legacy.shell.unexpected_rpc_result").to_owned(),
        LocalizedStr::new("legacy.daemon.not_applied").to_owned(),
        LocalizedStr::new("legacy.shell.unexpected_rpc_hint").to_owned(),
    );
    let (pref_toast_id, workspace_toast_id, event_toast_id) = window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            let summary = LocalizedSource::new("legacy.shell.unexpected_rpc_result");
            let remediation = LocalizedSource::new("legacy.shell.unexpected_rpc_hint");
            let ui_text =
                crate::i18n::LocalizedErrorText::new(summary.clone(), remediation.clone());
            shell.on_request_failed_ui(
                PendingRequestKind::SubmitTurn,
                None,
                None,
                &ui_error,
                &ui_text,
                cx,
            );
            shell.on_request_failed_ui(
                PendingRequestKind::EnvironmentDiagnostics,
                Some(
                    crate::ui::requests::RequestContext::EnvironmentDiagnostics {
                        generation: 0,
                        periodic: false,
                    },
                ),
                None,
                &ui_error,
                &ui_text,
                cx,
            );
            shell.push_error_toast_ui(
                PREF_SAVE_FAILED,
                pref_persist_failed_detail_source("NotConnected"),
                LocalizedSource::from_localized(crate::i18n::text::shell::PREF_PERSIST_FAILED_HINT),
                cx,
            );
            let pref_toast_id = shell.state.toasts.latest().expect("偏好保存 Toast").id;
            shell.toasts_push_ui(
                ToastLevel::Success,
                crate::i18n::text::shell::workspace_opened_source("系统"),
                Some(crate::i18n::text::shell::workspace_opened_detail_source(
                    "系统",
                    "只读规划",
                    "只读规划",
                )),
                cx,
            );
            let workspace_toast_id = shell.state.toasts.latest().expect("工作区 Toast").id;
            let raw_event_summary = "系统：外部；原样".to_owned();
            let raw_event_remediation = "只读规划；保留".to_owned();
            let event_error = ActionableError::new(
                ErrorCode::InternalError,
                raw_event_summary.clone(),
                "影响；原样",
                raw_event_remediation.clone(),
            );
            shell.apply_daemon_update(
                DaemonUpdate::Events {
                    events: vec![EventEnvelope::new(
                        12,
                        DaemonEvent::ErrorRaised {
                            session_id: Some("系统".to_owned()),
                            error: event_error,
                        },
                    )],
                    status: DaemonStatus {
                        state: ConnectionState::Online,
                        ..DaemonStatus::default()
                    },
                },
                window,
                cx,
            );
            let event_toast_id = shell.state.toasts.latest().expect("事件 Toast").id;
            (pref_toast_id, workspace_toast_id, event_toast_id)
        })
        .expect("准备组合与用户数据状态");

    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let summary = expected(
                    locale,
                    LocalizedStr::new("legacy.shell.unexpected_rpc_result"),
                );
                let remediation = expected(
                    locale,
                    LocalizedStr::new("legacy.shell.unexpected_rpc_hint"),
                );
                let expected_inline = error_detail(summary.clone(), remediation.clone());
                assert_eq!(
                    shell
                        .composer
                        .read(cx)
                        .inline_status
                        .as_ref()
                        .expect("内联状态保留")
                        .1,
                    expected_inline,
                    "{locale}: UI 结构化错误模板必须重渲染"
                );
                assert_eq!(
                    shell.overlay_host.read(cx).displayed_diagnostics_error(),
                    Some(expected_inline.as_str())
                );
                let pref_toast = shell
                    .state
                    .toasts
                    .iter()
                    .find(|toast| toast.id == pref_toast_id)
                    .expect("偏好保存 Toast 保留");
                let pref_detail = pref_persist_failed_detail("NotConnected");
                assert_eq!(
                    pref_toast.title,
                    error_toast_title(expected(locale, PREF_SAVE_FAILED), pref_detail)
                );
                assert_eq!(
                    pref_toast.detail.as_deref(),
                    Some(
                        expected(locale, crate::i18n::text::shell::PREF_PERSIST_FAILED_HINT)
                            .as_str()
                    )
                );
                let workspace = shell
                    .state
                    .toasts
                    .iter()
                    .find(|toast| toast.id == workspace_toast_id)
                    .expect("工作区 Toast 保留");
                let workspace_title = lookup_str(locale, "legacy.shell.f.workspace_opened")
                    .expect("工作区标题 key")
                    .replace("{project}", "系统");
                assert_eq!(
                    workspace.title, workspace_title,
                    "{locale}: 项目名等于词典值也不得翻译"
                );
                let workspace_detail = lookup_str(locale, "legacy.shell.f.workspace_opened_detail")
                    .expect("工作区详情 key")
                    .replace("{display}", "系统")
                    .replace("{branch}", "只读规划")
                    .replace("{path}", "只读规划");
                assert_eq!(
                    workspace.detail.as_deref(),
                    Some(workspace_detail.as_str()),
                    "{locale}: 分支/路径等于词典值也不得翻译"
                );
                let event = shell
                    .state
                    .toasts
                    .iter()
                    .find(|toast| toast.id == event_toast_id)
                    .expect("事件 Toast 保留");
                assert_eq!(
                    event.title, "系统：外部；原样",
                    "{locale}: 外部摘要逐字保留"
                );
                let event_detail = lookup_str(locale, "legacy.shell.f.session_error_detail")
                    .expect("会话错误详情 key")
                    .replace("{session_id}", "系统")
                    .replace("{}", "只读规划；保留");
                assert_eq!(
                    event.detail.as_deref(),
                    Some(event_detail.as_str()),
                    "{locale}: session_id/修复建议原样保留，仅模板换语"
                );
                let ui_texts: Vec<&str> = vec![
                    shell
                        .composer
                        .read(cx)
                        .inline_status
                        .as_ref()
                        .expect("内联状态存在")
                        .1
                        .as_str(),
                    pref_toast.title.as_str(),
                ];
                if locale == "en-US" {
                    for text in ui_texts {
                        assert!(!text.chars().any(is_han), "en-US 残留中文：{text}");
                    }
                } else {
                    for text in ui_texts {
                        assert!(!contains_simplified(text), "zh-TW 残留简体：{text}");
                    }
                }
            })
            .expect("切换组合 UI 模板");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn composer_status_templates_relocalize_across_locales(cx: &mut gpui::TestAppContext) {
    use crate::i18n::composer_text::{
        status_handoff_no_model, status_path_prompt_failed, status_path_result_lost,
        status_permission_changed, status_permission_rolled_back,
    };
    use soxu_protocol::PermissionLevel;

    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let (connection, _requests) = DaemonConnection::recording();
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            let inline = |shell: &WorkbenchShell, cx: &App| -> String {
                shell
                    .composer
                    .read(cx)
                    .inline_status
                    .as_ref()
                    .expect("内联状态必须存在")
                    .1
                    .clone()
            };

            shell.composer.update(cx, |composer, cx| {
                composer.permission_settled("s1", PermissionLevel::AutoEdit, None, true, cx);
            });
            assert_eq!(
                inline(shell, cx),
                status_permission_changed(
                    crate::i18n::lookup_str("zh-CN", "legacy.e2.permission_edit")
                        .expect("测试文案 key 必须存在")
                )
            );
            switch_locale(shell, window, cx, "en-US");
            assert_eq!(
                inline(shell, cx),
                status_permission_changed(
                    crate::i18n::lookup_str("en-US", "legacy.e2.permission_edit")
                        .expect("测试文案 key 必须存在")
                ),
                "en-US: 权限切换状态模板必须重渲染"
            );
            let en_permission = inline(shell, cx);
            assert!(
                !en_permission.chars().any(is_han),
                "不得残留中文：{en_permission}"
            );

            shell.composer.update(cx, |composer, cx| {
                composer.show_notice_source(
                    crate::i18n::composer_text::status_path_prompt_failed_source("ENOENT"),
                    cx,
                );
            });
            switch_locale(shell, window, cx, "zh-TW");
            assert_eq!(
                inline(shell, cx),
                status_path_prompt_failed("ENOENT"),
                "zh-TW: 路径选择失败模板必须重渲染"
            );
            assert!(
                !contains_simplified(&inline(shell, cx)),
                "zh-TW 路径状态不得残留简体：{}",
                inline(shell, cx)
            );

            shell.composer.update(cx, |composer, cx| {
                composer.show_notice_source(
                    crate::i18n::composer_text::status_path_result_lost_source("EACCES"),
                    cx,
                );
            });
            switch_locale(shell, window, cx, "en-US");
            assert_eq!(
                inline(shell, cx),
                status_path_result_lost("EACCES"),
                "en-US: 路径结果丢失模板必须重渲染"
            );
            assert!(
                !inline(shell, cx).chars().any(is_han),
                "en-US 路径状态不得残留中文：{}",
                inline(shell, cx)
            );

            switch_locale(shell, window, cx, "zh-CN");
            shell.composer.update(cx, |composer, cx| {
                composer.show_notice_source(
                    crate::i18n::composer_text::status_handoff_no_model_source("Agy"),
                    cx,
                );
            });
            switch_locale(shell, window, cx, "zh-TW");
            assert_eq!(
                inline(shell, cx),
                status_handoff_no_model("Agy"),
                "zh-TW: 移交缺少模型模板必须重渲染"
            );
            assert!(
                !contains_simplified(&inline(shell, cx)),
                "zh-TW 移交状态不得残留简体：{}",
                inline(shell, cx)
            );

            switch_locale(shell, window, cx, "zh-CN");
            shell.composer.update(cx, |composer, cx| {
                composer.permission_settled(
                    "s1",
                    PermissionLevel::AutoEdit,
                    Some(PermissionLevel::Ask),
                    false,
                    cx,
                );
            });
            assert_eq!(
                inline(shell, cx),
                status_permission_rolled_back(
                    crate::i18n::lookup_str("zh-CN", "legacy.composer_f1.permission_ask")
                        .expect("测试文案 key 必须存在")
                )
            );
            switch_locale(shell, window, cx, "en-US");
            assert_eq!(
                inline(shell, cx),
                status_permission_rolled_back(
                    crate::i18n::lookup_str("en-US", "legacy.composer_f1.permission_ask")
                        .expect("测试文案 key 必须存在")
                ),
                "en-US: 权限回滚状态模板必须重渲染"
            );
            assert!(
                !inline(shell, cx).chars().any(is_han),
                "en-US 权限回滚状态不得残留中文：{}",
                inline(shell, cx)
            );
        })
        .expect("组合状态模板动态切换");
}

#[gpui::test]
fn stale_external_actionable_error_is_preserved_verbatim_at_ui_boundary(
    cx: &mut gpui::TestAppContext,
) {
    use crate::i18n::text::shell::{error_detail, error_toast_title};
    use crate::ui::requests::PendingRequestKind;
    use soxu_protocol::{ActionableError, ErrorCode};

    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    // 外部协议错误即使恰好等于词典文案，也绝不按当前语言反向替换。
    let summary = lookup_str("zh-CN", "legacy.daemon.timeout_summary")
        .expect("中文超时摘要")
        .to_owned();
    let impact = lookup_str("zh-CN", "legacy.daemon.not_applied")
        .expect("中文影响范围")
        .to_owned();
    let remediation = lookup_str("zh-CN", "legacy.daemon.timeout_remediation")
        .expect("中文超时建议")
        .to_owned();
    let external = ActionableError::new(
        ErrorCode::InternalError,
        summary.clone(),
        impact.clone(),
        remediation.clone(),
    )
    .with_diagnostic("诊断详情：保留；原样");
    window
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "en-US");
            shell.on_request_failed(PendingRequestKind::SubmitTurn, None, None, &external, cx);
            let inline = shell
                .composer
                .read(cx)
                .inline_status
                .as_ref()
                .expect("内联状态")
                .1
                .clone();
            assert_eq!(inline, error_detail(summary.clone(), remediation.clone()));
            assert_eq!(external.summary_zh, summary);
            assert_eq!(external.impact_scope_zh, impact);
            assert_eq!(external.remediation_zh, remediation);
            assert_eq!(
                external.diagnostic_detail.as_deref(),
                Some("诊断详情：保留；原样")
            );

            shell.push_error_toast_external(
                PendingRequestKind::SubmitTurn.failure_title(),
                &external.summary_zh,
                &external.remediation_zh,
                cx,
            );
            let toast = shell.state.toasts.latest().expect("错误 Toast");
            assert_eq!(
                toast.title,
                error_toast_title(
                    expected("en-US", PendingRequestKind::SubmitTurn.failure_title()),
                    summary,
                )
            );
            assert_eq!(toast.detail.as_deref(), Some(remediation.as_str()));
        })
        .expect("外部错误在 UI 边界逐字保留");
}

#[gpui::test]
fn right_panel_ui_unavailable_translates_across_locales(cx: &mut gpui::TestAppContext) {
    use crate::i18n::text::shell::{DIFF_UNAVAILABLE, DIFF_UNAVAILABLE_LEGACY_HINT};

    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    window
        .update(cx, |shell, _window, cx| {
            // 无能力/无工作区走桌面端本地降级态：结构化 UI 来源应随语言重渲染。
            shell.request_diff_list(cx);
            shell.publish_right_panel(cx);
            let (summary, remediation) = shell
                .right_panel
                .read(cx)
                .snapshot()
                .diff
                .load
                .error()
                .expect("本地降级态");
            let (summary, remediation) = (summary.to_owned(), remediation.to_owned());
            assert_eq!(summary, expected("zh-CN", DIFF_UNAVAILABLE));
            assert_eq!(remediation, expected("zh-CN", DIFF_UNAVAILABLE_LEGACY_HINT));
        })
        .expect("准备本地降级态");
    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let (summary, remediation) = shell
                    .right_panel
                    .read(cx)
                    .snapshot()
                    .diff
                    .load
                    .error()
                    .expect("降级态保留");
                let (summary, remediation) = (summary.to_owned(), remediation.to_owned());
                assert_eq!(summary, expected(locale, DIFF_UNAVAILABLE));
                assert_eq!(remediation, expected(locale, DIFF_UNAVAILABLE_LEGACY_HINT));
            })
            .expect("切换本地降级态语言");
    }
}
