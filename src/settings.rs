//! @author 十四叔
//! @date 2026/09/06
//!
//! 轻量设置卡：danqing::Overlay 承载 scrim/居中/模态门控 + **不透明**卡
//! (多页签: 常规 / 快捷键 / 许可 / 关于)。
//!
//! 为什么分页签: 单列堆叠在加上「快捷键」段后会把卡片顶得很高 (矮窗口下顶到边),
//! 而分页签后每一页各自只有原来那么高 —— 也用上了框架自带 `Tabs` (自绘 tab 栏 + 指示线)。
//! 关闭：✕ 按钮 / Esc (app 级两阶段) / 点遮罩。

use std::any::Any;

use danqing::event::MouseButton;
use danqing::widget::{
    Box as UiBox, Button, Center, CloseButton, Column, EmptyState, EventResult, IconKind, MsgQueue,
    Node, Overlay, Padding, Row, SegmentedControl, Switch, Tabs, Text, TextInput, Widget,
};
use danqing::{
    AnimationCtx, Color, Constraints, Edges, Event, ImageBatch, Key, LightTheme, NamedKey, Point,
    Rect, RectBatch, Shadow, Size, TextBatch, Theme,
};

use crate::LogApp;
use crate::Msg;
use crate::config::{self, AppTheme};
use danqing_log::export::ExportPick;
use danqing_log::license::{self, Entitlement, PaidSource};

/// 卡片宽度。
const CARD_WIDTH: f32 = 360.0;
/// 卡片左右内边距。
const CARD_PAD_X: f32 = 24.0;
/// 弹层行列表封顶 (两处 RowList 同值; 评审 Optional: 16 行会把算符行/过滤钮
/// 挤出小窗 —— 框架不裁剪, 溢出画到卡外就点不中了; 超出折叠进「还有 N 列」
/// 尾行, 顺带让尾行实机可达)。
const POPOVER_ROWS_MAX: usize = 12;

/// 空态槽高 (SPEC-ui-empty-state N3/N5): `EmptyState` 内容自然高 ≈ 108
/// (icon 48 + 间距 20 + 两行文本 40, 全走 token) + 呼吸 = 140。二显一壳的
/// 空态侧按此收口 (填充语义见 `SwapWhen` 结构注), 内容在槽内居中。
const EMPTY_SLOT_H: f32 = 140.0;

/// 内容区宽度 = 卡片宽 - 左右内边距。
///
/// 抽成函数而不是在 `settings_card` 里就地算: **测试必须用同一个宽度**,
/// 换一个宽度去量页签内容等于没量。
fn content_width() -> f32 {
    CARD_WIDTH - CARD_PAD_X * 2.0
}
/// 页签**内容区**的固定高度 —— 各页签必须同高, 否则切换时卡片会跳。
///
/// 取「最高那一页 + 余量」。**这里不抄具体数字**: 本行原先写着「常规 36 /
/// 快捷键 125 / 关于 133.5 (有提示 165.5)」, 而 P36 给快捷键页加了两行之后
/// 那一串**整段过期** (最高页也从关于换成了快捷键)。数字会漂, 判据不会 ——
/// 真正的判据是 `panel_contents_fit_fixed_height` 那条守卫 (按各页自然高度实量,
/// 越界即红), 要查当前值就去跑它。
///
/// 曾取 216, 理由写的是「常规页 v1.x 要加授权行, 留余量免得再动常量」——
/// **那条理由是错的**: 常规页当时实测只有 36px, 加两行也够不着上限; 空留的 50px
/// 全变成了卡片下沿的空白。加内容时就地调这个常量, 别预留。
/// 高度加在内容上而不是整个 Tabs 上 —— 这样 tab 栏与面板间距是外加的,
/// 各页签的高度基准才一致。
/// **内容超过此值不会裁切, 而是溢出画到卡片外** —— 框架 `Box`/`Column` 都不裁剪
/// (`paint` 只是原样转交子组件; 全框架只有 `Scrollable`/`icon_input` 走 clip)。
/// 所以这个值**必须**盖住最高那一页; 真要加高某一页, 先看这条测试红不红。
const PANEL_CONTENT_H: f32 = 211.0; // 2026-09-28: 快捷键页加 Ctrl+R 追踪行 (T6) 后实测 211
/// 正文字号 (与 [`crate::view::FONT_SIZE`] 同源别名 —— 弹层/行列表必须与
/// 行文同号, 各写一个 14 会漂)。
const BODY_SIZE: u16 = crate::view::FONT_SIZE;

/// 卡圆角 (卡底与软阴影同源共用 —— 阴影与卡圆角同心是观感判据)。
const CARD_RADIUS: f32 = 12.0;

/// 浮层软阴影档位 (SPEC-ui-visual-depth Q2: 层次 lg/md/md)。
#[derive(Clone, Copy)]
enum Elev {
    /// 弹层浮卡 (导出格式 / 显示列 / 字段查询 / 会话 / 合并源)。
    Md,
    /// 居中模态大卡 (设置卡 / 升级提示)。
    Lg,
}

/// 浮层软阴影壳 (SPEC-ui-visual-depth): 在子件 (卡底圆角矩形) **之前**铺
/// `Theme::shadow_*` token 阴影 —— `push_soft_shadow` 契约: 同层先画阴影后画
/// 实体, 靠绘制顺序遮叠, 不 `push_layer`。委托面照 `Center` 先例 (8 方法 +
/// `children` 双口); focus/IME/hit 查询走 `children()` 遍历 (Center 同构)。
///
/// 阴影参数 **sync 每帧**从主题取 —— 构造期烘死是既有教训 (card_shell 底色同款,
/// 回归锁 `settings_card_background_follows_theme_switch` 的病灶)。
struct SoftShadow {
    elev: Elev,
    shadow: Shadow,
    child: Node,
}

impl SoftShadow {
    fn new(elev: Elev, child: impl Widget + 'static) -> Self {
        Self {
            elev,
            // 占位值; sync 每帧从主题真取 (不烘死)。
            shadow: Shadow {
                offset: Point::new(0.0, 0.0),
                blur_radius: 0.0,
                color: Color::TRANSPARENT,
            },
            child: Box::new(child),
        }
    }
}

impl Widget for SoftShadow {
    fn sync(&mut self, state: &dyn std::any::Any) {
        self.child.sync(state);
        if let Some(app) = state.downcast_ref::<LogApp>() {
            let t = app.theme.theme();
            self.shadow = match self.elev {
                Elev::Md => t.shadow_md(),
                Elev::Lg => t.shadow_lg(),
            };
        }
    }

    fn animate(&mut self, ctx: &AnimationCtx) {
        self.child.animate(ctx);
    }

    fn layout(&mut self, constraints: Constraints, texts: &mut TextBatch) -> Size {
        self.child.layout(constraints, texts)
    }

    fn paint(&self, area: Rect, rects: &mut RectBatch, texts: &mut TextBatch) {
        let s = self.shadow;
        rects.push_soft_shadow(area, CARD_RADIUS, s.offset, s.blur_radius, s.color);
        self.child.paint(area, rects, texts);
    }

    fn paint_image(&self, area: Rect, images: &mut ImageBatch) {
        self.child.paint_image(area, images);
    }

    fn event(&mut self, event: &Event, area: Rect, msgs: &mut MsgQueue) -> EventResult {
        self.child.event(event, area, msgs)
    }

    fn children(&self) -> &[Node] {
        std::slice::from_ref(&self.child)
    }

    fn children_mut(&mut self) -> &mut [Node] {
        std::slice::from_mut(&mut self.child)
    }
}

/// 条件显形壳 (SPEC-ui-empty-state Q2): 同一列位按态二显一 —— pred 真显 `a`,
/// 否则显 `b`。框架无通用 `bind_visible` (Scrollable 同名物是滚动语义); 若只
/// 挂单件留隐位, Column/Flow 的 gap 无条件计 (`layout::distribute` 按子件数
/// 平摊), 隐件会留 16px 幽灵缝 —— 二显一从结构上免掉。委托面照 `Center`
/// 先例; `children()` 只出活动侧 (防隐藏侧进焦点遍历/命中)。
///
/// `b_slot_h` = b 侧**定高槽位**: `EmptyState::layout` 是填充语义 (返回约束
/// 上限, 内容 paint 期居中 —— 2026-12-15 实机缺陷根因), 原样交给 Column 会把
/// 整列撑满、兄弟件全被推出卡外; 定高槽位把它收进内容自然高 + 呼吸。
struct SwapWhen {
    show_a: bool,
    a: Node,
    b: Node,
    when: Box<dyn Fn(&LogApp) -> bool>,
    b_slot_h: f32,
}

impl SwapWhen {
    fn new(
        when: impl Fn(&LogApp) -> bool + 'static,
        a: impl Widget + 'static,
        b: impl Widget + 'static,
        b_slot_h: f32,
    ) -> Self {
        Self {
            show_a: true,
            a: Box::new(a),
            b: Box::new(b),
            when: Box::new(when),
            b_slot_h,
        }
    }

    fn active(&self) -> &Node {
        if self.show_a { &self.a } else { &self.b }
    }

    fn active_mut(&mut self) -> &mut Node {
        if self.show_a {
            &mut self.a
        } else {
            &mut self.b
        }
    }
}

impl Widget for SwapWhen {
    fn sync(&mut self, state: &dyn std::any::Any) {
        if let Some(app) = state.downcast_ref::<LogApp>() {
            self.show_a = (self.when)(app);
        }
        self.a.sync(state);
        self.b.sync(state);
    }

    fn animate(&mut self, ctx: &AnimationCtx) {
        self.a.animate(ctx);
        self.b.animate(ctx);
    }

    fn layout(&mut self, constraints: Constraints, texts: &mut TextBatch) -> Size {
        if self.show_a {
            self.a.layout(constraints, texts)
        } else {
            // 定高槽位 (见结构注): 空态侧按 b_slot_h 收口, 不拿约束上限
            let slot = Size::new(constraints.max_width, self.b_slot_h);
            self.b.layout(Constraints::loose(slot), texts);
            constraints.constrain(slot)
        }
    }

    fn paint(&self, area: Rect, rects: &mut RectBatch, texts: &mut TextBatch) {
        self.active().paint(area, rects, texts);
    }

    fn paint_image(&self, area: Rect, images: &mut ImageBatch) {
        self.active().paint_image(area, images);
    }

    fn event(&mut self, event: &Event, area: Rect, msgs: &mut MsgQueue) -> EventResult {
        self.active_mut().event(event, area, msgs)
    }

    fn children(&self) -> &[Node] {
        std::slice::from_ref(self.active())
    }

    fn children_mut(&mut self) -> &mut [Node] {
        std::slice::from_mut(self.active_mut())
    }
}

/// N3 空态 (SPEC-ui-empty-state A3): 会话卡零会话。图标 `Save` (贴说明里
/// 「命名保存」的动作 —— 原 `List` 画出来是台账打勾形, 2026-12-15 用户裁换);
/// 文案静态 (EmptyState 无 bind_title, 组件限制)。
fn empty_sessions_state() -> EmptyState {
    EmptyState::themed(&LightTheme, "暂无会话")
        .icon(IconKind::Save)
        .description("调好过滤 / 搜索 / 摆列后, 可在下方命名保存")
        .bind_theme(|app: &LogApp| app.theme.theme())
}

/// N5 空态 (A5): 合并源卡未加源。图标 `Plus` (指路「加源…」同义)。
fn empty_merge_sources_state() -> EmptyState {
    EmptyState::themed(&LightTheme, "尚未添加源")
        .icon(IconKind::Plus)
        .description("点「加源…」把日志文件加进合并")
        .bind_theme(|app: &LogApp| app.theme.theme())
}

/// 弹层浮卡壳 (bg **取值**传入 —— 传 `&T` 会被不透明返回类型捕获生命周期):
/// 不透明底 + 圆角 + 内边距 + 定宽 + `shadow_md` 投影。内容列走 [`card_column`]。
/// 模态大卡 (设置卡/升级提示) 走 [`modal_card_shell`] 升 `shadow_lg` 档。
///
/// 底色用 `background()` 而非 `surface()`: `surface` 是 `rgba(1,1,1,0.72)`
/// (**半透明**, 框架的玻璃感), `surface_variant` 深色下也是半透明
/// —— 主题里唯一两种配色都**不透明**的就是 `background()` (清屏 fallback 色,
/// 必然是实色)。用户要求面板背景不透明, 故用它。
///
/// **不描边** (用户 2026-09-13 定)。与底层的区分 = **scrim + 投影双层**
/// (2026-12-14 visual-depth 起): 卡外被压暗 (实测 (18,18,24)) 之外, 卡沿再铺
/// token 软阴影拉开悬浮层次; 卡内是不透明的 `background()` ((25,25,32))。
/// 原先那圈 `border()` 在暗色下会渲染成 (131,131,135) 的亮框, 是**重复**的一道
/// (scrim 已经在做区分) 且过重。注: `UiBox` 不调 `.border_color()` 就完全不画边,
/// 所以这里是删掉而不是把 width 置 0。阴影**不是描边**, 不复活那圈边。
/// 底色走**绑定**而非构造值: `view()` 只在启动时求值一次, 构造态的颜色
/// 不会跟着主题切换走 (与标题栏同款的坑)。浅色启动、切到暗色 → 暗色 scrim 上
/// 浮着一张浅色卡。回归锁: `settings_card_background_follows_theme_switch`。
fn card_shell(bg: Color, body: impl Widget + 'static) -> impl Widget {
    SoftShadow::new(Elev::Md, card_box(bg, body))
}

/// 模态大卡壳 (设置卡 + 升级提示): 与 [`card_shell`] 同壳, 投影升 `shadow_lg`
/// 档 —— 居中模态大卡的悬浮高度与小浮卡不同, 一档会抹平层次
/// (SPEC-ui-visual-depth A1/Q2)。
fn modal_card_shell(bg: Color, body: impl Widget + 'static) -> impl Widget {
    SoftShadow::new(Elev::Lg, card_box(bg, body))
}

/// 卡壳本体 (不带投影, 被 [`card_shell`] / [`modal_card_shell`] 包裹):
/// 不透明底 + 圆角 + 内边距 + 定宽。
fn card_box(bg: Color, body: impl Widget + 'static) -> impl Widget {
    UiBox::new(bg)
        .bind_color(|app: &LogApp| app.theme.theme().background())
        .radius(CARD_RADIUS)
        .child(Padding::new(
            Edges {
                top: 24.0,
                right: CARD_PAD_X,
                bottom: 16.0,
                left: CARD_PAD_X,
            },
            body,
        ))
        .width(CARD_WIDTH)
}

/// 卡内容列 (五卡同形: 16 间距 + 横向居中)。
fn card_column() -> Column {
    Column::new().gap(16.0).cross_center()
}

/// 卡标题 (静态文案卡同用): 正文号 + 主文字色, 色随主题每帧取。
fn card_title(title: &str) -> impl Widget {
    Text::new(title.to_string())
        .font_size(BODY_SIZE)
        .bind_color(|app: &LogApp| app.theme.theme().text_primary())
}

/// 设置卡浮层：danqing::Overlay 承载 scrim/居中/模态门控 (簇 C 下沉)。
pub(crate) fn settings_overlay(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    Overlay::themed(&t, Center::new(settings_card(theme)).fill_max())
        .bind_open(|app: &LogApp| app.settings_open)
        .on_scrim_click(|| Msg::CloseSettings)
}

/// 设置卡片：关闭行 + 页签 (常规 / 快捷键 / 许可 / 关于)。
///
/// 卡面上**不再**另有关于区/版本行 —— 自 2026-09-13 起这两样各就其位在
/// 「关于」页签里, 摆在页签外会与页签内容同屏重复 (用户指出)。
fn settings_card(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    modal_card_shell(
        t.background(),
        card_column().child(close_row()).child(settings_tabs(&t)),
    )
}

/// 页签栏 (四页签 + 矢量图标)。
///
/// ⚠ 页签顺序的**唯一真身** —— `LogApp::settings_tab` 存的就是这里的下标
/// (0 = 常规 / 1 = 快捷键 / 2 = 许可 / 3 = 关于)。main.rs 那两处注释一律指向
/// 本处, 别在那边再列一份序号: 2026-09-13 加「常规」时就因为两处各写了一份
/// 而漂过一次。顺序理由: 常规在前 (设置卡首屏 = 设置), 关于居末 (产品线惯例);
/// 许可 (SPEC-v1x-licensing D8) 在快捷键后、关于前。别处要引用「许可」下标,
/// 用同文件相邻的 [`LICENSE_TAB_INDEX`] 常量。
///
/// 图标 (icon-adoption): 颜色由框架跟随页签文字四态, 无需另绑; `.tab_icon`
/// 附着最近一次 `.tab`。抽成函数 = 图标增宽后的布局守卫可测单点
/// (`settings_tabs_with_icons_fit_content_width`)。
fn settings_tabs(t: &config::LogTheme) -> Tabs {
    let content_w = content_width();
    Tabs::new(t)
        .tab("常规")
        .tab_icon(IconKind::Settings)
        .tab("快捷键")
        .tab_icon(IconKind::List)
        .tab("许可")
        .tab_icon(IconKind::Key)
        .tab("关于")
        .tab_icon(IconKind::Info)
        .child(panel_box(general_content()))
        .child(panel_box(shortcuts_section(content_w)))
        .child(panel_box(license_content(content_w)))
        .child(panel_box(about_content(content_w)))
        // 页签选择留在应用状态里: 重开卡片停在上次那页 (比每次弹回
        // 第一页更省事), 且 Esc/点遮罩关闭不丢。
        .bind(|app: &LogApp| app.settings_tab)
        // 页签**颜色**必须每帧重取 —— `Tabs::new(t)` 是构造值,
        // 不挂这个绑定的话切主题时页签名会停在旧主题色
        // (浅色启动切暗色 → 深灰字压暗底, 读不了)。
        // 回归锁: `settings_card_tabs_follow_theme_switch`。
        .bind_theme(|app: &LogApp| app.theme.theme())
        // 更新角标挂「关于」页签 (腿 A): 生产现查 hint() (与提示行
        // 同源); 测试经 update_hint_override 注入两态 (不碰全局 publish)。
        .bind_tab_badge(ABOUT_TAB_INDEX, |app: &LogApp| {
            app.update_hint_override
                .get()
                .unwrap_or_else(|| crate::app_update::hint().is_some())
        })
        .on_change(Msg::SelectSettingsTab)
}

/// 「许可」页签下标 —— 与 `.tab()` 链同文件相邻, 是唯一合法引用点 (T7 升级
/// 提示的「去激活」要跳这页)。别处别抄数字 (2026-09-13 序号双抄漂过的教训)。
pub(crate) const LICENSE_TAB_INDEX: usize = 2;

/// 「关于」页签下标 —— 更新角标的挂载位 (SPEC-update-hint-ui 腿 A)。
/// 同 [`LICENSE_TAB_INDEX`] 纪律: 唯一合法引用点, 别处别抄数字。
pub(crate) const ABOUT_TAB_INDEX: usize = 3;

/// 「常规」页签: 可配置项的家。
///
/// 留在原处(`关于`页)才是错的: 那儿是**只读**的产品身份页, 把可点击的开关混进去,
/// 用户没法一眼分辨「哪些能改、哪些只是展示」。v1.x 的授权有独立「许可」页签
/// (SPEC-v1x-licensing D8), 不归这页。
fn general_content() -> impl Widget {
    Column::new()
        .gap(16.0)
        .cross_center()
        .child(theme_row())
        .child(histogram_switch())
}

/// 「显示级别侧栏」开关 (P37 / T20)。
///
/// **为什么需要它**: 侧栏被 `Ctrl+L` 收起后, 界面上没有任何「如何找回」的入口 ——
/// 侧栏顶部那行只读提示随侧栏**一起消失**。底栏「设置」是设置卡的唯一入口, 找回入口就该在这儿。
///
/// **与 Ctrl+L 双向同步是免费得到的**: 开关读的是 `app.histogram_visible`, 两条路
/// 改的是同一个状态、走同一个 `save_config` (整文件同源, 见 `config.rs` 的约定),
/// 所以不存在「键盘关了、开关还亮着」的第二份真相。
fn histogram_switch() -> impl Widget {
    Row::new()
        .gap(8.0)
        .cross_center()
        .child(
            Text::new("显示级别侧栏".to_string())
                .font_size(BODY_SIZE)
                .bind_color(|app: &LogApp| app.theme.theme().text_secondary()),
        )
        .child(
            Switch::new()
                .bind(|app: &LogApp| app.histogram_visible)
                // `Switch::new()` 烘的是浅色 token —— 视图树只建一次, 不挂绑定
                // 就会「切到暗色后开关轨道还是浅色的」(`Switch::bind_theme` 的 doc
                // 正是为这个写的)。与 `theme_selector` 同法。
                .bind_theme(|app: &LogApp| app.theme.theme())
                .on_toggle(|| Msg::ToggleHistogram),
        )
}

// ─── 「许可」页签 (SPEC-v1x-licensing D8) ─────────────────────────────

/// 当前层一行字。试用天数按剩余整天数算, 不做日历换算 (零依赖)。
/// 纯逻辑形态 `*_at` 供测试; UI 用无参版 (读系统时钟)。
fn entitlement_label_at(e: &Entitlement, now_epoch: u64) -> String {
    match e {
        Entitlement::Free => "当前：免费层 —— 单文件全功能，永久免费".to_string(),
        Entitlement::Trial { expires_epoch } => {
            let days = expires_epoch.saturating_sub(now_epoch) / 86_400;
            format!("当前：付费层试用中（剩余约 {days} 天）")
        }
        Entitlement::Paid { source } => match source {
            PaidSource::License(p) => {
                let tier = match p.tier {
                    license::Tier::Personal => "个人版",
                    license::Tier::Enterprise => "企业版",
                };
                format!("当前：付费层 · {tier}（{}）", license::mask_email(&p.email))
            }
            PaidSource::StoreAddOn => "当前：付费层 · 商店内购".to_string(),
        },
    }
}

fn entitlement_label(e: &Entitlement) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    entitlement_label_at(e, now)
}

/// 「许可」页: 当前层 / key 激活 / 按钮行 / 激活反馈。
/// 反馈显示在页内 —— 底栏 notice 会被模态卡遮住, 看不见 (main.rs 同注)。
fn license_content(content_w: f32) -> impl Widget {
    Column::new()
        .gap(12.0)
        .cross_center()
        .child(content_row(tier_status_text(), content_w))
        .child(content_row(key_input_box(), content_w))
        .child(content_row(license_buttons_row(), content_w))
        .child(content_row(license_feedback_text(), content_w))
        .child(content_row(free_tier_scope_note(), content_w))
}

/// 免费层范围提示 (todo-gate-trio G3): 书签持久化已收付费 —— **提示位唯一归处**
/// 就是这行 (G3 裁决: 不在 toggle 时弹对话框, 会话内书签照用)。
/// 免费态才显示 (付费了再说就是噪音)。
fn free_tier_scope_note() -> impl Widget {
    Text::bind(|app: &LogApp| {
        if app.entitlement.allows(license::Feature::BookmarkPersist) {
            String::new()
        } else {
            "免费层: 书签仅本次会话内有效（跨重启不恢复）。".to_string()
        }
    })
    .font_size(BODY_SIZE)
    .bind_color(|app: &LogApp| app.theme.theme().text_secondary())
}

fn tier_status_text() -> impl Widget {
    Text::bind(|app: &LogApp| entitlement_label(&app.entitlement))
        .font_size(BODY_SIZE)
        .bind_color(|app: &LogApp| app.theme.theme().text_primary())
}

/// key 输入框。主题跟随照 `view.rs` 的 `base_input` 范式: 构造值只作首帧
/// 兜底, `bind_theme` 每帧重取 (回归锁 `filter_input_color_follows_theme`
/// 钉的是同一个坑)。**占位色不传主题色**: `bind_theme` 不刷新占位色
/// (框架设计如此), 亮主题深灰到了暗主题就是暗底暗字 (2026-09-20 人工
/// 验收) —— 用与过滤/搜索栏同款的中性灰, 明暗两底都可辨。
fn key_input_box() -> impl Widget {
    let input = TextInput::themed(&LightTheme)
        .bind_theme(|app: &LogApp| app.theme.theme())
        // 激活成功后清空框内明文 key (应用侧 bump `license_clear_rev`;
        // 框架 `TextInput::bind_clear`, 2026-09-19 下沉的机制)。
        .bind_clear(|app: &LogApp| app.license_clear_rev)
        .font_size(BODY_SIZE)
        .placeholder(
            "粘贴 license key（loglens1.…）",
            Color::rgb(0.45, 0.45, 0.48), // 与 base_input 占位灰同款
        )
        .on_change(|s: &str| Msg::LicenseKeyInput(s.to_owned()));
    UiBox::new(Color::TRANSPARENT)
        .width(content_width())
        .child(input)
}

/// 「激活」+「获取付费层」按钮行。
///
/// `Button` 没有 `bind_theme` (框架缺口, 已知): 用 `bind_color` 每帧跟随
/// 主题 accent, hover 自动提亮绑定色 1.2 倍 (button.rs paint 段), 主题切换
/// 不会留残色。radius/padding 取自构造主题的间距 token —— 明暗两主题的
/// 间距 token 相同, 只有颜色流动, 故构造期取哪个都无碍。
fn license_buttons_row() -> impl Widget {
    let mut row = Row::new().gap(8.0).cross_center().child(activate_btn());
    if show_purchase_button() {
        row = row.child(purchase_btn(|| Msg::PurchasePaidLayer));
    }
    row
}

/// 「激活」(许可页): 购买在途压淡禁点 —— 许可操作互斥, 防并发许可写
/// (SPEC-ui-interaction-states A2; disabled 自带事件拦截 + 焦点跳过)。
fn activate_btn() -> Button {
    Button::themed(&LightTheme, accent_label("激活"))
        .icon(IconKind::Check)
        .bind_color(|app: &LogApp| app.theme.theme().accent())
        .bind_icon_color(|app: &LogApp| app.theme.theme().on_accent())
        .bind_disabled(|app: &LogApp| app.purchase_in_flight)
        .on_click(|| Msg::ActivateLicenseClicked)
}

/// 「获取付费层」(许可页 + 升级对话框两处同用): 购买在途 = 框架加载脉冲
/// (隐字隐图标只留脉冲)。旧「购买中…」文案切换退役 —— 手搓在途表现拆除,
/// 统一走框架共享辅助 (SPEC-ui-interaction-states A1)。
fn purchase_btn(on_click: impl Fn() -> Msg + 'static) -> Button {
    Button::themed(&LightTheme, accent_label("获取付费层"))
        .icon(IconKind::Star)
        .bind_color(|app: &LogApp| app.theme.theme().accent())
        .bind_icon_color(|app: &LogApp| app.theme.theme().on_accent())
        .bind_loading(|app: &LogApp| app.purchase_in_flight)
        .on_click(on_click)
}

/// 「已有 key？去激活」(升级对话框): 购买在途压淡禁点 (A2 许可互斥)。
fn deactivate_btn() -> Button {
    Button::themed(&LightTheme, accent_label("已有 key？去激活"))
        .icon(IconKind::Key)
        .bind_color(|app: &LogApp| app.theme.theme().accent())
        .bind_icon_color(|app: &LogApp| app.theme.theme().on_accent())
        .bind_disabled(|app: &LogApp| app.purchase_in_flight)
        .on_click(|| Msg::UpgradeGotoActivate)
}

/// 「获取付费层」按钮显隐 (D8): 便携版在 `PURCHASE_URL` 回填前**隐藏**
/// (不给死链接); 商店版始终显示 (add-on 进目录前的窗口期点购买报
/// 「购买未完成」属预期, pomodoro 实测)。构造期求值即可: `PURCHASE_URL`
/// 是编译期常量, `is_packaged` 是进程级常量, 两者在进程生命内都不变。
fn show_purchase_button() -> bool {
    license::PURCHASE_URL.is_some() || danqing::platform::is_packaged()
}

fn license_feedback_text() -> impl Widget {
    Text::bind(|app: &LogApp| {
        app.license_feedback
            .as_ref()
            .map(|(t, _)| t.clone())
            .unwrap_or_default()
    })
    .font_size(BODY_SIZE)
    .bind_color(|app: &LogApp| match &app.license_feedback {
        Some((_, crate::NoticeKind::Warn)) => app.theme.theme().danger(),
        _ => app.theme.theme().text_secondary(),
    })
}

/// 统一升级提示 (SPEC-v1x-licensing D3 / T7): 免费用户触发付费功能时弹出。
/// 与设置卡同族 (Overlay scrim + 不透明 `background()` 卡), 内容 = 功能名 +
/// 一句分层说明 + 两个入口 (购买 / 去激活)。关闭路: 点遮罩 / Esc /
/// 任一入口按钮 —— 故卡面无独立关闭钮。
pub(crate) fn upgrade_overlay(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    let mut buttons = Row::new().gap(8.0).cross_center().child(deactivate_btn());
    if show_purchase_button() {
        buttons = buttons.child(purchase_btn(|| Msg::UpgradePurchase));
    }
    let card = modal_card_shell(
        t.background(),
        card_column()
            .child(
                Text::bind(|app: &LogApp| match app.upgrade_prompt {
                    Some(f) => format!("「{}」是付费层功能", f.label()),
                    None => String::new(),
                })
                .font_size(BODY_SIZE)
                .bind_color(|app: &LogApp| app.theme.theme().text_primary()),
            )
            .child(
                Text::new(
                    "付费层 = 批量 / 留存 / 交付：$29 个人买断 · $59 企业，永久使用".to_string(),
                )
                .font_size(BODY_SIZE)
                .bind_color(|app: &LogApp| app.theme.theme().text_secondary()),
            )
            .child(buttons),
    );
    Overlay::themed(&t, Center::new(card).fill_max())
        .bind_open(|app: &LogApp| app.upgrade_prompt.is_some())
        .on_scrim_click(|| Msg::CloseUpgradePrompt)
}

/// 导出格式小菜单 (SPEC-v1x-export D7): 格式行**按模式收口** —— 不可用格式
/// **不出现** (不灰置: 灰置要额外解释「为什么灰」, 不出现则无需解释)。
/// 两卡互斥 (bind_open 谓词): JSONL (`schema.is_some()`) = 三项 / 明文 = 仅原始行。
/// 注: 「JSONL 表格模式」判据取**文件是 JSONL** 而非当前 ViewMode —— Ctrl+T 切到
/// 原始视图不改文件的可导性 (实现口径, 与 spec D1 的模式表同读)。
pub(crate) fn export_menu_overlay(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    Overlay::themed(
        &t,
        Center::new(export_menu_card(t.background(), false)).fill_max(),
    )
    .bind_open(|app: &LogApp| app.export_menu_open && app.schema.is_none())
    .on_scrim_click(|| Msg::CloseExportMenu)
}

/// JSONL 卡: 原始行 / JSON 美化 / CSV 三项。
pub(crate) fn export_menu_overlay_jsonl(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    Overlay::themed(
        &t,
        Center::new(export_menu_card(t.background(), true)).fill_max(),
    )
    .bind_open(|app: &LogApp| app.export_menu_open && app.schema.is_some())
    .on_scrim_click(|| Msg::CloseExportMenu)
}

/// 卡体 (壳见 [`card_shell`]): 标题 + 格式钮行。
fn export_menu_card(bg: Color, jsonl: bool) -> impl Widget {
    let mut rows = Column::new()
        .gap(12.0)
        .cross_center()
        .child(export_format_btn(ExportPick::Raw, "原始行"));
    if jsonl {
        rows = rows
            .child(export_format_btn(ExportPick::Pretty, "JSON 美化"))
            .child(export_format_btn(ExportPick::Csv, "CSV"));
    }
    card_shell(bg, card_column().child(card_title("导出格式")).child(rows))
}

/// accent 底按钮标签: 正文号 + `on_accent` 墨色 (每帧绑定, 防构造期烘死)。
///
/// 暗色亮 accent 下白字不过 AA 时自动退页面底色墨水; 许可页 / 升级提示 /
/// 导出格式三处同用 (icon-adoption 收口, 原三份逐字同形闭包)。
fn accent_label(text: &str) -> Text {
    Text::new(text.to_string())
        .font_size(BODY_SIZE)
        .bind_color(|app: &LogApp| app.theme.theme().on_accent())
}

/// accent 底通用钮: 可选前置图标 (icon-adoption)。图标色随主题走 `on_accent`
/// —— `Button` 无 `bind_theme`, 构造期默认是 `LightTheme.on_accent()` 静态值,
/// 不绑会在暗色主题里留残色。
fn format_btn(icon: Option<IconKind>, label: Text, on_click: impl Fn() -> Msg + 'static) -> Button {
    let button = match icon {
        Some(kind) => Button::themed(&LightTheme, label).icon(kind),
        None => Button::themed(&LightTheme, label),
    };
    button
        .bind_color(|app: &LogApp| app.theme.theme().accent())
        .bind_icon_color(|app: &LogApp| app.theme.theme().on_accent())
        .on_click(on_click)
}

/// 导出格式钮 (原始行 / JSON 美化 / CSV 三处同用): 导出在途压淡禁点 ——
/// 20s 级窗口的可见反馈 (SPEC-ui-interaction-states A3); 「已有导出进行中」
/// Warn 保留作后手。
fn export_format_btn(pick: ExportPick, label_text: &str) -> Button {
    format_btn(None, accent_label(label_text), move || {
        Msg::ExportFormatChosen(pick)
    })
    .bind_disabled(|app: &LogApp| app.export_job.is_running())
}

/// 列管理弹层 (SPEC-v1x-table-column-config D3, 裁定①): 表头「列…」按钮/右键入口,
/// 卡体 = 每列一行开关 (行首复选框 = 框架 `Checkbox` 矢量盒, SPEC-checkbox-widget;
/// 原 `[x]`/`[ ]` ASCII 勾选已退役 —— 内嵌字体子集无 ✓ 字形, 矢量绕开字体约束) +
/// 「恢复默认」。复用 export 菜单四件套范式; 与导出菜单**互斥** (开一个先关另一个,
/// 防双 scrim 叠)。
/// 行集走 [`col_menu_rows`] (RowList 自绘, 每帧取态 —— T0 修复: 建树快照不许冻结)。
pub(crate) fn col_menu_overlay(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    Overlay::themed(&t, Center::new(col_menu_card(t.background())).fill_max())
        .bind_open(|app: &LogApp| app.col_menu_open)
        .on_scrim_click(|| Msg::CloseColMenu)
}

/// 弹层行序 = 列配置**显示序** (评审 Optional: 与表格同序, 摆到哪画到哪);
/// 空配置回退 schema 首见序 (未对账快照防御), 只保留 schema 内的列名。
fn col_menu_row_names(
    schema: Option<&danqing_log::jsonl::Schema>,
    columns: &danqing_log::columns::ColumnConfig,
) -> Vec<String> {
    let Some(s) = schema else {
        return Vec::new();
    };
    if columns.order.is_empty() {
        return s.columns.iter().map(|c| c.name.clone()).collect();
    }
    columns
        .order
        .iter()
        .filter(|n| s.columns.iter().any(|c| c.name == **n))
        .cloned()
        .collect()
}

/// 「显示列」行集 (T0, RowList): 行文案 = 纯列名 (勾选态在行首复选框,
/// SPEC-checkbox-widget T4 —— `[x]`/`[ ]` 文本前缀已退役), 载荷 = 列名 ——
/// **每帧从 LogApp 取** (`col_menu_row_names` + 显隐勾态), 建树后开文件/换文件
/// 行集跟随 (启动快照 bug 的修复本体, 锁
/// `col_menu_rows_follow_schema_across_sync`)。封顶见 [`POPOVER_ROWS_MAX`]。
fn col_menu_rows() -> crate::pick_list::RowList {
    crate::pick_list::RowList::new(
        POPOVER_ROWS_MAX,
        |app: &LogApp| {
            col_menu_row_names(app.schema.as_deref(), &app.columns)
                .into_iter()
                .map(|name| (name.clone(), name))
                .collect()
        },
        |_app: &LogApp| None,
        |payload: &str| Msg::ToggleColumn(payload.to_string()),
        |n| format!("… 还有 {n} 列"),
    )
    .with_checkbox(|app: &LogApp, payload: &str| Some(!app.columns.is_hidden(payload)))
}

/// 卡体 (壳见 [`card_shell`]; 行数据**不**取值传入 —— 那正是启动快照 bug 的
/// 病灶)。
fn col_menu_card(bg: Color) -> impl Widget {
    card_shell(
        bg,
        card_column()
            .child(card_title("显示列"))
            .child(col_menu_rows())
            .child(format_btn(
                Some(IconKind::Retry),
                Text::new("恢复默认".to_string())
                    .font_size(BODY_SIZE)
                    .bind_color(|app: &LogApp| app.theme.theme().on_accent()),
                || Msg::ResetColumns,
            )),
    )
}

/// 字段查询弹层 (SPEC-v1x-field-picker-ui D1): 过滤栏「字段…」按钮入口,
/// 卡体 = 字段行 (RowList 每帧取 schema 列名) + 算符六钮 (常显) + 值输入 +
/// 「过滤」钮 (与值输入 Enter 同路)。与 col_menu/export_menu 互斥 (开一关二)。
pub(crate) fn picker_overlay(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    Overlay::themed(&t, Center::new(picker_card(t.background())).fill_max())
        .bind_open(|app: &LogApp| app.picker_open)
        .on_scrim_click(|| Msg::ClosePicker)
}

/// 字段行 (RowList, T2): 行 = schema 列名, 载荷 = 列名, 高亮 = 当前选中字段。
/// 行数封顶见 [`POPOVER_ROWS_MAX`]。
fn picker_field_rows() -> crate::pick_list::RowList {
    crate::pick_list::RowList::new(
        POPOVER_ROWS_MAX,
        |app: &LogApp| {
            app.schema
                .as_deref()
                .map(|s| {
                    s.columns
                        .iter()
                        .map(|c| (c.name.clone(), c.name.clone()))
                        .collect()
                })
                .unwrap_or_default()
        },
        |app: &LogApp| app.picker_field.clone(),
        |payload: &str| Msg::PickPickerField(payload.to_string()),
        |n| format!("… 还有 {n} 列"),
    )
}

/// 算符钮 (静态结构, 选中色经 bind 每帧取): 显示 = `=` / `*` / `>=` / `<=` /
/// `>` / `<` (前缀 = `=` + 值尾 `*`, 拼接在 `build_clause`, 不新造算符)。
fn op_btn(label: &str, op: danqing_log::jsonl::Op) -> impl Widget {
    Button::themed(
        &LightTheme,
        Text::new(label.to_string())
            .font_size(BODY_SIZE)
            .color(Color::WHITE),
    )
    .bind_color(move |app: &LogApp| {
        if app.picker_op == op {
            app.theme.theme().accent()
        } else {
            app.theme.theme().text_secondary()
        }
    })
    .on_click(move || Msg::PickPickerOp(op))
}

/// 提交钮 + 值输入复合件的输入宽。
const SUBMIT_INPUT_W: f32 = 200.0;

/// 值输入 + 提交钮薄复合件 (Bar 同构; 评审 R3/R7/R8 三缺陷一次消解的持有者
/// 收口; 泛化自 picker 专用件, 行为零变化 —— picker 锁全程护航):
/// - **提交时读 `ti.value()` 随信** —— 值不设镜像 (镜像有 `set_text`/`clear`
///   不回 `on_change` 的脱钩窗, 评审 R3: 空框提交出脏子句);
/// - Enter 只在本件持焦时拦截 (兄弟钮的 Enter 归按钮自己, 评审 R7);
/// - 焦点代理 `focus_id` (`Open*` 送焦, 开弹层直接打字, 评审 R8)。
///
/// 提交钮 paint 侧 (hit 同源缓存) —— 兄弟节点读不到输入缓冲, 提交收口必须在
/// 持有者内 (plan 核实②的「不许绕」)。两处消费: picker 值框 (`PickerSubmit`)
/// 与会话命名框 (`SaveSession`) —— 提交钮标签/预留宽/焦点 id/清空代次/提交
/// Msg 全部构造注入。
struct SubmitInput {
    ti: TextInput,
    submit_rect: std::cell::Cell<Rect>,
    submit_hover: std::cell::Cell<bool>,
    /// 提交钮 pressed 锚点（左键按下 → release-inside 才提交）。
    submit_pressed: std::cell::Cell<bool>,
    /// 钮色 (sync 每帧从主题取 —— 构造值烘死会「浅色启动切暗色钮字发灰」)。
    submit_accent: Color,
    submit_idle: Color,
    /// pressed 钮色（accent 向 text_primary 压 18%）。
    submit_pressed_color: Color,
    /// 提交钮标签。
    submit_label: &'static str,
    /// 提交钮预留宽 (layout 定宽; 命中宽 paint 实测, picker 56 = 行为不变)。
    submit_w: f32,
    focus_id: &'static str,
    /// 提交 = 值 → Msg (Enter 与钮同路)。
    submit_fn: Box<dyn Fn(String) -> Msg>,
}

impl SubmitInput {
    fn new(
        placeholder: &str,
        submit_label: &'static str,
        submit_w: f32,
        focus_id: &'static str,
        clear_rev: impl Fn(&LogApp) -> u64 + 'static,
        submit_fn: impl Fn(String) -> Msg + 'static,
    ) -> Self {
        Self {
            ti: TextInput::themed(&LightTheme)
                .bind_theme(|app: &LogApp| app.theme.theme())
                .bind_clear(move |app: &LogApp| clear_rev(app))
                .font_size(BODY_SIZE)
                .placeholder(placeholder, Color::rgb(0.45, 0.45, 0.48)),
            submit_rect: std::cell::Cell::new(Rect::default()),
            submit_hover: std::cell::Cell::new(false),
            submit_pressed: std::cell::Cell::new(false),
            submit_accent: Color::rgb(0.18, 0.35, 0.60),
            submit_idle: Color::rgb(0.4, 0.4, 0.42),
            submit_pressed_color: Color::rgb(0.18, 0.35, 0.60)
                .lerp(Color::rgb(0.12, 0.12, 0.12), 0.18),
            submit_label,
            submit_w,
            focus_id,
            submit_fn: Box::new(submit_fn),
        }
    }

    /// 提交 = 值随信 (Enter 与提交钮同路)。
    fn submit(&self, msgs: &mut MsgQueue) -> EventResult {
        msgs.push(Box::new((self.submit_fn)(self.ti.value().to_owned())));
        EventResult::Consumed
    }
}

impl Widget for SubmitInput {
    fn sync(&mut self, state: &dyn Any) {
        // TextInput 是**字段**非子节点, 框架不替它传播 sync (Bar 同因)。
        self.ti.sync(state);
        if let Some(app) = state.downcast_ref::<LogApp>() {
            let t = app.theme.theme();
            self.submit_accent = t.accent();
            self.submit_idle = t.text_secondary();
            self.submit_pressed_color = crate::ui_kit::pressed_over(self.submit_accent, &t);
        }
    }

    fn layout(&mut self, _constraints: Constraints, texts: &mut TextBatch) -> Size {
        let ti = self
            .ti
            .layout(Constraints::loose(Size::new(SUBMIT_INPUT_W, 999.0)), texts);
        Size::new(SUBMIT_INPUT_W + 8.0 + self.submit_w, ti.height.max(28.0))
    }

    fn paint(&self, area: Rect, rects: &mut RectBatch, texts: &mut TextBatch) {
        self.ti.paint(
            Rect::from_xywh(
                area.origin.x,
                area.origin.y,
                SUBMIT_INPUT_W,
                area.size.height,
            ),
            rects,
            texts,
        );
        let w = texts.measure(self.submit_label, BODY_SIZE);
        let bx = area.origin.x + SUBMIT_INPUT_W + 8.0;
        let line_h = texts.line_height(f32::from(BODY_SIZE));
        let base =
            area.origin.y + (area.size.height - line_h) / 2.0 + texts.ascent(f32::from(BODY_SIZE));
        // hover 换 accent / pressed 再压一档（发现性与按压反馈）
        let color = if self.submit_pressed.get() {
            self.submit_pressed_color
        } else if self.submit_hover.get() {
            self.submit_accent
        } else {
            self.submit_idle
        };
        texts.push_text(self.submit_label, bx, base, BODY_SIZE, color);
        self.submit_rect.set(Rect::from_xywh(
            bx - 4.0,
            area.origin.y,
            w + 8.0,
            area.size.height,
        ));
    }

    fn event(&mut self, event: &Event, area: Rect, msgs: &mut MsgQueue) -> EventResult {
        match event {
            Event::CursorMoved(p) => {
                let inside = self.submit_rect.get().contains(*p);
                self.submit_hover.set(inside);
                if !inside {
                    self.submit_pressed.set(false);
                }
                self.ti.event(event, area, msgs)
            }
            Event::CursorLeft => {
                self.submit_hover.set(false);
                self.submit_pressed.set(false);
                self.ti.event(event, area, msgs)
            }
            Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position,
                ..
            } if self.submit_rect.get().contains(*position) => {
                self.submit_pressed.set(true);
                EventResult::Consumed
            }
            Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position,
                ..
            } if self.submit_pressed.get() => {
                self.submit_pressed.set(false);
                if self.submit_rect.get().contains(*position) {
                    self.submit(msgs)
                } else {
                    EventResult::Consumed
                }
            }
            Event::Key {
                key: Key::Named(NamedKey::Enter),
                pressed: true,
                ..
            } => self.submit(msgs),
            other => self.ti.event(other, area, msgs),
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn focus_id(&self) -> Option<&'static str> {
        Some(self.focus_id)
    }

    fn wants_ime(&self) -> bool {
        self.ti.wants_ime()
    }

    fn ime_area(&self) -> Option<Rect> {
        self.ti.ime_area()
    }

    fn selected_text(&self) -> Option<String> {
        self.ti.selected_text()
    }

    /// 命中区域 = 输入框 ∪ 提交钮: 提交钮不在文字输入框命中区内, 不并上则
    /// `cursor_icon` 永远探测不到 (框架只在 hit_area 命中节点上查询光标)。
    fn hit_area(&self) -> Option<Rect> {
        let ti = self.ti.hit_area();
        let submit = self.submit_rect.get();
        let submit = (submit.size.width > 0.0 && submit.size.height > 0.0).then_some(submit);
        match (ti, submit) {
            (Some(a), Some(b)) => Some(union_rect(a, b)),
            (a, b) => a.or(b),
        }
    }

    fn reset_focus(&mut self) {
        self.ti.reset_focus();
    }

    fn cursor_icon(&self) -> Option<danqing::CursorIcon> {
        if self.submit_hover.get() || self.submit_pressed.get() {
            Some(danqing::CursorIcon::Pointer)
        } else {
            None
        }
    }
}

/// 两矩形并集 (含点命中并集; 用于输入框 + 内嵌提交钮的 hit_area)。
fn union_rect(a: Rect, b: Rect) -> Rect {
    let x0 = a.origin.x.min(b.origin.x);
    let y0 = a.origin.y.min(b.origin.y);
    let x1 = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let y1 = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    Rect::from_xywh(x0, y0, x1 - x0, y1 - y0)
}

/// picker 值框 (SPEC-v1x-field-picker-ui): 提交 = `PickerSubmit` (值随信);
/// 56 预留宽 = 泛化前原值 (行为零变化)。
fn picker_input() -> SubmitInput {
    SubmitInput::new(
        "值 (如 ERROR / 42)",
        "过滤",
        56.0,
        "picker-value",
        |app: &LogApp| app.picker_clear_rev,
        Msg::PickerSubmit,
    )
}

/// 会话命名框 (SPEC-v1x-workspace-sessions D5): 提交 = `SaveSession`
/// (Enter 与「保存当前」同路)。
fn session_name_input() -> SubmitInput {
    SubmitInput::new(
        "会话名",
        "保存当前",
        64.0,
        "session-name",
        |app: &LogApp| app.session_clear_rev,
        Msg::SaveSession,
    )
}

/// 卡体 (壳见 [`card_shell`]): 标题「查询字段」+ 字段行 + 算符六钮 + 值输入。
fn picker_card(bg: Color) -> impl Widget {
    card_shell(
        bg,
        card_column()
            .child(card_title("查询字段"))
            .child(picker_field_rows())
            .child(
                Row::new()
                    .gap(8.0)
                    .cross_center()
                    .child(op_btn("=", danqing_log::jsonl::Op::Eq))
                    .child(op_btn("*", danqing_log::jsonl::Op::Prefix))
                    .child(op_btn(">=", danqing_log::jsonl::Op::GtEq))
                    .child(op_btn("<=", danqing_log::jsonl::Op::LtEq))
                    .child(op_btn(">", danqing_log::jsonl::Op::Gt))
                    .child(op_btn("<", danqing_log::jsonl::Op::Lt)),
            )
            .child(picker_input()),
    )
}

/// 命名会话弹层 (SPEC-v1x-workspace-sessions D5): 状态栏「会话」入口,
/// 卡体 = 会话行 (RowList 第三消费者 —— 评审留档「五闭包等第三消费者」在此
/// 落地, 契约零变化) + 命名框 (Enter/「保存当前」同路) + 「删除」
/// (作用选中, 无确认)。
pub(crate) fn session_menu_overlay(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    Overlay::themed(&t, Center::new(sessions_card(t.background())).fill_max())
        .bind_open(|app: &LogApp| app.session_menu_open)
        .on_scrim_click(|| Msg::CloseSessionMenu)
}

/// 会话行 (RowList): 行 = 会话名 (载荷 = 名), 点行 = **应用并记选中**
/// (热路径一击直达; 高亮 = 最近点选名 = 「删除」指针, Open Q3 只显本路径)。
fn session_rows() -> crate::pick_list::RowList {
    crate::pick_list::RowList::new(
        POPOVER_ROWS_MAX,
        |app: &LogApp| {
            // 展示序 = updated **降序** (评审 M3): 新存的永远在顶 —— 「存完
            // 即见」, 不许 push 队尾存完即从列表消失。
            let mut v: Vec<&danqing_log::columns::SessionEntry> = app.sessions.iter().collect();
            v.sort_by_key(|s| std::cmp::Reverse(s.updated));
            v.into_iter()
                .map(|s| {
                    // 合并组会话 (T8) 行内可辨: 后缀标源数 (点行 = 恢复合并);
                    // 载荷仍是会话名 (应用链按名找人)。
                    let label = match &s.merge {
                        Some(g) => format!("{} · 合并 {} 源", s.name, g.sources.len()),
                        None => s.name.clone(),
                    };
                    (label, s.name.clone())
                })
                .collect()
        },
        |app: &LogApp| app.session_selected.clone(),
        |payload: &str| Msg::ApplySession(payload.to_string()),
        |n| format!("… 还有 {n} 个"),
    )
}

/// 卡体 (壳见 [`card_shell`]): 标题「工作台会话」+ 会话行 + 命名框 + 「删除」。
fn sessions_card(bg: Color) -> impl Widget {
    card_shell(
        bg,
        card_column()
            .child(card_title("工作台会话"))
            // N3 空态二显一 (SPEC-ui-empty-state): 零会话出 EmptyState, 有行出行集
            .child(SwapWhen::new(
                |app: &LogApp| !app.sessions.is_empty(),
                session_rows(),
                empty_sessions_state(),
                EMPTY_SLOT_H,
            ))
            .child(session_name_input())
            .child(format_btn(
                Some(IconKind::Trash),
                Text::new("删除".to_string())
                    .font_size(BODY_SIZE)
                    .bind_color(|app: &LogApp| app.theme.theme().on_accent()),
                || Msg::DeleteSelectedSession,
            )),
    )
}

/// 合并源管理弹层 (SPEC-v1x-merge-timeline T4, 弹层族第七员): 底栏「合并…」/
/// `Ctrl+M` 入口 (门控在应用层)。卡体 = 源行 (RowList 第四消费者, 色块 = D11
/// 源色板按源序号) + 加源/移除/退出合并 三钮。互斥/Esc 插层入家族清单。
pub(crate) fn merge_menu_overlay(theme: config::AppTheme) -> impl Widget {
    let t = theme.theme();
    Overlay::themed(&t, Center::new(merge_menu_card(t.background())).fill_max())
        .bind_open(|app: &LogApp| app.merge_menu_open)
        .on_scrim_click(|| Msg::CloseMergeMenu)
}

/// 合并源行文案 (T4 抽出为可测纯函数, [`merge_union_hint`] 先例): 源名 ·
/// 格式结论 (+断流尾注)。勾选态已移交行首复选框 (`with_checkbox`) ——
/// 文案不含 `[x]`/`[ ]` (文本勾选退役, SPEC-checkbox-widget)。
fn merge_source_label(name: &str, route: &danqing_log::timestamp::TsRoute, stale: bool) -> String {
    // T7: 断流源行内明示 (stat/追加读取失败; 行集保持旧快照, 恢复可读自清) ——
    // 单源断流不拖垮全局, 但用户必须看得见。
    let tail = if stale { " · 断流" } else { "" };
    format!(
        "{name} · {}{tail}",
        danqing_log::merge_view::route_label(route)
    )
}

/// 按载荷 (路径字符串) 查合并源序号 —— 源行两个行首件 (色块/复选框) 闭包的
/// 共同起手式, 收口一处 (无合并/无该源 = None)。
fn merge_source_idx(app: &LogApp, payload: &str) -> Option<usize> {
    app.merge
        .as_ref()?
        .sources
        .iter()
        .position(|s| s.path.to_string_lossy() == payload)
}

/// 源行 (RowList): 行 = 复选框 (显隐) + 色块 + 源名 · 格式结论 ([`merge_source_label`]),
/// 载荷 = 路径; 点行 = 切显隐 + 记选中 (「移除」指针, ApplySession 同规)。
/// 行首色块 = `source_palette()[源序号]` (D11/CP2-A 同一 token 族);
/// 复选框 = 框架 `Checkbox::paint_box` (SPEC-checkbox-widget; 高亮行反白 D3b)。
fn merge_source_rows() -> crate::pick_list::RowList {
    crate::pick_list::RowList::new(
        POPOVER_ROWS_MAX,
        |app: &LogApp| {
            let Some(m) = app.merge.as_ref() else {
                return Vec::new(); // 未合并: 空列表 (「加源」起并后填)
            };
            m.sources
                .iter()
                .map(|s| {
                    let label = merge_source_label(s.name(), &s.route, s.stale);
                    (label, s.path.to_string_lossy().into_owned())
                })
                .collect()
        },
        |app: &LogApp| app.merge_source_selected.clone(),
        |payload: &str| Msg::ToggleMergeSource(payload.to_string()),
        |n| format!("… 还有 {n} 个"),
    )
    .with_swatch(|app: &LogApp, payload: &str| {
        Some(app.theme.theme().source_palette()[merge_source_idx(app, payload)?])
    })
    .with_checkbox(|app: &LogApp, payload: &str| {
        Some(!app.merge.as_ref()?.sources[merge_source_idx(app, payload)?].hidden)
    })
}

/// 并集列提示行 (spec Q3「弹层可见提示」): 截断时如实报「超上限截断」——
/// 用户要知道自己的列被截了; 未截只报列数。抽出独立函数是为可测。
fn merge_union_hint(app: &LogApp) -> String {
    let Some(m) = app.merge.as_ref() else {
        return String::new();
    };
    let u = danqing_log::merge_view::union_columns(m.sources.iter().map(|s| s.schema.as_deref()));
    if u.truncated > 0 {
        format!(
            "并集列 {} 列 · 超上限截断至 {}",
            u.names.len() + u.truncated,
            danqing_log::merge_view::UNION_COL_CAP
        )
    } else {
        format!("并集列 {} 列", u.names.len())
    }
}

/// 时间参数编辑区 (T5 腿 D, 作用**选中**源): 快捷档 ±1s/±1min/±1h (增量,
/// op_btn 同款小钮) + 偏移 ms 手输 + 时区手输。无选中时动作在应用层说清
/// (指针语义, DeleteSelectedSession 同规) —— 钮不因此禁用 (视觉态会漂,
/// 说清文案在应用层有唯一出处)。
fn merge_time_edit() -> impl Widget {
    let step = |label: &'static str, delta: i64| {
        Button::themed(
            &LightTheme,
            Text::new(label.to_string())
                .font_size(BODY_SIZE)
                .color(Color::WHITE),
        )
        // 横向 padding 收紧到 spacing_sm: 六枚一排按默认 (横 16) 自然宽 348,
        // 顶穿卡片内容宽 312、画到卡外 (守卫 merge_time_edit_row_fits_card_width)。
        // 纵向保持默认 (spacing_md) —— 钮高不变, 与卡上其他钮同高。
        .padding(Edges::symmetric(
            LightTheme.spacing_sm(),
            LightTheme.spacing_md(),
        ))
        .bind_color(|app: &LogApp| app.theme.theme().text_secondary())
        .on_click(move || Msg::NudgeMergeOffset(delta))
    };
    Row::new()
        .gap(6.0)
        .cross_center()
        .child(step("-1h", -3_600_000))
        .child(step("-1m", -60_000))
        .child(step("-1s", -1_000))
        .child(step("+1s", 1_000))
        .child(step("+1m", 60_000))
        .child(step("+1h", 3_600_000))
}

/// 偏移手输 (±ms 粒度, 绝对值): Enter/「设偏移」同路。
fn merge_offset_input() -> SubmitInput {
    SubmitInput::new(
        "偏移 ms (选中源)",
        "设偏移",
        64.0,
        "merge-offset",
        |app: &LogApp| app.merge_clear_rev,
        Msg::SetMergeOffset,
    )
}

/// 时区手输 (无 tz 时间戳按它解释, 腿 D): ±hh:mm 或小时数。
fn merge_tz_input() -> SubmitInput {
    SubmitInput::new(
        "时区 (如 +08:00)",
        "设时区",
        64.0,
        "merge-tz",
        |app: &LogApp| app.merge_clear_rev,
        Msg::SetMergeTz,
    )
}

/// 合并源动作行 (加源…/移除): 抽出为可测单点 —— 图标参与布局后的宽度守卫
/// [`merge_actions_row_fits_card_width`] 直接量这一行。
fn merge_actions_row() -> impl Widget {
    Row::new()
        .gap(8.0)
        .cross_center()
        .child(merge_action_btn(IconKind::Plus, "加源…", || {
            Msg::PickMergeSource
        }))
        .child(merge_action_btn(IconKind::Trash, "移除", || {
            Msg::RemoveSelectedMergeSource
        }))
}

/// 合并源动作钮 (加源…/移除): 合并重建在途压淡禁点 (SPEC-ui-interaction-states
/// A4) —— 可见反馈; AsyncJob 代次语义仍兜底拒旧轮。
fn merge_action_btn(
    icon: IconKind,
    label_text: &str,
    on_click: impl Fn() -> Msg + 'static,
) -> Button {
    format_btn(Some(icon), accent_label(label_text), on_click)
        .bind_disabled(|app: &LogApp| app.merge_job_live)
}

/// 卡体 (壳见 [`card_shell`]): 标题「合并源」+ 源行 + 加源/移除 + 退出合并。
/// 「退出合并/返回合并」label 随态 —— `Text::bind` 每帧取 (建树冻结铁律)。
fn merge_menu_card(bg: Color) -> impl Widget {
    card_shell(
        bg,
        card_column()
            .child(card_title("合并源"))
            // N5 空态二显一: 未加源出 EmptyState (指路「加源…」), 有源出行集
            .child(SwapWhen::new(
                |app: &LogApp| app.merge.as_ref().is_some_and(|m| !m.sources.is_empty()),
                merge_source_rows(),
                empty_merge_sources_state(),
                EMPTY_SLOT_H,
            ))
            .child(
                Text::bind(merge_union_hint)
                    .font_size(BODY_SIZE)
                    .bind_color(|app: &LogApp| app.theme.theme().text_secondary()),
            )
            .child(merge_time_edit())
            .child(merge_offset_input())
            .child(merge_tz_input())
            .child(merge_actions_row())
            // 图标偏差记账 (spec 表列 退出合并=Logout/返回合并=Back): 框架
            // `Button::icon` 是静态值、无 bind_icon, 随态文案配一枚固定图标
            // 会在另一态读错语义 → 按「不硬凑」留纯文字。
            .child(format_btn(
                None,
                Text::bind(|app: &LogApp| {
                    if app.workspace == crate::Workspace::Merge {
                        "退出合并".to_string()
                    } else {
                        "返回合并".to_string()
                    }
                })
                .font_size(BODY_SIZE)
                .bind_color(|app: &LogApp| app.theme.theme().on_accent()),
                || Msg::ToggleMergeWorkspace,
            )),
    )
}

/// 「关于」页签的内容: 产品名/版本/一句话 + 版本检查 + 反馈。
fn about_content(content_w: f32) -> impl Widget {
    Column::new()
        .gap(16.0)
        .cross_center()
        .child(about_section())
        .child(content_row(version_row(), content_w))
        .child(feedback_row())
}

/// 把一页的内容套进固定高度的透明盒 —— 各页签同高的实现点。
///
/// 各页的**内容**由 `*_content` / `shortcuts_section` 单独返回 (不带这个盒子),
/// 好让 `panel_contents_fit_fixed_height` 能独立量它们的自然高度。
fn panel_box(inner: impl Widget + 'static) -> impl Widget {
    UiBox::new(Color::TRANSPARENT)
        .height(PANEL_CONTENT_H)
        .child(inner)
}

/// 内容行：把内容收成固定宽度。
///
/// **不要在这里套 `Center`** (2026-09-13 去掉的): `Center` 在**两个轴上**都居中,
/// 而它若正好是 `panel_box` 的直接子级 —— 快捷键页就是这样 —— 整块内容会被
/// **垂直**居中, tab 栏下面凭空多出 `(PANEL_CONTENT_H - 内容高)/2` 的空档
/// (用户报的「快捷键内容和 tab 间隔大」, 快捷键页那会儿是 45px)。
/// 水平居中的活儿不必它干: 各页 Column 有 `cross_center`, 且这里的
/// `width` 就等于可用宽 (`content_width()` = 卡片宽 - 左右 padding), 本来就填满。
fn content_row(inner: impl Widget + 'static, width: f32) -> impl Widget {
    UiBox::new(Color::TRANSPARENT).width(width).child(inner)
}

/// 关闭行：右对齐 ✕。
fn close_row() -> impl Widget {
    Row::new()
        .cross_center()
        .fill(UiBox::new(Color::TRANSPARENT), 1)
        .child(
            CloseButton::new()
                .on_click(|| Msg::CloseSettings)
                .bind_color(|app: &LogApp| app.theme.theme().text_primary())
                .bind_hover_color(|app: &LogApp| app.theme.theme().surface_variant())
                // 焦点环走 accent: 框架默认是 `Color::WHITE`, 在**浅色卡片**上
                // 等于没有 (卡片底是 `background()`) —— P8 的验收是「Tab 停上去
                // 看得见」, 不绑色就只是把白圈画在白底上。
                .bind_focus_color(|app: &LogApp| app.theme.theme().accent()),
        )
}

/// 关于区：产品名 + 版本号 + 设计一句话。
fn about_section() -> impl Widget {
    Column::new()
        .gap(6.0)
        .cross_stretch()
        .child(Center::new(
            Text::new("丹青日志 LogLens".to_string())
                .font_size(18)
                .bind_color(|app: &LogApp| app.theme.theme().accent()),
        ))
        .child(Center::new(
            Text::bind(|_app: &LogApp| format!("v{}", env!("CARGO_PKG_VERSION")))
                .font_size(BODY_SIZE)
                .bind_color(|app: &LogApp| app.theme.theme().text_secondary()),
        ))
        .child(Center::new(
            Text::new("大文件日志/JSONL 查看分析器".to_string())
                .font_size(BODY_SIZE)
                .bind_color(|app: &LogApp| app.theme.theme().text_secondary()),
        ))
}

/// 版本行：更新提示 (有新版时显示「有新版本 vX.Y.Z」+ 前往下载按钮)。
fn version_row() -> impl Widget {
    VersionRow::new()
}

/// 快捷键固定键列宽 (成列才好扫; 与作用之间留出对齐感)。
const SHORTCUT_KEY_W: f32 = 120.0;

/// 快捷键一览的「键 → 作用」表 —— 「用户怎么知道有这个键」在界面上的唯一归处
/// (人工验收反馈: 用户无从得知 `Ctrl+L` 能收起侧栏)。
/// 只列**猜不出来**的那几个组合键 (方向键/翻页键不必教); 完整清单在 README。
/// 提为模块级常量: 回归锁 `shortcut_card_bookmark_rows_match_dispatch` 要读它。
const SHORTCUT_KEYS: [(&str, &str); 10] = [
    ("Ctrl+O", "打开文件"),
    ("Ctrl+F", "搜索"),
    ("Ctrl+T", "表格 / 原始模式互切"),
    ("Ctrl+L", "级别侧栏 显示 / 收起"),
    ("Ctrl+B", "添加书签 / 去掉书签"),
    ("Ctrl+G", "跳下一书签"),
    ("Ctrl+E", "导出…"),
    // 腿 E/T6: 追踪在界面上**没有任何 affordance** (无钮无菜单), 不进表
    // 就无人得知 (Ctrl+L 先例)。「合并…」入口本身底栏有钮, Ctrl+M 不列。
    ("Ctrl+R", "追踪选中值 (合并视图)"),
    // P36 (2026-09-15): 单键两条。判据就是本表自己那句话 ——「只列**猜不出来**的」,
    // 不是新造标准: 方向键/翻页键不必教 (常识), 但 `/` 是 Vim 习惯、`f` 是本应用
    // 自造的词, 两个都猜不出来。它们原先只写在**仓外 README**, 而商店版用户没有
    // 仓库语境 —— 那行字对他们等于不存在。
    // 都限**原始模式**: 表格模式有常驻过滤栏, `/` 无栏可开。
    //
    // **原始模式下的 `b` / `'` 有意不列**: 它们与上面的 Ctrl+B / Ctrl+G 是**同一个
    // 动作的两套按键** (切换书签 / 跳下一书签)。判据补一条「同一动作只列一条」——
    // 不补的话, 上面那条「猜不出来的就列」在 `b`/`'` 上自相矛盾 (它们同样猜不出来)。
    ("/", "搜索栏 (原始模式)"),
    ("f", "跟随文件增长 (原始模式)"),
];

/// 快捷键一览 —— 放设置卡而不是散在界面各处: 状态栏右下的设置入口是「设置卡」的
/// 唯一入口, 用户找说明会来这儿。
///
/// **不再有「完整清单见 README」引导行** (2026-09-14 用户去掉): 商店版用户
/// 没有仓库语境, 不知道 README 在哪 —— 那行字对他们是指向虚无。故本表即全部
/// 说教, README 的完整清单只服务 GitHub 读者。
fn shortcuts_section(content_w: f32) -> impl Widget {
    let mut col = Column::new().gap(4.0).cross_stretch();
    for (k, a) in SHORTCUT_KEYS {
        col = col.child(shortcut_row(k, a));
    }
    content_row(col, content_w)
}

/// 一行「键 → 作用」: 键固定列宽, 作用在右。
fn shortcut_row(key: &'static str, action: &'static str) -> impl Widget {
    Row::new()
        .cross_center()
        .fill(
            UiBox::new(Color::TRANSPARENT).width(SHORTCUT_KEY_W).child(
                Text::new(key.to_string())
                    .font_size(BODY_SIZE)
                    .bind_color(|app: &LogApp| app.theme.theme().text_primary()),
            ),
            0,
        )
        .child(
            Text::new(action.to_string())
                .font_size(BODY_SIZE)
                .bind_color(|app: &LogApp| app.theme.theme().text_secondary()),
        )
}

/// 反馈链接行。
fn feedback_row() -> impl Widget {
    Center::new(Link::new(
        "问题反馈",
        "https://github.com/14uncle/danqing-log/issues",
    ))
}

/// 主题分段控件高度。
///
/// `SegmentedControl` 默认取 `theme.control_height()` (36) —— 与同页「显示级别侧栏」的
/// `Switch` 轨道 (20px) 并排大小不协调 (2026-12-15 用户实机反馈)。取 30: 比开关略高
/// 一档 (分段是带文字的主控件), 又留出足够内边距 —— 选中填充内缩 2px × 2 后高 26,
/// 15px 字号上下各有呼吸空间 (24 试过太紧, 用户对照参考图否掉)。
const THEME_SEGMENT_HEIGHT: f32 = 30.0;

/// 主题切换分段控件 (SPEC-ui-theme-segmented A): 两段「浅色 / 深色」常显
/// 并排, 点击或 `←/→` 直接切换 —— 沿用既有 `Msg::SelectTheme(usize)` 通路
/// (索引 ↔ `AppTheme` ↔ config.toml `mode` 同源)。段文案/顺序取自
/// `AppTheme::options()` (与 `index()` 同序), 不另抄一份。
fn theme_selector() -> SegmentedControl {
    let mut control = SegmentedControl::themed(&LightTheme).height(THEME_SEGMENT_HEIGHT);
    for label in AppTheme::options() {
        control = control.segment(label);
    }
    control
        .bind(|app: &LogApp| app.theme.index())
        // 构造态烘的是浅色 token —— 不挂主题绑定的话, 切主题后段底色 /
        // 选中填充停在旧主题色 (旧控件时代同款坑)。
        .bind_theme(|app: &LogApp| app.theme.theme())
        .on_change(Msg::SelectTheme)
}

/// 主题行 (常规页): 标签 + 分段控件。`SegmentedControl` 无 `.width()` 设置器
/// (SPEC Q2), 取自然宽 —— 宽度守卫 `theme_selector_fits_general_content_row`
/// 钉住不溢出 `content_width()`。
fn theme_row() -> impl Widget {
    Row::new()
        .gap(8.0)
        .cross_center()
        .child(
            Text::new("主题".to_string())
                .font_size(BODY_SIZE)
                .bind_color(|app: &LogApp| app.theme.theme().text_secondary()),
        )
        .child(theme_selector())
}

/// 版本行高 —— 只在**有更新提示**时占位, 无提示时返回 0。
/// 抽成常量: `panel_contents_fit_fixed_height` 要拿它算关于页的最坏高度。
const VERSION_ROW_H: f32 = 32.0;

/// 版本行行内间距 (status 与动作按钮之间)。
const VERSION_ROW_GAP: f32 = 12.0;

/// 版本行：有新版时显示「有新版本 vX」+ link 形制动作按钮 (行内布局整体居中,
/// SPEC-update-hint-ui 腿 B); 无新版时零高度零痕迹。
///
/// 动作按钮是真 [`Link`] 实例 (行内形) —— 形制/命中/主题刷新全部复用, 点击发
/// [`Msg::PerformUpdateAction`] (双轨分派收敛在 `app_update::perform_action`)。
struct VersionRow {
    hint_status: String,
    has_hint: bool,
    action_link: Link,
    text_secondary: Color,
    /// 居中布局缓存 (layout 单点计算, paint/event 消费; 依赖 layout 先于
    /// 两者调用 —— 与旧 `btn_area` 同一款帧序约定)。
    status_x: std::cell::Cell<f32>,
    link_area: std::cell::Cell<Rect>,
    /// link 的绝对区域缓存 (paint/event 写入; `hit_area` 无 area 参数可读)。
    link_abs_area: std::cell::Cell<Rect>,
}

impl VersionRow {
    fn new() -> Self {
        Self {
            hint_status: String::new(),
            has_hint: false,
            action_link: Link::inline(crate::app_update::action_label(), || {
                Msg::PerformUpdateAction
            }),
            text_secondary: Color::rgb(0.40, 0.40, 0.42),
            status_x: std::cell::Cell::new(0.0),
            link_area: std::cell::Cell::new(Rect::default()),
            link_abs_area: std::cell::Cell::new(Rect::default()),
        }
    }

    /// link 的绝对命中矩形 (缓存相对坐标 + area 原点; paint/event 同源消费)。
    fn link_abs(&self, area: Rect) -> Rect {
        let link = self.link_area.get();
        Rect::from_xywh(
            area.origin.x + link.origin.x,
            area.origin.y + link.origin.y,
            link.size.width,
            link.size.height,
        )
    }
}

impl Widget for VersionRow {
    fn sync(&mut self, state: &dyn Any) {
        self.action_link.sync(state);
        if let Some(app) = state.downcast_ref::<LogApp>() {
            let t = app.theme.theme();
            self.text_secondary = t.text_secondary();
        }
        if let Some(hint) = crate::app_update::hint() {
            self.hint_status = hint.status;
            self.has_hint = true;
        } else {
            self.has_hint = false;
            // 提示消失: 内嵌 link 的 hover/pressed 一并复位, 防重建时残留。
            self.action_link.hovered = false;
            self.action_link.pressed = false;
            self.link_abs_area.set(Rect::default());
        }
    }

    fn layout(&mut self, constraints: Constraints, texts: &mut TextBatch) -> Size {
        let row_w = constraints.max().width;
        if !self.has_hint {
            return Size::new(row_w, 0.0);
        }
        let status_w = texts.measure(&self.hint_status, BODY_SIZE);
        let link_size = self
            .action_link
            .layout(Constraints::loose(Size::new(row_w, VERSION_ROW_H)), texts);
        // 行内布局整体居中: [status, gap, link] (腿 B 乱源一的修法)。
        let content_w = status_w + VERSION_ROW_GAP + link_size.width;
        let start_x = ((row_w - content_w) / 2.0).max(0.0);
        self.status_x.set(start_x);
        self.link_area.set(Rect::from_xywh(
            start_x + status_w + VERSION_ROW_GAP,
            (VERSION_ROW_H - link_size.height) / 2.0,
            link_size.width,
            link_size.height,
        ));
        Size::new(row_w, VERSION_ROW_H)
    }

    fn paint(&self, area: Rect, rects: &mut RectBatch, texts: &mut TextBatch) {
        self.link_abs_area.set(self.link_abs(area));
        if !self.has_hint {
            return;
        }
        let baseline = area.origin.y
            + (VERSION_ROW_H - texts.line_height(f32::from(BODY_SIZE))) / 2.0
            + texts.ascent(f32::from(BODY_SIZE));
        texts.push_text(
            &self.hint_status,
            area.origin.x + self.status_x.get(),
            baseline,
            BODY_SIZE,
            self.text_secondary,
        );
        self.action_link.paint(self.link_abs(area), rects, texts);
    }

    fn event(&mut self, event: &Event, area: Rect, msgs: &mut MsgQueue) -> EventResult {
        self.link_abs_area.set(self.link_abs(area));
        if !self.has_hint {
            return EventResult::Ignored;
        }
        self.action_link.event(event, self.link_abs(area), msgs)
    }

    fn hit_area(&self) -> Option<Rect> {
        if !self.has_hint {
            return None;
        }
        let area = self.link_abs_area.get();
        (area.size.width > 0.0 && area.size.height > 0.0).then_some(area)
    }

    fn cursor_icon(&self) -> Option<danqing::CursorIcon> {
        if self.has_hint {
            self.action_link.cursor_icon()
        } else {
            None
        }
    }
}

/// 可点击链接：常显下划线 (裸小字链接发现性太差), hover 圆角底色反馈。
///
/// 两种形制共享同一套绘制 (hover 底 = area、文字居中、下划线随文字), 差只在
/// layout: **整行形** [`Link::new`] 拉满约束宽 (「问题反馈」整行居中链接);
/// **行内形** [`Link::inline`] 自然宽随文字块 (版本行动作按钮, SPEC-update-hint-ui
/// 腿 B)。点击产出的消息可定制 —— 开 URL 与应用内动作共用同一形制语言。
struct Link {
    text: String,
    /// 点击消息工厂 (整行形 = `Msg::OpenUrl`; 行内形 = 应用内动作)。
    action: Box<dyn Fn() -> Msg>,
    /// 行内形: layout 取自然宽, hover/下划线随文字块。
    inline: bool,
    hovered: bool,
    /// pressed 锚点（左键按下 → release-inside 才发动作消息）。
    pressed: bool,
    /// 绝对区域 (paint/event 缓存; layout 只算尺寸, 不得写相对零点覆盖)。
    area: std::cell::Cell<Rect>,
    hover_bg: Color,
    pressed_bg: Color,
    accent: Color,
}

impl Link {
    /// 整行链接行 (「问题反馈」): 点击开 `url`, hover 整行底, 文本行内居中。
    fn new(text: &str, url: &str) -> Self {
        let url = url.to_string();
        Self::with_action(text, move || Msg::OpenUrl(url.clone()), false)
    }

    /// 行内 link 按钮 (版本行动作): 自然宽随文字块, 点击发自定义消息。
    fn inline(text: &str, action: impl Fn() -> Msg + 'static) -> Self {
        Self::with_action(text, action, true)
    }

    fn with_action(text: &str, action: impl Fn() -> Msg + 'static, inline: bool) -> Self {
        Self {
            text: text.to_string(),
            action: Box::new(action),
            inline,
            hovered: false,
            pressed: false,
            area: std::cell::Cell::new(Rect::default()),
            hover_bg: Color::TRANSPARENT,
            pressed_bg: Color::TRANSPARENT,
            accent: Color::rgb(0.18, 0.35, 0.60),
        }
    }
}

/// 链接行高。
const LINK_ROW_H: f32 = 32.0;
/// 行内形左右 padding (hover 底/下划线随文字块两侧各留一档)。
const LINK_INLINE_PAD: f32 = 8.0;

impl Widget for Link {
    fn sync(&mut self, state: &dyn Any) {
        if let Some(app) = state.downcast_ref::<LogApp>() {
            let t = app.theme.theme();
            self.hover_bg = t.surface_variant();
            self.pressed_bg = crate::ui_kit::pressed_over(self.hover_bg, &t);
            self.accent = t.accent();
        }
    }
    fn layout(&mut self, constraints: Constraints, texts: &mut TextBatch) -> Size {
        let w = if self.inline {
            texts.measure(&self.text, BODY_SIZE) + LINK_INLINE_PAD * 2.0
        } else {
            constraints.max().width
        };
        constraints.constrain(Size::new(w, LINK_ROW_H))
    }
    fn paint(&self, area: Rect, rects: &mut RectBatch, texts: &mut TextBatch) {
        self.area.set(area);
        if self.pressed {
            rects.push_rect(area, self.pressed_bg, 6.0);
        } else if self.hovered {
            rects.push_rect(area, self.hover_bg, 6.0);
        }
        // 文本整行居中，下划线随行
        let text_w = texts.measure(&self.text, BODY_SIZE);
        let text_x = area.origin.x + (area.size.width - text_w) / 2.0;
        let baseline = area.origin.y
            + (LINK_ROW_H - texts.line_height(f32::from(BODY_SIZE))) / 2.0
            + texts.ascent(f32::from(BODY_SIZE));
        texts.push_text(&self.text, text_x, baseline, BODY_SIZE, self.accent);
        // 常显下划线：链接身份不依赖 hover 才发现
        let underline_y = baseline + texts.descent(f32::from(BODY_SIZE)) + 1.0;
        rects.push_rect(
            Rect::from_xywh(text_x, underline_y, text_w, 1.0),
            self.accent,
            0.0,
        );
    }
    fn event(&mut self, event: &Event, area: Rect, msgs: &mut MsgQueue) -> EventResult {
        self.area.set(area);
        match event {
            Event::CursorMoved(p) => {
                let inside = area.contains(*p);
                self.hovered = inside;
                if !inside {
                    self.pressed = false;
                }
                if inside {
                    EventResult::Consumed
                } else {
                    EventResult::Ignored
                }
            }
            Event::CursorLeft => {
                self.hovered = false;
                self.pressed = false;
                EventResult::Ignored
            }
            Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position,
                ..
            } => {
                if area.contains(*position) {
                    self.pressed = true;
                    EventResult::Consumed
                } else {
                    EventResult::Ignored
                }
            }
            Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position,
                ..
            } if self.pressed => {
                self.pressed = false;
                if area.contains(*position) {
                    msgs.push(Box::new((self.action)()));
                }
                EventResult::Consumed
            }
            _ => EventResult::Ignored,
        }
    }
    fn focusable(&self) -> bool {
        true
    }
    fn hit_area(&self) -> Option<Rect> {
        let area = self.area.get();
        (area.size.width > 0.0 && area.size.height > 0.0).then_some(area)
    }

    fn cursor_icon(&self) -> Option<danqing::CursorIcon> {
        if self.hovered || self.pressed {
            Some(danqing::CursorIcon::Pointer)
        } else {
            None
        }
    }
}

/// Esc 关闭设置卡 (在 view 层的 event 处理中捕获)。
pub(crate) fn handle_settings_key(key: &Key) -> Option<Msg> {
    if matches!(key, Key::Named(NamedKey::Escape)) {
        Some(Msg::CloseSettings)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use danqing::event::MouseButton;
    use danqing::srgb_to_linear;

    /// 取 radius 3.0 正圆实例 (角标圆点形制; 与圆角面/指示线可辨)。
    fn round_dots(rects: &RectBatch) -> Vec<Rect> {
        rects
            .instance_rects()
            .into_iter()
            .zip(rects.instance_radii())
            .filter(|(_, rad)| *rad == [3.0; 4])
            .map(|(r, _)| r)
            .collect()
    }

    /// 布局一个组件, 返回它**自报的自然高度**(不受固定高盒子影响)。
    fn natural_height(w: &mut impl Widget, c: Constraints, texts: &mut TextBatch) -> f32 {
        w.layout(c, texts).height
    }

    /// 固定高盒子是「各页签同高」的实现, 但它**不会裁切** —— 内容超高会溢出,
    /// 画到卡片外面去 (框架的 `Box`/`Column` 都不裁剪)。这条测试就是那句话的
    /// 可执行版本: 谁把某一页加高到越过 `PANEL_CONTENT_H`, 这里立刻红,
    /// 而不是等他肉眼在卡片外沿发现多出来一行。
    /// 「许可」页当前层文案: 五态 (D8)。
    #[test]
    fn entitlement_label_covers_all_states() {
        use danqing_log::license::{Payload, Tier};
        assert_eq!(
            entitlement_label_at(&Entitlement::Free, 1_700_000_000),
            "当前：免费层 —— 单文件全功能，永久免费"
        );
        assert_eq!(
            entitlement_label_at(
                &Entitlement::Trial {
                    expires_epoch: 1_700_000_000 + 3 * 86_400
                },
                1_700_000_000
            ),
            "当前：付费层试用中（剩余约 3 天）"
        );
        // 过期瞬间 = 剩余 0 天 (文案不撒谎; 门控那侧 allows_at 同口径关闸)
        assert_eq!(
            entitlement_label_at(
                &Entitlement::Trial {
                    expires_epoch: 1_700_000_000
                },
                1_700_000_000
            ),
            "当前：付费层试用中（剩余约 0 天）"
        );
        let paid = |tier: Tier| Entitlement::Paid {
            source: PaidSource::License(Payload {
                tier,
                email: "alice@example.com".into(),
                issued_at: "1760000000".into(),
                nonce: "n".into(),
                expires: None,
            }),
        };
        assert_eq!(
            entitlement_label_at(&paid(Tier::Personal), 0),
            "当前：付费层 · 个人版（a***@example.com）"
        );
        assert_eq!(
            entitlement_label_at(&paid(Tier::Enterprise), 0),
            "当前：付费层 · 企业版（a***@example.com）"
        );
        assert_eq!(
            entitlement_label_at(
                &Entitlement::Paid {
                    source: PaidSource::StoreAddOn
                },
                0
            ),
            "当前：付费层 · 商店内购"
        );
    }

    /// 「获取付费层」按钮显隐 (D8): **2026-10-27 收银台开业**, `PURCHASE_URL`
    /// 已回填 → 便携版必须**显示**。前身是反向锁「占位期间隐藏」(设计即约定
    /// 回填当日翻转), 本测试即那次翻转的兑现。
    #[test]
    fn purchase_button_visible_since_shop_opened() {
        assert!(
            show_purchase_button(),
            "PURCHASE_URL 已回填 (2026-10-27), 便携版应显示购买按钮"
        );
    }

    #[test]
    fn license_tab_index_matches_tab_chain() {
        // tripwire (评审 Nit 修正自称): 这条只锁「改了常量没改测试」——
        // 它证不了常量与 .tab() 链的真一致, 只逼你重排链子时回来看一眼。
        assert_eq!(LICENSE_TAB_INDEX, 2, "「许可」是第三个页签 (0 起)");
    }

    /// 「关于」页签下标 tripwire (同 license 版弱锁, 自限照抄) —— 真一致的另一半在
    /// [`about_tab_badge_sits_on_the_active_about_title`] 的几何锚里。
    #[test]
    fn about_tab_index_matches_tab_chain() {
        assert_eq!(ABOUT_TAB_INDEX, 3, "「关于」是第四个页签 (0 起)");
    }

    /// 腿 A 真一致几何锁 (评审 Required #1): active 停在「关于」时, 选中指示线锚
    /// 「关于」标题底 —— 角标圆点必须钉在**同一标题**的右缘外 2px。绑定错页签
    /// (如误用 `LICENSE_TAB_INDEX`) 圆点与指示线脱钩 → 精确红。
    /// 几何恒等式 (框架 paint): 指示线 = 标题宽两侧各伸 [`INDICATOR_PAD`=8],
    /// 圆点 = 标题右缘外 2 → `dot.x == indicator.x + indicator.w − 6`。
    /// A/B: 把绑定下标改 2 须精确红 (留痕见 plan Review 轮)。
    #[test]
    fn about_tab_badge_sits_on_the_active_about_title() {
        let mut card = settings_card(AppTheme::Dark);
        let mut app = crate::LogApp::new_empty();
        app.update_hint_override.set(Some(true));
        app.settings_tab = ABOUT_TAB_INDEX;
        card.sync(&app);
        let mut texts = TextBatch::default();
        let mut rects = RectBatch::new();
        let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 600.0)), &mut texts);
        card.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);

        let dots = round_dots(&rects);
        let indicators: Vec<Rect> = rects
            .instance_rects()
            .into_iter()
            .zip(rects.instance_radii())
            .filter(|(r, rad)| *rad == [1.0; 4] && r.size.height == 2.0)
            .map(|(r, _)| r)
            .collect();
        assert_eq!(indicators.len(), 1, "恰一条选中指示线 (active=关于)");
        assert_eq!(dots.len(), 1, "恰一个角标圆点");
        let expected_x = indicators[0].origin.x + indicators[0].size.width - 6.0;
        assert!(
            (dots[0].origin.x - expected_x).abs() < 0.5,
            "角标必须锚在指示线同页签的标题右缘: dot.x={} expected={}",
            dots[0].origin.x,
            expected_x
        );
    }

    #[test]
    fn panel_contents_fit_fixed_height() {
        let w = content_width();
        let c = Constraints::loose(Size::new(w, 10_000.0));
        let mut texts = TextBatch::default();

        let mut general = general_content();
        let mut shortcuts = shortcuts_section(w);
        let mut license = license_content(w);
        let mut about = about_content(w);
        // 许可页两条 `Text::bind` 行 (当前层/反馈) 在合成几何处是空串,
        // 量不出真实行高 —— 手动补两行 (评审 Optional: 口径与名义对齐)。
        let bind_lines = 2.0 * texts.line_height(f32::from(BODY_SIZE));

        let cases = [
            ("常规", natural_height(&mut general, c, &mut texts)),
            ("快捷键", natural_height(&mut shortcuts, c, &mut texts)),
            (
                "许可(含绑定行)",
                natural_height(&mut license, c, &mut texts) + bind_lines,
            ),
            // 关于页会随「有新版本」长出一行, 按**最坏情况**(提示存在)算
            (
                "关于(含更新提示)",
                natural_height(&mut about, c, &mut texts) + VERSION_ROW_H,
            ),
        ];
        for (name, h) in cases {
            assert!(
                h <= PANEL_CONTENT_H,
                "{name} 页自然高度 {h} > PANEL_CONTENT_H={PANEL_CONTENT_H}: \
                 会溢出固定盒、画到卡片外 —— 请调大该常量"
            );
        }
    }

    /// 快捷键行的**横向**也要卡住 —— 上一条只管高度, 而框架的 `Text` **不换行**:
    /// 文案宽过可用宽是**横向画到卡片外**, 高度一点不涨, 于是那条守卫看不见。
    ///
    /// 判据: 键列固定宽 + 间隙 + 作用文案实测宽 ≤ 卡片内容宽。
    /// 现在有余量, 但这条是防**将来有人把某行文案改长**的 (改长一点点就顶穿右侧)。
    #[test]
    fn shortcut_rows_fit_the_card_width() {
        let mut texts = TextBatch::default();
        let w = content_width();
        for (key, action) in SHORTCUT_KEYS {
            let used = SHORTCUT_KEY_W + texts.measure(action, BODY_SIZE);
            assert!(
                used <= w,
                "「{key} → {action}」宽 {used} > 卡片内容宽 {w}: \
                 框架 Text 不换行, 会横向画到卡片外"
            );
        }
    }

    /// 版本行的实测高度必须等于 `VERSION_ROW_H` —— 上一条拿它当最坏情况增量,
    /// 常量与实现脱钩就等于白算。
    #[test]
    fn version_row_height_matches_const() {
        let mut row = VersionRow::new();
        row.has_hint = true;
        let mut texts = TextBatch::default();
        let h = row
            .layout(Constraints::loose(Size::new(300.0, 100.0)), &mut texts)
            .height;
        assert_eq!(h, VERSION_ROW_H);
    }

    /// P36 (T19) 回归锁: 快捷键卡按**它自己写的判据**列单键, 且不把方向键塞进来。
    ///
    /// 判据是那张表头上的注释「只列**猜不出来**的」—— 本测试把这句话变成可执行的:
    /// `/`(Vim 习惯) 与 `f`(本应用自造的词) 猜不出来 → 必须在; `→`/`←` 是方向键
    /// → 必须不在 (完整清单在 README, 那是另一条通道)。
    ///
    /// **这条守卫本批漏写了, 是 review 抓出来的** —— 当时 todo 里已经写着「守卫:
    /// `shortcut_card_lists_single_keys_but_not_arrow_keys`」, 但仓里根本没有这条
    /// 测试: 文档宣称的守卫与真实存在的守卫**对不上**, 比没写守卫更坏 (它会让人
    /// 以为已经挡住了)。写文档里的人名/测试名, 当时就该顺手 grep 一遍。
    #[test]
    fn shortcut_card_lists_single_keys_but_not_arrow_keys() {
        let has = |key: &str| SHORTCUT_KEYS.iter().any(|(k, _)| *k == key);
        assert!(has("/"), "`/` 猜不出来 (Vim 习惯), 必须在卡上");
        assert!(has("f"), "`f` 是本应用自造的词, 必须在卡上");
        assert!(!has("→") && !has("←"), "方向键属常识, 不进卡 (README 兜底)");
    }

    /// 并集列提示 (spec Q3 弹层可见提示): 未合并零文案; 截断如实报;
    /// 未截只报列数。
    #[test]
    fn merge_union_hint_reports_truncation_honestly() {
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-hint-{}-{}.toml",
            std::process::id(),
            "u"
        ));
        let mut app = LogApp::new_empty_at(Some(cfg.clone()));
        assert_eq!(merge_union_hint(&app), "", "未合并零文案");
        // 两源 3+3 列共 6 列 → 未截
        let dir = std::env::temp_dir();
        let pa = dir.join(format!("hint-a-{}.jsonl", std::process::id()));
        let pb = dir.join(format!("hint-b-{}.jsonl", std::process::id()));
        // 每源 ≥3 行 —— 探测 <3 行必拒 (T3 已知边界, 这里踩过一次)
        std::fs::write(
            &pa,
            br#"{"ts":"2026-09-28T00:00:00Z","level":"INFO","msg":"a"}
{"ts":"2026-09-28T00:00:01Z","level":"INFO","msg":"a"}
{"ts":"2026-09-28T00:00:02Z","level":"INFO","msg":"a"}
"#,
        )
        .unwrap();
        std::fs::write(
            &pb,
            br#"{"ts":"2026-09-28T00:00:03Z","req":"r","extra":"e"}
{"ts":"2026-09-28T00:00:04Z","req":"r","extra":"e"}
{"ts":"2026-09-28T00:00:05Z","req":"r","extra":"e"}
"#,
        )
        .unwrap();
        let out = danqing_log::merge_view::build_merge(
            &[pa.clone(), pb.clone()],
            &[],
            &std::sync::atomic::AtomicBool::new(false),
        );
        app.apply_merge_outcome(out);
        // ts 跨源去重: ts/level/msg + req/extra = 5 列
        assert_eq!(merge_union_hint(&app), "并集列 5 列", "未截只报列数");
        // 灌宽 schema → 截断如实报 (上限 24)
        {
            use danqing_log::jsonl::{Column, Schema};
            let m = app.merge.as_mut().unwrap();
            let wide: Vec<Column> = (0..30)
                .map(|i| Column {
                    name: format!("c{i:02}"),
                    width_chars: 8,
                })
                .collect();
            m.sources[0].schema = Some(std::sync::Arc::new(Schema { columns: wide }));
        }
        let h = merge_union_hint(&app);
        // 并集 = 宽源 30 列 + 源 b 的 ts/req/extra = 33; 截断 24 但总数如实报
        assert!(
            h.contains("超上限截断至 24") && h.starts_with("并集列 33 列"),
            "截断如实报总数与上限: {h}"
        );
        std::fs::remove_file(&pa).ok();
        std::fs::remove_file(&pb).ok();
        std::fs::remove_file(&cfg).ok();
    }

    /// 回归锁 (2026-09-14): 合并行 `("Ctrl+B · Ctrl+G", "切换书签 / 下一书签")` 拆成两行时,
    /// Ctrl+G 的作用被抄成「切换书签」—— 那是 Ctrl+B (`toggle_bookmark`) 的动词;
    /// Ctrl+G 实为 `goto_next_bookmark` 跳下一书签 (main.rs 键分发与 README 完整清单均为此义)。
    /// 卡上这两行的动词不可互换; 断言钉语义关键词而不是整串, 给措辞微调留余地。
    #[test]
    fn shortcut_card_bookmark_rows_match_dispatch() {
        let action_of = |key: &str| {
            SHORTCUT_KEYS
                .iter()
                .find(|(k, _)| *k == key)
                .unwrap_or_else(|| panic!("快捷键卡缺 {key} 行"))
                .1
        };
        assert!(
            action_of("Ctrl+B").contains("添加"),
            "Ctrl+B = 切换书签 (添加/去掉)"
        );
        assert!(
            action_of("Ctrl+G").contains("下一"),
            "Ctrl+G = 跳下一书签, 不是切换"
        );
    }

    /// SPEC-v1x-export T5 一致性锁: `Ctrl+E` 落表且动词是「导出」(清单两处抄
    /// 同一份会漂 —— 1041 行教训的同款锁)。
    #[test]
    fn shortcut_card_export_row_matches_dispatch() {
        let row = SHORTCUT_KEYS.iter().find(|(k, _)| *k == "Ctrl+E");
        let Some((_, action)) = row else {
            panic!("快捷键卡缺 Ctrl+E 行");
        };
        assert!(
            action.contains("导出"),
            "Ctrl+E = 导出 (与 main 键分发同源)"
        );
    }

    /// 切主题后**设置卡里的页签栏文字色也要跟着变**。
    ///
    /// 页签栏是 `Tabs`, 它原本**只有 `bind(active_index)`, 没有任何主题绑定** ——
    /// 构造时烘死的 4 个色不随切换而变: 浅色启动切暗色, 未选中页签名会用浅色主题的
    /// 深灰压在暗色卡面上, 读不了。
    ///
    /// 断言用「**旧主题的色必须一个不剩**」而不是「新主题的色存在」:
    /// 卡里另有别的 `Text` 绑着同一支 token (版本行 / 快捷键说明), 它们本来就对,
    /// 拿「存在」判会**永真**。本会话已经吃过一次「断言根本不会失败」的亏。
    #[test]
    fn settings_card_tabs_follow_theme_switch() {
        use danqing::theme::DarkTheme;

        let mut card = settings_card(AppTheme::Dark); // 构造用暗色
        let mut light_app = crate::LogApp::new_empty();
        light_app.theme = AppTheme::Light; // 每帧状态是浅色
        card.sync(&light_app);

        let mut texts = TextBatch::default();
        let mut rects = RectBatch::new();
        let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 600.0)), &mut texts);
        card.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);

        let stale = DarkTheme.text_secondary();
        let stale = [
            srgb_to_linear(stale.r),
            srgb_to_linear(stale.g),
            srgb_to_linear(stale.b),
        ];
        let left = texts
            .instance_colors()
            .iter()
            .filter(|c| {
                (c.r - stale[0]).abs() < 1e-3
                    && (c.g - stale[1]).abs() < 1e-3
                    && (c.b - stale[2]).abs() < 1e-3
            })
            .count();
        assert_eq!(
            left, 0,
            "切到浅色后卡里不该还剩暗色主题的 text_secondary —— 有 {left} 处即页签栏没挂 bind_theme"
        );
    }

    /// SPEC-ui-theme-segmented 锁 1: 主题分段两段均可点/键盘切换, 恰产
    /// `Msg::SelectTheme(0/1)`; 点当前已选段零消息 (沿既有 Msg 通路, 零新能力)。
    #[test]
    fn theme_selector_emits_select_theme_for_both_segments() {
        // 隔离真实用户配置: 本测试假定浅色启动 (index 0), 不能受本机 config.toml 影响。
        let cfg =
            std::env::temp_dir().join(format!("danqing-log-theme-sel-{}.toml", std::process::id()));
        let app = crate::LogApp::new_empty_at(Some(cfg)); // Light (index 0)
        let mut sc = theme_selector();
        sc.sync(&app);
        let mut texts = TextBatch::new();
        let size = sc.layout(Constraints::loose(Size::new(400.0, 60.0)), &mut texts);
        assert!(size.width > 0.0 && size.height > 0.0, "分段须有真实几何");
        let area = Rect::from_xywh(0.0, 0.0, size.width, size.height);
        let seg_center =
            |i: usize| Point::new(size.width * (i as f32 + 0.5) / 2.0, size.height / 2.0);
        let click = |sc: &mut SegmentedControl, i: usize, msgs: &mut MsgQueue| {
            sc.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: seg_center(i),
                },
                area,
                msgs,
            );
        };
        let select_theme_msgs = |msgs: &MsgQueue| -> Vec<usize> {
            msgs.iter()
                .filter_map(|m| match m.downcast_ref::<Msg>() {
                    Some(Msg::SelectTheme(i)) => Some(*i),
                    _ => None,
                })
                .collect()
        };

        // 点当前已选段 (浅色 = 0): 零消息
        let mut msgs = MsgQueue::new();
        click(&mut sc, 0, &mut msgs);
        assert!(msgs.is_empty(), "点已选段不得产消息");
        // 点「深色」(1): 恰一条 SelectTheme(1)
        let mut msgs = MsgQueue::new();
        click(&mut sc, 1, &mut msgs);
        assert_eq!(
            select_theme_msgs(&msgs),
            vec![1],
            "点「深色」须产 SelectTheme(1)"
        );
        // 点「浅色」(0): 恰一条 SelectTheme(0)
        let mut msgs = MsgQueue::new();
        click(&mut sc, 0, &mut msgs);
        assert_eq!(
            select_theme_msgs(&msgs),
            vec![0],
            "点「浅色」须产 SelectTheme(0)"
        );
        // 键盘 →/← 同款消息 (分段持焦后的导航路径)
        let key = |k: Key| Event::Key {
            key: k,
            pressed: true,
            shift: false,
            ctrl: false,
            alt: false,
        };
        let mut msgs = MsgQueue::new();
        sc.event(&key(Key::Named(NamedKey::ArrowRight)), area, &mut msgs);
        assert_eq!(select_theme_msgs(&msgs), vec![1], "→ 须切到「深色」");
        let mut msgs = MsgQueue::new();
        sc.event(&key(Key::Named(NamedKey::ArrowLeft)), area, &mut msgs);
        assert_eq!(select_theme_msgs(&msgs), vec![0], "← 须切回「浅色」");
    }

    /// SPEC-ui-theme-segmented 锁 2: 选中段位置与配色每帧随 `LogApp.theme`
    /// 流动 (`bind` + `bind_theme` 两件都挂)。构造态浅色 → sync 暗色: 选中
    /// 填充落第二段且为暗色 accent、浅色 accent 零残留; 再切回浅色同理。
    /// A/B: 漏 `bind` 选中错段 / 漏 `bind_theme` 旧色残留 → 精确红。
    #[test]
    fn theme_selector_active_and_colors_follow_app_theme() {
        use danqing::theme::{DarkTheme, LightTheme};
        let mut app = crate::LogApp::new_empty();
        app.theme = AppTheme::Dark;
        let mut sc = theme_selector(); // 构造态浅色
        sc.sync(&app);
        let mut texts = TextBatch::new();
        let size = sc.layout(Constraints::loose(Size::new(400.0, 60.0)), &mut texts);
        let area = Rect::from_xywh(0.0, 0.0, size.width, size.height);

        let find_fill = |rects: &RectBatch, c: Color| -> Option<Rect> {
            let want = [
                srgb_to_linear(c.r),
                srgb_to_linear(c.g),
                srgb_to_linear(c.b),
            ];
            rects
                .instance_rects()
                .into_iter()
                .zip(rects.instance_colors())
                .find(|(_, k)| {
                    (k[0] - want[0]).abs() < 1e-3
                        && (k[1] - want[1]).abs() < 1e-3
                        && (k[2] - want[2]).abs() < 1e-3
                })
                .map(|(r, _)| r)
        };

        // 暗色: 选中填充 = 暗色 accent 且落第二段 (x 中心 > 半宽)
        let mut rects = RectBatch::new();
        sc.paint(area, &mut rects, &mut texts);
        let dark_sel = find_fill(&rects, DarkTheme.accent()).expect("暗色下须画暗色 accent 选中段");
        assert!(
            dark_sel.origin.x + dark_sel.size.width / 2.0 > size.width / 2.0,
            "暗色应选中第二段「深色」: {dark_sel:?} total_w={}",
            size.width
        );
        assert!(
            find_fill(&rects, LightTheme.accent()).is_none(),
            "暗色下不得残留浅色 accent (bind_theme 没接通)"
        );

        // 切回浅色: 选中填充 = 浅色 accent 且落第一段, 暗色 accent 零残留
        app.theme = AppTheme::Light;
        sc.sync(&app);
        let mut rects = RectBatch::new();
        sc.paint(area, &mut rects, &mut texts);
        let light_sel =
            find_fill(&rects, LightTheme.accent()).expect("浅色下须画浅色 accent 选中段");
        assert!(
            light_sel.origin.x + light_sel.size.width / 2.0 < size.width / 2.0,
            "浅色应选中第一段「浅色」: {light_sel:?} total_w={}",
            size.width
        );
        assert!(
            find_fill(&rects, DarkTheme.accent()).is_none(),
            "切回浅色后不得残留暗色 accent"
        );
    }

    /// SPEC-ui-theme-segmented 锁 3: 主题行自然宽不得超出内容宽 (控件无
    /// `.width()`, 取自然宽的下界守卫); 常规页自然高仍 ≤ `PANEL_CONTENT_H`。
    /// A/B: 控件撑宽超限 / 行高溢出 → 红。
    #[test]
    fn theme_selector_fits_general_content_row() {
        let w = content_width();
        let mut texts = TextBatch::default();
        let mut row = theme_row();
        let natural = row.layout(
            Constraints::loose(Size::new(10_000.0, 10_000.0)),
            &mut texts,
        );
        assert!(
            natural.width <= w,
            "主题行自然宽 {} 超出 content_width {w}",
            natural.width
        );
        let mut general = general_content();
        let h = natural_height(
            &mut general,
            Constraints::loose(Size::new(w, 10_000.0)),
            &mut texts,
        );
        assert!(
            h <= PANEL_CONTENT_H,
            "常规页自然高 {h} 超出 PANEL_CONTENT_H {PANEL_CONTENT_H}"
        );
    }

    /// SPEC-ui-theme-segmented 验收补锁: 主题分段高钉死 30、选中填充高 26 ——
    /// 验收定稿尺寸 (36 太大 / 24 太紧 → 对照参考图定 30, 选中填充 26 与侧栏开关
    /// 轨道 20 比例协调)。框架 `Switch::TRACK_HEIGHT` 是私有常量, 本锁无法直接
    /// 断言与它的关系, 故只钉产品侧 literal 尺寸; 若框架开关轨道改高, 需人工复核
    /// 此常量是否仍协调。
    /// A/B: 去掉 `.height(THEME_SEGMENT_HEIGHT)` → 默认 36 精确红。
    #[test]
    fn theme_selector_height_is_pinned_to_30() {
        use danqing::theme::LightTheme;
        // 隔离真实用户配置: 本测试检查浅色构造态, 不能受本机 config.toml 影响。
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-theme-height-{}.toml",
            std::process::id()
        ));
        let app = crate::LogApp::new_empty_at(Some(cfg));
        let mut sc = theme_selector();
        sc.sync(&app);
        let mut texts = TextBatch::new();
        let size = sc.layout(Constraints::loose(Size::new(400.0, 60.0)), &mut texts);
        assert_eq!(
            size.height, THEME_SEGMENT_HEIGHT,
            "主题分段高须钉在验收定稿 30 (36 太大 / 24 太紧)"
        );

        // 选中填充: 内缩 2px × 2 后高 26 —— 15px 字号上下有呼吸空间。
        let mut rects = RectBatch::new();
        sc.paint(
            Rect::from_xywh(0.0, 0.0, size.width, size.height),
            &mut rects,
            &mut texts,
        );
        let accent = LightTheme.accent();
        let want = [
            srgb_to_linear(accent.r),
            srgb_to_linear(accent.g),
            srgb_to_linear(accent.b),
        ];
        let fill = rects
            .instance_rects()
            .into_iter()
            .zip(rects.instance_colors())
            .find(|(_, k)| {
                (k[0] - want[0]).abs() < 1e-3
                    && (k[1] - want[1]).abs() < 1e-3
                    && (k[2] - want[2]).abs() < 1e-3
            })
            .map(|(r, _)| r)
            .expect("浅色下须画 accent 选中填充");
        assert_eq!(
            fill.size.height, 26.0,
            "选中填充高须为 26 (分段高 30 内缩 2px×2)"
        );
    }

    /// SPEC-ui-theme-segmented 锁 4: 换控件不动配置格式 —— 既有
    /// `Msg::SelectTheme(1/0)` 落盘仍写 `mode = "dark"/"light"`。
    #[test]
    fn select_theme_msg_still_persists_config_mode_format() {
        use danqing::App as _;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-theme-persist-{}.toml",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&cfg);
        let mut app = LogApp::new_empty_at(Some(cfg.clone()));
        app.update(Msg::SelectTheme(1));
        let text = std::fs::read_to_string(&cfg).expect("SelectTheme(1) 须落盘 config.toml");
        assert!(
            text.contains("mode = \"dark\""),
            "select 深色后 config 值格式须仍为 mode = \"dark\": {text}"
        );
        app.update(Msg::SelectTheme(0));
        let text = std::fs::read_to_string(&cfg).expect("SelectTheme(0) 须落盘 config.toml");
        assert!(
            text.contains("mode = \"light\""),
            "select 浅色后 config 值格式须仍为 mode = \"light\": {text}"
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// 腿 A 接线锁: 「关于」页签角标随更新提示两态显隐 (SPEC-update-hint-ui)。
    ///
    /// 真画整卡 —— 绑定调用点在锁内 (helper 层锁不住「写死 false」)。
    /// 两态对拍取**恰一之差**: 卡里可能有其他 radius-3 圆角面 (控件), 差值免疫同形干扰。
    /// A/B: 把 `bind_tab_badge(ABOUT_TAB_INDEX, …)` 谓词写死 false 或删掉该行 → 精确红。
    /// 绑错页签的防护 = [`ABOUT_TAB_INDEX`] 常量单点纪律 (LICENSE_TAB_INDEX 同款);
    /// 角标几何本身由框架锁 `tab_badge_dot_sits_at_the_title_corner` 承担。
    #[test]
    fn about_tab_badge_follows_update_hint() {
        fn badge_like_dots(has_hint: bool) -> Vec<Rect> {
            let mut card = settings_card(AppTheme::Dark);
            let app = crate::LogApp::new_empty();
            app.update_hint_override.set(Some(has_hint));
            card.sync(&app);
            let mut texts = TextBatch::default();
            let mut rects = RectBatch::new();
            let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 600.0)), &mut texts);
            card.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
            round_dots(&rects)
        }
        let on = badge_like_dots(true);
        let off = badge_like_dots(false);
        assert_eq!(
            on.len(),
            off.len() + 1,
            "有提示恰添一个角标圆点 (on={} off={})",
            on.len(),
            off.len()
        );
    }

    /// 腿 B 布局锁: 版本行 = 行内 [status, gap, 按钮] 整体居中 + link 形制常显下划线;
    /// 无 hint 零高度 (零痕迹)。构造注入 has_hint (sync 后覆写字段 —— 全局 hint()
    /// 测试里恒 None, 注入两态不碰 publish)。
    #[test]
    fn version_row_is_centered_with_link_action() {
        let app = crate::LogApp::new_empty();

        // 无 hint: 零高度。
        let mut row = VersionRow::new();
        row.sync(&app);
        let mut texts = TextBatch::default();
        let size = row.layout(Constraints::loose(Size::new(400.0, 60.0)), &mut texts);
        assert_eq!(size.height, 0.0, "无 hint 零高度");

        // 有 hint (注入): 居中 + 行内顺序 + Link 下划线形制。
        let mut row = VersionRow::new();
        row.sync(&app);
        row.has_hint = true;
        row.hint_status = "有新版本 v1.0.2".to_string();
        let mut texts = TextBatch::default();
        let size = row.layout(Constraints::loose(Size::new(400.0, 60.0)), &mut texts);
        assert_eq!(size.height, VERSION_ROW_H);
        let link = row.link_area.get();
        let status_w = texts.measure(&row.hint_status, BODY_SIZE);
        let left = row.status_x.get();
        let right = 400.0 - (link.origin.x + link.size.width);
        assert!(
            (left - right).abs() < 0.5,
            "行内布局应整体居中: left={left} right={right}"
        );
        assert!(
            (link.origin.x - (left + status_w + VERSION_ROW_GAP)).abs() < 0.5,
            "行内顺序: 按钮紧跟 status + gap"
        );
        let mut rects = RectBatch::new();
        row.paint(
            Rect::new(Point::new(10.0, 10.0), size),
            &mut rects,
            &mut texts,
        );
        let underlines = rects
            .instance_rects()
            .iter()
            .zip(rects.instance_radii())
            .filter(|(r, rad)| *rad == [0.0; 4] && r.size.height == 1.0)
            .count();
        assert_eq!(underlines, 1, "动作按钮应有 Link 同款常显下划线");
    }

    /// 腿 B 消息锁: 点击动作按钮产出 `Msg::PerformUpdateAction` (运输按轨收敛在
    /// `app_update::perform_action`; 双臂目标锁在 app_update 的
    /// `action_target_dual_arm_never_splices_remote_tag` —— 评审 Required #2 分工:
    /// UI 层锁「发对消息」, 模型层锁「臂对目标」)。
    #[test]
    fn version_row_action_button_emits_perform_update_action() {
        let app = crate::LogApp::new_empty();
        let mut row = VersionRow::new();
        row.sync(&app);
        row.has_hint = true;
        row.hint_status = "有新版本".to_string();
        let mut texts = TextBatch::default();
        let size = row.layout(Constraints::loose(Size::new(400.0, 60.0)), &mut texts);
        let link = row.link_abs(Rect::new(Point::ZERO, size));
        let mut msgs: MsgQueue = Vec::new();
        let p = Point::new(
            link.origin.x + link.size.width / 2.0,
            link.origin.y + link.size.height / 2.0,
        );
        for pressed in [true, false] {
            let _ = row.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed,
                    position: p,
                },
                Rect::new(Point::ZERO, size),
                &mut msgs,
            );
        }
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::PerformUpdateAction))),
            "点击应发 PerformUpdateAction"
        );
    }

    /// Link 泛化回归锁: 旧调用点 (`Link::new(text, url)`, 「问题反馈」) 点击仍发
    /// `Msg::OpenUrl` —— 消息面泛化不许改它的行为 (SPEC-update-hint-ui §5)。
    #[test]
    fn link_open_url_behavior_is_preserved() {
        let mut link = Link::new("问题反馈", "https://example.invalid/x");
        let mut texts = TextBatch::default();
        let size = link.layout(Constraints::loose(Size::new(300.0, 32.0)), &mut texts);
        let mut msgs: MsgQueue = Vec::new();
        let p = Point::new(size.width / 2.0, size.height / 2.0);
        let mut last = EventResult::Ignored;
        for pressed in [true, false] {
            last = link.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed,
                    position: p,
                },
                Rect::new(Point::ZERO, size),
                &mut msgs,
            );
        }
        assert!(matches!(last, EventResult::Consumed));
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::OpenUrl(u)) if u == "https://example.invalid/x"
            )),
            "旧调用点点击仍发 OpenUrl"
        );
    }

    /// 设置卡底色必须**每帧**从应用状态重取 —— 与标题栏同款的坑。
    ///
    /// `view()` 只在启动时求值一次, 所以 `settings_card(theme)` 里
    /// `UiBox::new(t.background())` 烘进去的是**启动那一刻**的底色: 浅色启动、
    /// 切到暗色 → 暗色 scrim 上浮着一张浅色卡。
    /// **构造用一个主题、sync 用另一个**才测得到绑定本身 (两边同主题的话,
    /// 就算没绑定也照样绿)。
    #[test]
    fn settings_card_background_follows_theme_switch() {
        use danqing::theme::LightTheme;

        let mut card = settings_card(AppTheme::Dark); // 构造用暗色
        let mut light_app = crate::LogApp::new_empty();
        light_app.theme = AppTheme::Light; // 每帧状态是浅色
        card.sync(&light_app);

        let mut texts = TextBatch::default();
        let mut rects = RectBatch::new();
        let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 600.0)), &mut texts);
        card.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);

        let b = LightTheme.background();
        let want = [
            srgb_to_linear(b.r),
            srgb_to_linear(b.g),
            srgb_to_linear(b.b),
            b.a,
        ];
        assert!(
            rects
                .instance_colors()
                .iter()
                .any(|c| c.iter().zip(want.iter()).all(|(x, y)| (x - y).abs() < 1e-3)),
            "切到浅色后卡面底色应变成浅色主题的 background()"
        );
    }

    /// 设置卡**不描边** —— 用户 2026-09-13 的裁定。
    ///
    /// 与底层的区分交给 scrim 就够 (卡外被压暗、卡内是不透明的 `background()`),
    /// 再描一圈边是重复的一道。守的是「别为了定义感又把边加回来」:
    /// `UiBox` 的 `border_width` 默认就是 `1.0`, 加回来只要一行 `.border_color(...)`。
    #[test]
    fn settings_card_paints_no_border() {
        let theme = AppTheme::Dark;
        let mut card = settings_card(theme);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::default();
        let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 600.0)), &mut texts);
        card.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);

        // 实例里存的是 **linear** 值, 比较前同样解码 —— 否则比的是两个色彩空间
        // (这正是修好双重 gamma 之前那批断言的形态)。
        let b = theme.theme().border();
        let want = [
            srgb_to_linear(b.r),
            srgb_to_linear(b.g),
            srgb_to_linear(b.b),
            b.a,
        ];
        let painted_border = rects.instance_colors().iter().any(|c| {
            c.iter()
                .zip(want.iter())
                .all(|(x, y)| (x - y).abs() < 0.001)
        });
        assert!(
            !painted_border,
            "设置卡不应画边框 —— 区分交给 scrim (见 settings_card 的注释)"
        );
    }

    /// 评审 Optional (五轴⑤): 列管理弹层行序 = 列配置显示序 (与表格同序);
    /// 空配置回退 schema 首见序; 无 schema 空表。
    #[test]
    fn col_menu_rows_follow_column_config_order() {
        let schema = Some(danqing_log::jsonl::Schema {
            columns: vec![
                danqing_log::jsonl::Column {
                    name: "a".into(),
                    width_chars: 4,
                },
                danqing_log::jsonl::Column {
                    name: "b".into(),
                    width_chars: 4,
                },
                danqing_log::jsonl::Column {
                    name: "c".into(),
                    width_chars: 4,
                },
            ],
        });
        let mut cfg = danqing_log::columns::ColumnConfig::from_schema(&[
            "a".to_string(),
            "b".to_string(),
            "c".to_string(),
        ]);
        assert!(cfg.move_column(2, 0)); // c a b
        assert!(cfg.set_hidden("a", true));
        assert_eq!(
            col_menu_row_names(schema.as_ref(), &cfg),
            vec!["c", "a", "b"]
        );
        // 空配置回退 schema 首见序
        assert_eq!(
            col_menu_row_names(
                schema.as_ref(),
                &danqing_log::columns::ColumnConfig::default()
            ),
            vec!["a", "b", "c"]
        );
        // 无 schema = 空表 (弹层本就不该开)
        assert!(col_menu_row_names(None, &cfg).is_empty());
    }

    /// T0 判罪锁 (SPEC-v1x-field-picker-ui D2): 「显示列」行集**每帧取态** ——
    /// 建树后 schema 就位/换文件行跟随, 点击载荷 = 新 schema 的列名。
    /// 修复前: 行集是 view() 建树快照 (schema=None) → 弹层永远只剩「恢复默认」。
    #[test]
    fn col_menu_rows_follow_schema_across_sync() {
        use danqing::event::MouseButton;
        use danqing::widget::Widget;
        use danqing::{Constraints, Event, Point, Rect, Size, TextBatch};
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-rows-{}.toml",
            std::process::id()
        ));
        let mut list = col_menu_rows();
        let mut texts = TextBatch::new();
        let c = Constraints::loose(Size::new(300.0, 10_000.0));
        // 建树时无 schema (启动快照场景) = 零行
        let mut app = LogApp::new_empty_at(Some(cfg.clone()));
        list.sync(&app);
        assert_eq!(
            list.layout(c, &mut texts).height,
            0.0,
            "启动无 schema = 零行"
        );
        // schema 就位 → 行出现
        app.schema = Some(std::sync::Arc::new(danqing_log::jsonl::Schema {
            columns: vec![
                danqing_log::jsonl::Column {
                    name: "a".into(),
                    width_chars: 4,
                },
                danqing_log::jsonl::Column {
                    name: "b".into(),
                    width_chars: 4,
                },
            ],
        }));
        list.sync(&app);
        assert_eq!(
            list.layout(c, &mut texts).height,
            2.0 * crate::pick_list::ROW_H,
            "行跟随 schema 就位"
        );
        // 换文件 → 行换 + 点击载荷 = 新列名
        app.schema = Some(std::sync::Arc::new(danqing_log::jsonl::Schema {
            columns: vec![danqing_log::jsonl::Column {
                name: "fresh".into(),
                width_chars: 4,
            }],
        }));
        list.sync(&app);
        let area = Rect::from_xywh(0.0, 0.0, 300.0, 200.0);
        let mut msgs = danqing::widget::MsgQueue::new();
        let p = Point::new(20.0, 4.0);
        list.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        list.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::ToggleColumn(n)) if n == "fresh"
            )),
            "点击载荷 = 新 schema 列名 (非启动快照)"
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// 评审 R3/R7/R8: 提交值**随信** (`PickerSubmit(String)`, 不设镜像 ——
    /// 镜像有 set_text/clear 不回 on_change 的脱钩窗); Enter 与「过滤」钮同路
    /// (收口在持有者内, 兄弟钮读不到缓冲的唯一解)。
    #[test]
    fn picker_input_enter_and_button_carry_value() {
        use danqing::event::MouseButton;
        use danqing::widget::Widget;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-pin-{}.toml",
            std::process::id()
        ));
        let mut input = picker_input();
        let app = LogApp::new_empty_at(Some(cfg.clone()));
        input.sync(&app);
        input.ti.set_text("ERROR");
        let area = Rect::from_xywh(0.0, 0.0, 300.0, 32.0);
        let mut texts = TextBatch::new();
        let size = input.layout(Constraints::loose(Size::new(300.0, 32.0)), &mut texts);
        // Enter (值框持焦路径) → 值随信
        let mut msgs = MsgQueue::new();
        input.event(
            &Event::Key {
                key: Key::Named(NamedKey::Enter),
                pressed: true,
                shift: false,
                ctrl: false,
                alt: false,
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::PickerSubmit(v)) if v == "ERROR"
            )),
            "Enter 提交带出框内值 (无镜像)"
        );
        // 「过滤」钮 (paint 写 rect, hit 同源) → 同路
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        input.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
        input.ti.set_text("ER2");
        let r = input.submit_rect.get();
        let mut msgs = MsgQueue::new();
        for pressed in [true, false] {
            input.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed,
                    position: Point::new(r.origin.x + r.size.width / 2.0, 16.0),
                },
                area,
                &mut msgs,
            );
        }
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::PickerSubmit(v)) if v == "ER2"
            )),
            "「过滤」钮与 Enter 同路"
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// T2 真 paint 锁 (非零平移原点 —— v1.0.2 平移不变教训): 查询卡产出字形,
    /// 字段行行数跟随 schema (高亮跟随在 pick_list 通用锁)。
    #[test]
    fn picker_card_paints_glyphs_and_field_rows_follow() {
        use danqing::widget::Widget;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-picker-{}.toml",
            std::process::id()
        ));
        let mut app = LogApp::new_empty_at(Some(cfg.clone()));
        app.picker_open = true;
        app.picker_field = Some("b".to_string());
        app.schema = Some(std::sync::Arc::new(danqing_log::jsonl::Schema {
            columns: vec![
                danqing_log::jsonl::Column {
                    name: "a".into(),
                    width_chars: 4,
                },
                danqing_log::jsonl::Column {
                    name: "b".into(),
                    width_chars: 4,
                },
            ],
        }));
        // 真 paint: 卡体字形产出 (非零平移原点)
        let mut card = picker_card(Color::rgb(0.1, 0.1, 0.1));
        card.sync(&app);
        let mut texts = TextBatch::new();
        let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 900.0)), &mut texts);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        card.paint(
            Rect::new(Point::new(137.0, 89.0), size),
            &mut rects,
            &mut texts,
        );
        assert!(
            texts.glyph_clips().count() > 0,
            "查询卡须产出字形 (标题/行/钮)"
        );
        // 字段行行数跟随 schema (T0 判罪面在 pick_list 通用锁, 此处锁 builder 接线)
        let mut rows = picker_field_rows();
        rows.sync(&app);
        assert_eq!(
            rows.layout(Constraints::loose(Size::new(200.0, 900.0)), &mut texts)
                .height,
            2.0 * crate::pick_list::ROW_H
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// 会话命名框与 picker 同构锁 (R3 持有者收口, SubmitInput 泛化零回退面):
    /// Enter 与「保存当前」同路, 值随信 `SaveSession`。
    #[test]
    fn session_name_input_enter_and_button_carry_value() {
        use danqing::event::MouseButton;
        use danqing::widget::Widget;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-sni-{}.toml",
            std::process::id()
        ));
        let mut input = session_name_input();
        let app = LogApp::new_empty_at(Some(cfg.clone()));
        input.sync(&app);
        input.ti.set_text("排障A");
        let area = Rect::from_xywh(0.0, 0.0, 320.0, 32.0);
        let mut texts = TextBatch::new();
        let size = input.layout(Constraints::loose(Size::new(320.0, 32.0)), &mut texts);
        let mut msgs = MsgQueue::new();
        input.event(
            &Event::Key {
                key: Key::Named(NamedKey::Enter),
                pressed: true,
                shift: false,
                ctrl: false,
                alt: false,
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::SaveSession(v)) if v == "排障A"
            )),
            "Enter 提交带出框内值"
        );
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        input.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
        input.ti.set_text("排障B");
        let r = input.submit_rect.get();
        let mut msgs = MsgQueue::new();
        for pressed in [true, false] {
            input.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed,
                    position: Point::new(r.origin.x + r.size.width / 2.0, 16.0),
                },
                area,
                &mut msgs,
            );
        }
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::SaveSession(v)) if v == "排障B"
            )),
            "「保存当前」与 Enter 同路"
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// 真 paint 锁 (非零平移原点): 会话卡字形产出 + 行数跟随本路径会话
    /// (第三消费面接线锁; RowList 判罪面在通用锁)。
    #[test]
    fn sessions_card_paints_names_and_rows_follow() {
        use danqing::widget::Widget;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-sess-{}.toml",
            std::process::id()
        ));
        let mut app = LogApp::new_empty_at(Some(cfg.clone()));
        app.session_menu_open = true;
        app.sessions = vec![danqing_log::columns::SessionEntry {
            path: "p".into(),
            name: "排障A".into(),
            filter: String::new(),
            search: String::new(),
            config: danqing_log::columns::ColumnConfig::default(),
            expands: Vec::new(),
            merge: None,
            updated: 1,
        }];
        app.session_selected = Some("排障A".into());
        let mut card = sessions_card(Color::rgb(0.1, 0.1, 0.1));
        card.sync(&app);
        let mut texts = TextBatch::new();
        let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 900.0)), &mut texts);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        card.paint(
            Rect::new(Point::new(137.0, 89.0), size),
            &mut rects,
            &mut texts,
        );
        assert!(
            texts.glyph_clips().count() > 0,
            "会话卡须产出字形 (标题/行/钮)"
        );
        let mut rows = session_rows();
        rows.sync(&app);
        assert_eq!(
            rows.layout(Constraints::loose(Size::new(200.0, 900.0)), &mut texts)
                .height,
            1.0 * crate::pick_list::ROW_H,
            "行数跟随本路径会话"
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// 空态接线锁 (SPEC-ui-empty-state N3/N5): `SwapWhen` 谓词与行集互补 ——
    /// 零会话显空态侧 / 有会话显行集侧 / 未加源显空态侧 (合并「有源」侧的谓词
    /// 是 `merge_source_rows` 空集判据的逐字镜像, 由 is_some_and 单行承担)。
    /// 外加空态真画一遍 (直方图消失教训: 没画过的组件测试看不见)。
    /// A/B: 摘/翻任一谓词即红。
    #[test]
    fn popover_empty_states_show_on_empty_lists() {
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-empty-{}.toml",
            std::process::id()
        ));
        let mut app = LogApp::new_empty_at(Some(cfg.clone()));

        let mut swap = SwapWhen::new(
            |a: &LogApp| !a.sessions.is_empty(),
            session_rows(),
            empty_sessions_state(),
            EMPTY_SLOT_H,
        );
        swap.sync(&app);
        assert!(!swap.show_a, "零会话应显空态侧");
        app.sessions.push(danqing_log::columns::SessionEntry {
            path: "p".into(),
            name: "x".into(),
            filter: String::new(),
            search: String::new(),
            config: danqing_log::columns::ColumnConfig::default(),
            expands: Vec::new(),
            merge: None,
            updated: 1,
        });
        swap.sync(&app);
        assert!(swap.show_a, "有会话应显行集侧");

        let mut mswap = SwapWhen::new(
            |a: &LogApp| a.merge.as_ref().is_some_and(|m| !m.sources.is_empty()),
            merge_source_rows(),
            empty_merge_sources_state(),
            EMPTY_SLOT_H,
        );
        mswap.sync(&app);
        assert!(!mswap.show_a, "未加源应显空态侧");

        // 空态真画一遍 (标题/说明字形须产出)
        let mut es = empty_sessions_state();
        es.sync(&app);
        let mut texts = TextBatch::new();
        let size = es.layout(Constraints::loose(Size::new(400.0, 400.0)), &mut texts);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        es.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
        assert!(
            texts.glyph_clips().count() >= 8,
            "「暂无会话」+ 说明须真画出字形"
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// 空态槽位回归锁 (2026-12-15 实机缺陷, N3/N5): `EmptyState::layout` 是
    /// **填充语义** (返回约束上限, 内容 paint 期居中) —— 空态侧不给定高槽位,
    /// 卡会被撑成约束高, 名字框/删除钮/加源行/时间参数等兄弟件全被推出卡外
    /// (实机截图: 两张卡只剩空态孤悬中央)。A/B: 摘槽位钳制即红。
    #[test]
    fn empty_state_slot_does_not_inflate_card() {
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-slot-{}.toml",
            std::process::id()
        ));
        let app = LogApp::new_empty_at(Some(cfg.clone()));
        let mut texts = TextBatch::new();

        // 零会话 → 会话卡走空态侧: 卡高须仍按内容走 (含名字框/删除钮), 不撑满
        let mut card = sessions_card(Color::rgb(0.1, 0.1, 0.1));
        card.sync(&app);
        let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 900.0)), &mut texts);
        assert!(
            size.height <= 450.0,
            "零会话卡高 {} = 空态把列撑满, 兄弟件被推出卡外 (空态侧须定高槽位)",
            size.height
        );

        // 未加源 → 合并卡走空态侧: 同判据 (约束上限 900 不许拿满)
        let mut mcard = merge_menu_card(Color::rgb(0.1, 0.1, 0.1));
        mcard.sync(&app);
        let msize = mcard.layout(Constraints::loose(Size::new(CARD_WIDTH, 900.0)), &mut texts);
        assert!(
            msize.height <= 750.0,
            "未加源合并卡高 {} = 空态把列撑满 (含时间参数/动作行在内应 ~550)",
            msize.height
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// 评审 M3: 上限与可视封顶取齐 (12 = 12) —— 满员时全部可达 (无「还有 N」
    /// 尾行死角); 展示序 = updated **降序**, 新存的永远在第一行 (点行锁)。
    #[test]
    fn session_rows_show_all_up_to_cap_newest_first() {
        use danqing::widget::Widget;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-srows-{}.toml",
            std::process::id()
        ));
        let mut app = LogApp::new_empty_at(Some(cfg.clone()));
        for i in 0..danqing_log::columns::MAX_SESSIONS_PER_PATH {
            app.sessions.push(danqing_log::columns::SessionEntry {
                path: "p".into(),
                name: format!("s{i:02}"),
                filter: String::new(),
                search: String::new(),
                config: danqing_log::columns::ColumnConfig::default(),
                expands: Vec::new(),
                merge: None,
                updated: i as u64,
            });
        }
        let mut rows = session_rows();
        rows.sync(&app);
        let mut texts = TextBatch::new();
        let h = rows
            .layout(Constraints::loose(Size::new(300.0, 900.0)), &mut texts)
            .height;
        assert_eq!(
            h,
            danqing_log::columns::MAX_SESSIONS_PER_PATH as f32 * crate::pick_list::ROW_H,
            "上限即可视: 满员 12 条全画, 无尾行死角"
        );
        // 降序: updated 最大 (最后存) 的在第一行 —— 点第一行 = 应用它
        let area = Rect::from_xywh(0.0, 0.0, 300.0, 500.0);
        let mut msgs = MsgQueue::new();
        rows.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(20.0, 4.0),
            },
            area,
            &mut msgs,
        );
        rows.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: Point::new(20.0, 4.0),
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::ApplySession(n)) if n == "s11"
            )),
            "降序: 最新会话 (updated 最大) 在第一行"
        );
        std::fs::remove_file(&cfg).ok();
    }

    /// 复现 (2026-09-28 用户实机): 合并源卡第一排钮 (±1h/±1m/±1s 六枚步进)
    /// 自然宽超出卡片内容宽 —— 框架 `Row` 不折行不裁剪, 超宽直接画到卡外。
    /// 量的是这排钮**自报的自然宽** vs 卡片内容宽 (与 `shortcut_rows_fit_the_card_width`
    /// 同一把尺, 那条只管文案行, 没管钮排)。
    #[test]
    fn merge_time_edit_row_fits_card_width() {
        let mut texts = TextBatch::default();
        let mut row = merge_time_edit();
        let w = row
            .layout(Constraints::loose(Size::new(10_000.0, 100.0)), &mut texts)
            .width;
        assert!(
            w <= content_width(),
            "步进钮排自然宽 {w} > 卡片内容宽 {}: Row 不换行不裁剪, 会画出卡片右边界",
            content_width()
        );
    }

    /// icon-adoption 布局守卫: 许可页两钮 (激活/获取付费层) 连图标后收在卡
    /// 内容宽内 —— `Button::icon` 使每钮增宽 ≈ icon_size + spacing_xs。
    #[test]
    fn license_buttons_row_fits_card_width() {
        let mut texts = TextBatch::default();
        let mut row = license_buttons_row();
        let w = row
            .layout(Constraints::loose(Size::new(10_000.0, 100.0)), &mut texts)
            .width;
        assert!(
            w <= content_width(),
            "许可钮行自然宽 {w} > 卡片内容宽 {}: 图标加宽后顶穿卡右缘, 需收 padding",
            content_width()
        );
    }

    /// icon-adoption 布局守卫: 合并源动作行 (加源…/移除) 连图标后收在卡内容宽内。
    #[test]
    fn merge_actions_row_fits_card_width() {
        let mut texts = TextBatch::default();
        let mut row = merge_actions_row();
        let w = row
            .layout(Constraints::loose(Size::new(10_000.0, 100.0)), &mut texts)
            .width;
        assert!(
            w <= content_width(),
            "合并动作行自然宽 {w} > 卡片内容宽 {}: 图标加宽后顶穿卡右缘, 需收 padding",
            content_width()
        );
    }

    /// icon-adoption 布局守卫 (粗溢出): 四页签 + 矢量图标后, 卡上**墨迹起点**
    /// 不越内容右缘。
    ///
    /// 局限如实记: `Tabs::layout` 撑满约束 (量不到自然宽)、页签几何字段私有、
    /// `glyph_clips` 的 cmax 是无裁剪哨兵 —— 产品层拿不到页签墨迹右端。本条只
    /// 抓「页签被图标推得整体越界」的粗溢出; 精观感 (页签内距/间隙贴边) 归
    /// 人工验收 K1。图标宽度契约本身由框架锁 `vector_icon_grows_title_width`。
    #[test]
    fn settings_card_glyphs_start_within_content_width() {
        let mut card = settings_card(AppTheme::Light);
        let app = crate::LogApp::new_empty();
        card.sync(&app);
        let mut texts = TextBatch::default();
        let mut rects = RectBatch::new();
        let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 600.0)), &mut texts);
        card.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
        let content_right = (CARD_WIDTH - content_width()) / 2.0 + content_width();
        let mut max_start = 0.0_f32;
        for (pos, _cmin, _cmax) in texts.glyph_clips() {
            max_start = max_start.max(pos[0]);
        }
        assert!(
            max_start <= content_right,
            "卡上墨迹起点 {max_start} 越过内容右界 {content_right} —— 页签/内容溢出"
        );
    }

    /// icon-adoption 接线锁: accent 底标签色走 `Theme::on_accent`。
    /// 切到许可页再画 (许可面板不活跃时不在树上)。暗色卡上**不应再出现纯白
    /// 文字** —— 旧硬编码白字全退场 (A/B: 任一处改回 `Color::WHITE` 即红);
    /// 浅色主题 `on_accent` = 白, 许可页应仍有白字 (0 = 绑定没接通)。
    #[test]
    fn accent_labels_use_on_accent_ink() {
        fn white_text_count(theme: AppTheme) -> usize {
            let mut card = settings_card(theme);
            let mut app = crate::LogApp::new_empty();
            app.theme = theme;
            app.settings_tab = LICENSE_TAB_INDEX;
            card.sync(&app);
            let mut texts = TextBatch::default();
            let mut rects = RectBatch::new();
            let size = card.layout(Constraints::loose(Size::new(CARD_WIDTH, 600.0)), &mut texts);
            card.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
            texts
                .instance_colors()
                .iter()
                .filter(|c| {
                    (c.r - 1.0).abs() < 1e-3 && (c.g - 1.0).abs() < 1e-3 && (c.b - 1.0).abs() < 1e-3
                })
                .count()
        }
        assert_eq!(
            white_text_count(AppTheme::Dark),
            0,
            "暗色主题下不该再有纯白 accent 前景 —— 标签没走 on_accent"
        );
        assert!(
            white_text_count(AppTheme::Light) > 0,
            "浅色主题 on_accent = 白, 许可页应存在白字 —— 0 说明绑定没接通"
        );
    }

    // ---- interaction-states (SPEC-ui-interaction-states A1–A4) ----

    /// A1 接线锁: 购买在途 = 框架加载脉冲 (`is_loading`), 平时非常态。
    /// A/B: 摘 `purchase_btn` 的 `bind_loading` 即红。
    #[test]
    fn purchase_button_shows_loading_while_purchase_in_flight() {
        let mut btn = purchase_btn(|| Msg::PurchasePaidLayer);
        let mut app = crate::LogApp::new_empty();
        btn.sync(&app);
        assert!(!btn.is_loading(), "平时不该是加载态");
        app.purchase_in_flight = true;
        btn.sync(&app);
        assert!(btn.is_loading(), "购买在途必须进加载态 (脉冲 + 隐字隐图标)");
    }

    /// A2 接线锁: 购买在途 激活/去激活 压淡禁点; 平时可点 (许可操作互斥)。
    /// A/B: 摘任一 `bind_disabled` 即红。
    #[test]
    fn license_actions_disabled_while_purchase_in_flight() {
        let mut activate = activate_btn();
        let mut deactivate = deactivate_btn();
        let mut app = crate::LogApp::new_empty();
        activate.sync(&app);
        deactivate.sync(&app);
        assert!(
            !activate.is_disabled() && !deactivate.is_disabled(),
            "平时两钮都可点"
        );
        app.purchase_in_flight = true;
        activate.sync(&app);
        deactivate.sync(&app);
        assert!(activate.is_disabled(), "购买在途「激活」应压淡禁点");
        assert!(deactivate.is_disabled(), "购买在途「去激活」应压淡禁点");
    }

    /// A3 接线锁: 导出在途格式三钮压淡禁点。在途确定性构造 = `ExportJob::launch`
    /// 同步置 running、只在 poll/invalidate 复位 —— **不 poll** 即在途, 不赌 worker
    /// 线程竞态。A/B: 摘 `bind_disabled` 即红。
    #[test]
    fn export_format_buttons_disabled_while_export_running() {
        use danqing_log::export::{ExportFormat, ExportSet};
        use danqing_log::logfile::LogFile;
        use std::sync::Arc;
        let src = std::env::temp_dir().join(format!(
            "danqing-log-is-export-src-{}.log",
            std::process::id()
        ));
        let dest = std::env::temp_dir().join(format!(
            "danqing-log-is-export-dest-{}.log",
            std::process::id()
        ));
        std::fs::write(&src, b"a\nb\n").unwrap();
        let file = Arc::new(LogFile::open(&src).unwrap());
        let mut app = crate::LogApp::new_empty();
        assert!(
            app.export_job
                .launch(file, ExportSet::all(2), ExportFormat::Raw, dest.clone())
        );
        let mut raw = export_format_btn(ExportPick::Raw, "原始行");
        let mut pretty = export_format_btn(ExportPick::Pretty, "JSON 美化");
        let mut csv = export_format_btn(ExportPick::Csv, "CSV");
        for b in [&mut raw, &mut pretty, &mut csv] {
            b.sync(&app);
        }
        assert!(
            raw.is_disabled() && pretty.is_disabled() && csv.is_disabled(),
            "导出在途格式三钮应压淡禁点"
        );
        app.export_job.invalidate();
        raw.sync(&app);
        assert!(!raw.is_disabled(), "导出收起后回可点");
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dest);
    }

    /// A4 接线锁: 合并重建在途 加源/移除 压淡禁点 (可见反馈; 代次语义仍兜底)。
    /// A/B: 摘 `bind_disabled` 即红。
    #[test]
    fn merge_actions_disabled_while_merge_job_live() {
        let mut add = merge_action_btn(IconKind::Plus, "加源…", || Msg::PickMergeSource);
        let mut remove =
            merge_action_btn(IconKind::Trash, "移除", || Msg::RemoveSelectedMergeSource);
        let mut app = crate::LogApp::new_empty();
        add.sync(&app);
        remove.sync(&app);
        assert!(!add.is_disabled() && !remove.is_disabled(), "平时两钮可点");
        app.merge_job_live = true;
        add.sync(&app);
        remove.sync(&app);
        assert!(
            add.is_disabled() && remove.is_disabled(),
            "合并重建在途应压淡禁点"
        );
    }

    /// 收起对齐锁 (跨模块契约): 状态源复位 → loading/disabled 全收, 不得卡死
    /// (loading 早退/滞留都会让用户读作「按钮坏了」)。
    #[test]
    fn loading_and_disabled_clear_with_state() {
        let mut purchase = purchase_btn(|| Msg::PurchasePaidLayer);
        let mut activate = activate_btn();
        let mut app = crate::LogApp::new_empty();
        app.purchase_in_flight = true;
        purchase.sync(&app);
        activate.sync(&app);
        assert!(purchase.is_loading() && activate.is_disabled());
        app.purchase_in_flight = false;
        purchase.sync(&app);
        activate.sync(&app);
        assert!(
            !purchase.is_loading(),
            "购买收起后加载必收 (滞留 = 按钮永久脉冲)"
        );
        assert!(!activate.is_disabled(), "购买收起后禁用必收");
    }

    // ---- visual-depth (SPEC-ui-visual-depth A1–A3) ----

    /// 期望软阴影层 (由外到内 8 层), 与 `RectBatch::push_soft_shadow` 公式逐项
    /// 同源: `t = (8-i)/9`, `spread = blur*t`, `rect = area.inset(-spread).translate(offset)`,
    /// `alpha = color.a * (1-t) * (2/8)`, 圆角 = `radius + spread`。返回
    /// (矩形, 圆角, [linear 色, alpha])。
    fn expected_shadow_layers(area: Rect, radius: f32, s: Shadow) -> Vec<(Rect, f32, [f32; 4])> {
        let n = 8.0_f32;
        (0..8)
            .map(|i| {
                let t = (n - i as f32) / (n + 1.0);
                let spread = s.blur_radius * t;
                let alpha = s.color.a * (1.0 - t) * (2.0 / n);
                (
                    area.inset(-spread).translate(s.offset.x, s.offset.y),
                    radius + spread,
                    [
                        danqing::srgb_to_linear(s.color.r),
                        danqing::srgb_to_linear(s.color.g),
                        danqing::srgb_to_linear(s.color.b),
                        alpha,
                    ],
                )
            })
            .collect()
    }

    /// 卡壳一画的实例账目 (几何/圆角/色三表 + 卡矩形)。
    struct PaintedCard {
        area: Rect,
        rects: Vec<Rect>,
        radii: Vec<[f32; 4]>,
        colors: Vec<[f32; 4]>,
    }

    /// 画一个卡壳最小实例, 返回实例账目。
    fn painted_card(w: &mut impl Widget) -> PaintedCard {
        let mut texts = TextBatch::default();
        let mut rects = RectBatch::new();
        let sz = w.layout(
            Constraints::loose(Size::new(10_000.0, 10_000.0)),
            &mut texts,
        );
        let area = Rect::new(Point::ZERO, sz);
        w.paint(area, &mut rects, &mut texts);
        PaintedCard {
            area,
            rects: rects.instance_rects(),
            radii: rects.instance_radii(),
            colors: rects.instance_colors(),
        }
    }

    fn minimal_body() -> Text {
        Text::new("x".to_string()).font_size(BODY_SIZE)
    }

    /// 逐层对拍 (几何/圆角/色 1e-3 容差): 实得 8 层 == token 公式期望。
    fn assert_shadow_layers(
        what: &str,
        area: Rect,
        radius: f32,
        s: Shadow,
        rs: &[Rect],
        radii: &[[f32; 4]],
        colors: &[[f32; 4]],
    ) {
        let exp = expected_shadow_layers(area, radius, s);
        for (i, (want_rect, want_r, want_c)) in exp.iter().enumerate() {
            let got = rs[i];
            assert!(
                (got.origin.x - want_rect.origin.x).abs() < 1e-3
                    && (got.origin.y - want_rect.origin.y).abs() < 1e-3
                    && (got.size.width - want_rect.size.width).abs() < 1e-3
                    && (got.size.height - want_rect.size.height).abs() < 1e-3,
                "{what} 第 {i} 层阴影几何不符: 得 {got:?}, 期望 {want_rect:?}"
            );
            assert!(
                (radii[i][0] - want_r).abs() < 1e-3,
                "{what} 第 {i} 层阴影圆角不符: 得 {}, 期望 {want_r}",
                radii[i][0]
            );
            for (k, (g, wv)) in colors[i].iter().zip(want_c.iter()).enumerate() {
                assert!(
                    (g - wv).abs() < 1e-3,
                    "{what} 第 {i} 层阴影色[{k}]不符: 得 {g}, 期望 {wv}"
                );
            }
        }
    }

    /// A 接线锁: 卡壳软阴影 8 层在卡底**之前** (顺序 + 计数), 几何走
    /// `shadow_md` token 公式 (零硬编码)。A/B: 摘 `push_soft_shadow` 精确红。
    #[test]
    fn card_shell_paints_soft_shadow_beneath_background() {
        let app = crate::LogApp::new_empty();
        let mut card = card_shell(Color::rgb(0.2, 0.2, 0.2), minimal_body());
        card.sync(&app);
        let PaintedCard {
            area,
            rects: rs,
            radii,
            colors,
        } = painted_card(&mut card);
        assert!(
            rs.len() >= 9,
            "8 层阴影 + 卡底至少 9 实例, 实得 {}",
            rs.len()
        );
        let s = app.theme.theme().shadow_md();
        assert_shadow_layers("card_shell", area, CARD_RADIUS, s, &rs, &radii, &colors);
        // 卡底 (第 8 实例) 必须在全部阴影层之后, 且是 background() 实色
        // (遮叠顺序反了阴影会盖住卡面)。
        let bg = app.theme.theme().background();
        let bg_c = [
            danqing::srgb_to_linear(bg.r),
            danqing::srgb_to_linear(bg.g),
            danqing::srgb_to_linear(bg.b),
            bg.a,
        ];
        assert!(
            colors[8]
                .iter()
                .zip(bg_c.iter())
                .all(|(g, w)| (g - w).abs() < 1e-3),
            "卡底应在第 8 实例 (阴影之后) 且色 = background(); 得 {:?}",
            colors[8]
        );
    }

    /// token 接线锁: 阴影参数全来自 `Theme::shadow_*` —— 换任何自定色值/半径
    /// 即红 (期望值直接取 token, 不抄常数)。
    #[test]
    fn card_shadow_params_come_from_theme_token() {
        let app = crate::LogApp::new_empty();
        let mut card = card_shell(Color::rgb(0.2, 0.2, 0.2), minimal_body());
        card.sync(&app);
        let PaintedCard {
            area,
            rects: rs,
            radii,
            colors,
        } = painted_card(&mut card);
        // 明暗两主题逐一验 (token 同源委托, 但取值路径必须都走 theme)。
        for theme in [
            crate::config::AppTheme::Light,
            crate::config::AppTheme::Dark,
        ] {
            let mut a = crate::LogApp::new_empty();
            a.theme = theme;
            let mut c = card_shell(Color::rgb(0.2, 0.2, 0.2), minimal_body());
            c.sync(&a);
            let PaintedCard {
                area: ar,
                rects: rr,
                radii: ri,
                colors: co,
            } = painted_card(&mut c);
            let s = a.theme.theme().shadow_md();
            assert_shadow_layers("card_shell(token)", ar, CARD_RADIUS, s, &rr, &ri, &co);
        }
        // 首轮产物也对拍 (防循环变量遮蔽写错)。
        let s = app.theme.theme().shadow_md();
        assert_shadow_layers(
            "card_shell(token-2)",
            area,
            CARD_RADIUS,
            s,
            &rs,
            &radii,
            &colors,
        );
    }

    /// 层次分配锁: 模态大卡 (设置卡/升级提示) 投影 = `shadow_lg` 档
    /// (blur 28), 不是浮卡的 `shadow_md` (16)。A/B: 摘档位区分即红。
    #[test]
    fn modal_cards_use_lg_elevation() {
        let app = crate::LogApp::new_empty();
        let lg = app.theme.theme().shadow_lg();
        let md = app.theme.theme().shadow_md();
        // 单点: modal_card_shell 本体
        let mut card = modal_card_shell(Color::rgb(0.2, 0.2, 0.2), minimal_body());
        card.sync(&app);
        let PaintedCard {
            area,
            rects: rs,
            radii,
            colors,
        } = painted_card(&mut card);
        assert_shadow_layers(
            "modal_card_shell",
            area,
            CARD_RADIUS,
            lg,
            &rs,
            &radii,
            &colors,
        );
        // 消费点: 设置卡本体同样 lg 档
        let mut settings = settings_card(crate::config::AppTheme::Dark);
        settings.sync(&app);
        let PaintedCard {
            area: a2,
            rects: r2,
            radii: i2,
            colors: c2,
        } = painted_card(&mut settings);
        assert_shadow_layers("settings_card", a2, CARD_RADIUS, lg, &r2, &i2, &c2);
        // 反证: md 档的最外层外扩与 lg 不同 (16*8/9 ≈ 14.2 vs 28*8/9 ≈ 24.9)
        let md_spread = md.blur_radius * 8.0 / 9.0;
        let lg_spread = lg.blur_radius * 8.0 / 9.0;
        let got_spread = (rs[0].size.width - area.size.width) / 2.0;
        assert!(
            (got_spread - lg_spread).abs() < 1e-3 && (got_spread - md_spread).abs() > 1.0,
            "大卡最外层外扩 {got_spread} 应 = lg {lg_spread} 而非 md {md_spread}"
        );
    }

    // ---- T4: 复选框换挂 (SPEC-checkbox-widget) ----

    /// 前缀退役锁 (断言**产出串**, 不 grep 源码 —— 防注释骗锁): 「显示列」
    /// 行文案 = 纯列名, 载荷 = 列名不变; `[x]`/`[ ]` 文本勾选随复选框换挂退役。
    #[test]
    fn col_menu_rows_have_no_ascii_check_prefix() {
        use crate::jsonl::{Column, Schema};
        use std::sync::Arc;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-t4-colmenu-{}.toml",
            std::process::id()
        ));
        let mut app = LogApp::new_empty_at(Some(cfg.clone()));
        app.has_file = true;
        app.schema = Some(Arc::new(Schema {
            columns: ["a", "b"]
                .iter()
                .map(|n| Column {
                    name: (*n).to_string(),
                    width_chars: 4,
                })
                .collect(),
        }));
        app.columns =
            danqing_log::columns::ColumnConfig::from_schema(&["a".to_string(), "b".to_string()]);
        app.columns.toggle_hidden("b"); // 隐藏列同规: 勾态在盒不在文案
        let mut list = col_menu_rows();
        list.sync(&app);
        let rows = list.rows_snapshot();
        assert_eq!(rows.len(), 2, "行集 = 两列");
        assert_eq!(
            rows[0],
            ("a".to_string(), "a".to_string()),
            "文案 = 纯列名, 载荷不变"
        );
        assert_eq!(rows[1].0, "b");
        for (label, _) in rows {
            assert!(
                !label.contains("[x]") && !label.contains("[ ]"),
                "前缀应退役, 实得: {label}"
            );
        }
        std::fs::remove_file(&cfg).ok();
    }

    /// T4: 合并源行文案 = 纯「源名 · 格式结论 (+断流尾注)」; 勾选前缀退役,
    /// 断流尾注 (T7 明示) 保留。
    #[test]
    fn merge_source_label_has_no_ascii_check_prefix() {
        use danqing_log::timestamp::TsRoute;
        let route = TsRoute::JsonlField("ts".to_string());
        let label = merge_source_label("src0.jsonl", &route, false);
        assert!(
            !label.contains("[x]") && !label.contains("[ ]"),
            "前缀应退役, 实得: {label}"
        );
        assert!(label.starts_with("src0.jsonl · "), "源名打头: {label}");
        let stale = merge_source_label("src1.log", &route, true);
        assert!(stale.ends_with(" · 断流"), "断流尾注保留: {stale}");
    }

    /// T4 行宽守卫 ×2 (G-d 同族, 判据不同): 行内容 = 左距 + [色块] + 盒位 + 文案,
    /// 用**代表性** label 量 —— 锁的是「常量同源 + 排版不漂移」, 不是「任意长
    /// 文件名不溢出」(真实源名可任意长, RowList 文案无裁剪, 超长溢出是既有边界,
    /// 已挂 `ROADMAP-v1x.md` §四 待裁)。
    ///
    /// 换挂后净宽 −8px (评审实测; `[x] ` 前缀 28px 退役 vs 盒位 20px)。
    #[test]
    fn merge_source_row_width_within_card_budget() {
        use danqing_log::timestamp::TsRoute;
        let mut texts = TextBatch::default();
        let route = TsRoute::JsonlField("ts".to_string());
        let worst = merge_source_label("src0.jsonl", &route, true); // 代表性 (含断流尾注)
        let w = crate::pick_list::ROW_PAD_X
            + crate::pick_list::RowList::SWATCH_W
            + crate::pick_list::RowList::CHECK_W
            + texts.measure(&worst, crate::view::FONT_SIZE);
        assert!(
            w <= content_width(),
            "代表性行内容宽 {w} > 卡片内容宽 {}: 常量漂移了 (同源守卫)",
            content_width()
        );
    }

    #[test]
    fn col_menu_row_width_within_card_budget() {
        let mut texts = TextBatch::default();
        let worst = "http_request_duration_ms"; // 代表性长列名 (24 字符)
        let w = crate::pick_list::ROW_PAD_X
            + crate::pick_list::RowList::CHECK_W
            + texts.measure(worst, crate::view::FONT_SIZE);
        assert!(
            w <= content_width(),
            "代表性行内容宽 {w} > 卡片内容宽 {}: 常量漂移了 (同源守卫)",
            content_width()
        );
    }

    // ---- loglens-adoption T6: SubmitInput / Link pressed + Pointer + release ----

    fn lin(c: Color) -> [f32; 4] {
        [
            srgb_to_linear(c.r),
            srgb_to_linear(c.g),
            srgb_to_linear(c.b),
            c.a,
        ]
    }

    #[test]
    fn submit_input_pressed_color_pointer_and_release_only() {
        use danqing::widget::Widget;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-settings-t6-submit-{}.toml",
            std::process::id()
        ));
        let mut input = picker_input();
        let app = LogApp::new_empty_at(Some(cfg.clone()));
        input.sync(&app);
        input.ti.set_text("ER3");
        let area = Rect::from_xywh(0.0, 0.0, 320.0, 32.0);
        let mut texts = TextBatch::new();
        let size = input.layout(Constraints::loose(Size::new(320.0, 32.0)), &mut texts);
        let mut rects = RectBatch::new();
        input.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
        let r = input.submit_rect.get();
        let p = Point::new(r.origin.x + r.size.width / 2.0, 16.0);
        let hit = input.hit_area().expect("渲染后应有 hit_area");
        assert!(hit.contains(p), "hit_area 应并入提交钮 (框架手型探测前提)");
        assert!(
            hit.contains(Point::new(10.0, 16.0)),
            "hit_area 应覆盖文字输入框"
        );
        let mut msgs = MsgQueue::new();

        // hover → Pointer + hover 色
        input.event(&Event::CursorMoved(p), area, &mut msgs);
        assert!(input.submit_hover.get());
        assert_eq!(input.cursor_icon(), Some(danqing::CursorIcon::Pointer));
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        input.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
        assert!(
            texts
                .instance_colors()
                .iter()
                .any(|c| [c.r, c.g, c.b, c.a] == lin(input.submit_accent)),
            "hover 提交钮应画 accent 色"
        );

        // press → 不发消息 + pressed 色
        assert_eq!(
            input.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: p,
                },
                area,
                &mut msgs
            ),
            EventResult::Consumed
        );
        assert!(msgs.is_empty(), "按下当帧不提交");
        assert!(input.submit_pressed.get());
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        input.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
        assert!(
            texts
                .instance_colors()
                .iter()
                .any(|c| [c.r, c.g, c.b, c.a] == lin(input.submit_pressed_color)),
            "pressed 提交钮应画 accent 压一档色"
        );

        // release-inside → 提交
        assert_eq!(
            input.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: false,
                    position: p,
                },
                area,
                &mut msgs
            ),
            EventResult::Consumed
        );
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::PickerSubmit(v)) if v == "ER3"
            )),
            "release-inside 提交带出框内值"
        );
        assert!(!input.submit_pressed.get());

        // 按下后拖出 → 清 pressed、抬起不提交
        msgs.clear();
        input.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        input.event(&Event::CursorMoved(Point::new(2.0, 2.0)), area, &mut msgs);
        assert!(!input.submit_pressed.get(), "拖出应清 pressed");
        input.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: Point::new(2.0, 2.0),
            },
            area,
            &mut msgs,
        );
        assert!(msgs.is_empty(), "拖出抬起不提交");
        input.event(&Event::CursorLeft, area, &mut msgs);
        assert!(!input.submit_hover.get());
        assert_eq!(input.cursor_icon(), None);
        std::fs::remove_file(&cfg).ok();
    }

    #[test]
    fn link_pressed_backdrop_pointer_and_release_only() {
        let mut link = Link::new("问题反馈", "https://example.invalid/y");
        let mut texts = TextBatch::default();
        let size = link.layout(Constraints::loose(Size::new(300.0, 32.0)), &mut texts);
        let area = Rect::new(Point::ZERO, size);
        // sync 一次以拿到主题派生色（构造值仅占位）
        let app = crate::LogApp::new_empty();
        link.sync(&app);
        let p = Point::new(size.width / 2.0, size.height / 2.0);
        let mut msgs: MsgQueue = Vec::new();

        link.event(&Event::CursorMoved(p), area, &mut msgs);
        assert!(link.hovered);
        assert_eq!(link.cursor_icon(), Some(danqing::CursorIcon::Pointer));
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::default();
        link.paint(area, &mut rects, &mut texts);
        assert!(
            rects.instance_colors().contains(&lin(link.hover_bg)),
            "Link hover 应画 hover_bg"
        );

        assert_eq!(
            link.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: p,
                },
                area,
                &mut msgs
            ),
            EventResult::Consumed
        );
        assert!(msgs.is_empty(), "按下当帧不发 OpenUrl");
        assert!(link.pressed);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::default();
        link.paint(area, &mut rects, &mut texts);
        assert!(
            rects.instance_colors().contains(&lin(link.pressed_bg)),
            "Link pressed 应画 pressed_bg"
        );
        assert!(!rects.instance_colors().contains(&lin(link.hover_bg)));

        link.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::OpenUrl(u)) if u == "https://example.invalid/y"
            )),
            "release-inside 发 OpenUrl"
        );
        assert!(!link.pressed);

        // 按下后拖出 → 清 pressed、抬起不发
        msgs.clear();
        link.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        link.event(&Event::CursorLeft, area, &mut msgs);
        assert!(!link.pressed);
        assert!(!link.hovered);
        assert_eq!(link.cursor_icon(), None);
        link.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert!(msgs.is_empty(), "离窗后抬起不发 OpenUrl");

        // 绝对区域缓存: layout 后 hit_area 不得被重置为布局零点; paint 写绝对区
        let offset_area = Rect::from_xywh(40.0, 24.0, size.width, size.height);
        let mut layout_texts = TextBatch::default();
        link.layout(
            Constraints::loose(Size::new(300.0, 32.0)),
            &mut layout_texts,
        );
        let mut rects = RectBatch::new();
        let mut paint_texts = TextBatch::default();
        link.paint(offset_area, &mut rects, &mut paint_texts);
        assert_eq!(link.hit_area(), Some(offset_area), "hit_area 应为绝对区域");
    }

    #[test]
    fn version_row_forwards_inline_link_hit_area_and_pointer() {
        let mut row = VersionRow::new();
        row.has_hint = true;
        row.hint_status = "有新版本".to_string();
        let area = Rect::from_xywh(0.0, 0.0, 300.0, VERSION_ROW_H);
        let mut layout_texts = TextBatch::default();
        row.layout(
            Constraints::loose(Size::new(300.0, VERSION_ROW_H)),
            &mut layout_texts,
        );
        let mut rects = RectBatch::new();
        let mut paint_texts = TextBatch::default();
        row.paint(area, &mut rects, &mut paint_texts);
        let hit = row
            .hit_area()
            .expect("has_hint 时 VersionRow 应转发内嵌 Link 的 hit_area");
        assert!(hit.size.width > 0.0 && hit.size.height > 0.0);
        let center = Point::new(
            hit.origin.x + hit.size.width / 2.0,
            hit.origin.y + hit.size.height / 2.0,
        );
        let mut msgs = MsgQueue::new();
        row.event(&Event::CursorMoved(center), area, &mut msgs);
        assert_eq!(
            row.cursor_icon(),
            Some(danqing::CursorIcon::Pointer),
            "悬停内嵌 Link 时 VersionRow 应转发手型"
        );
        row.event(&Event::CursorLeft, area, &mut msgs);
        assert_eq!(row.cursor_icon(), None);
        row.has_hint = false;
        assert_eq!(row.hit_area(), None, "has_hint=false 时无命中区");
    }
}
