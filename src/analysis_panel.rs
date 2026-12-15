//! @author 十四叔
//! @date 2026/09/19
//!
//! 字段分析侧栏区 (SPEC-v1x-field-analytics D4/D5) —— 直方图同侧栏的下半段。
//!
//! 两态: **选择器** (schema 列名逐行可点 —— 点字段即分析, 字段行就是「分析」
//! 按钮, D5 门控点位) 与 **结果视图** (统计表 / Top N 计数条 + 作用域行 +
//! 「换字段 / 重跑」)。spec 起草时写的是「字段下拉」, 实现改逐行可点:
//! 下拉是框架控件、内容在建树时冻结, 而 schema 是开文件后才有 —— 逐行可点
//! 与直方图桶行同构 (hover 反馈 / 命中测试同一套手法)。
//!
//! 门控不在本组件: 点字段行产 `Msg::AnalyzeField`, 门在 main.rs 的 handler
//! (免费态弹升级提示且不发起扫描)。本组件只管呈现与命中。

use std::any::Any;
use std::borrow::Cow;
use std::cell::Cell;
use std::sync::Arc;

use danqing::widget::{EmptyState, EventResult, IconKind, MsgQueue, Node, Widget};
use danqing::{
    Color, Constraints, Event, LightTheme, Point, Rect, RectBatch, Size, TextBatch, Theme,
};

use crate::histogram::{HIST_WIDTH, LABEL_SIZE, PAD_X, PAD_Y, ROW_H, bar_fraction};
use crate::{LogApp, Msg};
use danqing_log::analysis::{Analysis, AnalysisResult};

/// 结果视图顶部两行（「换字段」/「重跑」）的行号 —— 命中测试与 paint 共用。
const ROW_BACK: usize = 0;
const ROW_RERUN: usize = 1;
/// 结果态动作行图标边长与图文间距。
const ACTION_ICON_SIZE: f32 = 12.0;
const ACTION_ICON_GAP: f32 = 4.0;
/// 动作行标签（图标代替旧 `←` / `↻` 字符）。
const ACTION_BACK_LABEL: &str = "换个字段";
const ACTION_RERUN_LABEL: &str = "重跑";

/// 选择器态字段行上限 (评审 R6): 无上限时 30-50 列的宽 schema 把直方图挤到
/// 零高、底部字段不可达。超上限的列不进面板 (仍可走字段过滤语法查询) ——
/// 选择器没有滚动机构, 封顶 + 「还有 N 列」行是 spec Open Question 的落地。
const MAX_PICKER_FIELDS: usize = 16;

/// 面板自然高占可用高度的上限 (2026-09-20 人工验收: fill(0) 自然高无界,
/// 结果态 25 行 ≈730px 在矮窗上把直方图 (fill 1) 挤到零高 —— 「只看到
/// 分析区」。0.55 = 直方图在任何窗口高度下至少保住 45%)。
const HEIGHT_BUDGET_FRAC: f32 = 0.55;

/// 枚举取值展示的字符上限 (spec 已知局限: 32 字符, 同列宽惯例)。
const ENUM_VALUE_CHARS: usize = 32;

/// 高度 h 内放得下的行数 —— 全组件唯一的「高度 → 行数」换算
/// (layout 定高 / paint / 命中测试共用, 账目与画笔同源)。
fn rows_fit(h: f32) -> usize {
    (((h - 2.0 * PAD_Y) / ROW_H).floor() as usize).max(1)
}

/// N4 结果空判据 (SPEC-ui-empty-state A4): 数值 count==0 / 枚举 top 空且无其他桶
/// = 该字段没有可统计的值 (全空值/全跳过)。与结果行绘制共用同一真源。
fn analysis_result_is_empty(a: &Analysis) -> bool {
    match &a.result {
        AnalysisResult::Numeric(s) => s.count == 0,
        AnalysisResult::Enum(s) => s.top.is_empty() && s.others == 0,
    }
}

/// N4 空态件: 无图标 (Q3 宁缺不硬凑 —— 无贴切候选)。
fn empty_analysis_state() -> EmptyState {
    EmptyState::themed(&LightTheme, "无数据可分析")
        .description("该字段无可统计的值")
        .bind_theme(|app: &LogApp| app.theme.theme())
}

/// 侧栏「字段分析」区。
pub(crate) struct AnalysisPanel {
    /// 侧栏开关 (`Ctrl+L`) —— 关掉时宽度归零 (与直方图同一条路径)。
    visible: bool,
    /// 表格模式且有 schema 才有这区 (.log 不显示, 不是灰掉 —— D4)。
    has_schema: bool,
    /// schema 列名缓存 (只在 schema 指针变化时重建 —— 每帧克隆 16 个串是浪费)。
    columns: Vec<String>,
    /// 缓存所依据的 schema Arc 指针。
    columns_src: usize,
    /// 最近结果 (None = 选择器态)。
    result: Option<Analysis>,
    /// 结果是否基于旧过滤 (过滤串变了但未重跑)。
    stale: bool,
    /// 分析在途 (job 已发起未交付) —— 显示「分析中…」而不是空结果区。
    running: bool,
    /// 悬停行 (仅可点行进) —— **纯视觉**, 光标驱动 (直方图同款);
    /// 点击判定不读它, 读 `pressed` 锚点。
    hover: Cell<Option<usize>>,
    /// 按下锚点行 (可点行才记): 抬起时与命中行比对, 同才触发。
    /// 与 hover 分家 —— 按下拖出再抬起不该触发, 也不该残留高亮。
    pressed: Cell<Option<usize>>,
    /// 按下时的模式 (false = 选择器态, true = 结果态): 按下期间后台结果交付
    /// 会切换行义, 抬起须校验模式一致, 防同行号被解释成另一动作。
    pressed_result: Cell<bool>,
    /// 最近一帧的绝对区域 (paint 缓存; `hit_area` 供框架探测手型/焦点)。
    area: Cell<Rect>,
    // 主题色 sync 期解析缓存, paint 零查表 (与 histogram 同款)。
    bg: Color,
    text_primary: Color,
    text_secondary: Color,
    accent: Color,
    /// accent 底前景墨色 (`Theme::on_accent`, icon-adoption)。
    accent_ink: Color,
    /// 动作行 hover / pressed 派生底色（sync 期从主题 token 派生）。
    hover_bg: Color,
    pressed_bg: Color,
    /// 选择器高亮行 pressed 填充（accent 向 text_primary 压 18%）。
    accent_pressed: Color,
    /// N4 结果空态 (SPEC-ui-empty-state A4): 空值字段/枚举全跳过时替 NaN 堆。
    empty: EmptyState,
}

impl AnalysisPanel {
    pub(crate) fn new() -> Self {
        Self {
            visible: true,
            has_schema: false,
            columns: Vec::new(),
            columns_src: 0,
            result: None,
            stale: false,
            running: false,
            hover: Cell::new(None),
            pressed: Cell::new(None),
            pressed_result: Cell::new(false),
            area: Cell::new(Rect::default()),
            bg: Color::rgb(1.0, 1.0, 1.0),
            text_primary: Color::rgb(0.12, 0.12, 0.12),
            text_secondary: Color::rgb(0.40, 0.40, 0.42),
            accent: Color::rgb(0.18, 0.35, 0.60),
            accent_ink: Color::WHITE,
            hover_bg: Color::rgba(0.12, 0.12, 0.12, 0.10),
            pressed_bg: Color::rgba(0.12, 0.12, 0.12, 0.18),
            accent_pressed: Color::rgb(0.18, 0.35, 0.60).lerp(Color::rgb(0.12, 0.12, 0.12), 0.18),
            empty: empty_analysis_state(),
        }
    }

    /// 选择器态字段行的绝对上限 (宽 schema 不刷屏; 超出的列仍可走过滤语法)。
    fn shown_fields(&self) -> usize {
        self.columns.len().min(MAX_PICKER_FIELDS)
    }

    /// 选择器态的**逻辑**行数 (不计高度预算: 标题 + 字段行 + 「还有 N 列」行)。
    fn picker_logical_rows(&self) -> usize {
        1 + self.shown_fields() + usize::from(self.columns.len() > MAX_PICKER_FIELDS)
    }

    /// 结果态的**逻辑**行数 (标题/换字段/重跑/作用域 + 内容行)。
    fn result_logical_rows(&self) -> usize {
        let Some(a) = &self.result else { return 0 };
        let content = if analysis_result_is_empty(a) {
            // 空态块自占行 (N4, 账画同源): 结果全空时画的是 EmptyState 而非
            // 统计行 —— 不给它留高, 内容区≈0, 「无数据可分析」贴到窗口底缘、
            // 说明被裁 (2026-12-15 实机缺陷: 枚举全空时 content=0)。5 行 =
            // 空态自然高 ≈48 (标题+说明) + 呼吸。
            5
        } else {
            match &a.result {
                // count/min/max/mean/p50/p95/p99 + 采样标注行 (评审 R1: 漏算它会让
                // 面板自然高度少一行, 「分位数为采样估计」被窗口底边裁掉 —— 而这条
                // 恰在旗舰实测路径 (超 reservoir 上限) 上必现)。
                AnalysisResult::Numeric(s) => 7 + usize::from(s.sampled),
                AnalysisResult::Enum(e) => e.top.len() + usize::from(e.others > 0 || e.capped),
            }
        };
        4 + content
    }

    fn logical_rows(&self) -> usize {
        if self.result.is_some() {
            self.result_logical_rows()
        } else {
            self.picker_logical_rows()
        }
    }

    /// 预算内可见行数 —— **几何单一公式**, layout 定高 / paint 画行 /
    /// 命中测试共用 (评审 R1 的「账目与画笔不同源」与人工验收的「面板把
    /// 直方图挤到零高」都靠这一处防)。
    fn visible_rows(&self, area_h: f32) -> usize {
        self.logical_rows().min(rows_fit(area_h))
    }

    /// 内容自然高度 (无 schema → 0 坍缩)。上限 = 可用高度 ×
    /// [`HEIGHT_BUDGET_FRAC`] —— 2026-09-20 人工验收: 结果态 25 行 ≈730px
    /// 的自然高在矮窗上把直方图 (fill 1) 挤到零高, 「只看到分析区」;
    /// 评审 R6 的原话本就是「可用高度的某比例」, 行数封顶只挡了选择器态。
    fn natural_height(&self, avail_h: f32) -> f32 {
        if !self.has_schema {
            return 0.0;
        }
        let rows = self
            .logical_rows()
            .min(rows_fit(avail_h * HEIGHT_BUDGET_FRAC));
        2.0 * PAD_Y + rows as f32 * ROW_H
    }

    /// 选择器态在高度 h 内的排布: (展示字段行数, 是否有「还有 N 列」行)。
    /// 字段行让位于标题行与溢出指示行。
    fn picker_plan(&self, h: f32) -> (usize, bool) {
        let budget = self.visible_rows(h).saturating_sub(1); // 标题行
        let mut shown = self.shown_fields().min(budget);
        let more = self.columns.len() > shown;
        if more && shown == budget && shown > 0 {
            shown -= 1; // 给「还有 N 列」行腾位
        }
        (shown, more)
    }

    /// 枚举结果在高度 h 内的排布: (展示的 top 条数, 是否有「还有 K 条」行)。
    /// chrome 4 行 (标题/换字段/重跑/作用域) 雷打不动; 「其他」行优先保住
    /// (它承载 capped 语义), 装不下的 top 条目折叠进「还有 K 条」。
    fn enum_plan(&self, e: &danqing_log::analysis::EnumStats, h: f32) -> (usize, bool) {
        let budget = self.visible_rows(h).saturating_sub(4);
        let others = usize::from(e.others > 0 || e.capped);
        if e.top.len() + others <= budget {
            return (e.top.len(), false);
        }
        (budget.saturating_sub(others + 1), true)
    }

    /// 行矩形 (选择器与结果共用同一行几何: 顶部 PAD_Y 起, 逐行 ROW_H)。
    fn row_rect(&self, area: Rect, i: usize) -> Rect {
        Rect::from_xywh(
            area.origin.x,
            area.origin.y + PAD_Y + i as f32 * ROW_H,
            area.size.width,
            ROW_H,
        )
    }

    fn row_at(&self, area: Rect, p: Point) -> Option<usize> {
        if p.x < area.origin.x || p.x >= area.origin.x + area.size.width {
            return None;
        }
        let y = p.y - area.origin.y - PAD_Y;
        if y < 0.0 {
            return None;
        }
        let i = (y / ROW_H) as usize;
        (i < self.visible_rows(area.size.height)).then_some(i)
    }

    /// 该行可点吗 —— hover 留痕与按下锚点共用同一判据 (直方图
    /// `is_row_clickable` 同款: 可点性是单一事实源)。
    fn row_clickable(&self, area: Rect, row: usize) -> bool {
        if self.result.is_some() {
            row == ROW_BACK + 1 || row == ROW_RERUN + 1
        } else {
            let (shown, _) = self.picker_plan(area.size.height);
            row >= 1 && row <= shown
        }
    }
}

impl Widget for AnalysisPanel {
    fn sync(&mut self, state: &dyn Any) {
        let Some(app) = state.downcast_ref::<LogApp>() else {
            return;
        };
        let t = app.theme.theme();
        self.bg = t.background();
        self.text_primary = t.text_primary();
        self.text_secondary = t.text_secondary();
        self.accent = t.accent();
        self.accent_ink = t.on_accent();
        self.hover_bg = crate::ui_kit::hover_bg(&t);
        self.pressed_bg = crate::ui_kit::pressed_bg(&t);
        self.accent_pressed = crate::ui_kit::pressed_over(self.accent, &t);
        let prev_visible = self.visible;
        let prev_result_some = self.result.is_some();
        let prev_columns_src = self.columns_src;
        self.visible = app.histogram_visible;
        self.has_schema = app.has_file && app.schema.is_some();
        // 列名缓存: schema 指针变了才重建
        let src = app.schema.as_ref().map_or(0, |s| Arc::as_ptr(s) as usize);
        if src != self.columns_src {
            self.columns_src = src;
            self.columns = app.schema.as_ref().map_or_else(Vec::new, |s| {
                s.columns.iter().map(|c| c.name.clone()).collect()
            });
        }
        self.result = app.analysis_result.clone();
        self.running = app.analysis_running;
        self.stale = self.result.is_some() && app.analysis_filter_src != app.filter_applied;
        // 可见性 / picker↔result 模式 / 列集变化: 旧 hover 行号与按下锚点失效,
        // 必须复位 —— 否则结果交付后同行号会被解释成另一动作 (如 Back)。
        if !self.visible
            || self.visible != prev_visible
            || self.result.is_some() != prev_result_some
            || self.columns_src != prev_columns_src
        {
            self.hover.set(None);
            self.pressed.set(None);
        }
        // N4 空态件每帧同步 (bind_theme 颜色流)
        self.empty.sync(state);
    }

    fn layout(&mut self, constraints: Constraints, texts: &mut TextBatch) -> Size {
        // N4 空态件布局缓存 (内容自然尺寸; 居中在 paint 传入内容区完成)
        self.empty
            .layout(Constraints::loose(constraints.max()), texts);
        let max = constraints.max();
        // 宽度**拿来即用** (截到 HIST_WIDTH): 折叠判定 (Ctrl+L / 窄窗) 归侧栏
        // 容器 (见 `sidebar.rs` 模块头)。本组件只决定「有没有内容可显示」:
        // 无 schema (.log) 或侧栏关 → 宽 0 → paint 的宽度闸自然不画。
        let w = if self.visible && self.has_schema {
            max.width.min(HIST_WIDTH)
        } else {
            0.0
        };
        Size::new(w, self.natural_height(max.height))
    }

    fn paint(&self, area: Rect, rects: &mut RectBatch, texts: &mut TextBatch) {
        self.area.set(area);
        if area.size.width < 1.0 || area.size.height < 1.0 {
            return;
        }
        // 裁剪兜底 (评审 R4): 文本以 measure 截断为主, 但 rect span 先于 text span
        // 渲染, 任何漏网的超长内容不得盖画到 LogView 行内容上。
        rects.push_clip(area);
        texts.push_clip(area);
        rects.push_rect(area, self.bg, 0.0);
        let x = area.origin.x + PAD_X;
        let right = area.origin.x + area.size.width - PAD_X;
        // 内容可用宽: 文本截断上限与枚举计数条满宽同源 (同一个数, 两个用途)。
        let avail_w = (area.size.width - 2.0 * PAD_X).max(1.0);

        // 标题行 (选择器 = 「字段分析」, 结果 = 「字段分析 · <field>」)
        let title = match &self.result {
            Some(a) => format!("字段分析 · {}", a.field),
            None => "字段分析".to_string(),
        };
        let base0 = vcenter_base(texts, self.row_rect(area, 0).origin.y, ROW_H);
        // 「分析中…」尾随标题 —— 在途时给它留出位置, 别让两段叠着溢出。
        let suffix_w = if self.running {
            texts.measure("  分析中…", LABEL_SIZE)
        } else {
            0.0
        };
        let title_fit = fit(texts, &title, (avail_w - suffix_w).max(1.0));
        texts.push_text(
            title_fit.as_ref(),
            x,
            base0,
            LABEL_SIZE,
            self.text_secondary,
        );

        match &self.result {
            None => {
                // 选择器: 字段名逐行可点 (与直方图桶行同一交互语言);
                // 展示行数 = 绝对封顶 ∩ 高度预算 (picker_plan 单点账目)。
                let (shown, more) = self.picker_plan(area.size.height);
                for (i, name) in self.columns.iter().take(shown).enumerate() {
                    let row = i + 1;
                    let r = self.row_rect(area, row);
                    let hovered = self.hover.get() == Some(row);
                    let pressed = self.pressed.get() == Some(row);
                    if pressed || hovered {
                        let fill = if pressed {
                            self.accent_pressed
                        } else {
                            self.accent
                        };
                        rects.push_rect(
                            Rect::from_xywh(
                                r.origin.x + 2.0,
                                r.origin.y + 2.0,
                                area.size.width - 4.0,
                                ROW_H - 4.0,
                            ),
                            fill,
                            3.0,
                        );
                    }
                    let color = if pressed || hovered {
                        self.accent_ink
                    } else {
                        self.text_primary
                    };
                    let name_fit = fit(texts, name, avail_w);
                    texts.push_text(
                        name_fit.as_ref(),
                        x,
                        vcenter_base(texts, r.origin.y, ROW_H),
                        LABEL_SIZE,
                        color,
                    );
                }
                if more {
                    let r = self.row_rect(area, shown + 1);
                    let more = format!("… 还有 {} 列", self.columns.len() - shown);
                    texts.push_text(
                        &more,
                        x,
                        vcenter_base(texts, r.origin.y, ROW_H),
                        LABEL_SIZE,
                        self.text_secondary,
                    );
                }
            }
            Some(a) => {
                // 顶部两行: 换字段 / 重跑（图标 + 图文，hover/pressed 状态底）
                for (row, kind, label) in [
                    (ROW_BACK + 1, IconKind::ArrowLeft, ACTION_BACK_LABEL),
                    (ROW_RERUN + 1, IconKind::Retry, ACTION_RERUN_LABEL),
                ] {
                    let r = self.row_rect(area, row);
                    let hovered = self.hover.get() == Some(row);
                    let pressed = self.pressed.get() == Some(row);
                    if pressed || hovered {
                        let bg = if pressed {
                            self.pressed_bg
                        } else {
                            self.hover_bg
                        };
                        rects.push_rect(
                            Rect::from_xywh(
                                r.origin.x + 2.0,
                                r.origin.y + 2.0,
                                area.size.width - 4.0,
                                ROW_H - 4.0,
                            ),
                            bg,
                            3.0,
                        );
                    }
                    let color = if pressed || hovered {
                        self.accent
                    } else {
                        self.text_secondary
                    };
                    let icon_y = r.origin.y + (ROW_H - ACTION_ICON_SIZE) / 2.0;
                    crate::ui_kit::paint_icon(
                        rects,
                        texts,
                        kind,
                        Rect::from_xywh(x, icon_y, ACTION_ICON_SIZE, ACTION_ICON_SIZE),
                        color,
                    );
                    texts.push_text(
                        label,
                        x + ACTION_ICON_SIZE + ACTION_ICON_GAP,
                        vcenter_base(texts, r.origin.y, ROW_H),
                        LABEL_SIZE,
                        color,
                    );
                }
                // 作用域行 (D3: 分布数字必须说作用域) + 过期标注 (D8)
                let mut scope = format!("{} 行", a.scope_rows);
                if self.stale {
                    scope.push_str(" · 基于旧过滤");
                }
                if a.skipped > 0 {
                    scope.push_str(&format!(" · 跳过 {} 行", a.skipped));
                }
                let r = self.row_rect(area, 3);
                let scope_fit = fit(texts, &scope, avail_w);
                texts.push_text(
                    scope_fit.as_ref(),
                    x,
                    vcenter_base(texts, r.origin.y, ROW_H),
                    LABEL_SIZE,
                    self.text_secondary,
                );

                let content_start = 4;
                if analysis_result_is_empty(a) {
                    // N4 结果空 (SPEC-ui-empty-state A4): 全空值/全跳过的字段没有
                    // 可统计的值, NaN 堆不出信息 —— 换空态件 (作用域行保留, 它仍
                    // 有信息)。
                    let top = self.row_rect(area, content_start).origin.y;
                    let content = Rect::from_xywh(
                        area.origin.x,
                        top,
                        area.size.width,
                        (area.origin.y + area.size.height - top).max(0.0),
                    );
                    self.empty.paint(content, rects, texts);
                } else {
                    match &a.result {
                        AnalysisResult::Numeric(s) => {
                            let rows = [
                                ("count", fmt_num(s.count as f64)),
                                ("min", fmt_num(s.min)),
                                ("max", fmt_num(s.max)),
                                ("mean", fmt_num(s.mean)),
                                ("p50", fmt_num(s.p50)),
                                ("p95", fmt_num(s.p95)),
                                ("p99", fmt_num(s.p99)),
                            ];
                            for (i, (label, val)) in rows.iter().enumerate() {
                                let r = self.row_rect(area, content_start + i);
                                let base = vcenter_base(texts, r.origin.y, ROW_H);
                                texts.push_text(label, x, base, LABEL_SIZE, self.text_secondary);
                                let vw = texts.measure(val, LABEL_SIZE);
                                texts.push_text(
                                    val,
                                    right - vw,
                                    base,
                                    LABEL_SIZE,
                                    self.text_primary,
                                );
                            }
                            if s.sampled {
                                let r = self.row_rect(area, content_start + rows.len());
                                let note = fit(texts, "分位数为采样估计", avail_w);
                                texts.push_text(
                                    note.as_ref(),
                                    x,
                                    vcenter_base(texts, r.origin.y, ROW_H),
                                    LABEL_SIZE,
                                    self.text_secondary,
                                );
                            }
                        }
                        AnalysisResult::Enum(e) => {
                            let max = e.top.first().map_or(0, |(_, c)| *c);
                            // 展示条数 = 高度预算内能装的条数 (enum_plan 单点账目);
                            // 装不下的折叠成「… 还有 K 条」, 「其他」行优先保住。
                            let (shown, folded) = self.enum_plan(e, area.size.height);
                            for (i, (val, count)) in e.top.iter().take(shown).enumerate() {
                                let r = self.row_rect(area, content_start + i);
                                // 枚举行文本在「计数条之上」的区间里居中 —— 条占
                                // 底部 [ROW_H-10, ROW_H-4], 文本区 = ROW_H-10。
                                let base = vcenter_base(texts, r.origin.y, ROW_H - 10.0);
                                let frac = bar_fraction(*count, max);
                                let bw = (avail_w * frac).max(2.0);
                                rects.push_rect(
                                    Rect::from_xywh(x, r.origin.y + ROW_H - 10.0, bw, 6.0),
                                    self.accent,
                                    2.0,
                                );
                                let cs = count.to_string();
                                let cw = texts.measure(&cs, LABEL_SIZE);
                                // 取值先按 spec 惯例截 32 字符, 再按剩余宽度截
                                // (计数右对齐, 给它留出位置)。
                                let val_cap: Cow<'_, str> =
                                    if val.chars().count() > ENUM_VALUE_CHARS {
                                        Cow::Owned(format!(
                                            "{}…",
                                            val.chars().take(ENUM_VALUE_CHARS).collect::<String>()
                                        ))
                                    } else {
                                        Cow::Borrowed(val.as_str())
                                    };
                                let val_fit = fit(texts, &val_cap, (avail_w - cw - 8.0).max(1.0));
                                texts.push_text(
                                    val_fit.as_ref(),
                                    x,
                                    base,
                                    LABEL_SIZE,
                                    self.text_primary,
                                );
                                texts.push_text(
                                    &cs,
                                    right - cw,
                                    base,
                                    LABEL_SIZE,
                                    self.text_secondary,
                                );
                            }
                            let mut tail_row = content_start + shown;
                            if folded {
                                let r = self.row_rect(area, tail_row);
                                let more = format!("… 还有 {} 条取值", e.top.len() - shown);
                                texts.push_text(
                                    &more,
                                    x,
                                    vcenter_base(texts, r.origin.y, ROW_H),
                                    LABEL_SIZE,
                                    self.text_secondary,
                                );
                                tail_row += 1;
                            }
                            if e.others > 0 || e.capped {
                                let r = self.row_rect(area, tail_row);
                                let label = if e.capped {
                                    format!("其他（{} 行, 取值过多已合并）", e.others)
                                } else {
                                    format!("其他（{} 行）", e.others)
                                };
                                let label_fit = fit(texts, &label, avail_w);
                                texts.push_text(
                                    label_fit.as_ref(),
                                    x,
                                    vcenter_base(texts, r.origin.y, ROW_H),
                                    LABEL_SIZE,
                                    self.text_secondary,
                                );
                            }
                        }
                    }
                }
            }
        }
        // 分析在途: 标题行旁标「分析中…」(结果未到前不拿空区冒充)
        if self.running {
            let tw = texts.measure(title_fit.as_ref(), LABEL_SIZE);
            texts.push_text("  分析中…", x + tw, base0, LABEL_SIZE, self.accent);
        }
        texts.pop_clip();
        rects.pop_clip();
    }

    fn event(&mut self, event: &Event, area: Rect, msgs: &mut MsgQueue) -> EventResult {
        self.area.set(area);
        // hover: 只在**可点**行上留痕, 光标驱动 (直方图同款) —— 评审 R2:
        // 原先只在按下瞬间置位, 字段行没有悬停反馈 (「可点行无 hover = 用户
        // 不知道能点」), 且按下拖出再抬起会残留高亮。
        match event {
            Event::CursorMoved(p) => {
                let hit = self
                    .row_at(area, *p)
                    .filter(|&r| self.row_clickable(area, r));
                self.hover.set(hit);
                if let Some(pr) = self.pressed.get()
                    && hit != Some(pr)
                {
                    self.pressed.set(None);
                }
                return EventResult::Ignored;
            }
            Event::CursorLeft => {
                self.hover.set(None);
                self.pressed.set(None);
                return EventResult::Ignored;
            }
            _ => {}
        }
        let Event::MouseInput {
            button,
            pressed,
            position,
            ..
        } = event
        else {
            return EventResult::Ignored;
        };
        if *button != danqing::event::MouseButton::Left {
            return EventResult::Ignored;
        }
        let row = self.row_at(area, *position);
        if *pressed {
            // 锚点只记可点行; 点在有东西的地方一律吞掉, 不穿透到底层列表。
            self.pressed
                .set(row.filter(|&r| self.row_clickable(area, r)));
            if self.pressed.get().is_some() {
                self.pressed_result.set(self.result.is_some());
            }
            return if row.is_some() {
                EventResult::Consumed
            } else {
                EventResult::Ignored
            };
        }
        // 抬起: 与按下锚点同一条可点行、同一模式才触发 (按下拖出再抬起 = 取消;
        // 按下期间 picker↔result 切换 = 行义已变, 取消)。
        let anchor = self.pressed.take();
        let Some(row) = row else {
            return EventResult::Ignored;
        };
        if anchor != Some(row) || self.result.is_some() != self.pressed_result.get() {
            return EventResult::Consumed;
        }
        if self.result.is_some() {
            match row {
                r if r == ROW_BACK + 1 => msgs.push(Box::new(Msg::AnalysisBack)),
                r if r == ROW_RERUN + 1 => {
                    if let Some(idx) = self
                        .result
                        .as_ref()
                        .and_then(|a| self.columns.iter().position(|c| c == &a.field))
                    {
                        msgs.push(Box::new(Msg::AnalyzeField(idx)));
                    }
                }
                _ => {}
            }
        } else {
            let (shown, _) = self.picker_plan(area.size.height);
            if row >= 1 && row <= shown {
                msgs.push(Box::new(Msg::AnalyzeField(row - 1)));
            }
        }
        EventResult::Consumed
    }

    fn children(&self) -> &[Node] {
        &[]
    }
    fn children_mut(&mut self) -> &mut [Node] {
        &mut []
    }

    fn cursor_icon(&self) -> Option<danqing::CursorIcon> {
        if self.hover.get().is_some() || self.pressed.get().is_some() {
            Some(danqing::CursorIcon::Pointer)
        } else {
            None
        }
    }

    fn hit_area(&self) -> Option<Rect> {
        let area = self.area.get();
        (self.visible && self.has_schema && area.size.width >= 1.0 && area.size.height >= 1.0)
            .then_some(area)
    }
}

/// 行内文本基线: 文本行盒在 `zone_h` 高度内垂直居中 (2026-09-20 人工验收:
/// 顶对齐文本在 hover 块内读作「偏上不居中」—— 直方图「清除筛选」行同款
/// 教训在档, 居中参照物是**可视块**不是逻辑行; hover 块与行矩形同心,
/// 对行居中即对块居中)。
fn vcenter_base(texts: &TextBatch, y: f32, zone_h: f32) -> f32 {
    y + (zone_h - texts.line_height(f32::from(LABEL_SIZE))) / 2.0
        + texts.ascent(f32::from(LABEL_SIZE))
}

/// f64 展示: 整数值不带小数点, 其余保留两位 (分位数不假装比采样更精确)。
fn fmt_num(x: f64) -> String {
    if x.is_nan() {
        return "—".to_string();
    }
    if x.fract() == 0.0 && x.abs() < 1e15 {
        return format!("{x:.0}");
    }
    format!("{x:.2}")
}

/// 文本适配可用宽度: 超宽按字符截断加省略号 (评审 R4 —— 侧栏 112px,
/// 长字段名/长取值/「4021125 行 · 基于旧过滤 · 跳过 12 行」这类作用域行
/// 必撞; 截断是主防, paint 里的 push_clip 是兜底)。
fn fit<'a>(texts: &mut TextBatch, s: &'a str, max_w: f32) -> Cow<'a, str> {
    if texts.measure(s, LABEL_SIZE) <= max_w {
        return Cow::Borrowed(s);
    }
    let ell_w = texts.measure("…", LABEL_SIZE);
    let mut out = String::new();
    for ch in s.chars() {
        let cand_w = texts.measure(&out, LABEL_SIZE)
            + texts.measure(ch.encode_utf8(&mut [0; 4]), LABEL_SIZE);
        if cand_w + ell_w > max_w {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LogApp;
    use crate::histogram::HIST_WIDTH;

    fn temp_cfg(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "danqing-log-panel-{}-{tag}.toml",
            std::process::id()
        ))
    }

    #[test]
    fn panel_collapses_without_schema_or_when_sidebar_hidden() {
        let mut app = LogApp::new_empty_at(Some(temp_cfg("collapse")));
        let mut panel = AnalysisPanel::new();
        let c = Constraints::loose(Size::new(HIST_WIDTH, 800.0));
        let mut texts = TextBatch::default();
        // 无文件: 高度 0
        panel.sync(&app);
        assert_eq!(panel.layout(c, &mut texts).height, 0.0);
        // 表格模式有 schema: 有高度
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![
                danqing_log::jsonl::Column {
                    name: "level".into(),
                    width_chars: 5,
                },
                danqing_log::jsonl::Column {
                    name: "duration_ms".into(),
                    width_chars: 11,
                },
            ],
        }));
        panel.sync(&app);
        let h = panel.layout(c, &mut texts).height;
        assert!(h > 0.0, "有 schema 要有自然高度");
        assert_eq!(panel.columns.len(), 2);
        // 侧栏关掉: 宽度归零
        app.histogram_visible = false;
        panel.sync(&app);
        assert_eq!(panel.layout(c, &mut texts).width, 0.0);
    }

    #[test]
    fn picker_row_click_emits_analyze_msg() {
        let mut app = LogApp::new_empty_at(Some(temp_cfg("click")));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![
                danqing_log::jsonl::Column {
                    name: "level".into(),
                    width_chars: 5,
                },
                danqing_log::jsonl::Column {
                    name: "duration_ms".into(),
                    width_chars: 11,
                },
            ],
        }));
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        let area = Rect::from_xywh(0.0, 0.0, HIST_WIDTH, 400.0);
        // 第 2 个字段行 (duration_ms) 的中心点: 标题行 0 + 字段行 1=level, 2=duration_ms
        let mut msgs = MsgQueue::default();
        let center = Point::new(HIST_WIDTH / 2.0, PAD_Y + 2.0 * ROW_H + ROW_H / 2.0);
        let down = Event::MouseInput {
            button: danqing::event::MouseButton::Left,
            pressed: true,
            position: center,
        };
        let up = Event::MouseInput {
            button: danqing::event::MouseButton::Left,
            pressed: false,
            position: center,
        };
        panel.event(&down, area, &mut msgs);
        panel.event(&up, area, &mut msgs);
        let saw = msgs
            .iter()
            .filter_map(|m| m.downcast_ref::<Msg>())
            .find_map(|m| {
                if let Msg::AnalyzeField(i) = m {
                    Some(*i)
                } else {
                    None
                }
            });
        assert_eq!(saw, Some(1), "点第 2 个字段行 → AnalyzeField(1)");
    }

    #[test]
    fn result_marks_stale_when_filter_changed() {
        let mut app = LogApp::new_empty_at(Some(temp_cfg("stale")));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![danqing_log::jsonl::Column {
                name: "d".into(),
                width_chars: 1,
            }],
        }));
        app.analysis_result = Some(Analysis {
            field: "d".into(),
            scope_rows: 5,
            skipped: 0,
            result: AnalysisResult::Enum(danqing_log::analysis::EnumStats {
                top: vec![("x".into(), 5)],
                others: 0,
                capped: false,
                total: 5,
            }),
        });
        app.analysis_filter_src = "level=ERROR".to_string();
        let mut panel = AnalysisPanel::new();
        // 过滤串与结果快照一致: 不标
        app.filter_applied = "level=ERROR".to_string();
        panel.sync(&app);
        assert!(!panel.stale);
        // 过滤变了没重跑: 标「基于旧过滤」
        app.filter_applied = String::new();
        panel.sync(&app);
        assert!(panel.stale, "过滤变更后旧结果必须标注 (D8)");
    }

    /// N4 空态落位回归锁 (2026-12-15 实机缺陷): 结果全空时画 EmptyState ——
    /// **行账目必须与画笔同源**给它留高, 否则内容区≈0, 「无数据可分析」贴到
    /// 窗口底缘、说明被裁 (实机: user 字段枚举全空 → content=0 → 面板只分 4 行)。
    /// A/B: 摘账目留行即红。
    #[test]
    fn empty_result_reserves_room_for_empty_state() {
        let mut app = LogApp::new_empty_at(Some(temp_cfg("n4-empty")));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![danqing_log::jsonl::Column {
                name: "d".into(),
                width_chars: 1,
            }],
        }));
        // 枚举全空 (实机 user 字段形态: top 空 + others 0)
        app.analysis_result = Some(Analysis {
            field: "d".into(),
            scope_rows: 100,
            skipped: 100,
            result: AnalysisResult::Enum(danqing_log::analysis::EnumStats {
                top: vec![],
                others: 0,
                capped: false,
                total: 0,
            }),
        });
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        // 账目腿: 空态块自占行 (4 头行 + ≥5 空态行)
        assert!(
            panel.result_logical_rows() >= 9,
            "空态须自占 ≥5 行账目, 实得 {} (账画不同源 = 空态贴底)",
            panel.result_logical_rows()
        );
        // 画笔腿: 真画一遍, 全部字形须在面板内 (贴底缺陷 = 标题/说明越出底缘)
        let mut texts = TextBatch::new();
        let size = panel.layout(Constraints::loose(Size::new(112.0, 600.0)), &mut texts);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        panel.paint(Rect::new(Point::ZERO, size), &mut rects, &mut texts);
        let n = texts.glyph_clips().count();
        assert!(n >= 10, "空态标题/说明须真画出 (实得 {n} 字形)");
        for (pos, _, _) in texts.glyph_clips() {
            assert!(
                pos[1] < size.height + 1.0,
                "空态字形 y={} 越出面板底缘 {} (贴底缺陷)",
                pos[1],
                size.height
            );
        }
    }

    /// 行账目守卫 (评审 R1): result_rows 必须等于 paint 实际画出的行数 ——
    /// 漏一行 = 该行被窗口底边裁掉 (采样标注恰在旗舰路径上必现)。
    #[test]
    fn result_rows_accounts_for_sampled_note_and_others_row() {
        use danqing_log::analysis::{EnumStats, NumericStats};
        let mut app = LogApp::new_empty_at(Some(temp_cfg("rows")));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![danqing_log::jsonl::Column {
                name: "d".into(),
                width_chars: 1,
            }],
        }));
        let mut panel = AnalysisPanel::new();
        // 数值 + 采样: 2(顶部) + 1(作用域) + 7(统计) + 1(采样标注) + 1(标题) = 12
        app.analysis_result = Some(Analysis {
            field: "d".into(),
            scope_rows: 4_000_000,
            skipped: 0,
            result: AnalysisResult::Numeric(NumericStats {
                count: 4_000_000,
                min: 0.0,
                max: 9.0,
                mean: 4.5,
                p50: 4.0,
                p95: 8.0,
                p99: 9.0,
                sampled: true,
            }),
        });
        panel.sync(&app);
        assert_eq!(
            panel.result_logical_rows(),
            12,
            "数值+采样: 标注行必须计入逻辑高度"
        );
        // 数值未采样: 11
        if let Some(a) = &mut app.analysis_result {
            a.result = AnalysisResult::Numeric(NumericStats {
                count: 3,
                min: 0.0,
                max: 9.0,
                mean: 4.5,
                p50: 4.0,
                p95: 8.0,
                p99: 9.0,
                sampled: false,
            });
        }
        panel.sync(&app);
        assert_eq!(panel.result_logical_rows(), 11);
        // 枚举: 2 个 top + 其他行 → 2+1+3+1 = 7
        app.analysis_result = Some(Analysis {
            field: "d".into(),
            scope_rows: 9,
            skipped: 0,
            result: AnalysisResult::Enum(EnumStats {
                top: vec![("a".into(), 5), ("b".into(), 3)],
                others: 1,
                capped: false,
                total: 9,
            }),
        });
        panel.sync(&app);
        assert_eq!(panel.result_logical_rows(), 7, "其他行必须计入逻辑高度");
        // 枚举无其他: 2+1+1+1 = 5
        if let Some(a) = &mut app.analysis_result {
            a.result = AnalysisResult::Enum(EnumStats {
                top: vec![("a".into(), 5)],
                others: 0,
                capped: false,
                total: 5,
            });
        }
        panel.sync(&app);
        assert_eq!(panel.result_logical_rows(), 5);
    }

    /// hover 光标驱动 (评审 R2): 可点行留痕、不可点行不留、CursorLeft 清空;
    /// 按下拖出再抬起 = 取消, 不触发也不残留。
    #[test]
    fn hover_follows_cursor_and_drag_out_cancels_click() {
        let mut app = LogApp::new_empty_at(Some(temp_cfg("hover")));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![
                danqing_log::jsonl::Column {
                    name: "level".into(),
                    width_chars: 5,
                },
                danqing_log::jsonl::Column {
                    name: "duration_ms".into(),
                    width_chars: 11,
                },
            ],
        }));
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        let area = Rect::from_xywh(0.0, 0.0, HIST_WIDTH, 400.0);
        let mut msgs = MsgQueue::default();
        let row_center =
            |r: usize| Point::new(HIST_WIDTH / 2.0, PAD_Y + r as f32 * ROW_H + ROW_H / 2.0);
        // 光标到字段行 2 → hover 留痕
        panel.event(&Event::CursorMoved(row_center(2)), area, &mut msgs);
        assert_eq!(panel.hover.get(), Some(2));
        // 光标到标题行 (不可点) → 不留痕
        panel.event(&Event::CursorMoved(row_center(0)), area, &mut msgs);
        assert_eq!(panel.hover.get(), None, "不可点行不留 hover");
        // 按下字段行 2, 拖到字段行 1 抬起 → 不触发
        let down = |p: Point| Event::MouseInput {
            button: danqing::event::MouseButton::Left,
            pressed: true,
            position: p,
        };
        let up = |p: Point| Event::MouseInput {
            button: danqing::event::MouseButton::Left,
            pressed: false,
            position: p,
        };
        panel.event(&down(row_center(2)), area, &mut msgs);
        panel.event(&Event::CursorMoved(row_center(1)), area, &mut msgs);
        panel.event(&up(row_center(1)), area, &mut msgs);
        assert!(
            !msgs
                .iter()
                .filter_map(|m| m.downcast_ref::<Msg>())
                .any(|m| matches!(m, Msg::AnalyzeField(_))),
            "按下拖出再抬起不得触发分析"
        );
        // CursorLeft 清空 hover
        panel.event(&Event::CursorMoved(row_center(1)), area, &mut msgs);
        assert_eq!(panel.hover.get(), Some(1));
        panel.event(&Event::CursorLeft, area, &mut msgs);
        assert_eq!(panel.hover.get(), None);
    }

    /// 选择器封顶 (评审 R6): 宽 schema 不得把直方图挤到零高;
    /// 「还有 N 列」行不可点。
    /// 选择器封顶 (评审 R6 + 2026-09-20 验收): 绝对封顶 (高窗) 与高度预算
    /// (矮窗) 双闸; 「还有 N 列」行不可点。
    #[test]
    fn picker_caps_rows_and_overflow_row_is_inert() {
        let mut app = LogApp::new_empty_at(Some(temp_cfg("cap")));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: (0..30)
                .map(|i| danqing_log::jsonl::Column {
                    name: format!("f{i}"),
                    width_chars: 3,
                })
                .collect(),
        }));
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        assert_eq!(panel.picker_logical_rows(), 1 + MAX_PICKER_FIELDS + 1);
        let mut texts = TextBatch::default();
        // 高窗 (1200): 绝对封顶生效 —— 18 行全出
        let tall = panel
            .layout(
                Constraints::loose(Size::new(HIST_WIDTH, 1200.0)),
                &mut texts,
            )
            .height;
        assert_eq!(
            tall,
            2.0 * PAD_Y + (1 + MAX_PICKER_FIELDS + 1) as f32 * ROW_H,
            "高窗: 绝对封顶 18 行"
        );
        // 矮窗 (800): 高度预算生效 —— 800*0.55=440 → 15 行, 且永不超过预算
        let short = panel
            .layout(Constraints::loose(Size::new(HIST_WIDTH, 800.0)), &mut texts)
            .height;
        assert!(
            short <= 800.0 * HEIGHT_BUDGET_FRAC,
            "面板自然高不得超可用高度的预算比例 (直方图保底): {short}"
        );
        let budget_rows = ((short - 2.0 * PAD_Y) / ROW_H) as usize;
        // 事件面的行账目必须与 layout 产出的高度一致 (area = 实际分到的高度)
        let area = Rect::from_xywh(0.0, 0.0, HIST_WIDTH, short);
        let (shown, more) = panel.picker_plan(short);
        assert!(more, "30 列在 15 行预算内必须有「还有 N 列」行");
        assert_eq!(1 + shown + 1, budget_rows, "标题+字段+指示行 = 预算行数");
        // 「还有 N 列」行: 按下抬起 → 无消息
        let mut msgs = MsgQueue::default();
        let click = |panel: &mut AnalysisPanel, msgs: &mut MsgQueue, row: usize| {
            let p = Point::new(HIST_WIDTH / 2.0, PAD_Y + row as f32 * ROW_H + ROW_H / 2.0);
            for pressed in [true, false] {
                panel.event(
                    &Event::MouseInput {
                        button: danqing::event::MouseButton::Left,
                        pressed,
                        position: p,
                    },
                    area,
                    msgs,
                );
            }
        };
        click(&mut panel, &mut msgs, shown + 1);
        assert!(
            !msgs
                .iter()
                .filter_map(|m| m.downcast_ref::<Msg>())
                .any(|m| matches!(m, Msg::AnalyzeField(_))),
            "「还有 N 列」行不可点"
        );
        // 预算内最后一行真实字段仍可点
        click(&mut panel, &mut msgs, shown);
        let saw = msgs
            .iter()
            .filter_map(|m| m.downcast_ref::<Msg>())
            .find_map(|m| {
                if let Msg::AnalyzeField(i) = m {
                    Some(*i)
                } else {
                    None
                }
            });
        assert_eq!(saw, Some(shown - 1), "预算内的字段行仍可点");
    }

    /// 枚举结果的高度预算 (2026-09-20 人工验收根因): Top 20 全出 ≈730px
    /// 在矮窗把直方图挤到零高。预算内折叠成「… 还有 K 条」, 「其他」行保住。
    #[test]
    fn enum_result_folds_into_height_budget_and_keeps_others_row() {
        use danqing_log::analysis::EnumStats;
        let mut app = LogApp::new_empty_at(Some(temp_cfg("fold")));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![danqing_log::jsonl::Column {
                name: "d".into(),
                width_chars: 1,
            }],
        }));
        app.analysis_result = Some(Analysis {
            field: "d".into(),
            scope_rows: 210,
            skipped: 0,
            result: AnalysisResult::Enum(EnumStats {
                top: (0..20).map(|i| (format!("v{i}"), 20 - i as u64)).collect(),
                others: 10,
                capped: false,
                total: 220,
            }),
        });
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        assert_eq!(
            panel.result_logical_rows(),
            4 + 21,
            "逻辑行: Top20+其他 全量"
        );
        let mut texts = TextBatch::default();
        // 矮窗 (800 → 预算 15 行): 自然高不得超预算, 折叠行出现
        let h = panel
            .layout(Constraints::loose(Size::new(HIST_WIDTH, 800.0)), &mut texts)
            .height;
        assert!(h <= 800.0 * HEIGHT_BUDGET_FRAC, "结果态同样受预算约束: {h}");
        let (shown, folded) = {
            let AnalysisResult::Enum(e) = &panel.result.as_ref().unwrap().result else {
                panic!()
            };
            panel.enum_plan(e, h)
        };
        assert!(folded, "21 条内容在 15 行预算内必须折叠");
        // chrome 4 + shown + 折叠行 1 + 其他行 1 = 预算行数
        let budget_rows = ((h - 2.0 * PAD_Y) / ROW_H) as usize;
        assert_eq!(4 + shown + 1 + 1, budget_rows, "折叠后总行数 = 预算行数");
        assert!(shown < 20, "部分 top 条目折叠进「还有 K 条」");
        // 高窗 (2000 → 预算 ≥ 逻辑行): 全量展示不折叠
        let tall = panel
            .layout(
                Constraints::loose(Size::new(HIST_WIDTH, 2000.0)),
                &mut texts,
            )
            .height;
        let (shown_tall, folded_tall) = {
            let AnalysisResult::Enum(e) = &panel.result.as_ref().unwrap().result else {
                panic!()
            };
            panel.enum_plan(e, tall)
        };
        assert_eq!(shown_tall, 20);
        assert!(!folded_tall, "空间够时不折叠");
    }

    /// fit: 短文本原样 (借用), 长文本截断加省略号且量得出 ≤ max_w。
    #[test]
    fn fit_truncates_to_width_with_ellipsis() {
        let mut texts = TextBatch::default();
        let short = fit(&mut texts, "level", 92.0);
        assert!(matches!(short, Cow::Borrowed(_)), "短文本不该分配");
        let long = "x".repeat(80);
        let out = fit(&mut texts, &long, 92.0);
        assert!(out.ends_with('…'));
        assert!(
            texts.measure(&out, LABEL_SIZE) <= 92.0,
            "截断结果必须量得出 ≤ max_w"
        );
    }

    /// SPEC-v1x-table-column-config D5 对等锁 (评审五轴①): 分析面板字段列表
    /// 取 schema 首见序, **不受列配置影响** (摆列/隐藏都不跟随 —— 显示归显示,
    /// 交付归交付; CSV 半边有 `csv_columns_ignore_column_config`, 这里补面板半边)。
    #[test]
    fn picker_fields_ignore_column_config() {
        let mut app = LogApp::new_empty_at(Some(temp_cfg("d5-cols")));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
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
        // 列配置真身照常可摆: 换序 + 隐藏
        app.columns =
            danqing_log::columns::ColumnConfig::from_schema(&["a".to_string(), "b".to_string()]);
        assert!(app.columns.move_column(1, 0)); // b a
        assert!(app.columns.set_hidden("a", true));
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        assert_eq!(
            panel.columns,
            vec!["a".to_string(), "b".to_string()],
            "字段列表 = schema 首见序全列, 不跟随显示配置 (D5)"
        );
    }

    // ---- loglens-adoption T3: 分析面板图标/反馈 ----

    fn lin(c: Color) -> [f32; 4] {
        use danqing::srgb_to_linear;
        [
            srgb_to_linear(c.r),
            srgb_to_linear(c.g),
            srgb_to_linear(c.b),
            c.a,
        ]
    }

    fn result_app(tag: &str) -> LogApp {
        let mut app = LogApp::new_empty_at(Some(temp_cfg(tag)));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![
                danqing_log::jsonl::Column {
                    name: "level".into(),
                    width_chars: 5,
                },
                danqing_log::jsonl::Column {
                    name: "duration_ms".into(),
                    width_chars: 11,
                },
            ],
        }));
        app.analysis_result = Some(Analysis {
            field: "duration_ms".into(),
            scope_rows: 5,
            skipped: 0,
            result: AnalysisResult::Numeric(danqing_log::analysis::NumericStats {
                count: 5,
                min: 1.0,
                max: 5.0,
                mean: 3.0,
                p50: 3.0,
                p95: 5.0,
                p99: 5.0,
                sampled: false,
            }),
        });
        app
    }

    fn picker_app(tag: &str) -> LogApp {
        let mut app = LogApp::new_empty_at(Some(temp_cfg(tag)));
        app.has_file = true;
        app.schema = Some(Arc::new(danqing_log::jsonl::Schema {
            columns: vec![
                danqing_log::jsonl::Column {
                    name: "level".into(),
                    width_chars: 5,
                },
                danqing_log::jsonl::Column {
                    name: "duration_ms".into(),
                    width_chars: 11,
                },
            ],
        }));
        app
    }

    fn layout_panel(panel: &mut AnalysisPanel) -> Rect {
        let mut texts = TextBatch::new();
        let size = panel.layout(Constraints::loose(Size::new(HIST_WIDTH, 600.0)), &mut texts);
        Rect::new(Point::ZERO, size)
    }

    fn icon_ids(kinds: &[IconKind]) -> Vec<u16> {
        use danqing::widget::{Icon, Widget};
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        for k in kinds {
            Icon::new(*k).size(12.0).color(Color::BLACK).paint(
                Rect::from_xywh(0.0, 0.0, 12.0, 12.0),
                &mut rects,
                &mut texts,
            );
        }
        texts.icon_mask_ids()
    }

    #[test]
    fn result_action_rows_paint_arrow_left_and_retry_masks() {
        let app = result_app("t3-masks");
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        let area = layout_panel(&mut panel);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        panel.paint(area, &mut rects, &mut texts);
        let want = icon_ids(&[IconKind::ArrowLeft, IconKind::Retry]);
        let got = texts.icon_mask_ids();
        assert!(
            want.iter().all(|id| got.contains(id)),
            "动作行应画 ArrowLeft + Retry 掩码: {got:?}"
        );
        assert!(
            !ACTION_BACK_LABEL.contains('←') && !ACTION_RERUN_LABEL.contains('↻'),
            "动作行标签不得再含旧将就字符"
        );

        // 选择器态无动作行图标
        let app = picker_app("t3-masks-picker");
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        let area = layout_panel(&mut panel);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        panel.paint(area, &mut rects, &mut texts);
        assert!(texts.icon_mask_ids().is_empty(), "选择器态不应画动作行图标");
    }

    #[test]
    fn action_rows_hover_pressed_and_pointer() {
        let app = result_app("t3-hover");
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        let area = layout_panel(&mut panel);
        let row_center =
            |r: usize| Point::new(HIST_WIDTH / 2.0, PAD_Y + r as f32 * ROW_H + ROW_H / 2.0);
        let row = ROW_BACK + 1;
        let p = row_center(row);
        let mut msgs = MsgQueue::default();

        // hover：Pointer + hover_bg 底
        panel.event(&Event::CursorMoved(p), area, &mut msgs);
        assert_eq!(panel.cursor_icon(), Some(danqing::CursorIcon::Pointer));
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        panel.paint(area, &mut rects, &mut texts);
        assert!(
            rects.instance_colors().contains(&lin(panel.hover_bg)),
            "动作行 hover 应画 hover_bg 底"
        );

        // press：无消息 + pressed_bg 底
        panel.event(
            &Event::MouseInput {
                button: danqing::event::MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert!(msgs.is_empty(), "按下当帧不得发消息");
        assert_eq!(panel.pressed.get(), Some(row));
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        panel.paint(area, &mut rects, &mut texts);
        assert!(
            rects.instance_colors().contains(&lin(panel.pressed_bg)),
            "动作行 pressed 应画 pressed_bg 底"
        );
        assert!(
            !rects.instance_colors().contains(&lin(panel.hover_bg)),
            "pressed 态不叠 hover_bg"
        );

        // release-inside → AnalysisBack
        panel.event(
            &Event::MouseInput {
                button: danqing::event::MouseButton::Left,
                pressed: false,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::AnalysisBack))),
            "release-inside 发 AnalysisBack"
        );
        assert_eq!(panel.pressed.get(), None);

        // CursorLeft 清 hover + pressed + 手型
        panel.event(&Event::CursorMoved(p), area, &mut msgs);
        panel.event(
            &Event::MouseInput {
                button: danqing::event::MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        panel.event(&Event::CursorLeft, area, &mut msgs);
        assert_eq!(panel.hover.get(), None);
        assert_eq!(panel.pressed.get(), None);
        assert_eq!(panel.cursor_icon(), None);

        // 不可点行不给手型
        panel.event(&Event::CursorMoved(row_center(0)), area, &mut msgs);
        assert_eq!(panel.hover.get(), None);
        assert_eq!(panel.cursor_icon(), None);
    }

    #[test]
    fn picker_rows_paint_pressed_fill_and_drag_out_cancels() {
        let app = picker_app("t3-picker");
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        let area = layout_panel(&mut panel);
        let row_center =
            |r: usize| Point::new(HIST_WIDTH / 2.0, PAD_Y + r as f32 * ROW_H + ROW_H / 2.0);
        let p = row_center(2);
        let mut msgs = MsgQueue::default();
        panel.event(&Event::CursorMoved(p), area, &mut msgs);
        assert_eq!(panel.cursor_icon(), Some(danqing::CursorIcon::Pointer));
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        panel.paint(area, &mut rects, &mut texts);
        assert!(
            rects.instance_colors().contains(&lin(panel.accent)),
            "picker 行 hover 仍用 accent 填充"
        );

        panel.event(
            &Event::MouseInput {
                button: danqing::event::MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        panel.paint(area, &mut rects, &mut texts);
        assert!(
            rects.instance_colors().contains(&lin(panel.accent_pressed)),
            "picker 行 pressed 应画 accent 压一档填充"
        );
        assert!(
            texts
                .instance_colors()
                .iter()
                .any(|c| [c.r, c.g, c.b, c.a] == lin(panel.accent_ink)),
            "picker 行 pressed 前景仍为 accent_ink"
        );

        // 拖到别行：pressed 清空、抬起不触发
        panel.event(&Event::CursorMoved(row_center(1)), area, &mut msgs);
        assert_eq!(panel.pressed.get(), None, "拖出行应清 pressed");
        panel.event(
            &Event::MouseInput {
                button: danqing::event::MouseButton::Left,
                pressed: false,
                position: row_center(1),
            },
            area,
            &mut msgs,
        );
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::AnalyzeField(_)))),
            "拖出后抬起不得触发分析"
        );
    }

    #[test]
    fn picker_press_cancels_when_result_arrives_before_release() {
        let mut app = result_app("t3-mode-switch");
        let saved = app.analysis_result.clone().expect("result_app 带结果");
        app.analysis_result = None;
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        let area = layout_panel(&mut panel);
        let row_center =
            |r: usize| Point::new(HIST_WIDTH / 2.0, PAD_Y + r as f32 * ROW_H + ROW_H / 2.0);
        let p = row_center(1);
        let mut msgs = MsgQueue::default();
        panel.event(
            &Event::MouseInput {
                button: danqing::event::MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert_eq!(panel.pressed.get(), Some(1));
        // 后台分析在按下期间交付结果 → 模式切换成结果视图
        app.analysis_result = Some(saved);
        panel.sync(&app);
        assert_eq!(panel.pressed.get(), None, "picker→result 切换应清锚点");
        assert_eq!(panel.hover.get(), None, "模式切换应清 hover");
        panel.event(
            &Event::MouseInput {
                button: danqing::event::MouseButton::Left,
                pressed: false,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::AnalysisBack))),
            "picker 锚点不得被错当结果态 Back 行触发"
        );
        assert!(panel.cursor_icon().is_none(), "切换后无 hover 不应残留手型");
    }

    #[test]
    fn hit_area_covers_painted_panel_and_clears_when_hidden() {
        let mut app = result_app("t3-hit");
        let mut panel = AnalysisPanel::new();
        panel.sync(&app);
        let area = layout_panel(&mut panel);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        panel.paint(area, &mut rects, &mut texts);
        let hit = panel.hit_area().expect("可见面板应有 hit_area");
        assert!(hit.contains(Point::new(HIST_WIDTH / 2.0, PAD_Y + ROW_H / 2.0)));
        app.histogram_visible = false;
        panel.sync(&app);
        assert_eq!(panel.hit_area(), None, "隐藏后 hit_area 应为 None");
    }
}
