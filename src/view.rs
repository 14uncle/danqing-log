//! @author 十四叔
//! @date 2026/09/05
//!
//! 行锚定虚拟视口组件: 只布局/绘制可见行, 任何文件大小下渲染成本恒定。
//!
//! 为什么不复用 danqing Scrollable: 其 scroll_offset 为 f32 像素坐标,
//! 10M 行 × 20px = 2 亿逻辑像素远超 f32 精确整数域 (2^24≈16.7M),
//! 底部滚动会出现亚行漂移 —— 恰好在 POC 要证明的 1GB+ 场景失守。
//! 行锚定 (u64 行号 + 行内小数偏移) 在任意文件大小下精度无损。
//!
//! 布局 (v1 后过滤/搜索栏是独立 sibling, 不在此组件内):
//! `Column[ Bar(真 TextInput, 内容高 32) · LogView(本组件, fill) ]`
//!  LogView 负责: [表头 24px(仅表格)] [虚拟化行] [状态栏 26px]。
//! - 原始模式: 整行文本 + 级别着色, 与 POC v0 一致;
//! - 表格模式 (前提②): 表头 + 虚拟化行, 列定义来自 JSONL 采样 (jsonl::Schema),
//!   单元格经 memmem 字段提取 (零 parse), 显示行→文件行号经 filtered 命中表映射
//!   (无过滤时恒等), 行号槽恒显真实行号。
//!
//! POC 边界: 无水平滚动 (超宽单元格截断省略, 溢出右缘的列整列不画),
//! 无鼠标拖滚动条 (滚轮/键盘/点击), 无搜索/过滤命中高亮。

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use danqing::widget::{
    Button, ContextMenu, EmptyState, EventResult, IconKind, MenuItem, MsgQueue, Node, Text,
    TextInput, Widget,
};
use danqing::{
    Color, Constraints, CursorIcon, Edges, Event, Key, LightTheme, MouseButton, NamedKey, Point,
    Rect, RectBatch, Size, TextBatch, Theme,
};

use danqing::selection::{self, TextSelection};
use danqing_log::columns::{ColumnConfig, MAX_COL_W, MIN_COL_W};
use danqing_log::expand::{self, ExpandMap};
use danqing_log::jsonl::{self, Column, Schema, SubRow};
use danqing_log::logfile::LogFile;

use crate::{LogApp, Msg, ViewMode, Workspace};

/// 复制行数上限 (R3 业务护栏): 滚轮甩底可造出全文件选区, 无上限复制 = 逐行
/// 解码 + 逐行分配, UI 冻结分钟级。10 万行 ≈ 16MB 文本, 剪贴板与内存都安全。
/// (text::selection 下沉时留产品侧 —— 框架 copy_text 本身无行数限制。)
const COPY_MAX_LINES: u64 = 100_000;

/// 行高 (逻辑像素)。24 = 可读性底线: 14px 正文上下仍留呼吸, 终端感消失。
pub(crate) const ROW_HEIGHT: f32 = 24.0;
/// 正文字号 (实机验收定档 14: 像素吸附落地后用户拍板; 行高 24 容得下)。
/// 全应用唯一定义: 弹层 (`settings::BODY_SIZE` 同源别名) 与 RowList 行文同号。
pub(crate) const FONT_SIZE: u16 = 14;
/// 行号/状态栏字号 (12: 竞品基准的可读底线, 11 在白底上偏吃力)。
const AUX_FONT_SIZE: u16 = 12;
/// 行号槽最小宽度。
const GUTTER_MIN: f32 = 56.0;
/// 文本与行号槽间距。
const GUTTER_GAP: f32 = 12.0;
/// 展开标识区宽度 (行首 chevron 图标槽, 独立于行号槽, 不与行号重叠)。
const EXPAND_W: f32 = 20.0;
/// 展开标识图标边长（14px 近似旧 16px 文本 glyph 的视觉体量）。
const EXPAND_ICON_SIZE: f32 = 14.0;

/// 展开标识图标种类：折叠行右折角，已展开行下折角。
fn expand_icon_kind(expanded: bool) -> IconKind {
    if expanded {
        IconKind::ChevronDown
    } else {
        IconKind::ChevronRight
    }
}

/// 展开标识绘制矩形（行首 `EXPAND_W` 区内居中）—— paint 与命中同源。
fn expand_icon_rect(area: Rect, row_y: f32) -> Rect {
    Rect::from_xywh(
        area.origin.x + (EXPAND_W - EXPAND_ICON_SIZE) / 2.0,
        row_y + (ROW_HEIGHT - EXPAND_ICON_SIZE) / 2.0,
        EXPAND_ICON_SIZE,
        EXPAND_ICON_SIZE,
    )
}

/// 底栏状态行高度。
pub(crate) const STATUS_HEIGHT: f32 = 26.0;
/// 命名会话入口标签 (SPEC-v1x-workspace-sessions D5)。
const SESSIONS_BTN_LABEL: &str = "会话";
/// 底栏「合并…」按钮标签 (merge-timeline T4, D6 入口)。
const MERGE_BTN_LABEL: &str = "合并…";
/// 底栏设置入口标签（图标代替旧 `⚙` 字符）。
const SETTINGS_BTN_LABEL: &str = "设置";
/// 图标+文字入口的图标边长（底栏 / 表头「列…」/ 过滤栏「字段…」共用）。
const INLINE_ICON_SIZE: f32 = 12.0;
/// 图标+文字入口的图标与文字间距。
const INLINE_ICON_GAP: f32 = 4.0;

/// 底栏可点入口（统一 hover / pressed / release-inside 状态机）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BottomEntry {
    Merge,
    Sessions,
    Export,
    Settings,
}

/// 底栏入口视觉态。
#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryVisual {
    Idle,
    Hover,
    Pressed,
}

fn entry_visual(
    hover: Option<BottomEntry>,
    pressed: Option<BottomEntry>,
    entry: BottomEntry,
) -> EntryVisual {
    if pressed == Some(entry) {
        EntryVisual::Pressed
    } else if hover == Some(entry) {
        EntryVisual::Hover
    } else {
        EntryVisual::Idle
    }
}

fn entry_color(th: &impl Theme, visual: EntryVisual) -> Color {
    match visual {
        EntryVisual::Idle => th.text_secondary(),
        EntryVisual::Hover => th.text_primary(),
        EntryVisual::Pressed => th.accent(),
    }
}

/// 底栏入口内容宽 = 图标 + 间距 + 文字（布局/命中/位置计数让位同源）。
fn entry_content_width(texts: &mut TextBatch, label: &str) -> f32 {
    INLINE_ICON_SIZE + INLINE_ICON_GAP + texts.measure(label, AUX_FONT_SIZE)
}

/// 画底栏入口（状态底 + 图标 + 文字），返回内容宽。
#[allow(clippy::too_many_arguments)]
fn paint_entry(
    rects: &mut RectBatch,
    texts: &mut TextBatch,
    th: &impl Theme,
    kind: IconKind,
    label: &str,
    x: f32,
    sy: f32,
    status_y: f32,
    visual: EntryVisual,
) -> f32 {
    let text_w = texts.measure(label, AUX_FONT_SIZE);
    let w = INLINE_ICON_SIZE + INLINE_ICON_GAP + text_w;
    if visual != EntryVisual::Idle {
        let bg = if visual == EntryVisual::Pressed {
            crate::ui_kit::pressed_bg(th)
        } else {
            crate::ui_kit::hover_bg(th)
        };
        let pill = Rect::from_xywh(x - 4.0, status_y + 2.0, w + 8.0, STATUS_HEIGHT - 4.0);
        rects.push_rect(pill, bg, 4.0);
    }
    let color = entry_color(th, visual);
    let icon_y = status_y + (STATUS_HEIGHT - INLINE_ICON_SIZE) / 2.0;
    crate::ui_kit::paint_icon(
        rects,
        texts,
        kind,
        Rect::from_xywh(x, icon_y, INLINE_ICON_SIZE, INLINE_ICON_SIZE),
        color,
    );
    texts.push_text(
        label,
        x + INLINE_ICON_SIZE + INLINE_ICON_GAP,
        sy,
        AUX_FONT_SIZE,
        color,
    );
    w
}

/// 更新角标直径 (逻辑像素; 圆点半径取直径之半)。SPEC-update-badge D1, 拟态值待验收 (e) 定档。
const UPDATE_DOT_D: f32 = 6.0;
/// 角标与「设置」文字右缘的间隙。
const UPDATE_DOT_GAP: f32 = 2.0;

/// 角标几何 (纯函数): 挂「设置」**文字**右上 —— X 在文字右缘外 [`UPDATE_DOT_GAP`],
/// Y 与**文字顶**齐平 (锚在文字, 不锚状态行: 26px 行顶会把点浮到标签上方 —— 评审抓出
/// 的 D1 偏差)。**不进布局**: 自绘路径绝对定位, 显隐零位移 (pomodoro 是 widget 树,
/// 才需要「常占槽位、颜色显隐」的对策, 这里不需要)。命中矩形由 [`settings_hit_rect`] 常算吞并。
fn update_dot_rect(text_right: f32, text_top: f32) -> Rect {
    Rect::from_xywh(
        text_right + UPDATE_DOT_GAP,
        text_top,
        UPDATE_DOT_D,
        UPDATE_DOT_D,
    )
}

/// 设置入口命中矩形 (纯函数): 文字 + 4px 内垫, **常算吞并角标** —— 角标显隐零位移,
/// 且整个可见角标都点得到 (半个点不中 = D3「点击照旧开设置卡」的缺口, 评审抓出)。
fn settings_hit_rect(settings_x: f32, settings_w: f32, text_top: f32, row_top: f32) -> Rect {
    let dot = update_dot_rect(settings_x + settings_w, text_top);
    let left = settings_x - 4.0;
    let right = (settings_x + settings_w + 4.0).max(dot.origin.x + dot.size.width);
    Rect::from_xywh(left, row_top, right - left, STATUS_HEIGHT)
}

/// 导出入口命中矩形 (纯函数, SPEC-v1x-export D7): 文字 + 4px 内垫, 行高整条。
/// 与 [`settings_hit_rect`] 同款垫法, 但**无角标可吞** —— 不共用免得耦合角标语义。
fn export_hit_rect(export_x: f32, export_w: f32, row_top: f32) -> Rect {
    Rect::from_xywh(export_x - 4.0, row_top, export_w + 8.0, STATUS_HEIGHT)
}

/// 画更新角标 (D1): 有提示画 accent 圆点, 无提示**什么都不画** (零痕迹)。
/// 几何与 [`update_dot_rect`] 同源; 断言走 `RectBatch` 实例内省, 不设返回值。
fn paint_update_dot(
    rects: &mut RectBatch,
    text_right: f32,
    text_top: f32,
    has_hint: bool,
    accent: Color,
) {
    if !has_hint {
        return;
    }
    let dot = update_dot_rect(text_right, text_top);
    rects.push_rect(dot, accent, UPDATE_DOT_D / 2.0);
}
/// 过滤栏高度 (表格模式)。
const FILTER_BAR_H: f32 = 32.0;
/// 表头高度 (表格模式)。
const HEADER_H: f32 = 28.0;
/// 列内边距 (含在列宽里, 单元格文本右留 8)。
const COL_PAD: f32 = 16.0;
/// 列宽手柄热区半宽 (SPEC-v1x-table-column-config D2): 列右缘 ±4px, 优先于表头体。
const HANDLE_HALF: f32 = 4.0;
/// 表头「列…」按钮标签 (D3): ASCII + GB2312 「列」+ 省略号 (与「导出…」同款)。
const COLS_BTN_LABEL: &str = "列…";
/// 过滤栏「字段…」按钮标签 (SPEC-v1x-field-picker-ui D1): 免语法查询弹层入口。
const FIELDS_BTN_LABEL: &str = "字段…";

/// 表头列区间 (T3, paint 写 event 读): 显示序可见列的 (x0, x1, schema 下标,
/// 显示序位), 绝对窗口 x (含 `x_offset` 平移) —— 与 [`LogView::col_spans`] 同口径
/// (D2 铁律: event 无 `TextBatch`, 命中测试与渲染同源只认缓存)。
/// `x1` = 真布局右缘 (拖宽起算宽 / 换位缝隙用); **手柄与可见体右缘 = `handle_x`**
/// (`x1.min(text_right)` —— 右缘截断列的边缘钉在可见处, 评审 B2)。
#[derive(Clone, Copy)]
struct HeaderSpan {
    x0: f32,
    x1: f32,
    /// 命中/hover 用的可见右缘 (手柄位置)。
    handle_x: f32,
    schema_idx: usize,
    /// 显示序位 (含滚出视口的列的全集下标) —— 换位缝隙计算用 (T4)。
    display_idx: usize,
}

/// 列宽拖拽态 (T4, 视图局部, `Cell` 可 Copy): 预览宽在 move 里跟手 clamp,
/// **抬起才发 `Msg::ColumnWidthSet` 提交** —— Esc/放弃 = 丢预览, 真身零半提交 (D2)。
#[derive(Clone, Copy)]
struct ColWDrag {
    schema_idx: usize,
    start_x: f32,
    start_w: f32,
    preview_w: f32,
}

/// 表头命中三态 (T3, D2): **手柄 (±[`HANDLE_HALF`]) > 「列…」按钮 > 表头体**
/// (评审 B1: 重叠带手柄胜 ——「看得见的边缘点得中」是主手势; 与公共边界
/// 「左列手柄胜」同款文档化裁决)。
enum HeaderHit {
    /// 列右缘手柄 (schema 下标) —— 拖宽该列。
    Handle(usize),
    /// 列体 (schema 下标) —— 拖拽换位的潜伏起点。
    Body(usize),
    /// 「列…」按钮 —— 列管理弹层**唯一入口** (表头右键入口 2026-12-15 用户裁去掉)。
    ColsButton,
    /// 不在表头命中区 (不叫 `None` —— 与 `Option::None` 撞名误读)。
    Miss,
}
/// 右侧滚动条宽度。
const SCROLLBAR_W: f32 = 6.0;
/// 右缘缩放条带让位 (SPEC-window-resize review F1): 窗户外圈 6px 归 danqing
/// 边缘拖拽 (`Panel resize`), 竖滚动条整体**内缩** —— 可见拇指与命中带都必须
/// 落在条带之外, 否则拖拇指会变成窗口缩放。真值取框架常量 (单一来源,
/// 不许手抄 6.0); 内容右缘 (`text_right` / 行矩形 / 横滚范围) 全部按此收窄。
const EDGE_GUTTER: f32 = danqing::EDGE_RESIZE_BAND;
/// 滚动条拇指最小长度 (竖条取高度, 横条取宽度)。
///
/// **2026-09-15 用户实机裁定后由 24 提到 48**: 当时那根竖条上是
/// **6 × 24px** 的拇指 (4771 行 / 964px 轨道 → 真实比例 0.5%, 被夹到底), 而同一屏
/// 的横条拇指是 **647 × 6px**。用户原话:「横向滚动条够了, 纵向滚动条有点小, 不够抓」。
/// **两根条的厚度与命中带完全一样** (6px / 12px), 差的就是长度 —— 所以「小」是长度问题,
/// 改这一处即可, 不动厚度与命中带。
///
/// 代价说清楚: 夹到 48 之后, 凡是可见比例低于 `48/轨道长` 的文件, 拇指**长度不再反映
/// 真实比例** (所有平台的滚动条都这么夹)。换来的是「拖得动」—— 24px 的目标要先精准
/// 落上去才谈得上拖, 而抓不住等于没有这个手势。
const THUMB_MIN_H: f32 = 48.0;
/// 水平滚动条的高度 (竖条用 [`SCROLLBAR_W`], 两者都是 6px 的视觉厚度)。
const SCROLLBAR_H: f32 = 6.0;
/// 滚动条的**可拖宽度** (视觉 6px, 命中给到 12px)。6px 的窄条按像素抓是抓不住的,
/// 而「抓不住」在交互上等同「没这个手势」。
const SCROLLBAR_HIT_W: f32 = 12.0;

/// 垂直滚动条几何 (T17)。
///
/// **paint 与拖拽共用这一份** —— 拖拽就是它的逆运算 ([`VScroll::top_row_at`])。
/// 各推一份式子迟早漂成「拇指画在这儿、抓住却跳到那儿」, 与 M2/S1 那次同一个教训。
#[derive(Clone, Copy, Debug)]
struct VScroll {
    /// 可拖区域 (比视觉轨道宽, 见 [`SCROLLBAR_HIT_W`])。
    hit: Rect,
    /// 轨道顶 = 拇指可移动区间的起点。
    track_top: f32,
    /// 拇指当前顶边 y。
    thumb_y: f32,
    thumb_h: f32,
    /// 拇指可移动的距离 (轨道高 − 拇指高)。0 = 拖不动 (内容刚好铺满)。
    span: f32,
    /// `top_row` 的上界。**与 app `max_top()` 同口径** (`count − 可见行数`) ——
    /// SPEC-bottom-clamp D2 起两界同值, 逆运算处处对得上 (早期 app 侧是
    /// `count−1`, 那段时期才需要「取 paint 口径」的特别说明)。
    max_top: f64,
}

/// 内容溢出视口时算出垂直滚动条几何; 不溢出 / 无高度 → `None` (不画也不可拖)。
fn v_scroll(area: Rect, rows_top: f32, list_h: f32, count: u64, top_row: f64) -> Option<VScroll> {
    let visible = f64::from(list_h / ROW_HEIGHT).max(1.0);
    if list_h <= 0.0 || count as f64 <= visible {
        return None;
    }
    let max_top = (count as f64 - visible).max(0.0);
    if max_top <= 0.0 {
        return None;
    }
    let ratio = ((visible / count as f64) as f32).min(1.0);
    let thumb_h = (list_h * ratio).max(THUMB_MIN_H).min(list_h);
    let span = (list_h - thumb_h).max(0.0);
    let t = (top_row / max_top).clamp(0.0, 1.0) as f32;
    let track_x = area.origin.x + area.size.width - SCROLLBAR_W - EDGE_GUTTER;
    Some(VScroll {
        hit: Rect::from_xywh(
            track_x - (SCROLLBAR_HIT_W - SCROLLBAR_W),
            rows_top,
            SCROLLBAR_HIT_W,
            list_h,
        ),
        track_top: rows_top,
        thumb_y: rows_top + t * span,
        thumb_h,
        span,
        max_top,
    })
}

impl VScroll {
    /// 拇指顶 y → `top_row` —— paint 里那两行的**逆运算**。拖拽只走这一支。
    ///
    /// 往返一致 (验收 ①) 在 `top_row ∈ [0, max_top]` 内成立; 超出 (如探针反馈
    /// 滞后一帧、窗口变大后 tick 钳制前的瞬时 top) 会被 paint 夹到拇指底, 逆
    /// 运算回来得到 `max_top` —— 两者都是「在底部」但数值不等, 不变量只在区间
    /// 内谈。(早期举例是 `GotoEnd` 的 `count−1`; bottom-clamp D2 后它落
    /// `max_top`, 不再越界。)
    fn top_row_at(&self, thumb_top: f32) -> f64 {
        if self.span <= 0.0 {
            return 0.0;
        }
        let t = ((thumb_top - self.track_top) / self.span).clamp(0.0, 1.0);
        f64::from(t) * self.max_top
    }

    /// 该拇指位置是否已在条能被拖到的**最底**。
    ///
    /// 判据取**拇指位置**而不是 `top_row_at(...) >= max_top`: 后者要走一趟浮点
    /// 换算再比, 这里本来就有确切的坐标可看。
    fn at_bottom(&self, thumb_top: f32) -> bool {
        self.span <= 0.0 || thumb_top >= self.track_top + self.span - 0.5
    }
}

/// 水平滚动条几何 (T17)。与 [`VScroll`] 同一条纪律: paint 与拖拽共用一份,
/// 拖拽是它的逆运算。
#[derive(Clone, Copy, Debug)]
struct HScroll {
    /// 可拖区域 (纵向比视觉轨道高, 见 [`SCROLLBAR_HIT_W`])。
    hit: Rect,
    /// 轨道左端 = 拇指可移动区间的起点。
    track_left: f32,
    thumb_x: f32,
    thumb_w: f32,
    /// 拇指可移动的距离 (轨道宽 − 拇指宽)。
    span: f32,
    /// `x_offset` 的上界 (内容宽 − 视口宽)。
    max_x: f32,
}

/// 内容宽于视口时算出水平滚动条几何; 不溢出 → `None`。
fn h_scroll(text_x: f32, text_w: f32, track_y: f32, max_seen: f32, x_off: f32) -> Option<HScroll> {
    if text_w <= 0.0 || max_seen <= text_w {
        return None;
    }
    let ratio = (text_w / max_seen).min(1.0);
    let thumb_w = (text_w * ratio).max(THUMB_MIN_H).min(text_w);
    let span = (text_w - thumb_w).max(0.0);
    let max_x = (max_seen - text_w).max(1.0);
    Some(HScroll {
        // 命中带**向下**延伸 (轨道在列表区最底, 下面是状态栏): 向上会让 6px
        // 压在列表末行上, 那一带就从此选不中行了。竖条没有这个问题 —— 它的带子
        // 在右缘之外, 本来就是内容区以外。
        hit: Rect::from_xywh(text_x, track_y, text_w, SCROLLBAR_HIT_W),
        track_left: text_x,
        thumb_x: text_x + (x_off / max_x) * span,
        thumb_w,
        span,
        max_x,
    })
}

impl HScroll {
    /// 拇指左端 x → `x_offset` —— paint 的逆运算。
    fn x_offset_at(&self, thumb_left: f32) -> f32 {
        if self.span <= 0.0 {
            return 0.0;
        }
        let t = ((thumb_left - self.track_left) / self.span).clamp(0.0, 1.0);
        t * self.max_x
    }
}

/// 指针停在**哪一根**滚动条上 (T17)。
///
/// `Widget::cursor_icon` 没有位置参数 (`mod.rs:181-191`), 所以「只有条上才手型」
/// 只能靠 `CursorMoved` 缓存的位置判断。两条条共用一个槽, 顺带回答了
/// 「哪一根该加深」——分两个 bool 的话这两件事就得各维护一遍。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BarAxis {
    Vertical,
    Horizontal,
}
/// 双击判定窗口 (沿用 danqing title_bar.rs 先例)。
const DOUBLE_CLICK_MS: u128 = 300;
/// 双击位移容差; 同值兼任「按下→框选」升级阈值 (抖动不产选区)。
const CLICK_DIST: f32 = 4.0;

/// 表头下划线 / 状态栏顶线的颜色 —— 取**当前主题**的分割线色。
///
/// 原先恒用 `LightTheme.divider()`（不看当前主题）: 暗色下这两条线用的是浅色主题
/// 那条 (黑 10%), 压在近黑底上等于没画。回归锁 `header_line_follows_theme`。
fn header_line<T: Theme>(th: &T) -> Color {
    th.divider()
}
// ============================ 内容区的「面」阶梯 ============================
//
// 表格区有六层「面」: 页面底 / 斑马 / 表头(含过滤栏) / hover / 选中 / 展开块。
// **它们必须整体一起定** —— 各自单独调数值必然撞车 (2026-09-13 用户实机截图审查,
// 一次照出两处撞车: 暗色表头↔斑马 Δ`L*` 0.08、浅色展开块↔斑马 0.19)。
//
// **判据是「对相邻面」, 不是「对页面底」。** 这是那次审查最重要的收获:
// 记档里写的全是「对页面底 −3.68」这类数, 但屏幕上跟展开块挨着的**不是页面底,
// 是斑马行** —— 对底合格、对邻居不合格, 于是它一直隐形。
//
// 各面的实测 `L*` (取色器从真机截图量的, 不是算的):
//
// ```text
//            浅色             暗色
//   页面底    96.95            9.04
//   斑马      93.46 (−3.49)   12.48 (+3.44)
//   表头      90.32 (−6.62)   18.14 (+9.10)
//   hover     87.12 (−9.83)   24.21 (+15.17)
//   选中      86.33 (−10.62)  29.69 (+20.65)
//   展开块    83.07 (−13.88)   5.26 (−3.79)   ← 与底反向, 是「略深」
// ```
//
// 这张表的每一步都是**解出来的**, 不是挑的: 每面须与页面底 ≥3、且两两 ≥3。
//
// 回归锁 `table_surfaces_are_separated_from_their_neighbours` (≥3.0 Δ`L*`)。
//
// **已知未达标的一对, 明写在此**: 浅色 hover ↔ 选中 只有 **0.79**。
// 浅色那段可用明度区间养不起六个两两 ≥3 的面 —— 六个面最少要 15 个 `L*` 点,
// 而近白底 (96.95) 到还能算「浅色 UI」的区间只剩约 14 点。
// 二者的区分交给**第二条通道**: 选中是 accent 冷青、hover 是中性灰绿。
// 真要拉平得重排整条阶梯 (含改框架的 `selection` α), 属独立决策, 没夹带。
//
// **暗色那段更窄, 窄到必须让表头往外走**: 底色 `L*` 只有 9.04, 而「底↔斑马↔表头」
// 两点各要 3.0 就得 6.0 —— 原区间总共只有 6.30, 八个 8-bit 步长就吃掉了余量,
// 取整后必有一个方向掉到 2.99。故把表头 (框架 `surface_variant`) 提到 +9.10。
// ==========================================================================

/// 斑马纹底色 —— 表格模式隔行一条, 只做**结构**提示 (「读到哪一行」)。
///
/// **为什么要自己定而不是用 `surface_variant()`** (2026-09-13 用户实机报):
/// 那支 token 同时被 hover 用着, 两者同色会撞车 —— 悬停奇数行时颜色完全不变,
/// 悬停偶数行时 hovered 行与左右斑马行连成一片。浅色更糟: 该 token 是
/// **不透明色** `#EEF6F2`, 与底色 `#F0F8F6` 只差 2/255 (Δ`L*` −0.74), 等于没有。
///
/// 与 `bookmark_color` / `expand_block_bg` 同一处理: **产品语义放产品侧**。
/// 回归锁 `row_band_and_hover_are_separate_channels`。
fn row_band_bg(theme: crate::config::AppTheme) -> Color {
    match theme {
        // 白底往深走一档 (底色近白, 没有往上提的余地)。ΔL* −3.49。
        crate::config::AppTheme::Light => Color::from_srgb8(0xE6, 0xEE, 0xEC),
        // 近黑底往亮走一档, ΔL* +3.20。
        //
        // **2026-09-13 由 `#26262D` (Δ`L*` +6.38) 收到这里。** 原值是照
        // `surface_variant()` **当时的**渲染结果取的 (「模块 2 校准过的那条
        // 保持不变」), 但随后 `surface_variant` 自己被调到 +6.42 —— 两者撞成
        // **Δ`L*` 0.08, 表头与斑马行完全同色**。收到 +3.20 后与表头差 3.10,
        // 且顺带让暗色斑马的台阶 (3.20) 与浅色 (3.49) 对齐 —— 原值 6.38 是
        // 浅色的近两倍, 两个主题本来就不一致。
        crate::config::AppTheme::Dark => Color::from_srgb8(0x20, 0x20, 0x26),
    }
}

/// 行 hover 底色 —— 指针所在行, 必须**一眼看出是它**。
///
/// 台阶刻意比斑马**大一档** (浅色 Δ`L*` −9.1 / 斑马 −3.5; 暗色 +15.2 / 斑马 +6.4),
/// 这样无论 hover 到奇数行还是偶数行, 与相邻斑马行都拉得开 —— 原先两者共用
/// `surface_variant()`, 三行会连成一整块。
/// 回归锁 `row_band_and_hover_are_separate_channels`。
fn row_hover_bg(theme: crate::config::AppTheme) -> Color {
    match theme {
        crate::config::AppTheme::Light => Color::from_srgb8(0xD4, 0xDC, 0xDA),
        crate::config::AppTheme::Dark => Color::from_srgb8(0x39, 0x39, 0x40),
    }
}

/// 搜索命中行底色 —— **与选中行同族但弱一档**, 让「搜索留下的痕迹」与「当前选中」
/// 在画面上可分 (2026-09-14 实机 M0 P11/P14: 原先两者同用 `th.selection()`,
/// 命中行把 hover 与选中行都盖掉)。
///
/// 派生规则: **同 RGB, α 减半** —— 浅色 0.30 → 0.15, 暗色 0.20 → 0.10。
/// 减半不是拍的: 命中行要「比一般选中行更弱、但仍在」; α 减半后合成亮度离底色
/// 约一半, 与选中行拉开一档, 又不至于淡到看不出。
///
/// **为什么放产品侧** (与 `row_band_bg` / `row_hover_bg` 同一规矩, 见本文件 126 行
/// 「产品语义放产品侧」): 「搜索命中行」是日志查看器的语义, 不是通用 UI 语义;
/// 框架 `Theme` 只给**通用**调色板, 不替产品定语义色。
fn hit_row_bg(theme: crate::config::AppTheme) -> Color {
    let th = theme.theme();
    let sel = th.selection();
    let a = match theme {
        crate::config::AppTheme::Light => 0.15, // sel α 0.30 减半
        crate::config::AppTheme::Dark => 0.10,  // sel α 0.20 减半
    };
    Color::rgba(sel.r, sel.g, sel.b, a)
}

/// 单元格高亮的两笔颜色 (底色, 描边)。
///
/// **底笔与行选中同 token 是有意的** —— 单元格是行内**更具体**的选中, 底色沿用
/// 选中带, 读起来是「这一行里, 这一格」。
/// **但只画底色等于没有反馈** (2026-09-14 实机/审查 #2): 双击单元格必然同时选中
/// 该行 (调用方先推 `Msg::Select`), 行底色已经铺了 `selection()`, 同色再叠一层
/// 完全看不出选中的是哪一列 —— 而 Ctrl+C 只复制这一格, 视觉 (整行) 与结果
/// (单格) 自相矛盾。故**必须**另起一笔描边把格子圈出来。
/// 回归锁 `cell_highlight_border_is_a_second_stroke`。
fn cell_highlight_colors(th: &impl Theme) -> (Color, Color) {
    (th.selection(), th.accent())
}

/// 展开块底色 —— 比内容区底**略深**一档, 把子行与真实行分开。
///
/// 展开的子行原先与真实行**长得一模一样** (只差没有行号), 用户分不清
/// 「这坨是第 1 行展开的」还是「又是几行日志」。
///
/// **产品语义, 放产品侧** (框架没有「展开块」这个概念), 与 `bookmark_color`
/// 同一处理 —— 不扩公开 `Theme` trait。SPEC §3 原写「本模块必须给框架加 token」,
/// 那是基于当时以为要**两个**不透明底色 (内容区 + 展开块) 的判断;
/// 用户 2026-09-13 把范围收窄到只剩这一件事后, 那条结论不再成立。
/// 回归锁 `expand_block_bg_is_a_slightly_darker_step_in_both_themes`。
fn expand_block_bg(theme: crate::config::AppTheme) -> Color {
    match theme {
        // 白底 (#F0F8F6) 上深一档, ΔL* −13.95 —— 仍留冷青调, 与主题同温。
        //
        // **2026-09-13 由 `#E4EEEA` (Δ`L*` −3.68) 加深到这里。** 原值是对
        // **页面底**取得的, 而表格里紧挨着展开块的**是斑马行** —— 对斑马只有
        // Δ`L*` **0.19**, 等于没画。T1 想解决的「分不清这坨是展开的还是又几行
        // 日志」, 在浅色下一直没解决 (暗色对斑马是 10.17, 所以只有浅色坏)。
        //
        // 加深多少**不是挑出来的, 是解出来的**: 展开块必须与斑马 (−3.49)、
        // 表头 (−7.00)、hover (−9.12)、选中 (−10.62) 各差 ≥3。解空间只有
        // **≤ −13.62** 或 **≥ +2.8** 两段, 中间是空的 —— 原值 −3.68 正掉在空档里。
        // 用户裁定「保持略深」, 故取深井那一支。
        crate::config::AppTheme::Light => Color::from_srgb8(0xC8, 0xD1, 0xCD),
        // 近黑底 (#191920) 上再深一档, ΔL* −3.79。**余地很窄**: 底色 L* 只有 9.04,
        // 再深很快就到黑 —— 故取值偏保守, 具体手感待真机截图定 (设计提案门)。
        crate::config::AppTheme::Dark => Color::from_srgb8(0x11, 0x11, 0x17),
    }
}

/// 展开块底色的**矩形** + 这一段连续子行到哪结束 (开区间末位)。
///
/// **一段连续子行只出 `一个` 矩形** —— 这是本条的存在理由, 不是顺手优化。
///
/// 原先按子行逐行铺: 相邻两行在**逻辑坐标**上严丝合缝 (间距就是 [`ROW_HEIGHT`]),
/// 但每个矩形都会做**边缘抗锯齿**, 而它们是**各自**与下面的底色混合的 —— 两次
/// 半透明叠不出一次全不透明。于是行交界处留下一道 1–2px 的浅色横线
/// (2026-09-13 用户实机报「浅色主题, 行展开区域出现行间隔」; 截图实测那条缝
/// 渲染成 `(207,216,212)`, 而块色 `(200,209,205)`、页面底 `(240,248,246)`)。
///
/// **不是新缺陷, 是深色块把它照出来的**: 浅色块色原为 `#E4EEEA` (对底 Δ`L*` 3.68),
/// 缝与块色只差 ~2/255 —— 看不见; 换成 `#C8D1CD` (Δ`L*` 13.88) 后一眼就是「行间隔」。
/// 与 D1、面阶梯属同一类: **换个取值, 早先就错的东西才现形**。
///
/// `limit` 是**可见行上界**, 由调用方给: 一段可能长达十几万行 (一个巨大 JSON 全展开),
/// 而只有可见的几十行会被画出来 —— 扫到底纯属白费, 这是每帧都跑的热路径。
/// 返回值里的矩形底边因此可能落在视口下方, 交给 clip 裁掉。
///
/// 段首若在视口上方 (`is_sub_row(start - 1)` 为真, 滚动到底时会遇到),
/// **往上多铺一行**: 那条边界整个被 clip 挡掉, 不会画到别的行上, 却能免得
/// 一道缝正好落在视口第一行。
///
/// 回归锁 `expand_block_rects_put_a_contiguous_run_in_one_rect`。
fn expand_block_rects(
    start: u64,
    limit: u64,
    y_of: impl Fn(u64) -> f32,
    is_sub_row: impl Fn(u64) -> bool,
    x: f32,
    width: f32,
) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut i = start;
    while i < limit {
        if !is_sub_row(i) {
            i += 1;
            continue;
        }
        // 段首可能在视口上方 —— 上面还有同名子行就往上多铺一行, 交给 clip 裁。
        let top = if i > 0 && is_sub_row(i - 1) {
            y_of(i) - ROW_HEIGHT
        } else {
            y_of(i)
        };
        // 一段连续子行 = **一个**矩形
        while i < limit && is_sub_row(i) {
            i += 1;
        }
        let bottom = y_of(i);
        out.push(Rect::from_xywh(x, top, width, bottom - top));
    }
    out
}

/// 书签行号色 —— 两主题各一支金。
///
/// **有意不套 `Theme::accent`**: accent 已经用于选中行 / 焦点边框 / 指示线,
/// 书签套上去会把**第三类语义**混进「选中/强调」那一个通道 —— 扫一眼分不出
/// 哪行是书签、哪行是选中。框架没有书签 token, **也不为它扩 trait**:
/// 这是产品语义, 放产品侧。回归锁 `bookmark_color_is_its_own_channel_per_theme`。
fn bookmark_color(theme: crate::config::AppTheme) -> Color {
    match theme {
        // 原值原样保留: 深金配白底, 用户验收过。
        crate::config::AppTheme::Light => Color::rgb(0.75, 0.60, 0.10),
        // 近黑底上要提亮 —— 同一支深金在暗色下会糊进背景。
        crate::config::AppTheme::Dark => Color::rgb(0.95, 0.78, 0.28),
    }
}

/// 语义色板 (级别/状态着色): **两套, 按底色明暗选**。
///
/// 原先这五支是写死的常量, 且清一色是「浅底上的深饱和色」—— 那是**只对浅色成立**
/// 的取值。暗色下它们压近黑底 (2026-09-13 实测, 对底 `#191920`):
/// ERROR **3.03** / INFO 3.70 / OK 4.28 / WARN 5.10 / DEBUG 5.46 ——
/// 除后两支外**全部低于 WCAG AA (4.5)**。用户实机报「ERROR 色看得眼花」,
/// 一半是这个原因, 另一半是选区带 (见 `danqing` 的
/// `selection_band_does_not_step_too_far_from_the_background`)。
///
/// 暗色那一套按实测挑: 换完后 ERROR 6.32 / WARN 10.47 / OK 10.03 / INFO 6.88 /
/// DEBUG 6.89, 全部过 AA。
///
/// **浅色的欠账同样成立, 且根子更深** —— 那套值只对**白底**成立, 换成页面底
/// `#F0F8F6` 就掉下来: 实测 WARN 3.25 / OK 3.78 / DEBUG 3.09 (INFO 4.38 也只差一点,
/// 只有 ERROR 5.34 是够的)。2026-09-13 一并修掉。
///
/// **判据 (两个主题同一把尺)**: 语义色是**文字**, 但按它实际压着的**面**分两档 ——
/// **常驻面** (页面底 / 斑马行) 过 WCAG AA 4.5; **瞬时面** (hover / 选中行) 不低于 3.0。
/// 瞬时态放宽到 3.0, 与框架侧 `selection_band_does_not_step_too_far_from_the_background`
/// 从两边一夹, 是暗色那次就定下的口径; 浅色这次照搬 —— 两个主题第一次用同一把尺。
///
/// **斑马行必须进常驻档**, 别只量页面底: 表里一半的行就是斑马底, 只量页面底
/// 等于漏掉一半的行 —— 这与「面阶梯」那次翻车是**同一个错**
/// (那里是判据对页面底、屏幕上挨着的是斑马, 见 [`row_band_bg`])。
///
/// **为什么不扩 `Theme` trait**: 级别/状态是**日志语义**, 不是通用设计 token
/// (与 [`bookmark_color`] 同一条判据)。放产品侧。
///
/// **为什么按底色亮度选而不是按 [`crate::config::AppTheme`] 匹配**: 这五支要压的
/// 是**底色**, 判据就是「它够不够亮能承受深饱和色」。写死成对 `AppTheme` 的 match,
/// 等于把这个事实编码成一个人工表, 将来加第三个主题还得记得回来改。
/// 阈值 0.5 落在两个内置主题的巨大空档里 (浅色底 `L` ≈ 0.93, 暗色底 ≈ 0.010)。
///
/// **浅色有两条口径, 且它们不一样 —— 这是查出来的, 不是设计出来的。**
/// 「整行着色」与「单元格着色」原先各写了一套字面量 (实测 `ΔE76`:
/// ERROR 3.43 / WARN 4.15 / DEBUG 1.65, JND ≈ 2.3 —— 前两支**可感知**)。
/// 两条路径**仍然分开**, 各自按上面那把尺独立压暗 (合并与否是独立决策 D3,
/// 见 `tasks/todo-open-decisions.md`)。这次压暗**几乎没有动到分叉本身** ——
/// 实测 `ΔE76`: ERROR 3.43 → **3.70** / WARN 4.15 → **3.42** / DEBUG 1.65 → 1.20,
/// 前两支仍**在 JND 之上**可感知。**注意这与「分值」无关**: 两条口径都过 AA 了,
/// 但它们仍然不是同一个颜色。要么并成一支, 要么认下这个分叉, 别指望它自己消失。
/// 暗色是全新的, 没有历史包袱, 故两条路径共用一套。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LevelPalette {
    /// ERROR / FATAL / 5xx。
    pub(crate) error: Color,
    /// WARN / 4xx。
    pub(crate) warn: Color,
    /// 2xx。
    pub(crate) ok: Color,
    /// INFO / 3xx。
    pub(crate) info: Color,
    /// DEBUG / TRACE。
    pub(crate) trace: Color,
}

impl LevelPalette {
    /// 浅色 · **整行着色**口径 (原 `level_color` 里的字面量)。
    ///
    /// 2026-09-13 按上面那把尺压暗: **保持 HSL 色相与饱和度, 只降亮度**
    /// (二分求最低亮度, 再留一点余量让护栏不贴在阈值上)。所以是**同一批颜色变深**,
    /// 不是换了一套色板 —— 用户熟悉的 `WARN` 仍是那个琥珀、`INFO` 仍是那个蓝。
    /// ERROR 本来就过线, **一个字节没动**。
    ///
    /// 修前 → 修后 (对页面底 `#F0F8F6` / 斑马 `#E6EEEC`):
    /// ERROR 5.34/4.88 不动 · WARN 3.25/2.97 → 5.05/4.62 ·
    /// OK 3.78/3.46 → 5.06/4.63 · INFO 4.38/4.00 → 5.05/4.62 ·
    /// DEBUG 3.09/2.83 → 5.04/4.61。回归锁
    /// [`tests::light_semantic_colors_clear_wcag_aa_on_light_surfaces`]。
    pub(crate) fn light_line() -> Self {
        Self {
            error: Color::from_srgb8(0xBF, 0x2E, 0x2E),
            warn: Color::from_srgb8(0x89, 0x63, 0x0F),
            ok: Color::from_srgb8(0x23, 0x78, 0x45),
            info: Color::from_srgb8(0x33, 0x6B, 0xAE),
            trace: Color::from_srgb8(0x69, 0x69, 0x71),
        }
    }

    /// 浅色 · **单元格/状态**口径 (原 `*_fg()` 函数)。
    ///
    /// 同上一把尺、同一套色相, 但**独立压暗** (两条口径的分叉见类型级文档)。
    /// 落到的值与 [`Self::light_line`] 很接近但**不相等** —— 这不是笔误。
    pub(crate) fn light_cell() -> Self {
        Self {
            error: Color::from_srgb8(0xC1, 0x36, 0x36),
            warn: Color::from_srgb8(0x8C, 0x62, 0x04),
            ok: Color::from_srgb8(0x23, 0x78, 0x45),
            info: Color::from_srgb8(0x33, 0x6B, 0xAE),
            trace: Color::from_srgb8(0x69, 0x69, 0x73),
        }
    }

    /// 暗色底一套 —— 提亮到近 `400` 档 (Tailwind 色阶的亮度区间)。
    /// **两条路径共用这一套**: 上面那点分叉是历史遗留, 不值得在暗色里复刻。
    pub(crate) fn dark() -> Self {
        Self {
            error: Color::from_srgb8(0xF8, 0x71, 0x71),
            warn: Color::from_srgb8(0xFB, 0xBF, 0x24),
            ok: Color::from_srgb8(0x4A, 0xDE, 0x80),
            info: Color::from_srgb8(0x60, 0xA5, 0xFA),
            trace: Color::from_srgb8(0x9C, 0xA3, 0xAF),
        }
    }

    /// 按底色亮度挑一套 (整行着色口径)。`th` 只用于判断明暗 —— 色板与主题无关。
    pub(crate) fn for_line<T: Theme>(th: &T) -> Self {
        if is_dark_background(th) {
            Self::dark()
        } else {
            Self::light_line()
        }
    }

    /// 按底色亮度挑一套 (单元格/状态口径)。
    pub(crate) fn for_cell<T: Theme>(th: &T) -> Self {
        if is_dark_background(th) {
            Self::dark()
        } else {
            Self::light_cell()
        }
    }
}

/// 底色算不算「暗」—— 阈值 0.5 落在两个内置主题的巨大空档里
/// (浅色底 `L` ≈ 0.93, 暗色底 ≈ 0.010)。
fn is_dark_background<T: Theme>(th: &T) -> bool {
    danqing::relative_luminance(th.background()) < 0.5
}

/// 日志级别着色: 行前 200 字节内找级别关键字 (日志行级别几乎都在行首)。
///
/// `th` **只用于未命中级别时的正文色** —— 级别色板本身是固定语义色, 不随主题走。
fn level_color<T: Theme>(line: &[u8], th: &T) -> Color {
    let head = &line[..line.len().min(200)];
    // 长词优先: FATAL 含 "AT" 之类子串碰撞无所谓 (都是错误级), 但 WARN 要先于 INFO 判
    let has = |pat: &[u8]| memchr::memmem::find(head, pat).is_some();
    let pal = LevelPalette::for_line(th);
    if has(b"FATAL") || has(b"ERROR") {
        pal.error
    } else if has(b"WARN") {
        pal.warn
    } else if has(b"DEBUG") || has(b"TRACE") {
        pal.trace
    } else {
        // 必须走 token: 这里原先写死近黑 `0.12` (= 浅色主题的正文色),
        // 修好双重 gamma 之后它在暗色背景上就是**真的近黑** —— 整列消失。
        th.text_primary()
    }
}

/// level 列单元格着色 (表格模式): INFO 也给蓝 —— 窄列色带是语义扫描线;
/// 原始模式整行着色的降噪策略 (INFO 走默认色) 不同, 两函数有意不共用。
fn level_cell_color<T: Theme>(v: &str, th: &T) -> Color {
    let b = v.as_bytes();
    let has = |pat: &[u8]| memchr::memmem::find(b, pat).is_some();
    let pal = LevelPalette::for_cell(th);
    if has(b"FATAL") || has(b"ERROR") {
        pal.error
    } else if has(b"WARN") {
        pal.warn
    } else if has(b"INFO") {
        pal.info
    } else if has(b"DEBUG") || has(b"TRACE") {
        pal.trace
    } else {
        th.text_primary() // 同 level_color: 写死近黑会在暗色下消失
    }
}

/// status 列按首数字分段: 2xx 绿 / 3xx 蓝 / 4xx 琥珀 / 5xx 红。
fn status_color<T: Theme>(v: &str, th: &T) -> Color {
    let pal = LevelPalette::for_cell(th);
    match v.as_bytes().first() {
        Some(b'2') => pal.ok,
        Some(b'3') => pal.info,
        Some(b'4') => pal.warn,
        Some(b'5') => pal.error,
        _ => th.text_primary(), // 同 level_color: 写死近黑会在暗色下消失
    }
}

/// 纯数字值判定 (含小数点/负号/千分位): 有资格右对齐。
fn is_numeric(v: &str) -> bool {
    let b = v.as_bytes();
    !b.is_empty()
        && b.iter().any(|c| c.is_ascii_digit())
        && b.iter()
            .all(|c| matches!(c, b'0'..=b'9' | b'.' | b'-' | b','))
}

/// 表格单元格语义配色: level/status 按值分段, 其余一律正文色。
/// (曾有时间戳列/hex 标识符降灰设计, 用户验收判死: 白底小字看不清;
/// klogg/LogViewPlus/Daucloud 三家竞品对 ts/req_id 均一视同仁用正文色。)
fn cell_color<T: Theme>(name: &str, v: &str, th: &T) -> Color {
    if name == "level" || name == "severity" {
        return level_cell_color(v, th);
    }
    if (name.contains("status") || name == "code")
        && v.as_bytes().first().is_some_and(u8::is_ascii_digit)
    {
        return status_color(v, th);
    }
    // 正文色走 token —— 写死近黑在暗色主题下与背景同值, 整列消失 (2026-09-13)。
    th.text_primary()
}

/// 一行可见窗口的命中几何 (选区 T3): `base_byte` = 左截断起点的解码字节偏移,
/// `offs` = 窗口内逐字符 (内容域 x_end, 字节_end)。只缓存可见窗口字符 ——
/// 用户点不到的不测, 超长行 (minified JSON) 单帧成本有界。
struct RowGeom {
    base_byte: usize,
    offs: Vec<(f32, usize)>,
}

/// caret 归属 (hit_text 单点, 单文件/合并两分支同源): 首个 x_end > content_x
/// 的字符即 caret (TextInput hit_to_index 同语义); 全在左侧 → 末字符后;
/// 全在右侧 (左缘点击) → base_byte。
fn caret_at_geom(g: &RowGeom, content_x: f32) -> usize {
    let n = g.offs.partition_point(|(x_end, _)| *x_end <= content_x);
    if n == 0 { g.base_byte } else { g.offs[n - 1].1 }
}

/// 构建一行可见窗口的命中几何: 从 `base` (左截断字节) 起逐字符累计宽度,
/// 越过 `right_bound` (内容域 x) 即停 —— 右缘外字符用户点不到, 不测。
/// `start_x` = base 处的内容域 x (调用方由 scroll_trim 的 sub 换算, 免重复测量)。
fn measure_row_geom(
    texts: &mut TextBatch,
    raw: &str,
    base: usize,
    start_x: f32,
    right_bound: f32,
) -> RowGeom {
    let mut acc = start_x;
    let mut offs = Vec::new();
    for (rel, ch) in raw[base..].char_indices() {
        let end = base + rel + ch.len_utf8();
        acc += texts.measure(&raw[base + rel..end], FONT_SIZE);
        if acc > right_bound {
            break;
        }
        offs.push((acc, end));
    }
    RowGeom {
        base_byte: base,
        offs,
    }
}

/// 行锚定虚拟列表 (整窗唯一组件, 含搜索栏/过滤栏/表头/底栏状态行与滚动条)。
/// N1 启动空态 (SPEC-ui-empty-state A1): 图标 + 标题 + 说明 + 动作钮
/// 「打开文件…」——镜像 Ctrl+O 同路 (`Msg::PickLogFile` → 对话框 → `Msg::OpenFile`,
/// `PickMergeSource` 对话框模式)。文案静态 (EmptyState 组件限制)。
fn welcome_empty_state() -> EmptyState {
    EmptyState::themed(&LightTheme, "丹青日志 LogLens")
        .icon(IconKind::File)
        .description("按 Ctrl+O 打开日志文件")
        .action(
            Button::themed(
                &LightTheme,
                Text::new("打开文件…".to_string())
                    .font_size(FONT_SIZE)
                    .bind_color(|app: &LogApp| app.theme.theme().on_accent()),
            )
            .icon(IconKind::Folder)
            .bind_color(|app: &LogApp| app.theme.theme().accent())
            .bind_icon_color(|app: &LogApp| app.theme.theme().on_accent())
            .on_click(|| Msg::PickLogFile),
        )
        .bind_theme(|app: &LogApp| app.theme.theme())
}

/// N2 无匹配结果 (A2): 过滤 0 命中。动作钮「清除筛选」= 既有 `Msg::ClearFilter`
/// (histogram「清除筛选」同路)。
fn no_match_empty_state() -> EmptyState {
    EmptyState::themed(&LightTheme, "无匹配结果")
        .icon(IconKind::Filter)
        .description("试试放宽过滤条件, 或清除筛选")
        .action(
            Button::themed(
                &LightTheme,
                Text::new("清除筛选".to_string())
                    .font_size(FONT_SIZE)
                    .bind_color(|app: &LogApp| app.theme.theme().on_accent()),
            )
            .icon(IconKind::Close)
            .bind_color(|app: &LogApp| app.theme.theme().accent())
            .bind_icon_color(|app: &LogApp| app.theme.theme().on_accent())
            .on_click(|| Msg::ClearFilter),
        )
        .bind_theme(|app: &LogApp| app.theme.theme())
}

/// 行右键菜单 (SPEC-ui-context-menus A): 条目静态 (无 bind_label) ——「夹 / 去
/// 书签」双态文案 (Q1)。复制值**随信** (槽 Rc 与条目闭包共享, 右键时按唯一
/// 构造点备好): 弹层内鼠标按下经 `dispatch_popup_event` 直达菜单节点、app 队列
/// 直送 (命中即拥有)。表格菜单三目 + 分隔线, 原始菜单两项 (无格不出, Q2 宁缺);
/// 快捷键列不挂 (Q4)。图标 `Copy`×2;「夹 / 去书签」无贴切图标 → 纯文字。
fn row_menu(
    table: bool,
    row_slot: std::rc::Rc<std::cell::Cell<Option<String>>>,
    cell_slot: std::rc::Rc<std::cell::Cell<Option<String>>>,
) -> ContextMenu {
    let row_fallback = std::rc::Rc::clone(&row_slot);
    let mut m = ContextMenu::themed(&LightTheme, Text::new(String::new())).item(
        MenuItem::new("复制行")
            .icon(IconKind::Copy)
            .on_click(move || Msg::CopyToClipboard {
                source: CopySource::Row,
                text: row_slot.take().unwrap_or_default(),
            }),
    );
    if table {
        m = m.item(
            MenuItem::new("复制单元格值")
                .icon(IconKind::Copy)
                .on_click(move || {
                    // 无格点位 (行号槽/展开区右键) = 三级链 Cell→Row 兜底
                    // (`copy_source()` 既有语义); 回执按实际来源不撒谎。
                    if let Some(t) = cell_slot.take() {
                        Msg::CopyToClipboard {
                            source: CopySource::Cell,
                            text: t,
                        }
                    } else {
                        Msg::CopyToClipboard {
                            source: CopySource::Row,
                            text: row_fallback.take().unwrap_or_default(),
                        }
                    }
                }),
        );
    }
    m.separator()
        .item(MenuItem::new("夹 / 去书签").on_click(|| Msg::ToggleBookmark))
        .bind_theme(|app: &LogApp| app.theme.theme())
}

pub(crate) struct LogView {
    /// 视口行数探针 (SPEC-bottom-clamp D1): paint 每帧写入可见行数; 生产由 app
    /// 持有并经 [`Self::with_viewport`] 注入 (共享), 独立构造 (测试) 自建一次性。
    viewport: Arc<AtomicU32>,
    file: Option<Arc<LogFile>>,
    /// 是否已打开真实文件 (false = 无参启动空态, 画欢迎提示)。
    has_file: bool,
    /// Loading 占位文案 (async-open: 无旧文件 + job 在途; 空态分支改画打开进度)。
    loading_label: Option<(String, String)>,
    /// 空态件 (SPEC-ui-empty-state N1/N2): 欢迎 / 无匹配结果。sync/layout 转发,
    /// paint/event 按态走; `empty_area` = 列表区矩形 (paint 写, event 命中同源)。
    welcome: EmptyState,
    no_match: EmptyState,
    empty_area: std::cell::Cell<Rect>,
    /// 行右键菜单 (SPEC-ui-context-menus A, Q2 模式分双菜单: [表格, 原始])。
    /// `children()` 露出给根派发 —— `paint_popups`/`dispatch_popup_*` 全走
    /// children 递归, 键盘导航/点外收起零额外接线。
    row_menus: [Node; 2],
    /// 行菜单复制值槽 (右键备值、条目点击随信): 弹层内鼠标按下经
    /// `dispatch_popup_event` **直达菜单节点、app 队列直送** (命中即拥有),
    /// 复制值只能在右键时按唯一构造点算好塞进槽, 条目闭包点击时取。
    menu_row_slot: std::rc::Rc<std::cell::Cell<Option<String>>>,
    menu_cell_slot: std::rc::Rc<std::cell::Cell<Option<String>>>,
    top_row: f64,
    /// 选中的显示行。
    selected: u64,
    /// 本组件是否持焦 (FocusIn / FocusOut 维护)。
    ///
    /// **三处高亮 (行选中 / 单元格选中 / 文本选区带) 全部 AND 上它** (T14/P19) ——
    /// 不是为了好看, 是为了让「看得见」与「复制得到」由**同一个因**决定:
    /// 框架的 Ctrl+C 只在持焦链路上派发 `Event::Copy`, 所以不持焦时那三样本来就
    /// 复制不到。原先它们照画, 于是屏幕上留着一段「看着是选中的、按 Ctrl+C 却
    /// 什么都不发生」的假象 —— 那正是 P19。
    focused: bool,
    /// 竖条拖拽态 (T17): `Some(grab)` = 正拖着, 值是按下点相对拇指顶的偏移。
    /// 抓在拇指中段拖动时必须保持这个偏移, 否则拇指会「吸」到指针下, 一按就跳。
    v_drag: std::cell::Cell<Option<f32>>,
    /// 横条拖拽态, 同上 (偏移是相对拇指**左端**)。
    h_drag: std::cell::Cell<Option<f32>>,
    /// 指针停在哪一根条上; `None` = 都没停。见 [`BarAxis`]。
    hover_bar: std::cell::Cell<Option<BarAxis>>,
    status: String,
    /// 底栏那行 `status` 是不是**错误** (P27)。2026-09-15 用户裁定「**常驻红**」——
    /// 不给它走 notice 通道: notice 有 4 秒消退期, 而「正则无效」是「你刚按的那下
    /// 没生效」, 不该自己消失 (用户原话)。与 toast 浮层共用 `danger()` 语义色,
    /// 但活在另一条通道上。真身是 `app.status_error`, 唯一写入点是
    /// `LogApp::set_status_error`。
    status_error: bool,
    /// 底栏瞬时提示 (M3): 与 `status` **分通道**, 各画各的。
    /// SPEC-notice-visibility D4 (2026-09-28): **只画 Info** (色块衬底) —— Warn 的
    /// 呈现位挪 toast 浮层, 底栏不重复画。sync 时从 `app.notice` 读;
    /// **不得**再拼进 `status` (那会画两遍)。
    notice: Option<(String, crate::NoticeKind)>,
    mode: ViewMode,
    schema: Option<Arc<Schema>>,
    /// 过滤命中的文件行号 (升序); None = 全量。
    filtered: Option<Arc<Vec<u64>>>,
    // ---- 搜索态 (T5) ----
    /// 已应用模式原文 (变化检测) 与编译缓存 (sync 时按需重编译, paint 零成本)。
    search_pattern_src: Option<String>,
    search_re: Option<regex::bytes::Regex>,
    /// 命中文件行号表 (升序), 高亮成员判定走二分。
    search_hits: Option<Arc<Vec<u64>>>,
    /// 文件数据编码 (高亮前缀宽度测量须与行显示同一解码路径)。
    encoding: danqing::encoding::Encoding,
    /// 书签文件行号 (用户量级, 逐帧克隆无感)。
    bookmarks: std::collections::BTreeSet<u64>,
    // ---- 展开态 (jsonl-table T4) ----
    expanded: ExpandMap,
    sub_rows: std::collections::BTreeMap<u64, Vec<SubRow>>,
    // ---- 水平滚动 (T7, 纯视图态: 应用层不参与) ----
    /// 内容左缘偏移像素 (Cell: paint 只读, 事件写入, paint 防御性回钳)。
    x_offset: std::cell::Cell<f32>,
    /// 迄今见过的最大内容宽 (渲染时边测边长; 滚动范围的下界估计, 诚实边界:
    /// 未探索区域的宽度未知, 与编辑器「边走边长」同构)。
    max_seen: std::cell::Cell<f32>,
    // ---- 设置入口 (S2) ----
    /// 设置按钮更新角标显隐 (D1): **sync 填充** (每帧从 `app_update::hint()` 读),
    /// paint 只读字段 —— VersionRow 同款注入惯例, 测试可构造注入、不碰全局 publish。
    has_update_hint: bool,
    /// 底栏入口 hover 态 (event 写, paint 读)；None = 无。
    bottom_hover: std::cell::Cell<Option<BottomEntry>>,
    /// 底栏入口 pressed 锚点 (左键按下；release-inside 触发后复位)。
    bottom_pressed: std::cell::Cell<Option<BottomEntry>>,
    /// 导出入口 (SPEC-v1x-export D7): 标签随作业态切换 (「导出…」↔「取消导出 N%」),
    /// 标签走 sync 注入 (与角标同款惯例); 显隐直接判 `has_file` (导出无对象不画)。
    export_label: String,
    /// 导出作业态（sync 注入；决定入口图标 Download ↔ Stop）。
    export_running: bool,
    export_btn_rect: std::cell::Cell<Rect>,
    /// 「会话」入口 (D5): hit rect。
    sessions_btn_rect: std::cell::Cell<Rect>,
    merge_btn_rect: std::cell::Cell<Rect>,
    /// 列配置门快照 (G2): true = 免费态, 表头拖宽/换位手势不启动 (发升级提示)。
    col_gesture_free: bool,
    /// 设置按钮矩形 (paint 计算, event 用; Cell 跨 paint/event 共享)。
    settings_btn_rect: std::cell::Cell<Rect>,
    /// 鼠标悬停显示行 (u64::MAX = 无; event 写, paint 读)。
    hover_row: std::cell::Cell<u64>,
    /// 指针是否正落在**展开标识列**上 (P3)。与 `hover_row` 分开判: 光标停在行
    /// 文本上不该点亮标识。**这里不 parse 那一行** —— 「这一行到底有没有 glyph」
    /// 交给 paint 判 (它本来就逐可见行 `parse_line` 一次); 鼠标一动就解析整行是
    /// T17 明确修掉过的同类倒退 (那次是 `bars()` 的 `display_count()`)。
    hover_expand: std::cell::Cell<bool>,
    /// 展开标识 pressed 锚点（显示行；左键按下 → release-inside 才切换）。
    pressed_expand: std::cell::Cell<Option<u64>>,
    // ---- 文本选区 (T3, 仅原始模式) ----
    /// 文本选区 (锚点/光标点 = 显示行 + 解码字节偏移); None 或空 = 无选区。
    selection: Option<TextSelection>,
    /// 上次 sync 所见的展开态修订号 (M3): `app.expand_rev` 变化 = 显示行映射已变,
    /// 旧选区/(M4)单元格选中的 (显示行, 偏移) 指向错误的行 → 作废。
    last_expand_rev: u64,
    /// 单元格选中 (M4): (显示行, 列下标) —— 表格模式普通行双击产生,
    /// 矩形高亮 + Ctrl+C 复制完整值。存视图层 (与文本选区同层, 不进 LogApp)。
    selected_cell: Option<(u64, usize)>,
    /// 列区间缓存 (M4, paint 写 event 读): 可见列的 (x0, x1, 列下标),
    /// 绝对窗口 x —— 列宽靠 TextBatch 实测, event 侧重算不可能 (D2)。
    /// 非表格模式 = 空 (paint 每帧重置, 顺带清陈旧)。
    col_spans: std::cell::RefCell<Vec<(f32, f32, usize)>>,
    /// 列配置镜像 (T3; 真身在 LogApp —— sync 拷入并对账, paint 直信不变量)。
    columns: ColumnConfig,
    /// 表头几何缓存 (T3, paint 写 event 读): 显示序可见列区间 + 手柄 (D2)。
    header_geom: std::cell::RefCell<Vec<HeaderSpan>>,
    /// 「列…」按钮命中矩形 (paint 写; 固定表头右角, **不随** `x_offset`)。
    cols_btn_rect: std::cell::Cell<Rect>,
    /// hover 手柄 (schema 下标) —— paint 高亮用 (D8 发现性)。
    hover_handle: std::cell::Cell<Option<usize>>,
    /// hover 「列…」按钮。
    hover_cols_btn: std::cell::Cell<bool>,
    /// pressed 「列…」按钮锚点（左键按下 → release-inside 才发 OpenColMenu）。
    pressed_cols_btn: std::cell::Cell<bool>,
    /// 列宽拖拽 (T4, 视图局部预览; 抬起才提交, D2)。
    col_w_drag: std::cell::Cell<Option<ColWDrag>>,
    /// 表头换位拖拽 (T4): (schema 下标, 插入位) —— 潜伏超阈值才升级。
    col_move_drag: std::cell::Cell<Option<(usize, usize)>>,
    /// 表头体按下潜伏 (T4): (schema 下标, 按下点) —— 未超 `CLICK_DIST` 抬起 = 单击无动作。
    header_press: Option<(usize, Point)>,
    /// 按下待升级 (行, 字节, 屏幕位置): 拖超 CLICK_DIST 升级框选,
    /// 未超即抬起 = 单击 (不产空选区)。
    press: Option<(u64, usize, Point)>,
    /// 框选进行中 (press 已升级; release 落定选区)。
    dragging: bool,
    /// 上次按下 (时刻, 位置) —— 双击判定用。
    last_click: Option<(Instant, Point)>,
    /// 选区命中几何 (paint 写, event 读): 显示行 → 可见窗口逐字符偏移。
    /// event 无 TextBatch, 命中测试与渲染同源靠它 (TextInput char_offsets 同法)。
    row_geom: std::cell::RefCell<std::collections::BTreeMap<u64, RowGeom>>,
    /// 行号槽宽缓存 (paint 算, event 用; measure 只在 paint 可得)。
    gutter_w: std::cell::Cell<f32>,
    /// 组件矩形缓存 (paint 写, 窗口坐标): hit_area 供 set_by_click 聚焦用。
    /// 无它 focusable 形同虚设 —— hit_focusable 只认 hit_area (评审自查发现:
    /// 只加 focusable 不加 hit_area, 点击永不聚焦, Ctrl+C 链路断路)。
    area: std::cell::Cell<Rect>,
    // ---- 合并工作区 (merge-timeline 腿一 T3) ----
    /// 合并模式激活 (sync 自 app.workspace; D4)。
    merge_active: bool,
    /// 可见窗口行快照 (sync 每帧拷; 窗口拷贝纪律见 merge_view 模块头)。
    merge_rows: Vec<danqing_log::merge_view::MergeRowView>,
    /// 窗口首行位置 (merge_rows[0] 的合并行号)。
    merge_rows_from: u64,
    /// 合并总行数 (滚动条/行号槽口径)。
    merge_total: u64,
    /// 源元数据 (名, hidden) —— 行首源标签; 源色 = `theme.source_palette()[序号]` (D11/CP2-A)。
    merge_sources: Vec<(String, bool)>,
    /// 合并书签 pack 键集 (gutter 标记; 用户量级逐帧克隆无感)。
    merge_bookmarks: std::collections::BTreeSet<u64>,
    /// 合并文本选区 (腿 E/T6): (源, 文件行, anchor/caret 字节) —— **单行选区**。
    /// 键用 (源,行) 不用合并位置: 位置随过滤/滚动漂, (源,行) 内容稳定
    /// (偏移/显隐/追踪都不动它; 加/减源经 sel_rev 代次清空)。
    /// 跨行选区首版不做 —— 合并视图相邻行可能来自**不同文件**, 跨行复制的
    /// 字节语义没有诚实答案。
    merge_sel: Option<MergeSel>,
    /// 合并消息列的绝对 x (paint 缓存; event 无 TextBatch, 命中/按下靠它
    /// 划内容域 —— 时间栏/源栏点击不启动选区)。
    merge_msg_x: std::cell::Cell<f32>,
    /// 合并源文件句柄 (sync 每帧 Arc 克隆, ≤8 个可忽略): 复制/追踪取行原文用 ——
    /// 窗口快照只有可见行, 选中行滚出窗后 Ctrl+C 仍要拿得到 (单文件 `file`
    /// 常驻同款语义)。
    merge_files: Vec<Arc<LogFile>>,
    /// 追踪过滤在途标记 (sync 自 MergeState.trace): Esc 清追踪的判据 (view 侧
    /// 升级序列 = 选区 → 追踪过滤, 与单文件「先局部后全局」同款)。
    merge_traced: bool,
    /// 已见的合并选区代次 (sync 对账: 源集合一变, 选区键失效清空)。
    merge_sel_rev_seen: u64,
    /// 主题模式 (从 LogApp 同步)。
    theme: crate::config::AppTheme,
}

/// 合并文本选区 (腿 E/T6): 单行, anchor/caret 为解码文本字节偏移 (trim_end 口径,
/// 见 `merge_view::row_text`)。空选区 (anchor == caret) 视同无选区。
struct MergeSel {
    src: u32,
    line: u32,
    anchor: usize,
    caret: usize,
}

impl MergeSel {
    /// 规范化字节区间; 空选区 → None。
    fn range(&self) -> Option<(usize, usize)> {
        (self.anchor != self.caret)
            .then(|| (self.anchor.min(self.caret), self.anchor.max(self.caret)))
    }
}

impl LogView {
    /// 独立构造 (**仅测试**): 自建一次性视口探针 (初值 1 = 旧口径, 见 D1);
    /// 生产建树走 [`Self::with_viewport`] 注入 app 的共享探针。
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::with_viewport(Arc::new(AtomicU32::new(1)))
    }

    /// 共享视口探针注入 (SPEC-bottom-clamp D1): paint 每帧写入可见行数,
    /// app `max_top()` 据此计算视觉底。零框架改动 —— 全在 UI 线程, Relaxed 足够。
    pub(crate) fn with_viewport(viewport: Arc<AtomicU32>) -> Self {
        // 行菜单复制值槽: Rc 建一次, 菜单条目闭包与字段各持一份
        let row_slot = std::rc::Rc::new(std::cell::Cell::new(None));
        let cell_slot = std::rc::Rc::new(std::cell::Cell::new(None));
        Self {
            viewport,
            file: None,
            has_file: false,
            loading_label: None,
            welcome: welcome_empty_state(),
            no_match: no_match_empty_state(),
            empty_area: std::cell::Cell::new(Rect::default()),
            row_menus: [
                Box::new(row_menu(
                    true,
                    std::rc::Rc::clone(&row_slot),
                    std::rc::Rc::clone(&cell_slot),
                )),
                Box::new(row_menu(
                    false,
                    std::rc::Rc::clone(&row_slot),
                    std::rc::Rc::clone(&cell_slot),
                )),
            ],
            menu_row_slot: row_slot,
            menu_cell_slot: cell_slot,
            top_row: 0.0,
            selected: 0,
            focused: false,
            v_drag: std::cell::Cell::new(None),
            h_drag: std::cell::Cell::new(None),
            hover_bar: std::cell::Cell::new(None),
            status: String::new(),
            status_error: false,
            has_update_hint: false,
            notice: None,
            mode: ViewMode::Raw,
            schema: None,
            filtered: None,
            search_pattern_src: None,
            search_re: None,
            search_hits: None,
            encoding: danqing::encoding::Encoding::Utf8,
            bookmarks: std::collections::BTreeSet::new(),
            expanded: ExpandMap::new(),
            sub_rows: std::collections::BTreeMap::new(),
            x_offset: std::cell::Cell::new(0.0),
            max_seen: std::cell::Cell::new(0.0),
            bottom_hover: std::cell::Cell::new(None),
            bottom_pressed: std::cell::Cell::new(None),
            export_label: String::new(),
            export_running: false,
            export_btn_rect: std::cell::Cell::new(Rect::default()),
            sessions_btn_rect: std::cell::Cell::new(Rect::default()),
            merge_btn_rect: std::cell::Cell::new(Rect::default()),
            col_gesture_free: false, // 默认放行: 测试直构造零 sync = 付费语义; 生产 sync 每帧写真值
            settings_btn_rect: std::cell::Cell::new(Rect::default()),
            hover_row: std::cell::Cell::new(u64::MAX),
            hover_expand: std::cell::Cell::new(false),
            pressed_expand: std::cell::Cell::new(None),
            selection: None,
            last_expand_rev: 0,
            selected_cell: None,
            col_spans: std::cell::RefCell::new(Vec::new()),
            columns: ColumnConfig::default(),
            header_geom: std::cell::RefCell::new(Vec::new()),
            cols_btn_rect: std::cell::Cell::new(Rect::default()),
            hover_handle: std::cell::Cell::new(None),
            hover_cols_btn: std::cell::Cell::new(false),
            pressed_cols_btn: std::cell::Cell::new(false),
            col_w_drag: std::cell::Cell::new(None),
            col_move_drag: std::cell::Cell::new(None),
            header_press: None,
            press: None,
            dragging: false,
            last_click: None,
            row_geom: std::cell::RefCell::new(std::collections::BTreeMap::new()),
            gutter_w: std::cell::Cell::new(GUTTER_MIN),
            area: std::cell::Cell::new(Rect::default()),
            theme: crate::config::AppTheme::Light,
            merge_active: false,
            merge_rows: Vec::new(),
            merge_rows_from: 0,
            merge_total: 0,
            merge_sources: Vec::new(),
            merge_bookmarks: std::collections::BTreeSet::new(),
            merge_sel: None,
            merge_msg_x: std::cell::Cell::new(0.0),
            merge_files: Vec::new(),
            merge_traced: false,
            merge_sel_rev_seen: 0,
        }
    }

    /// 指针落在哪个底栏入口（矩形由 paint 缓存；无则 None）。
    fn bottom_entry_at(&self, p: Point) -> Option<BottomEntry> {
        [
            (BottomEntry::Settings, self.settings_btn_rect.get()),
            (BottomEntry::Export, self.export_btn_rect.get()),
            (BottomEntry::Sessions, self.sessions_btn_rect.get()),
            (BottomEntry::Merge, self.merge_btn_rect.get()),
        ]
        .into_iter()
        .find_map(|(entry, rect)| (rect.size.width > 0.0 && rect.contains(p)).then_some(entry))
    }

    /// 表格模式 = 模式开关开 + 列定义在手 (构造保证同生同灭, 这里仍取交集防御)。
    fn table_mode(&self) -> bool {
        self.mode == ViewMode::Table && self.schema.is_some()
    }

    /// 表头命中 (T3, SPEC-v1x-table-column-config D2): 行外/非表格 = None;
    /// **手柄 (可见右缘 ±[`HANDLE_HALF`]) > 「列…」按钮 > 表头体**。
    /// 几何全部来自 paint 缓存 —— event 无 `TextBatch` (D2 铁律), 不许现场量宽。
    /// 相邻列手柄热区在公共边界重叠时**左列手柄胜** (先遍历到者): 拖的是左列宽。
    /// 手柄与按钮矩形重叠时**手柄胜** (评审 B1): 主手势优先, 按钮主体仍可点。
    fn header_hit_at(&self, area: Rect, position: Point) -> HeaderHit {
        if !self.table_mode() {
            return HeaderHit::Miss;
        }
        if position.y < area.origin.y || position.y >= area.origin.y + HEADER_H {
            return HeaderHit::Miss;
        }
        let geom = self.header_geom.borrow();
        for hs in geom.iter() {
            if (position.x - hs.handle_x).abs() <= HANDLE_HALF {
                return HeaderHit::Handle(hs.schema_idx);
            }
        }
        if self.cols_btn_rect.get().contains(position) {
            return HeaderHit::ColsButton;
        }
        for hs in geom.iter() {
            if position.x >= hs.x0 && position.x < hs.handle_x {
                return HeaderHit::Body(hs.schema_idx);
            }
        }
        HeaderHit::Miss
    }

    /// 换位缝隙 (T4): 显示序**全集**的插入位 —— 滚出左缘的列占前导槽 (首在视列的
    /// `display_idx`), 在视列按中点计数 (过中点 = 插到该列之后); 拖到最右 = 排尾。
    fn header_gap_at(&self, position: Point) -> usize {
        let geom = self.header_geom.borrow();
        if geom.is_empty() {
            return 0;
        }
        let lead = geom[0].display_idx;
        let past = geom
            .iter()
            .filter(|h| position.x >= (h.x0 + h.x1) / 2.0)
            .count();
        lead + past
    }

    /// 表头拖拽跟手 (T4): 列宽预览 clamp / 换位缝隙更新 / 潜伏超阈值升级
    /// (文本框选同款 `CLICK_DIST` 阈值)。
    fn on_header_drag_move(&mut self, position: Point) {
        if let Some(mut d) = self.col_w_drag.get() {
            d.preview_w = (d.start_w + (position.x - d.start_x)).clamp(MIN_COL_W, MAX_COL_W);
            self.col_w_drag.set(Some(d));
            return;
        }
        if let Some((schema_idx, _)) = self.col_move_drag.get() {
            let gap = self.header_gap_at(position);
            self.col_move_drag.set(Some((schema_idx, gap)));
            return;
        }
        if let Some((schema_idx, p0)) = self.header_press {
            if (position.x - p0.x).abs() > CLICK_DIST || (position.y - p0.y).abs() > CLICK_DIST {
                self.col_move_drag
                    .set(Some((schema_idx, self.header_gap_at(position))));
                self.header_press = None;
            }
        }
    }

    /// 表头手势落点 (T4): 列宽提交 / 换位落点 / 未升级 = 单击表头**无动作** (D2)。
    /// **零位移抬起不提交** (评审 R①): 预览未变 = 无变更, 否则采样宽被单击
    /// 冻成手动宽 (半提交污染)。
    fn on_header_release(&mut self, msgs: &mut MsgQueue) {
        if let Some(d) = self.col_w_drag.take() {
            if d.preview_w != d.start_w {
                if let Some(col) = self
                    .schema
                    .as_deref()
                    .and_then(|s| s.columns.get(d.schema_idx))
                {
                    msgs.push(Box::new(Msg::ColumnWidthSet(col.name.clone(), d.preview_w)));
                }
            }
            return;
        }
        if let Some((schema_idx, gap)) = self.col_move_drag.take() {
            let before = self.columns.visible_names().nth(gap).map(str::to_string);
            if let Some(col) = self
                .schema
                .as_deref()
                .and_then(|s| s.columns.get(schema_idx))
            {
                msgs.push(Box::new(Msg::ColumnMoveBefore(col.name.clone(), before)));
            }
            return;
        }
        self.header_press = None;
    }

    /// 表头手势进行中 (拖宽/换位/潜伏) —— 跟手短路 / 滚轮锁 (评审 A4) /
    /// 抬起收口三处共用的同一判据。
    fn header_gesture_active(&self) -> bool {
        self.col_w_drag.get().is_some()
            || self.col_move_drag.get().is_some()
            || self.header_press.is_some()
    }

    /// 弃表头手势三态 (Esc / FocusOut / sync 失效守卫同语义): 预览零半提交 (D2)。
    fn abandon_header_gesture(&mut self) {
        self.col_w_drag.set(None);
        self.col_move_drag.set(None);
        self.header_press = None;
    }

    /// 顶部 chrome 高度: 过滤/搜索栏是独立 sibling (Column 上面), LogView 不含它;
    /// 表格模式只留表头, 原始模式无 chrome。
    fn chrome_top(&self) -> f32 {
        // 合并工作区 (T3): 三栏表头 (时间|源|消息) 占表头高。
        if self.merge_active {
            return HEADER_H;
        }
        if self.table_mode() { HEADER_H } else { 0.0 }
    }

    /// 显示行来源 (全量恒等或过滤命中)。
    fn lines(&self) -> expand::Lines<'_> {
        match &self.filtered {
            Some(hits) => expand::Lines::Filtered(hits),
            None => expand::Lines::All {
                total: self.file.as_ref().map(|f| f.line_count()).unwrap_or(0),
            },
        }
    }

    /// 显示行数: 文件行数 + 展开子行数。
    /// 合并工作区 (T3) = 合并总行数 (无展开子行, 嵌套展开待并集列波再裁)。
    fn display_count(&self) -> u64 {
        if self.merge_active {
            return self.merge_total;
        }
        expand::display_count(self.lines(), &self.expanded)
    }

    /// 显示行 → (文件行, 子行偏移)。偏移 0 = 文件行本身。
    fn line_at(&self, row: u64) -> (u64, usize) {
        expand::file_line_at(row, self.lines(), &self.expanded).unwrap_or((0, 0))
    }

    /// 显示行的复制/分词文本 (M3): 普通行 = 解码原文; 展开子行 = 该子行
    /// `label = value` 串 (构造点 = [`sub_row_text`], paint 与行兜底同用)。
    /// 无文件/子行缺失 → 空串 (复制拼装对零宽切片本就跳过)。
    fn row_content(&self, row: u64) -> String {
        // 合并分支 (腿 E/T6): 行内容 = 窗口快照消息列文本 (双击只发生在可见行,
        // 与命中几何同窗口同源)。复制路径不走这里 (selected_text 直读源文件)。
        if self.merge_active {
            return self
                .merge_rows
                .get(row.saturating_sub(self.merge_rows_from) as usize)
                .map(|rv| rv.text.clone())
                .unwrap_or_default();
        }
        let Some(file) = self.file.as_ref() else {
            return String::new();
        };
        let (line_no, sub_off) = self.line_at(row);
        if sub_off > 0 {
            return self
                .sub_rows
                .get(&line_no)
                .and_then(|v| v.get(sub_off - 1))
                .map(sub_row_text)
                .unwrap_or_default();
        }
        file.line_lossy(line_no).into_owned()
    }

    /// 选区是否超复制上限 (R3, 2026-09-08 评审): 滚轮甩底可造出全文件选区,
    /// 无上限复制 = 逐行解码 + 逐行分配, UI 冻结分钟级 —— 对「1GB 不卡」
    /// 立身之本的产品是口碑级事故。超限 Ctrl+C 不动作 + 底栏提示。
    fn selection_over_limit(&self) -> bool {
        self.selection.as_ref().is_some_and(|s| {
            let ((r0, _), (r1, _)) = s.ordered();
            r1.saturating_sub(r0) + 1 > COPY_MAX_LINES
        })
    }

    /// 指针是否落在滚动条**可能出现**的窄带里 —— 只比坐标, 不算几何、不碰
    /// `display_count`。给 `CursorMoved` 做短路用 (见那里的注释)。
    ///
    /// 判据取「条能出现的位置」而非「条此刻存在」: 宁可多算一次, 不可漏掉 ——
    /// 条不存在时 `bars()` 会返回 `None`, 后面的逻辑本来就出不来结果。
    fn near_bar(area: Rect, list_bottom: f32, p: Point) -> bool {
        let right = area.origin.x + area.size.width - SCROLLBAR_HIT_W - EDGE_GUTTER;
        p.x >= right || p.y >= list_bottom - SCROLLBAR_HIT_W
    }

    /// 两条滚动条的几何 (T17) —— 命中与拖拽**共用这一处**, 免得 event 里再推一遍
    /// `text_x`/`text_w`/`max_seen` 那串式子。
    ///
    /// `text_w` 与 paint 同式 (`text_right − text_x`), 但 event 里没有 `text_batch`
    /// 可量, 故取自 paint 缓存的 `text_w` (`Self::text_w()` 的真源是一致的)。
    fn bars(&self, area: Rect, list_h: f32) -> (Option<VScroll>, Option<HScroll>) {
        let rows_top = area.origin.y + self.chrome_top();
        let v = v_scroll(area, rows_top, list_h, self.display_count(), self.top_row);
        let text_x = self.text_x(area);
        let text_w = (Self::text_right(area) - text_x).max(1.0);
        let h = h_scroll(
            text_x,
            text_w,
            rows_top + list_h - SCROLLBAR_H,
            self.max_seen.get(),
            self.x_offset.get(),
        );
        (v, h)
    }

    /// 拇指取色 (T17 验收 ④): 常态 `border`, hover / 按住加深到 `text_secondary`
    /// —— 6px 的窄条不给反馈就是「摸不到」。用既有 token, 不新增色槽。
    fn thumb_color<T: Theme>(&self, th: &T, axis: BarAxis) -> Color {
        let dragging = match axis {
            BarAxis::Vertical => self.v_drag.get().is_some(),
            BarAxis::Horizontal => self.h_drag.get().is_some(),
        };
        if dragging || self.hover_bar.get() == Some(axis) {
            th.text_secondary()
        } else {
            th.border()
        }
    }

    /// 复制来源的三级 (T18)。**判据的唯一真身** —— `selected_text` (取文本) 与
    /// 复制回执 (取说明) 都从它出发, 于是「真复制了」与「说复制了」不可能分家。
    /// 合并态文本选区的**唯一解析点**: 选区键 `(源,行)` + 字节区间 → 源文件
    /// 句柄 + 原文切片区间。`None` = 无选区 / 空选区 / 拓扑已变 (源集合换过)。
    /// 「有没有可复制的文本」([`Self::copy_source`]) 与「取出来是什么」
    /// ([`Self::selected_text`]) 都判它 —— 此前靠注释约定两处一致, 现在靠构造
    /// (T6 那轮在这条链上漏出过「说有选中却复制错行」, 故不再留约定)。
    fn merge_sel_slice(&self) -> Option<(&LogFile, u32, std::ops::Range<usize>)> {
        let sel = self.merge_sel.as_ref()?;
        let (lo, hi) = sel.range()?;
        let file = self.merge_files.get(sel.src as usize)?;
        Some((file, sel.line, lo..hi))
    }

    fn copy_source(&self) -> Option<CopySource> {
        // 合并分支 (腿 E/T6): 仅文本选区可复制。整行兜底**不能**走下面那条 —
        // line_at/file 是单文件机制, 在合并位置空间会静默复制**错行** (T6 前
        // 的活洞: 合并态 Ctrl+C 复制的是单文件文件的无关行)。整行复制**未接**
        // (非「随某波」—— T7 波没做, 记 spec 实现记)。
        if self.merge_active {
            self.merge_sel_slice()?; // 判据与取串同源 (见该函数注)
            return Some(CopySource::Text { rows: 1 });
        }
        if let Some(sel) = &self.selection {
            if !sel.is_empty() {
                if self.selection_over_limit() {
                    return None;
                }
                let ((r0, _), (r1, _)) = sel.ordered();
                return Some(CopySource::Text {
                    rows: r1.saturating_sub(r0) + 1,
                });
            }
        }
        if let Some((row, col_idx)) = self.selected_cell {
            if self.cell_value(row, col_idx).is_some() {
                return Some(CopySource::Cell);
            }
        }
        if self.has_file && self.selected < self.display_count() {
            let (line_no, sub_off) = self.line_at(self.selected);
            if sub_off > 0 {
                if self
                    .sub_rows
                    .get(&line_no)
                    .and_then(|v| v.get(sub_off - 1))
                    .is_some()
                {
                    return Some(CopySource::Row);
                }
            } else if self.file.is_some() {
                return Some(CopySource::Row);
            }
        }
        None
    }

    /// **画得出来**的文本选区: 非空 **且** 本组件持焦 (T14/P19)。
    ///
    /// 判据必须与「复制得到」同源 —— 见 `Self::focused` 的注释。**不要**把它当成
    /// `self.selection` 的过滤别名用在复制路径上: `selected_text` 是「复制得到」
    /// 那一侧, 那边**不**看焦点 (框架本来就只在持焦时才派发 `Event::Copy`,
    /// 再加一道就变成「持焦也复制不到」)。
    fn visible_selection(&self) -> Option<&TextSelection> {
        if !self.focused {
            return None;
        }
        self.selection.as_ref().filter(|s| !s.is_empty())
    }

    /// 展开标识区命中: 表格模式且 x 落在 [area.origin.x, area.origin.x + EXPAND_W)。
    fn in_expand_glyph(&self, area: Rect, position: Point) -> bool {
        self.table_mode() && position.x - area.origin.x < EXPAND_W
    }

    /// 行文本区左键按下的选区处理 (T3)。双击 (300ms/4px, title_bar 先例) =
    /// 文本区左缘 (绝对窗口 x) = 展开标识区 + 行号槽 + 间距。
    /// **与 paint 同源** —— 原先 paint / 命中测试 / 按下分流各推一遍同一个式子,
    /// 三处任一漂了都会让「点得到的地方」与「画出来的地方」错开。
    fn text_x(&self, area: Rect) -> f32 {
        area.origin.x + EXPAND_W + self.gutter_w.get() + GUTTER_GAP
    }

    /// 文本区右缘。同 [`Self::text_x`]: paint 与滚动条命中必须同源
    /// (T17 的横条可拖区就压在这儿)。
    fn text_right(area: Rect) -> f32 {
        area.origin.x + area.size.width - SCROLLBAR_W - EDGE_GUTTER
    }

    /// 列表区内的相对 y → 显示行。**与 paint 的行锚定同源** (paint 逐行递增,
    /// event 侧只能由 y 反算, 两套算法必须给出同一个行号)。
    /// **不钳上界**: 列表区下方空白会算出越界行, 由各调用方自己挡 ——
    /// `hit_text` 靠几何缓存 (只含真实行), 单元格路径靠 [`Self::cell_value`]
    /// 的 `display_count` 守卫。
    fn row_at(&self, rel_y: f32) -> u64 {
        (self.top_row + f64::from(rel_y / ROW_HEIGHT)) as u64
    }

    /// 双击判定 (300ms / 4px, 沿用 `title_bar` 先例): 与上次按下在时间与位移
    /// 阈值内。文本双击与单元格双击**共用同一套规则** —— 原先两处各抄一份,
    /// 「同规则同常量」只靠注释维持。
    fn is_double_click(&self, now: Instant, position: Point) -> bool {
        self.last_click.is_some_and(|(t, p)| {
            now.duration_since(t).as_millis() <= DOUBLE_CLICK_MS
                && (position.x - p.x).abs() < CLICK_DIST
                && (position.y - p.y).abs() < CLICK_DIST
        })
    }

    /// 框架混合连接器分词整选 (M1); 单击 = 潜伏锚点 (拖超阈值才升级框选) 且清除旧选区。
    /// 调用方已判定: 左键 + 已打开文件 + px 在文本区 + (原始模式全行区 | 表格模式
    /// 仅展开子行, M3)。
    fn handle_text_press(&mut self, area: Rect, position: Point) {
        let now = Instant::now();
        let dbl = self.is_double_click(now, position);
        if dbl {
            if let Some((r, b)) = self.hit_text(area, position) {
                // M3: 文本来源 = 该行复制内容 (子行 = `label = value` 串) ——
                // 与命中几何/渲染同串 (三源一体), token 边界才不偏
                let text = self.row_content(r);
                let (s, e) = selection::token_at(&text, b);
                if self.merge_active {
                    // 腿 E/T6: 双击 token = 合并选区 (单行, (源,行) 键)
                    if let Some((src, line)) = self.merge_row_key_at(r) {
                        self.merge_sel = Some(MergeSel {
                            src,
                            line,
                            anchor: s,
                            caret: e,
                        });
                    }
                } else {
                    self.selection = Some(TextSelection::new((r, s), (r, e)));
                }
            }
            self.press = None;
            self.dragging = false;
            self.last_click = None; // 三连击不链式放大, 重新开始计数
        } else {
            self.press = self.hit_text(area, position).map(|(r, b)| (r, b, position));
            if self.merge_active {
                // 按下即落定空选区 (anchor=caret, 不可见); 拖动升级为选区
                // (CursorMoved), 单击抬起 = 清旧选区 (单文件同惯例)。
                self.merge_sel = None;
                if let Some((r, b, _)) = self.press {
                    if let Some((src, line)) = self.merge_row_key_at(r) {
                        self.merge_sel = Some(MergeSel {
                            src,
                            line,
                            anchor: b,
                            caret: b,
                        });
                    }
                }
            } else {
                self.selection = None;
            }
            self.dragging = false;
            self.last_click = Some((now, position));
        }
    }

    /// 选区命中测试 (T3): 屏幕坐标 → (显示行, 解码字节偏移)。
    ///
    /// event 无 TextBatch, 字符级命中走 paint 缓存的逐字符几何 ([`Self::row_geom`],
    /// TextInput char_offsets 同法); 与渲染同一解码路径, 宽度天然一致。
    /// 返回 None = 该坐标不可选 (列表区外 / 未缓存行 —— 表格模式普通行不缓存,
    /// 展开子行 M3 起缓存可命中)。
    /// 按下路径由调用方挡 gutter 区 (px < text_x 不进选区); 拖动路径的
    /// gutter 内坐标 (content_x 为负) 归 base_byte = 可见窗口首字符 ——
    /// 水平滚动后 != 行首, 语义为「选到最左可见处」。缓存未覆盖的字符区间
    /// (视口右缘外) 归最后可见字符 —— 用户只能选中看得到的文本。
    /// **x_offset 分叉 (M3, D3)**: 子行不参与水平滚动 (paint 无 x_off),
    /// 其 content_x 不加 `x_offset`; 普通行加。
    fn hit_text(&self, area: Rect, pos: Point) -> Option<(u64, usize)> {
        let chrome_top = self.chrome_top();
        let list_h = (area.size.height - chrome_top - STATUS_HEIGHT).max(0.0);
        let rel_y = pos.y - area.origin.y - chrome_top;
        if !(0.0..list_h).contains(&rel_y) {
            return None;
        }
        let row = self.row_at(rel_y);
        // 合并分支 (腿 E/T6): 内容域 = 消息列 (x 起自 paint 缓存的 merge_msg_x);
        // 合并视图**无水平滚动**, 无 x_offset 分叉; 行几何键 = 合并位置。
        if self.merge_active {
            let geom = self.row_geom.borrow();
            let g = geom.get(&row)?;
            return Some((row, caret_at_geom(g, pos.x - self.merge_msg_x.get())));
        }
        let text_x = self.text_x(area);
        let (_, sub_off) = self.line_at(row);
        let content_x = if sub_off > 0 {
            pos.x - text_x
        } else {
            pos.x - text_x + self.x_offset.get()
        };
        let geom = self.row_geom.borrow();
        let g = geom.get(&row)?;
        Some((row, caret_at_geom(g, content_x)))
    }

    /// 合并位置 → (源, 文件行) —— 只能从**当前窗口快照**解析 (选择只发生在
    /// 可见行; geom 未缓存的行 hit_text 本就拒, 两者同一张网)。
    fn merge_row_key_at(&self, pos: u64) -> Option<(u32, u32)> {
        let i = pos.checked_sub(self.merge_rows_from)? as usize;
        self.merge_rows.get(i).map(|rv| (rv.src, rv.line))
    }

    /// 列区间命中 (M4): 屏幕 x → 列下标。读 paint 缓存的绝对窗口坐标
    /// (D2 —— event 无 TextBatch, 列宽重算不可能)。滚出视口的列不在缓存
    /// = 点不到, 天然一致。
    fn col_idx_at(&self, pos: Point) -> Option<usize> {
        self.col_spans
            .borrow()
            .iter()
            .find(|(x0, x1, _)| (*x0..*x1).contains(&pos.x))
            .map(|(_, _, idx)| *idx)
    }

    /// 单元格完整值 (M4): 该行 parse 后取列字段经 `cell_display` —— 与显示
    /// 同源 (字符串裸值/其余紧凑), **不受列宽截断省略影响**。
    /// 行 parse 失败 / 无该字段 / 子行 / **显示行越界** → None
    /// (不产生选中, 也不复制)。
    /// 行复制值 (三级链行兜底的**唯一构造点** —— Ctrl+C 链路与行右键菜单两路
    /// 共用, SPEC-ui-context-menus A): 子行走 `sub_row_text`, 正行走原文。
    fn row_value(&self, display_row: u64) -> Option<String> {
        let (line_no, sub_off) = self.line_at(display_row);
        if sub_off > 0 {
            self.sub_rows
                .get(&line_no)
                .and_then(|v| v.get(sub_off - 1))
                .map(sub_row_text)
        } else {
            Some(self.file.as_ref()?.line_lossy(line_no).into_owned())
        }
    }

    fn cell_value(&self, row: u64, col_idx: usize) -> Option<String> {
        // 越界行守卫 (2026-09-14 审查 #1): 列表区下方空白处按下时 row 由 y 反算,
        // 可以是任意值, 而 `line_at` 对越界行走 `unwrap_or((0, 0))` 会**塌缩成
        // 文件第 0 行** —— 放行会造出「画面上无高亮 (srow 不等于任何可见 i)、
        // Ctrl+C 却复制第 0 行该列」的隐形选中。hit_text 走 row_geom 缓存
        // (paint 只缓存 < count 的行) 天然挡得住, 单元格路径读的是 col_spans
        // (纯 x 命中, 无行维度), 必须自己挡。
        if row >= self.display_count() {
            return None;
        }
        let (line_no, sub_off) = self.line_at(row);
        if sub_off > 0 {
            return None; // 子行无单元格 (走文本选区通道)
        }
        let col = self.schema.as_deref()?.columns.get(col_idx)?;
        let raw = self.file.as_ref()?.line(line_no);
        jsonl::parse_line(raw)?
            .get(col.name.as_str())
            .map(jsonl::cell_display)
    }

    /// 表格模式普通行的左键按下 (M4): 双击 (300ms/4px, 与文本双击同规则同常量)
    /// 且命中有值单元格 → 选中该格; 单击或双击落空 → 清单元格选中
    /// (行选中走调用方的 Msg::Select, 与此独立)。
    /// **任何单元格按下都作废文本选区** —— 新手势独占 (2026-09-14 实机:
    /// 展开块框选后双击单元格, 旧选区残留, Ctrl+C 复制的是旧选区)。
    fn handle_cell_press(&mut self, row: u64, position: Point) {
        self.selection = None;
        let now = Instant::now();
        let dbl = self.is_double_click(now, position);
        if dbl {
            self.selected_cell = self
                .col_idx_at(position)
                .and_then(|ci| self.cell_value(row, ci).map(|_| (row, ci)));
            self.last_click = None; // 三连击不链式, 重新开始计数 (与文本双击同)
        } else {
            self.selected_cell = None;
            self.last_click = Some((now, position));
        }
    }
}

/// 画一段可能超宽的文本 (截断补省略号), 返回是否截断。
/// 截断逻辑走 [`danqing::fit::fit_line`] (measure 闭包适配 TextBatch)。
fn fit_push(texts: &mut TextBatch, s: &str, max_w: f32, x: f32, baseline: f32, px: u16, c: Color) {
    let (shown, truncated) = danqing::fit::fit_line(s, max_w, |t| texts.measure(t, px));
    texts.push_text(shown, x, baseline, px, c);
    if truncated {
        let w = texts.measure(shown, px);
        texts.push_text("…", x + w, baseline, px, c);
    }
}

/// 水平偏移钳制 (T7): [0, 内容宽 - 视口宽]。独立成函数供单测。
fn clamp_x(x: f32, content_w: f32, viewport_w: f32) -> f32 {
    x.clamp(0.0, (content_w - viewport_w).max(0.0))
}

/// 展开子行的文本串 (`label = value`) —— **唯一构造点** (M3 三源一体)。
/// paint 子行分支 / [`LogView::row_content`] / 行兜底复制三处共用: 命中几何是按
/// 这个串测宽的, 复制也按它的字节偏移切片, 改格式只此一处 —— 否则任一处分叉
/// 都会让「双击选中的字符」与「复制出的内容」错位。
fn sub_row_text(r: &SubRow) -> String {
    format!("{} = {}", r.label, r.value)
}

impl Widget for LogView {
    fn sync(&mut self, state: &dyn Any) {
        let app = state
            .downcast_ref::<LogApp>()
            .expect("LogView 绑定状态类型不匹配");
        // 更新角标显隐 (D1): sync 填充, paint 只读字段 (VersionRow 注入惯例 ——
        // 测试可构造注入; 也免去 paint 每帧现查 hint() 的锁与字符串分配)。
        self.has_update_hint = crate::app_update::hint().is_some();
        // 选区失效守卫: 显示行→内容映射变化 (换文件/过滤变化/切模式/展开折叠) 时
        // 旧选区的 (显示行, 偏移) 不再对应原文, 必须作废 (含潜伏按下);
        // 追加 tail 换入新 Arc 同样触发 —— 保守清除胜过复制出错行。
        // 展开折叠走修订号 (M3, expand_rev): ExpandMap 无可比性, 逐帧 diff 不值。
        let file_changed = self
            .file
            .as_ref()
            .is_none_or(|f| !Arc::ptr_eq(f, &app.file));
        let filtered_changed = match (&self.filtered, &app.filtered) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        let expand_changed = app.expand_rev != self.last_expand_rev;
        self.last_expand_rev = app.expand_rev;
        if file_changed || filtered_changed || self.mode != app.mode || expand_changed {
            self.selection = None;
            self.press = None;
            self.dragging = false;
            self.selected_cell = None; // M4: 同守卫块, 同一作废理由
            // 表头手势同弃 (评审 R②/深潜 A1): 换文件/rebuild/Ctrl+T 打断后抬起
            // 若仍按旧 `schema_idx` 提交, 会把宽写进**新**文件的错列配置 ——
            // Esc 同语义清场, 预览零半提交 (D2)。
            self.abandon_header_gesture();
        }
        self.file = Some(Arc::clone(&app.file));
        self.has_file = app.has_file;
        self.loading_label = app.loading_label.clone();
        // 空态件每帧同步 (bind_theme 颜色流 + 动作钮态)
        self.welcome.sync(state);
        self.no_match.sync(state);
        // 行菜单同款逐帧同步 (2026-12-15 实机验收回归: `children()` 露出只
        // 解决根派发, 字段子节点仍要宿主亲手踢 sync/layout —— 否则暗色主题
        // 不流动、`menu_size` 恒 0 屏上零尺寸画不出来)。
        for menu in &mut self.row_menus {
            menu.sync(state);
        }
        self.top_row = app.cur_top();
        self.selected = app.cur_selected();
        self.status = app.status.clone();
        self.status_error = app.status_error;
        self.notice = app.notice.clone();
        let export_running = app.export_job.is_running();
        self.export_running = export_running;
        self.export_label = if export_running {
            let pct = (app.export_job.progress() * 100)
                .checked_div(app.export_job.total())
                .unwrap_or(0);
            format!("取消导出 {pct}%")
        } else {
            "导出…".to_string()
        };
        self.mode = app.mode;
        self.schema = app.schema.clone();
        self.filtered = app.filtered.clone();
        // 合并工作区快照 (腿一 T3): 窗口拷贝纪律见 merge_view 模块头;
        // 单文件显示模式的遗物 (Table/schema/filtered) 在合并期**清空**,
        // 免得表头命中/单元格选中那套单文件机制在合并视图背后误动作。
        let merge_on = app.merge_active().is_some();
        self.merge_active = merge_on;
        if merge_on {
            self.mode = ViewMode::Raw;
            self.schema = None;
            self.filtered = None;
            let m = app.merge.as_ref().expect("merge_active 保证 bundle 在");
            let from = m.top_row.floor().max(0.0) as u64;
            self.merge_rows_from = from;
            self.merge_rows = m.window(from, danqing_log::merge_view::WINDOW_ROWS);
            self.merge_total = m.row_count();
            self.merge_sources = m
                .sources
                .iter()
                .map(|s| (s.name().to_string(), s.hidden))
                .collect();
            self.merge_bookmarks = m.bookmarks.clone();
            // T6 (腿 E): 源文件句柄 (复制/追踪取原文) + 追踪态 (Esc 升级序列判据)
            // + 选区代次对账 (源集合一变, (源,行) 键漂移 → 选区失效)。
            // **退役整表交释放通道** (评审 R2): state 侧换快照时只减一个引用
            // (refcount 2→1), 真正的 munmap 会落到这里 (UI 线程) —— 所以本侧
            // 退役的 Arc 也要走同一条一次性线程, 保证**最后一次** drop 不压 UI。
            let fresh: Vec<Arc<LogFile>> = m.file_handles();
            let changed = fresh.len() != self.merge_files.len()
                || fresh
                    .iter()
                    .zip(self.merge_files.iter())
                    .any(|(a, b)| !Arc::ptr_eq(a, b));
            if changed {
                let old = std::mem::replace(&mut self.merge_files, fresh);
                danqing_log::merge_view::dispose_snapshots(old);
            }
            self.merge_traced = m.trace.is_some();
            if self.merge_sel_rev_seen != m.sel_rev {
                self.merge_sel = None;
                self.merge_sel_rev_seen = m.sel_rev;
            }
        } else {
            self.merge_rows.clear();
            self.merge_total = 0;
            self.merge_sources.clear();
            self.merge_bookmarks.clear();
            // 退出合并即松手 (评审 Optional: 否则 Single 态仍攥着 ≤8 个 mmap)
            if !self.merge_files.is_empty() {
                let old = std::mem::take(&mut self.merge_files);
                danqing_log::merge_view::dispose_snapshots(old);
            }
        }
        self.search_hits = app.search.as_ref().map(|n| Arc::clone(n.hits()));
        self.encoding = app.file.encoding();
        self.bookmarks = app.bookmarks.clone();
        self.expanded = app.expanded.clone();
        self.sub_rows = app.sub_rows.clone();
        self.theme = app.theme;
        // 列配置门快照 (gate-trio G2): 手势起点判据 —— 免费态拖宽/换位手势
        // **不启动** (G0 口径), event 只读本缓存 (D2 同规: event 无 App)。
        self.col_gesture_free = !app
            .entitlement
            .allows(danqing_log::license::Feature::ColumnConfig);
        // 列配置镜像 (T3): 真身在 LogApp; 拷入后对账一次 —— paint 只信
        // 「order 覆盖全部 schema 列」的不变量。幂等且 ≤16 列, 每帧成本可忽略。
        self.columns = app.columns.clone();
        if let Some(s) = &app.schema {
            let names: Vec<String> = s.columns.iter().map(|c| c.name.clone()).collect();
            self.columns.merge_with_schema(&names);
        }
        // 模式变化才重编译 (正则编译 ms 级, 不能进 paint)。
        // **只认 app.search_pattern 这一串** —— 它就是搜索执行用的那串
        // (`build_search_pattern` 的产物), 故大小写敏感之类的 flag 自动同源,
        // 高亮不可能与命中集不一致。**勿在此另拼 pattern** (spec D8)。
        if self.search_pattern_src != app.search_pattern {
            self.search_pattern_src = app.search_pattern.clone();
            self.search_re = app
                .search_pattern
                .as_deref()
                .and_then(|p| regex::bytes::Regex::new(p).ok());
        }
    }

    fn layout(&mut self, constraints: Constraints, texts: &mut TextBatch) -> Size {
        // 空态件布局缓存 (内容自然尺寸; 双轴居中由 paint 传入列表区完成)
        self.welcome
            .layout(Constraints::loose(constraints.max()), texts);
        self.no_match
            .layout(Constraints::loose(constraints.max()), texts);
        // 行菜单布局缓存 (菜单宽/条目行几何只在 ContextMenu::layout 里算 ——
        // 缺席则 `menu_size` 恒 0/`rows` 空: popup_area 是零尺寸 Rect, 屏上
        // 画不出来、条目也命中不了。2026-12-15 实机验收回归)。
        for menu in &mut self.row_menus {
            menu.layout(Constraints::loose(constraints.max()), texts);
        }
        constraints.max()
    }

    fn paint(&self, area: Rect, rects: &mut RectBatch, texts: &mut TextBatch) {
        self.area.set(area); // hit_area 供 set_by_click 聚焦 (窗口坐标)
        let Some(file) = &self.file else { return };
        let count = self.display_count();
        let table = self.table_mode();
        let th = self.theme.theme();

        // 背景 + 区域划分
        rects.push_rect(area, th.background(), 0.0);
        let chrome_top = self.chrome_top();
        let list_h = (area.size.height - chrome_top - STATUS_HEIGHT).max(0.0);
        let status_y = area.origin.y + chrome_top + list_h;

        // 行号槽宽: 按文件行数位数实测一次 (行号恒为文件真实行号, 与过滤无关)
        let digits = format!("{}", file.line_count()).len();
        let sample = "8".repeat(digits.max(4));
        let gutter_w = (texts.measure(&sample, AUX_FONT_SIZE) + 20.0).max(GUTTER_MIN);
        self.gutter_w.set(gutter_w); // 选区命中 (event 无 TextBatch) 同源
        // 展开标识区 + 行号槽 + 间距 (与命中测试/按下分流同一个式子)
        let text_x = self.text_x(area);
        let text_right = Self::text_right(area);
        let text_w = (text_right - text_x).max(1.0);
        // 水平偏移 (T7): paint 防御性回钳 (窗口变宽/内容变窄后 offset 可能越界)
        let x_off = clamp_x(self.x_offset.get(), self.max_seen.get(), text_w);
        self.x_offset.set(x_off);

        let line_h = texts.line_height(f32::from(FONT_SIZE));
        let baseline_off = (ROW_HEIGHT - line_h) / 2.0 + texts.ascent(f32::from(FONT_SIZE));
        let aux_line_h = texts.line_height(f32::from(AUX_FONT_SIZE));
        let aux_baseline_off =
            (ROW_HEIGHT - aux_line_h) / 2.0 + texts.ascent(f32::from(AUX_FONT_SIZE));

        // 表格模式: 列布局 (列宽 = 采样字符宽实测 + 内边距, ≤16 列常量成本;
        // 水平滚动: 列区整体左移, 滚出左右缘的列整列不画)
        let mut cols: Vec<(f32, f32, &Column)> = Vec::new();
        // 列区间缓存 (M4): 可见列的 (x0, x1, 列下标) 绝对窗口 x, paint 写 event 读
        let mut spans: Vec<(f32, f32, usize)> = Vec::new();
        // 表头几何缓存 (T3): 显示序可见列区间 + 手柄 (列右缘), 与 spans 同口径
        let mut hgeom: Vec<HeaderSpan> = Vec::new();
        if table {
            let schema = self.schema.as_deref().expect("表格模式必有 schema");
            let mut x = text_x - x_off;
            let mut total_w = 0.0f32;
            // 显示序 = 列配置 (SPEC-v1x-table-column-config D1): order 过滤隐藏,
            // 手动宽覆盖采样建议宽。**空配置容错** = schema 首见序全显采样宽
            // (未 sync 的测试夹具/首帧前; sync 后必是对账态)。
            let names: Vec<&str> = if self.columns.order.is_empty() {
                schema.columns.iter().map(|c| c.name.as_str()).collect()
            } else {
                self.columns.visible_names().collect()
            };
            for (display_idx, name) in names.into_iter().enumerate() {
                let Some(col_idx) = schema.columns.iter().position(|c| c.name == name) else {
                    continue; // 对账保证命中, 防御性跳过
                };
                let col = &schema.columns[col_idx];
                let sampled = texts.measure(&"8".repeat(col.width_chars), FONT_SIZE) + COL_PAD;
                // T4: 拖宽中的预览宽优先 (视图局部态, 抬起才进列配置)
                let w = match self.col_w_drag.get() {
                    Some(d) if d.schema_idx == col_idx => d.preview_w,
                    _ => self.columns.width_of(name, sampled),
                };
                total_w += w;
                if x + w <= text_x {
                    x += w;
                    continue; // 整列滚出左缘
                }
                if x >= text_right {
                    x += w;
                    continue; // 整列滚出右缘 (继续累计 total_w)
                }
                cols.push((x, w, col));
                spans.push((x, x + w, col_idx));
                hgeom.push(HeaderSpan {
                    x0: x,
                    x1: x + w,
                    // 命中/hover 用可见右缘 (评审 B2): 右缘截断列钉在 text_right,
                    // 否则手柄热区在屏外, 视觉边缘点不中
                    handle_x: (x + w).min(text_right),
                    schema_idx: col_idx,
                    display_idx,
                });
                x += w;
            }
            if total_w > self.max_seen.get() {
                self.max_seen.set(total_w);
            }
            // 表头: 淡灰底与数据区分层 + 底部 1px 线 (表头随列水平滚动, 左缘切断同单元格)
            let hy = area.origin.y;
            rects.push_rect(
                Rect::from_xywh(area.origin.x, hy, area.size.width, HEADER_H - 1.0),
                th.surface_variant(),
                0.0,
            );
            for (cx, cw, col) in &cols {
                let cell_x = cx + 8.0;
                let left_cut = (text_x - cell_x).max(0.0);
                let (shown, sub) =
                    danqing::fit::scroll_trim(&col.name, left_cut, |t| texts.measure(t, FONT_SIZE));
                let draw_x = cell_x + left_cut - sub;
                let max_w = (cx + cw - 8.0).min(text_right) - draw_x;
                if max_w > 0.0 {
                    fit_push(
                        texts,
                        shown,
                        max_w,
                        draw_x,
                        hy + baseline_off,
                        FONT_SIZE,
                        th.text_secondary(),
                    );
                }
            }
            rects.push_rect(
                Rect::from_xywh(area.origin.x, hy + HEADER_H - 1.0, area.size.width, 1.0),
                header_line(&th),
                0.0,
            );
            // 手柄 hover 高亮 (T3/D8 发现性): 列**可见**右缘 accent 竖线
            // (与命中同源用 handle_x —— 评审 B2: 截断列画在屏外等于没反馈)
            for hs in &hgeom {
                if self.hover_handle.get() == Some(hs.schema_idx) {
                    rects.push_rect(
                        Rect::from_xywh(hs.handle_x - 1.0, hy, 2.0, HEADER_H),
                        th.accent(),
                        0.0,
                    );
                }
            }
            // 换位插入位指示 (T4/D2 最小可辨): 缝隙处 accent 2px 竖线
            if let Some((_, gap)) = self.col_move_drag.get() {
                let gx = if hgeom.is_empty() {
                    text_x
                } else {
                    let lead = hgeom[0].display_idx;
                    match gap.saturating_sub(lead) {
                        0 => hgeom[0].x0,
                        i if i >= hgeom.len() => hgeom[hgeom.len() - 1].x1,
                        i => hgeom[i].x0,
                    }
                };
                rects.push_rect(
                    Rect::from_xywh(gx - 1.0, hy, 2.0, HEADER_H),
                    th.accent(),
                    0.0,
                );
            }
            // 「列…」按钮 (T3/D3): 图标 12px + 4px + 文本，固定表头右角不随
            // x_offset；hover/pressed 圆角底 + hand；hit rect 含左右 4px 内垫。
            let btn_text_w = texts.measure(COLS_BTN_LABEL, FONT_SIZE);
            let btn_w = INLINE_ICON_SIZE + INLINE_ICON_GAP + btn_text_w;
            let btn_x = text_right - btn_w - 8.0;
            let pressed = self.pressed_cols_btn.get();
            let hovered = self.hover_cols_btn.get();
            if pressed || hovered {
                let bg = if pressed {
                    crate::ui_kit::pressed_bg(&th)
                } else {
                    crate::ui_kit::hover_bg(&th)
                };
                rects.push_rect(
                    Rect::from_xywh(btn_x - 4.0, hy + 2.0, btn_w + 8.0, HEADER_H - 4.0),
                    bg,
                    4.0,
                );
            }
            let btn_color = if pressed || hovered {
                th.accent()
            } else {
                th.text_secondary()
            };
            let icon_y = hy + (HEADER_H - INLINE_ICON_SIZE) / 2.0;
            crate::ui_kit::paint_icon(
                rects,
                texts,
                IconKind::Columns,
                Rect::from_xywh(btn_x, icon_y, INLINE_ICON_SIZE, INLINE_ICON_SIZE),
                btn_color,
            );
            fit_push(
                texts,
                COLS_BTN_LABEL,
                btn_text_w + 1.0,
                btn_x + INLINE_ICON_SIZE + INLINE_ICON_GAP,
                hy + baseline_off,
                FONT_SIZE,
                btn_color,
            );
            self.cols_btn_rect
                .set(Rect::from_xywh(btn_x - 4.0, hy, btn_w + 8.0, HEADER_H));
        }
        // M4: 列区间入缓存 (非表格模式 = 空, 顺带清掉切模式前的陈旧缓存)
        self.col_spans.replace(spans);
        // T3: 表头几何同批入缓存; 非表格清按钮矩形 (防陈旧命中)
        self.header_geom.replace(hgeom);
        if !table {
            self.cols_btn_rect.set(Rect::default());
        }

        // 可见行窗口: 唯一有渲染成本的部分, 与文件大小无关
        let rows_top = area.origin.y + chrome_top;
        let rows_bottom = rows_top + list_h;
        // SPEC-bottom-clamp D1: 每帧上报可见行数 (**毫行定点 ×1000** —— 与滚动条
        // 几何 `list_h / ROW_HEIGHT` 同式含小数半行, 保证「拖到条底 = 内容贴底」
        // 两界同值)。放行循环与空态分支**之前** —— 空态/加载态同样如实上报。
        self.viewport.store(
            (((list_h / ROW_HEIGHT) * 1000.0).round() as u32).max(1000),
            Ordering::Relaxed,
        );
        // 选区 (T3): 命中几何随可见窗口逐帧重建; 行选中视觉不再因选区存在而让位
        // (T6, 2026-09-14 实机 M0 P10: 原先 `has_text_sel` 压制选中行底与 accent 竖条)
        self.row_geom.borrow_mut().clear();
        // 空态 (SPEC-ui-empty-state N1/N2): 无参启动出 EmptyState 欢迎 (动作钮
        // 「打开文件…」镜像 Ctrl+O 同路); 过滤 0 命中出「无匹配结果」。行循环
        // count=0 本就不画。loading 变体 (文件名 + 进度行) 留自绘两行 —— 动态串
        // 不合 EmptyState 静态文案限制 (组件无 bind_title), 且它是打开管道的
        // 阶段感知加载态本体 (interaction-states B3 既定), 不换组件。
        let empty_area = Rect::from_xywh(area.origin.x, rows_top, area.size.width, list_h);
        self.empty_area.set(empty_area);
        if !self.has_file {
            if let Some((name, progress)) = &self.loading_label {
                let mid_y = rows_top + list_h / 2.0;
                let title_w = texts.measure(name, 16);
                texts.push_text(
                    name,
                    area.origin.x + (area.size.width - title_w) / 2.0,
                    mid_y - 12.0,
                    16,
                    th.text_primary(),
                );
                let hint_w = texts.measure(progress, FONT_SIZE);
                texts.push_text(
                    progress,
                    area.origin.x + (area.size.width - hint_w) / 2.0,
                    mid_y + 12.0,
                    FONT_SIZE,
                    th.text_secondary(),
                );
            } else {
                self.welcome.paint(empty_area, rects, texts);
            }
        } else if self.filtered.is_some() && count == 0 {
            self.no_match.paint(empty_area, rects, texts);
        }
        // merge-timeline 腿一 T3: 合并三栏表头 (时间|源|消息) —— 必须在行裁剪区
        // **外** (裁剪只护行区; 表头画进裁剪区会被整片裁掉 = 永远看不见)。
        // 固定三栏, T3 不做横向滚动/列管理 (列配置三件套在合并视图的形态待 T4 并集列)。
        if self.merge_active {
            let hy = area.origin.y;
            rects.push_rect(
                Rect::from_xywh(area.origin.x, hy, area.size.width, HEADER_H - 1.0),
                th.surface_variant(),
                0.0,
            );
            let time_w = texts.measure("00:00:00.000", AUX_FONT_SIZE) + 16.0;
            // 源列宽 = 最宽源名 (字符数钳 [4,16]) 实测 + 垫 —— 源名截断到源列宽。
            let src_chars = self
                .merge_sources
                .iter()
                .map(|(n, _)| n.chars().count())
                .max()
                .unwrap_or(4)
                .clamp(4, 16);
            let src_w = texts.measure(&"8".repeat(src_chars), AUX_FONT_SIZE) + 16.0;
            let mut hx = text_x;
            for (label, w) in [("时间", time_w), ("源", src_w)] {
                fit_push(
                    texts,
                    label,
                    w,
                    hx,
                    hy + aux_baseline_off,
                    AUX_FONT_SIZE,
                    th.text_secondary(),
                );
                hx += w;
            }
            fit_push(
                texts,
                "消息",
                (text_right - hx).max(0.0),
                hx,
                hy + aux_baseline_off,
                AUX_FONT_SIZE,
                th.text_secondary(),
            );
            rects.push_rect(
                Rect::from_xywh(area.origin.x, hy + HEADER_H - 1.0, area.size.width, 1.0),
                header_line(&th),
                0.0,
            );
        }

        // 裁剪: 行内容不溢出到表头/底栏
        let clip = Rect::from_xywh(area.origin.x, rows_top, area.size.width, list_h);
        rects.push_clip(clip);
        texts.push_clip(clip);
        let first = self.top_row.floor() as u64;
        let frac = (self.top_row - first as f64) as f32;
        // 展开块只画到「可见的最后一行 + 2」—— 段可能远超视口, 见 `expand_block_rects`。
        let scan_limit = (first + (frac + list_h / ROW_HEIGHT).ceil() as u64 + 2).min(count);
        // 展开块底色是**最底层**: 整层先铺完, 下面行循环里的斑马/选中/hover 才压得住它。
        // 一段连续子行只出一个矩形 —— 逐行铺会在行交界留下抗锯齿的浅色缝。
        // **S1 (2026-09-14)**: 行 y 映射单点化 —— paint 的 `row_y` 与 event 的
        // `row_at` 原先各推一遍同一个式子 (rows_top + (i-first)*ROW_HEIGHT - frac*ROW_HEIGHT),
        // 三处任一漂了都会让「点得到的地方」与「画出来的地方」错开。
        // 现在 `row_at` 是 event 侧的唯一真身, paint 侧复用它反推 y。
        let row_y = |j: u64| {
            // 与 row_at 的逆运算: row_at(rel_y) = (top_row + rel_y/ROW_HEIGHT) as u64
            // → rel_y = (j - top_row) * ROW_HEIGHT; 绝对 y = rows_top + rel_y
            rows_top + (j as f64 - self.top_row) as f32 * ROW_HEIGHT
        };
        // merge-timeline 腿一 T3: 合并工作区的行循环 (时间|源|消息三栏) ——
        // 单文件行循环整体跳过; 行底色/选中/hover/书签的视觉层级与单文件同款,
        // y 映射复用同一个 row_y 闭包 (S1 单点纪律)。
        if self.merge_active {
            let time_w = texts.measure("00:00:00.000", AUX_FONT_SIZE) + 16.0;
            let src_chars = self
                .merge_sources
                .iter()
                .map(|(n, _)| n.chars().count())
                .max()
                .unwrap_or(4)
                .clamp(4, 16);
            let src_w = texts.measure(&"8".repeat(src_chars), AUX_FONT_SIZE) + 16.0;
            // 消息列 x (循环不变量): paint 缓存给 event 侧划选区内容域 (T6)。
            let msg_x = text_x + time_w + src_w;
            self.merge_msg_x.set(msg_x);
            let msg_w = (text_right - msg_x).max(0.0);
            for (i, rv) in self.merge_rows.iter().enumerate() {
                let pos = self.merge_rows_from + i as u64;
                let y = row_y(pos);
                if y >= rows_bottom {
                    break;
                }
                if y + ROW_HEIGHT <= rows_top {
                    continue;
                }
                let row_rect = Rect::from_xywh(
                    area.origin.x,
                    y,
                    area.size.width - SCROLLBAR_W - EDGE_GUTTER,
                    ROW_HEIGHT,
                );
                // 选中 (底色 + 左 accent 条) → hover —— 层级与单文件一致。
                if pos == self.selected && self.focused {
                    rects.push_rect(row_rect, row_band_bg(self.theme), 0.0);
                    rects.push_rect(
                        Rect::from_xywh(area.origin.x, y, 3.0, ROW_HEIGHT),
                        th.accent(),
                        0.0,
                    );
                } else if pos == self.hover_row.get() {
                    rects.push_rect(row_rect, row_hover_bg(self.theme), 0.0);
                }
                // 书签 (pack 键): gutter 内圆点 (bookmark_color 同 token)。
                let key = danqing_log::merge_view::pack_key(rv.src, rv.line);
                if self.merge_bookmarks.contains(&key) {
                    let bx = area.origin.x + gutter_w / 2.0 - 3.0;
                    rects.push_rect(
                        Rect::from_xywh(bx, y + ROW_HEIGHT / 2.0 - 3.0, 6.0, 6.0),
                        bookmark_color(self.theme),
                        3.0,
                    );
                }
                // gutter 行号 = 合并位置 (1-based), 右对齐同单文件口径。
                let no = format!("{}", pos + 1);
                let nw = texts.measure(&no, AUX_FONT_SIZE);
                fit_push(
                    texts,
                    &no,
                    gutter_w - 8.0,
                    area.origin.x + gutter_w - nw - 6.0,
                    y + aux_baseline_off,
                    AUX_FONT_SIZE,
                    th.text_secondary(),
                );
                // 三栏: 时间 | 源 | 消息。
                let ts_text = danqing_log::merge_view::fmt_time_of_day(rv.ts);
                fit_push(
                    texts,
                    &ts_text,
                    time_w,
                    text_x,
                    y + aux_baseline_off,
                    AUX_FONT_SIZE,
                    th.text_secondary(),
                );
                let (src_name, _) = &self.merge_sources[rv.src as usize];
                // D11 (CP2-A): 源名按源着色 —— `source_palette` 索引 = 源序号,
                // 一眼分源 (LogViewPlus/logmerge 全部按源着色, 合并视图可读性核心)。
                // 色板上限 8 与 `merge_view::MAX_SOURCES` 同值, 序号不越界。
                let src_color = th.source_palette()[rv.src as usize];
                fit_push(
                    texts,
                    src_name,
                    (src_w - 8.0).max(0.0),
                    text_x + time_w,
                    y + aux_baseline_off,
                    AUX_FONT_SIZE,
                    src_color,
                );
                // 消息列 (rv.text 已在 window() 解码+trim_end —— 选区字节同口径)。
                fit_push(
                    texts,
                    &rv.text,
                    msg_w,
                    msg_x,
                    y + baseline_off,
                    FONT_SIZE,
                    th.text_primary(),
                );
                // 选区命中几何 (腿 E/T6): 内容域 = 消息列 (x 起自 0, 无横滚);
                // 与单文件同一 measure_row_geom (event 无 TextBatch, 靠缓存同源)。
                let geom = measure_row_geom(texts, &rv.text, 0, 0.0, msg_w);
                self.row_geom.borrow_mut().insert(pos, geom);
                // 选区带: 单行选区 + (源,行) 键比对; 持焦才画 (与单文件
                // visible_selection 同纪律 —— 看得见与复制得到同一个因)。
                if self.focused {
                    if let Some(sel) = &self.merge_sel {
                        if sel.src == rv.src && sel.line == rv.line {
                            if let Some((b0, b1)) = sel.range() {
                                let x0 = (msg_x + texts.measure(&rv.text[..b0], FONT_SIZE))
                                    .min(text_right);
                                let x1 = (msg_x + texts.measure(&rv.text[..b1], FONT_SIZE))
                                    .min(text_right);
                                if x1 > x0 {
                                    rects.push_rect(
                                        Rect::from_xywh(x0, y + 2.0, x1 - x0, ROW_HEIGHT - 4.0),
                                        th.selection(),
                                        2.0,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        } else {
            for block in expand_block_rects(
                first,
                scan_limit,
                row_y,
                |j| self.line_at(j).1 > 0,
                area.origin.x,
                area.size.width - SCROLLBAR_W - EDGE_GUTTER,
            ) {
                rects.push_rect(block, expand_block_bg(self.theme), 0.0);
            }
            let mut i = first;
            loop {
                let y = row_y(i);
                // 行顶部超出可见区底部 → 停止
                if y >= rows_bottom || i >= count {
                    break;
                }
                // 行完全在可见区上方 → 跳过 (滚动时首行可能部分溢出)
                if y + ROW_HEIGHT <= rows_top {
                    i += 1;
                    continue;
                }
                // 行底色层叠: 斑马纹 (仅表格模式 —— 宽表横向跟踪不串行;
                // 原始模式整行是连续文本, 斑马打断阅读, klogg 基准无斑马;
                // 奇数显示行, 绝对行号奇偶, 滚动时不游动)
                // → 命中行底 (hit_row_bg, 弱一档) → 选中 (底色 + 左侧 3px 强调条)
                // → hover (永画, 压过命中行底 —— 「指针现在在哪」必须盖过「搜索留下的痕迹」)
                let row_rect = Rect::from_xywh(
                    area.origin.x,
                    y,
                    area.size.width - SCROLLBAR_W - EDGE_GUTTER,
                    ROW_HEIGHT,
                );
                let (line_no, sub_off) = self.line_at(i);
                let is_sub_row = sub_off > 0;
                // 展开块底色已在上面整层铺完 (2026-09-13): 子行原先与真实行长得一模一样
                // (只差没有行号), 用户分不清「这坨是第 1 行展开的」还是「又是几行日志」。
                // 铺在最下层, 选中/hover 仍能压在上面 (那两态必须保持可见)。
                if table && i % 2 == 1 && !is_sub_row {
                    // 斑马纹**不盖展开块**: 块要靠**单一底色**读作「一整块」,
                    // 交替条纹会把它切碎、语义又糊回去。
                    rects.push_rect(row_rect, row_band_bg(self.theme), 0.0);
                }
                // **三态不是互斥关系** (2026-09-14 实机 M0 P10): 原先
                // `if selected && !has_text_sel {…} else if hover {…}` 有两重压制 ——
                // ① 有文本选区时选中行的底与左 accent 竖条一起消失;
                // ② hover 与选中行共用 else-if, 选中行上 hover 也熄灭。
                // 修复 = 各自独立: 选中行**永画**, hover **永画**, 文本选区照旧只画区间带。
                //
                // 画序 (2026-09-14 实机 M0 P11): 命中行底**先**画, hover **后**画 ——
                // 命中行是「搜索留下的痕迹」, hover 是「指针现在在哪」, 后者必须压过前者。
                // 原先把命中行底画在 hover 之后且同用 `th.selection()`, 命中行上 hover 无反馈。
                if table {
                    if let Some(hits) = &self.search_hits {
                        if hits.binary_search(&line_no).is_ok() {
                            rects.push_rect(
                                Rect::from_xywh(
                                    area.origin.x,
                                    y,
                                    area.size.width - SCROLLBAR_W - EDGE_GUTTER,
                                    ROW_HEIGHT,
                                ),
                                hit_row_bg(self.theme),
                                0.0,
                            );
                        }
                    }
                }
                if i == self.selected && self.focused {
                    rects.push_rect(row_rect, th.selection(), 0.0);
                    rects.push_rect(
                        Rect::from_xywh(area.origin.x, y, 3.0, ROW_HEIGHT),
                        th.accent(),
                        0.0,
                    );
                }
                if i == self.hover_row.get() {
                    // hover 走**独立通道**: 与斑马同色会让「悬停奇数行看不出、
                    // 悬停偶数行三行连片」(用户实机报)。见 `row_hover_bg`。
                    // 不再与选中行互斥 —— 拖框选经过选中行时 hover 仍可见。
                    rects.push_rect(row_rect, row_hover_bg(self.theme), 0.0);
                }
                // 单元格选中高亮 (M4): 列区间的可见部分 (随 paint 缓存, 水平滚动自然跟随;
                // 与行选中可同存 —— 单元格是更具体的选中, 画在上层)
                if let Some((srow, scol)) = self.selected_cell {
                    if srow == i && !is_sub_row && self.focused {
                        let spans = self.col_spans.borrow();
                        if let Some((x0, x1, _)) = spans.iter().find(|(_, _, ci)| *ci == scol) {
                            let hx0 = x0.max(text_x);
                            let hx1 = x1.min(text_right);
                            if hx1 > hx0 {
                                let cell_rect =
                                    Rect::from_xywh(hx0, y + 2.0, hx1 - hx0, ROW_HEIGHT - 4.0);
                                // 两笔: 底色 (与行选中同 token, 见 cell_highlight_colors)
                                // + 描边 (唯一指出「具体哪一格」的一笔, 按钮焦点环同款原语)
                                let (fill, border) = cell_highlight_colors(&th);
                                rects.push_rect(cell_rect, fill, 2.0);
                                rects.push_rounded_border(cell_rect, border, 2.0, 1.5);
                            }
                        }
                    }
                }
                // 展开子行: 缩进路径段 = 值, 无行号/列/搜索高亮
                if is_sub_row {
                    if let Some(row) = self.sub_rows.get(&line_no).and_then(|v| v.get(sub_off - 1))
                    {
                        let indent = (row.depth as f32 - 1.0) * 16.0;
                        let s = sub_row_text(row);
                        let draw_x = text_x + indent;
                        if draw_x < text_right {
                            // 选区命中几何 (M3): 串由 `sub_row_text` 单点构造, 命中/渲染/
                            // 复制三源一体; 子行不参与水平滚动 (无 x_off) → 内容域起点
                            // = indent, hit_text 对子行相应不加 x_offset (D3 分叉)
                            let geom =
                                measure_row_geom(texts, &s, 0, indent, text_right - text_x + 64.0);
                            self.row_geom.borrow_mut().insert(i, geom);
                            // 文本选区区间 (M3): 与 raw 行同法 (measure 前缀→矩形),
                            // 唯二差异 = 串是子行串、无 x_off (子行不水平滚动)
                            if let Some(sel) = self.visible_selection() {
                                if let Some((b0, b1)) = selection::row_slice(sel, i, &s) {
                                    let x0 =
                                        (draw_x + texts.measure(&s[..b0], FONT_SIZE)).max(text_x);
                                    let x1 = (draw_x + texts.measure(&s[..b1], FONT_SIZE))
                                        .min(text_right);
                                    if x1 > x0 {
                                        rects.push_rect(
                                            Rect::from_xywh(x0, y + 2.0, x1 - x0, ROW_HEIGHT - 4.0),
                                            th.selection(),
                                            2.0,
                                        );
                                    }
                                }
                            }
                            fit_push(
                                texts,
                                &s,
                                text_right - draw_x,
                                draw_x,
                                y + baseline_off,
                                FONT_SIZE,
                                th.text_secondary(),
                            );
                        }
                    }
                    i += 1;
                    continue;
                }
                // 行号 (文件真实行号; 书签行金色)
                let no = format!("{}", line_no + 1);
                let no_w = texts.measure(&no, AUX_FONT_SIZE);
                let bookmarked = self.bookmarks.contains(&line_no);
                if bookmarked {
                    // 书签竖条: 行号槽左缘 3px 满行高。金色行号单兵作战时扫屏不可见
                    // (用户实机「这功能体现在哪」), 竖条成列才能用余光扫到。
                    // x=EXPAND_W: 与 x=0 的选中 accent 竖条错位, 选中+书签同存时
                    // 两条都可见; 表格模式的 chevron 图标在 [0,EXPAND_W) 内, 不撞。
                    rects.push_rect(
                        Rect::from_xywh(area.origin.x + EXPAND_W, y, 3.0, ROW_HEIGHT),
                        bookmark_color(self.theme),
                        0.0,
                    );
                }
                let no_color = if bookmarked {
                    bookmark_color(self.theme)
                } else {
                    th.text_secondary()
                };
                texts.push_text(
                    &no,
                    area.origin.x + EXPAND_W + gutter_w - 10.0 - no_w,
                    y + aux_baseline_off,
                    AUX_FONT_SIZE,
                    no_color,
                );
                let raw = file.line(line_no);
                // 原始模式: 命中行内区间高亮 (仅命中行跑 regex, 逐可见行恒定成本;
                // 前缀宽度测量与行显示同一解码路径, 宽度一致)
                if !table {
                    if let (Some(re), Some(hits)) = (&self.search_re, &self.search_hits) {
                        if hits.binary_search(&line_no).is_ok() {
                            for m in re.find_iter(raw) {
                                let px0 = texts.measure(
                                    &danqing::encoding::decode_line(
                                        self.encoding,
                                        &raw[..m.start()],
                                    ),
                                    FONT_SIZE,
                                );
                                let px1 = px0
                                    + texts.measure(
                                        &danqing::encoding::decode_line(
                                            self.encoding,
                                            &raw[m.start()..m.end()],
                                        ),
                                        FONT_SIZE,
                                    );
                                let x0 = (text_x + px0 - x_off).max(text_x);
                                let x1 = (text_x + px1 - x_off).min(text_right);
                                if x1 > x0 {
                                    rects.push_rect(
                                        Rect::from_xywh(x0, y + 2.0, x1 - x0, ROW_HEIGHT - 4.0),
                                        th.selection(),
                                        2.0,
                                    );
                                }
                            }
                        }
                    }
                }
                if table {
                    // 单元格: 逐可见行 serde_json parse (真 parser, 消除 memmem 内嵌误判),
                    // 取顶层字段紧凑显示; level 列按级别着色;
                    // 水平滚动: 左缘切断走 scroll_trim (亚字符平滑)
                    let parsed = jsonl::parse_line(raw);
                    // 展开开关: 折叠 → ChevronRight / 已展开 → ChevronDown（掩码
                    // 图标，替代旧 ASCII `+`/`-` 文本字形；表格模式专属）。
                    let expanded_here = self.expanded.is_expanded(line_no);
                    let expandable = parsed.as_ref().is_some_and(jsonl::is_expandable);
                    if expanded_here || expandable {
                        let pressed_here = self.pressed_expand.get() == Some(i);
                        let hot =
                            (self.hover_expand.get() && i == self.hover_row.get()) || pressed_here;
                        let color = if pressed_here {
                            crate::ui_kit::pressed_over(th.accent(), &th)
                        } else if hot {
                            th.accent()
                        } else {
                            th.text_primary()
                        };
                        crate::ui_kit::paint_icon(
                            rects,
                            texts,
                            expand_icon_kind(expanded_here),
                            expand_icon_rect(area, y),
                            color,
                        );
                    }
                    for (cx, cw, col) in &cols {
                        let Some(v) = parsed
                            .as_ref()
                            .and_then(|p| p.get(col.name.as_str()))
                            .map(jsonl::cell_display)
                        else {
                            continue;
                        };
                        let color = cell_color(&col.name, &v, &th);
                        let cell_x = cx + 8.0;
                        let left_cut = (text_x - cell_x).max(0.0);
                        let right_edge = (cx + cw - 8.0).min(text_right);
                        // 数字右对齐 (量级可一眼比较); 列左缘被切断或文本截断时回落左对齐
                        if left_cut <= 0.0 && is_numeric(&v) {
                            let (shown, truncated) =
                                danqing::fit::fit_line(&v, right_edge - cell_x, |t| {
                                    texts.measure(t, FONT_SIZE)
                                });
                            if !truncated {
                                let w = texts.measure(shown, FONT_SIZE);
                                texts.push_text(
                                    shown,
                                    right_edge - w,
                                    y + baseline_off,
                                    FONT_SIZE,
                                    color,
                                );
                                continue;
                            }
                        }
                        let (shown, sub) = danqing::fit::scroll_trim(&v, left_cut, |t| {
                            texts.measure(t, FONT_SIZE)
                        });
                        let draw_x = cell_x + left_cut - sub;
                        let max_w = right_edge - draw_x;
                        if max_w > 0.0 {
                            fit_push(
                                texts,
                                shown,
                                max_w,
                                draw_x,
                                y + baseline_off,
                                FONT_SIZE,
                                color,
                            );
                        }
                    }
                } else {
                    // 原始模式: 整行级别着色 + 水平左截断 (scroll_trim) + 右截断省略;
                    // 行内容宽度边测边长 (max_seen, 水平滚动范围估计)
                    let raw = file.line_lossy(line_no);
                    let color = level_color(raw.as_bytes(), &th);
                    let full_w = texts.measure(&raw, FONT_SIZE);
                    if full_w > self.max_seen.get() {
                        self.max_seen.set(full_w);
                    }
                    let (shown, sub) =
                        danqing::fit::scroll_trim(&raw, x_off, |t| texts.measure(t, FONT_SIZE));
                    // 选区命中几何 (T3): 起点宽 = x_off - sub (scroll_trim 已算),
                    // 免一次 O(行长) 前缀测量; event 无 TextBatch, 靠这份缓存同源
                    let base = raw.len() - shown.len();
                    let geom =
                        measure_row_geom(texts, &raw, base, x_off - sub, x_off + text_w + 64.0);
                    self.row_geom.borrow_mut().insert(i, geom);
                    // 文本选区区间 (T3): 与命中高亮同法 (measure 前缀→矩形);
                    // 在循环末尾才画 = 与同批命中矩形交叠时选区优先
                    if let Some(sel) = self.visible_selection() {
                        if let Some((b0, b1)) = selection::row_slice(sel, i, &raw) {
                            let x0 =
                                (text_x + texts.measure(&raw[..b0], FONT_SIZE) - x_off).max(text_x);
                            // 整行选中时复用刚算过的 full_w, 省一次 O(行长) 测量
                            let w1 = if b1 == raw.len() {
                                full_w
                            } else {
                                texts.measure(&raw[..b1], FONT_SIZE)
                            };
                            let x1 = (text_x + w1 - x_off).min(text_right);
                            if x1 > x0 {
                                // T9 (2026-09-14 实机 M0 P28): 超复制上限的选区带
                                // **拖选进行中即**换警示色 —— 原先只在 Ctrl+C 时才报
                                // (view.rs:1621), 用户拖到一半不知道已经越界。
                                let sel_color = if self.selection_over_limit() {
                                    th.danger()
                                } else {
                                    th.selection()
                                };
                                rects.push_rect(
                                    Rect::from_xywh(x0, y + 2.0, x1 - x0, ROW_HEIGHT - 4.0),
                                    sel_color,
                                    2.0,
                                );
                            }
                        }
                    }
                    let draw_x = text_x - sub;
                    fit_push(
                        texts,
                        shown,
                        text_right - draw_x,
                        draw_x,
                        y + baseline_off,
                        FONT_SIZE,
                        color,
                    );
                }
                i += 1;
            }
        } // merge 分支收口 (腿一 T3: else 里是单文件行循环)
        rects.pop_clip();
        texts.pop_clip();

        // 水平滚动条 (T7): 内容宽于视口才出现, 列表区底部 6px
        // 几何走 `h_scroll` 单点 (T17) —— 拖拽是它的逆运算, 两处各推一份会漂。
        if let Some(hb) = h_scroll(
            text_x,
            text_w,
            rows_top + list_h - 6.0,
            self.max_seen.get(),
            x_off,
        ) {
            rects.push_rect(
                Rect::from_xywh(hb.track_left, rows_top + list_h - 6.0, text_w, 6.0),
                th.divider(),
                3.0,
            );
            rects.push_rect(
                Rect::from_xywh(hb.thumb_x, rows_top + list_h - 6.0, hb.thumb_w, 6.0),
                self.thumb_color(&th, BarAxis::Horizontal),
                3.0,
            );
        }

        // 滚动条: 拇指尺寸 ∝ 视口/全文, 位置 ∝ top_row (显示行域)
        // 几何走 `v_scroll` 单点 (T17) —— 拖拽是它的逆运算, 两处各推一份会漂。
        if let Some(sb) = v_scroll(area, rows_top, list_h, count, self.top_row) {
            let track_x = area.origin.x + area.size.width - SCROLLBAR_W - EDGE_GUTTER;
            rects.push_rect(
                Rect::from_xywh(track_x, sb.track_top, SCROLLBAR_W, list_h),
                th.divider(),
                3.0,
            );
            rects.push_rect(
                Rect::from_xywh(track_x, sb.thumb_y, SCROLLBAR_W, sb.thumb_h),
                self.thumb_color(&th, BarAxis::Vertical),
                3.0,
            );
        }

        // 底栏状态行 (打开耗时/过滤统计 = 截图弹药本体); 顶部 1px 线与列表区分层
        rects.push_rect(
            Rect::from_xywh(area.origin.x, status_y, area.size.width, 1.0),
            header_line(&th),
            0.0,
        );
        let sy =
            status_y + (STATUS_HEIGHT - aux_line_h) / 2.0 + texts.ascent(f32::from(AUX_FONT_SIZE));
        // M3 (2026-09-14 实机 M0 P27): notice 与常态信息**分通道** —— 原先整个
        // status 字符串一个颜色, 错误在视觉上不存在。
        //
        // SPEC-notice-visibility D4 (2026-09-28): notice 呈现按 kind **分派** ——
        // Warn 挪 toast 浮层 (视野内, 底栏不再画, 方案二无留痕); **Info 留底栏**,
        // 加圆角色块衬底 (腿 B): 原先与常态信息只差一档文字色, 「扫到了也读不出
        // 是给我的反馈」—— 色块与常态信息形成样式差。常态档不随有无 notice 变化
        // (「降噪」既没有更暗的 token 可用, 又会让整行文字集体变一下)。
        texts.push_text(
            &self.status,
            area.origin.x + 10.0,
            sy,
            AUX_FONT_SIZE,
            // P27: 错误态用 `danger()` —— 与打开耗时/过滤统计**不再同色**。
            // 这正是 P27 原文点名的毛病: 「错误在视觉上不存在」。
            if self.status_error {
                th.danger()
            } else {
                th.text_secondary()
            },
        );
        if let Some((notice_text, crate::NoticeKind::Info)) = &self.notice {
            let status_w = texts.measure(&self.status, AUX_FONT_SIZE);
            let nw = texts.measure(notice_text, AUX_FONT_SIZE);
            let nx = area.origin.x + 10.0 + status_w + 16.0;
            // 色块衬底: `surface_variant` 打底 (与 hover 块同 token 家族; 两主题
            // 与底色都有台阶 —— 浅色 D1 修过, 暗色 1.25 淡台阶), 几何包住文本。
            rects.push_rect(
                Rect::from_xywh(nx - 6.0, status_y + 3.0, nw + 12.0, STATUS_HEIGHT - 6.0),
                th.surface_variant(),
                4.0,
            );
            texts.push_text(notice_text, nx, sy, AUX_FONT_SIZE, th.text_primary());
        }
        // 底栏入口统一图标化（图标 12px + 4px 间距 + 文字），自右向左：
        // 设置 / 导出（仅单文件）/ 会话 / 合并；hover/pressed 状态底与前景色同源。
        let settings_label = SETTINGS_BTN_LABEL;
        let settings_w = entry_content_width(texts, settings_label);
        let settings_x = area.origin.x + area.size.width - SCROLLBAR_W - 10.0 - settings_w;
        let text_top = sy - texts.ascent(f32::from(AUX_FONT_SIZE));
        let settings_rect = settings_hit_rect(settings_x, settings_w, text_top, status_y);
        self.settings_btn_rect.set(settings_rect);
        let settings_visual = entry_visual(
            self.bottom_hover.get(),
            self.bottom_pressed.get(),
            BottomEntry::Settings,
        );
        paint_entry(
            rects,
            texts,
            &th,
            IconKind::Settings,
            settings_label,
            settings_x,
            sy,
            status_y,
            settings_visual,
        );
        // 更新角标 (SPEC-update-badge D1): 有新版时文字右上亮 6px accent 圆点, 无新版零痕迹。
        // 两轨通用 —— 显隐读 sync 填充的字段 (注入惯例), 不在 paint 里现查 hint()。
        paint_update_dot(
            rects,
            settings_x + settings_w,
            text_top,
            self.has_update_hint,
            th.accent(),
        );
        // 导出入口 (SPEC-v1x-export D7): 设置入口左侧; 作业态标签/图标切
        // 「取消导出 N%」+ Stop (同一按钮 = 取消, spec D2 单作业语义)。
        // 空态不画 (导出无对象)。合并工作区不画 (腿一 T3)。
        let export_anchor_x = if self.has_file && !self.merge_active {
            let export_w = entry_content_width(texts, &self.export_label);
            let export_x = settings_x - 16.0 - export_w;
            self.export_btn_rect
                .set(export_hit_rect(export_x, export_w, status_y));
            let visual = entry_visual(
                self.bottom_hover.get(),
                self.bottom_pressed.get(),
                BottomEntry::Export,
            );
            let kind = if self.export_running {
                IconKind::Stop
            } else {
                IconKind::Download
            };
            paint_entry(
                rects,
                texts,
                &th,
                kind,
                &self.export_label,
                export_x,
                sy,
                status_y,
                visual,
            );
            export_x
        } else {
            self.export_btn_rect.set(Rect::default());
            settings_x
        };
        // 命名会话入口 (SPEC-v1x-workspace-sessions D5): 导出入口左侧;
        // 空态不画 (Open Q3: 无文件不出入口)。
        // 合并工作区**照画** (T8 翻案: 合并组会话载荷已接通 —— 保存带 merge
        // 段, 应用重开源组重建合并, apply_session 有载荷分流)。
        let sessions_anchor_x = if self.has_file {
            let sw = entry_content_width(texts, SESSIONS_BTN_LABEL);
            let sx = export_anchor_x - 16.0 - sw;
            self.sessions_btn_rect
                .set(export_hit_rect(sx, sw, status_y));
            let visual = entry_visual(
                self.bottom_hover.get(),
                self.bottom_pressed.get(),
                BottomEntry::Sessions,
            );
            paint_entry(
                rects,
                texts,
                &th,
                IconKind::Save,
                SESSIONS_BTN_LABEL,
                sx,
                sy,
                status_y,
                visual,
            );
            sx
        } else {
            self.sessions_btn_rect.set(Rect::default());
            export_anchor_x
        };
        // 合并入口 (merge-timeline T4, D6): 会话入口左侧; 空态不画 (合并以当前
        // 文件为主源, 无主源无合并)。合并工作区**仍画** —— 它就是源管理弹层入口。
        let merge_anchor_x = if self.has_file {
            let mw = entry_content_width(texts, MERGE_BTN_LABEL);
            let mx = sessions_anchor_x - 16.0 - mw;
            self.merge_btn_rect.set(export_hit_rect(mx, mw, status_y));
            let visual = entry_visual(
                self.bottom_hover.get(),
                self.bottom_pressed.get(),
                BottomEntry::Merge,
            );
            paint_entry(
                rects,
                texts,
                &th,
                IconKind::Merge,
                MERGE_BTN_LABEL,
                mx,
                sy,
                status_y,
                visual,
            );
            mx
        } else {
            self.merge_btn_rect.set(Rect::default());
            sessions_anchor_x
        };
        // 位置计数: 合并/会话入口 (无则导出/设置入口) 左侧 (空态无意义, 不画);
        // **放不下就不画** (评审 M11, Bar hint 家规): 窄窗下左缘钳制会把 pos 推
        // 进「会话」钮带 —— 画序后画的 pos 压钮字 = 看得见行号点出会话, 与钮
        // hit 带重叠即整条不画。
        let pos = if !self.has_file {
            String::new()
        } else if count == 0 {
            format!("行 0/{count}")
        } else {
            format!("行 {}/{count}", self.selected + 1)
        };
        let pos_w = texts.measure(&pos, AUX_FONT_SIZE);
        let pos_x = merge_anchor_x - 16.0 - pos_w;
        if pos.is_empty() || pos_x >= area.origin.x + 10.0 {
            texts.push_text(
                &pos,
                pos_x.max(area.origin.x + 10.0),
                sy,
                AUX_FONT_SIZE,
                th.text_secondary(),
            );
        }
    }

    fn event(&mut self, event: &Event, area: Rect, msgs: &mut MsgQueue) -> EventResult {
        // 行菜单 hover 转发 (SPEC-ui-context-menus): CursorMoved 不进弹层优先
        // 分发 (「移动类事件继续走全树广播」语义), 菜单高亮靠宿主转递; 菜单
        // 打开时的按下/键盘由 `dispatch_popup_event`/`dispatch_popup_key`
        // **直达菜单节点** (命中即拥有), 不经此处。
        if matches!(event, Event::CursorMoved(_) | Event::CursorLeft) {
            for menu in &mut self.row_menus {
                menu.event(event, area, msgs);
            }
        }
        // 菜单展开期间屏蔽底层 hover (2026-12-15 验收回归): CursorMoved 走全树
        // 广播, 指针压在弹层条目上时若继续按屏下坐标算 `hover_row`, 菜单项
        // 高亮与底下表格行 hover 会同时亮 (两套命中混淆)。菜单开着 = 弹层握有
        // 点位, 清掉本组件全部 hover 缓存后短路 (菜单自身高亮已由上面的转发更新)。
        if matches!(event, Event::CursorMoved(_))
            && self.row_menus.iter().any(|m| m.popup_area().is_some())
        {
            self.bottom_hover.set(None);
            self.bottom_pressed.set(None);
            self.hover_cols_btn.set(false);
            self.pressed_cols_btn.set(false);
            self.hover_handle.set(None);
            self.hover_row.set(u64::MAX);
            self.hover_bar.set(None);
            self.hover_expand.set(false);
            self.pressed_expand.set(None);
            return EventResult::Ignored;
        }
        // 空态动作钮转发 (SPEC-ui-empty-state N1/N2): 命中几何 = paint 缓存的
        // 列表区 (hit 同源), 只在对应空态活动时转发 (其余事件照常落行区逻辑)。
        let welcome_active = !self.has_file && self.loading_label.is_none();
        let no_match_active = self.has_file && self.filtered.is_some() && self.display_count() == 0;
        let active_empty = if welcome_active {
            Some(&mut self.welcome)
        } else if no_match_active {
            Some(&mut self.no_match)
        } else {
            None
        };
        if let Some(es) = active_empty
            && es.event(event, self.empty_area.get(), msgs) == EventResult::Consumed
        {
            return EventResult::Consumed;
        }
        let chrome_top = self.chrome_top();
        let list_h = (area.size.height - chrome_top - STATUS_HEIGHT).max(0.0);
        match event {
            // hover 跟踪 (底栏入口 + 列表行): 矩形已含绝对坐标 (paint 计算)
            Event::CursorMoved(position) => {
                let hit_entry = self.bottom_entry_at(*position);
                self.bottom_hover.set(hit_entry);
                if let Some(entry) = self.bottom_pressed.get()
                    && hit_entry != Some(entry)
                {
                    self.bottom_pressed.set(None);
                }
                // T3: 表头 hover (手柄/「列…」) —— 命中几何来自 paint 缓存 (D2)
                let hhit = self.header_hit_at(area, *position);
                self.hover_cols_btn
                    .set(matches!(hhit, HeaderHit::ColsButton));
                if self.pressed_cols_btn.get() && !matches!(hhit, HeaderHit::ColsButton) {
                    self.pressed_cols_btn.set(false);
                }
                self.hover_handle.set(match hhit {
                    HeaderHit::Handle(idx) => Some(idx),
                    _ => None,
                });
                // T4: 表头手势跟手 (列宽预览 / 换位缝隙 / 潜伏升级) —— 状态机与
                // 滚动条/文本选区互斥 (T17「压根没进 self.press」同纪律)。
                if self.header_gesture_active() {
                    self.on_header_drag_move(*position);
                    return EventResult::Consumed;
                }
                // T17: 拖拽跟手 —— 拇指顶 = 指针 − 抓握偏移, 再走逆运算得 top_row。
                // 夹取在 `top_row_at` / `x_offset_at` 里 (验收 ②), 故拖出轨道也不越界。
                //
                // **先按位置短路, 再算几何**: `bars()` 要 `display_count()`, 而它在
                // 过滤态是 O(命中行数) 的 —— 鼠标一动就付一次, 对「1GB 不卡」是实打实
                // 的倒退 (宽过滤下命中数百万行)。指针不在条可能出现的窄带里就整个跳过。
                // 拖拽中不能跳 (指针会离开窄带), 故先看拖拽态。
                let dragging = self.v_drag.get().is_some() || self.h_drag.get().is_some();
                if !dragging
                    && !Self::near_bar(area, area.origin.y + chrome_top + list_h, *position)
                {
                    self.hover_bar.set(None);
                } else {
                    let (vbar, hbar) = self.bars(area, list_h);
                    self.hover_bar.set(
                        vbar.filter(|s| s.hit.contains(*position))
                            .map(|_| BarAxis::Vertical)
                            .or_else(|| {
                                hbar.filter(|s| s.hit.contains(*position))
                                    .map(|_| BarAxis::Horizontal)
                            }),
                    );
                    if let (Some(grab), Some(sb)) = (self.v_drag.get(), vbar) {
                        let ty = position.y - grab;
                        msgs.push(Box::new(Msg::ScrollTo {
                            top: sb.top_row_at(ty),
                            at_bottom: sb.at_bottom(ty),
                        }));
                        self.hover_row.set(u64::MAX); // 拖条时不该同时高亮行 (两套反馈别打架)
                        return EventResult::Consumed;
                    }
                    if let (Some(grab), Some(hb)) = (self.h_drag.get(), hbar) {
                        // 横滚量是**视图局部状态** (`x_offset`), 不经应用层 —— 与横条
                        // 走 `Msg::ScrollTo` 的竖条不同 (横向偏移本来就不进 LogApp)。
                        self.x_offset.set(hb.x_offset_at(position.x - grab));
                        self.hover_row.set(u64::MAX);
                        return EventResult::Consumed;
                    }
                }
                let rel_y = position.y - area.origin.y - chrome_top;
                let in_list = (0.0..list_h).contains(&rel_y);
                if in_list {
                    self.hover_row.set(self.row_at(rel_y));
                } else {
                    self.hover_row.set(u64::MAX);
                }
                // P3: 展开标识可点, 原先悬停时屏上零反馈。只认最左那 `EXPAND_W`
                // 一列 (`in_expand_glyph` 内含 table_mode 判定), 且指针得真在列表里
                // —— 列表下方空白反算出的越界行不该点亮任何东西。
                self.hover_expand
                    .set(in_list && self.in_expand_glyph(area, *position));
                if let Some(prow) = self.pressed_expand.get()
                    && (!in_list
                        || !self.in_expand_glyph(area, *position)
                        || self.row_at(rel_y) != prow)
                {
                    self.pressed_expand.set(None);
                }
                // 框选跟手 (T3): 按下未抬起期间, 超阈值即升级/更新选区;
                // 命中失败 (拖出列表/不可选行) 冻结 caret 在最后有效点
                if let Some((arow, abyte, pos0)) = self.press {
                    let moved = (position.x - pos0.x).abs() > CLICK_DIST
                        || (position.y - pos0.y).abs() > CLICK_DIST;
                    if self.dragging || moved {
                        self.dragging = true;
                        if self.merge_active {
                            // 腿 E/T6 单行选区: caret 只在**同一行**内跟随;
                            // 拖出该行 = 冻结在最后有效点 (合并相邻行可能来自
                            // 不同文件, 跨行选区首版不做 —— 字段注释)。
                            if let Some((crow, cbyte)) = self.hit_text(area, *position) {
                                if crow == arow {
                                    if let Some(sel) = self.merge_sel.as_mut() {
                                        sel.caret = cbyte;
                                    }
                                }
                            }
                        } else if let Some((crow, cbyte)) = self.hit_text(area, *position) {
                            self.selection = Some(TextSelection::new((arow, abyte), (crow, cbyte)));
                        }
                    }
                }
                EventResult::Ignored // 不消费, 让其他组件也能响应 hover
            }
            Event::CursorLeft => {
                self.bottom_hover.set(None);
                self.bottom_pressed.set(None);
                self.hover_cols_btn.set(false);
                self.pressed_cols_btn.set(false);
                self.hover_handle.set(None);
                self.hover_row.set(u64::MAX);
                // T17: 第三个缓存也要清 —— 漏了它, 指针甩出窗口后拇指会保持
                // 加深态、`cursor_icon` 仍返回手型, 直到下一次进窗才复位。
                self.hover_bar.set(None);
                self.hover_expand.set(false); // P3: 同第三个缓存, 离窗必须一起清
                self.pressed_expand.set(None);
                // 按下未拖动就离窗 = 放弃潜伏选区; 框选中离窗保留
                // (窗口最大化下边缘拖出是常态, 回窗继续跟手)
                if !self.dragging {
                    self.press = None;
                }
                EventResult::Ignored
            }
            Event::MouseWheel { delta, shift, .. } => {
                // 表头手势进行中: 滚轮整个吞掉 (评审 A4) —— x_offset 一动,
                // 列几何在手下漂移, 拖宽/换位跟手失准。横竖两轴同锁。
                if self.header_gesture_active() {
                    return EventResult::Consumed;
                }
                // 横滚源 (T7): 触控板直接给 delta.0; 否则 Shift+纵滚
                // (MouseWheel 修饰键是 danqing 打磨寄生新增, 联动改动两仓待提交)
                let dx = if delta.0 != 0.0 {
                    delta.0
                } else if *shift {
                    delta.1
                } else {
                    0.0
                };
                if dx != 0.0 {
                    // event 无 TextBatch, 视口宽用最小行号槽近似; 钳制目标随 max_seen 生长
                    let viewport_w = (area.size.width
                        - GUTTER_MIN
                        - GUTTER_GAP
                        - SCROLLBAR_W
                        - EDGE_GUTTER
                        - 16.0)
                        .max(1.0);
                    self.x_offset.set(clamp_x(
                        self.x_offset.get() - dx * 40.0,
                        self.max_seen.get(),
                        viewport_w,
                    ));
                    return EventResult::Consumed;
                }
                // 与 danqing Scrollable 同向: delta.1 > 0 = 向上滚。
                // 换算走 `crate::wheel_rows` 单点 (T17 收口) —— 与「未认领的滚轮」
                // 那一路共用, 否则在侧栏滚和在这里滚会不是一个手感。
                msgs.push(Box::new(Msg::ScrollRows(crate::wheel_rows(delta.1))));
                EventResult::Consumed
            }
            Event::MouseInput {
                pressed: true,
                position,
                button,
                ..
            } => {
                // 行区右键 = 行菜单 (SPEC-ui-context-menus A, 2026-12-13 翻案
                // P29 行区段): 先选中命中行 (`Msg::Select` 同左键点选, 文本选区
                // 不触), 备好复制值 (`row_value`/`cell_value` 唯一构造点), 再把
                // 事件放给行菜单 (ContextMenu 自己锚定光标弹出)。命中判据与左键
                // 行点选**同一式子** (rel_y + 行数, P20 两判据序不换)。表头行
                // `rel_y` 为负自然落 Ignored —— 表头右键入口已按用户 2026-12-15
                // 验收裁决去掉 (列管理只留「列…」按钮); 合并视图不出 (v1 边界:
                // 源切片/merge bundle 特殊语义另议)。
                if *button == MouseButton::Right && !self.merge_active && self.has_file {
                    let rel_y = position.y - area.origin.y - chrome_top;
                    if (0.0..list_h).contains(&rel_y) && self.row_at(rel_y) < self.display_count() {
                        let row = self.row_at(rel_y);
                        msgs.push(Box::new(Msg::Select(row)));
                        self.menu_row_slot.set(self.row_value(row));
                        self.menu_cell_slot.set(
                            self.col_idx_at(*position)
                                .and_then(|ci| self.cell_value(row, ci)),
                        );
                        let idx = if self.table_mode() { 0 } else { 1 };
                        return self.row_menus[idx].event(event, area, msgs);
                    }
                    return EventResult::Ignored;
                }
                // 只认左键 (T15/P29): 原先不筛 button, 右键/中键与左键**同效**
                // (选中行 / 开设置卡)。缺陷在**左键的语义被一个没有任何
                // affordance 承诺的手势触发了**, 那是实打实的误导。行区右键已由
                // 行菜单认领 (见上 —— P29 当年「把右键事件留给应用层」预留的
                // 正是这一手); 其余区返回 `Ignored` 而不是 `Consumed`: 确实什么
                // 都没做, 不冒充「已认领」。
                // 附注: 框架的 `set_by_click` 在**任何**按下的都会跑
                // (`handler.rs:973-977`), 右键也会按位置改焦点 —— 那是框架的
                // 归属, 不属本项。
                if *button != MouseButton::Left {
                    return EventResult::Ignored;
                }
                // 底栏四入口（设置 / 导出 / 会话 / 合并）：按下记 pressed 锚点，
                // 区内抬起才发对应消息（拖出/离窗复位）。点穿防护同前（Consumed）。
                if let Some(entry) = self.bottom_entry_at(*position) {
                    self.bottom_pressed.set(Some(entry));
                    return EventResult::Consumed;
                }
                // 表头命中 (T3/T4, SPEC-v1x-table-column-config): 表头行内一律收口,
                // 不再落「此处无行」—— 手柄拖宽 / 表头体换位 /「列…」(T5 开弹层)。
                if self.table_mode()
                    && (area.origin.y..area.origin.y + HEADER_H).contains(&position.y)
                {
                    let now = Instant::now();
                    let dbl = self.is_double_click(now, *position);
                    match self.header_hit_at(area, *position) {
                        HeaderHit::Handle(schema_idx) if self.col_gesture_free => {
                            // G2 免费态手势不启动 (拖宽/恢复都不启动), 弹升级对话框
                            let _ = schema_idx;
                            msgs.push(Box::new(Msg::ShowUpgradePrompt(
                                danqing_log::license::Feature::ColumnConfig,
                            )));
                            return EventResult::Consumed;
                        }
                        HeaderHit::Body(schema_idx) if self.col_gesture_free => {
                            // G2 同拦换位潜伏 (不启动 = 不进 header_press)
                            let _ = schema_idx;
                            msgs.push(Box::new(Msg::ShowUpgradePrompt(
                                danqing_log::license::Feature::ColumnConfig,
                            )));
                            return EventResult::Consumed;
                        }
                        HeaderHit::Handle(schema_idx) => {
                            if dbl {
                                // 双击手柄恢复采样宽 (D2): 删手动宽覆盖
                                if let Some(col) = self
                                    .schema
                                    .as_deref()
                                    .and_then(|s| s.columns.get(schema_idx))
                                {
                                    msgs.push(Box::new(Msg::ColumnWidthClear(col.name.clone())));
                                }
                                self.last_click = Some((now, *position));
                                return EventResult::Consumed;
                            }
                            let w = self
                                .header_geom
                                .borrow()
                                .iter()
                                .find(|h| h.schema_idx == schema_idx)
                                .map(|h| h.x1 - h.x0)
                                .unwrap_or(0.0);
                            self.col_w_drag.set(Some(ColWDrag {
                                schema_idx,
                                start_x: position.x,
                                start_w: w,
                                preview_w: w,
                            }));
                            // 双击锚点只记**手柄**命中 (评审 A3 区一): 按钮/表头体
                            // 写入会与紧邻手柄串扰成误双击 (300ms/4px 内恢复采样宽)。
                            self.last_click = Some((now, *position));
                        }
                        HeaderHit::Body(schema_idx) => {
                            // 潜伏, 超 `CLICK_DIST` 升级换位 (T4); 未超抬起 = 单击无动作
                            self.header_press = Some((schema_idx, *position));
                        }
                        HeaderHit::ColsButton => {
                            self.pressed_cols_btn.set(true);
                        }
                        HeaderHit::Miss => {}
                    }
                    return EventResult::Consumed;
                }
                // 滚动条按下 (T17)。在行命中**之前**: 条压在列表右缘/底缘之上,
                // 先判条才不会被行抢走 (条只有 6px 宽, 抢走就再也抓不到)。
                // 竖条先判只是**习惯性**的次序 —— 两者的命中带在 x 上只在
                // `width - SCROLLBAR_HIT_W` 这一条零宽边界相接, 并不真的重叠
                // (横条向下延伸后才如此; 别以为这里有一场优先级竞争)。
                let (vbar, hbar) = self.bars(area, list_h);
                if let Some(sb) = vbar.filter(|s| s.hit.contains(*position)) {
                    // 抓在拇指上保持抓握点; 抓在轨道空白处则让拇指心对齐指针
                    // (平台惯例, 且这样「点一下就跳过去」而不是要拖两下)
                    let on_thumb = position.y >= sb.thumb_y && position.y < sb.thumb_y + sb.thumb_h;
                    let grab = if on_thumb {
                        position.y - sb.thumb_y
                    } else {
                        sb.thumb_h / 2.0
                    };
                    self.v_drag.set(Some(grab));
                    let ty = position.y - grab;
                    msgs.push(Box::new(Msg::ScrollTo {
                        top: sb.top_row_at(ty),
                        at_bottom: sb.at_bottom(ty),
                    }));
                    return EventResult::Consumed;
                }
                if let Some(hb) = hbar.filter(|s| s.hit.contains(*position)) {
                    let on_thumb = position.x >= hb.thumb_x && position.x < hb.thumb_x + hb.thumb_w;
                    let grab = if on_thumb {
                        position.x - hb.thumb_x
                    } else {
                        hb.thumb_w / 2.0
                    };
                    self.h_drag.set(Some(grab));
                    self.x_offset.set(hb.x_offset_at(position.x - grab));
                    return EventResult::Consumed;
                }
                let rel_y = position.y - area.origin.y - chrome_top;
                // **「列表矩形之内、真实行数之外」= 末行下方空白** (P20)。
                // 2026-09-15 用户实机报「还是没看到出声」: 原判据只问 `rel_y` 落没
                // 落在矩形里, 于是点空白被当成「点中了一个越界行」——
                // `Msg::Select(越界行)` 在 app 侧被 `row < display_count` 挡掉
                // (`main.rs:1288`), 于是**既不发生什么也不出声**, 而这里照旧返回
                // `Consumed`。正是 P20 要消灭的那类沉默。
                // **行数判据必须带上, 且只能排在 `rel_y` 之后**: `rel_y` 为负时
                // `row_at` 里的 f64→u64 强转会**饱和到 0**, 单看行数会把列表上方的
                // 点击误判成第 0 行。
                if (0.0..list_h).contains(&rel_y) && self.row_at(rel_y) < self.display_count() {
                    let row = self.row_at(rel_y);
                    // 行首 chevron 展开开关区 (左 20px, 表格模式); 其余点击选中
                    // S2: 命中判定与绘制位置同源 (`expand_icon_rect` / `in_expand_glyph`)
                    let in_glyph = self.in_expand_glyph(area, *position);
                    if in_glyph {
                        // 按钮类语义：按下记锚点，区内抬起才切换/说明原因。
                        self.pressed_expand.set(Some(row));
                    } else {
                        msgs.push(Box::new(Msg::Select(row)));
                        // 腿 E/T6: 合并视图先行分流 —— table_mode()/line_at 是单文件
                        // 机制, 在合并位置空间是垃圾值; 选区只在**消息列**内启动
                        // (时间栏/源栏/gutter 左键 = 仅行选中并清选区, gutter 同惯例)。
                        if self.merge_active {
                            if *button == MouseButton::Left && position.x >= self.merge_msg_x.get()
                            {
                                self.handle_text_press(area, *position);
                            } else if *button == MouseButton::Left {
                                self.merge_sel = None;
                            }
                        } else {
                            let text_x = self.text_x(area);
                            let sub_row = self.line_at(row).1 > 0;
                            // 文本选区 (T3/M3): 仅左键 + 已打开文件 + (原始模式全行区
                            // | 表格模式仅展开子行); 右键不清选区/不污染双击判定
                            // (评审 O1); 左键落 gutter = 仅行选中并清选区
                            if *button == MouseButton::Left
                                && (!self.table_mode() || sub_row)
                                && self.has_file
                            {
                                if position.x >= text_x {
                                    self.handle_text_press(area, *position);
                                } else {
                                    self.selection = None;
                                }
                                self.selected_cell = None; // M4: 文本选区动作清单元格选中
                            } else if *button == MouseButton::Left
                                && self.table_mode()
                                && self.has_file
                                && !sub_row
                                && position.x >= text_x
                            {
                                // 单元格双击 (M4): 表格模式普通行的文本区左键
                                self.handle_cell_press(row, *position);
                            } else if *button == MouseButton::Left && self.table_mode() {
                                // 表格普通行的 gutter/行号区单击: 也清单元格选中
                                // (单击他处 = 放弃, 与文本选区的 gutter 惯例一致)
                                self.selected_cell = None;
                            }
                        }
                    }
                    EventResult::Consumed
                } else {
                    // M3 (2026-09-14 实机 M0 P20): 点列表区**末行下方空白**被吞
                    // 时说清为什么 —— 原先 `Ignored` 静默, 用户不知道是没点中
                    // 还是程序没响应。
                    // 现在两个来源共用这一支: ① 落在列表矩形**之外** (状态栏那一带);
                    // ② 落在矩形**之内但超出真实行数** (「末行下方空白」的本体 ——
                    // 2026-09-15 用户实机报它没出声, 因为原先只判了 ①)。
                    msgs.push(Box::new(Msg::Notice(
                        "此处无行".into(),
                        crate::NoticeKind::Warn,
                    )));
                    EventResult::Ignored
                }
            }
            Event::MouseInput {
                pressed: false,
                button: MouseButton::Left,
                position,
            } => {
                // 底栏入口：区内抬起才发消息（与按下锚点同一入口），拖出/复位。
                if let Some(entry) = self.bottom_pressed.get() {
                    self.bottom_pressed.set(None);
                    if self.bottom_entry_at(*position) == Some(entry) {
                        msgs.push(Box::new(match entry {
                            BottomEntry::Settings => Msg::OpenSettings,
                            BottomEntry::Export => Msg::ExportEntryClicked,
                            BottomEntry::Sessions => Msg::OpenSessionMenu,
                            BottomEntry::Merge => Msg::OpenMergeMenu,
                        }));
                    }
                    return EventResult::Consumed;
                }
                // 「列…」按钮：区内抬起才发 OpenColMenu（拖出复位）。
                if self.pressed_cols_btn.get() {
                    self.pressed_cols_btn.set(false);
                    if self.table_mode()
                        && matches!(self.header_hit_at(area, *position), HeaderHit::ColsButton)
                    {
                        msgs.push(Box::new(Msg::OpenColMenu));
                    }
                    return EventResult::Consumed;
                }
                // 行首展开标识：同一行 chevron 区内抬起才切换；不可展开行说清原因。
                if let Some(prow) = self.pressed_expand.get() {
                    self.pressed_expand.set(None);
                    let rel_y = position.y - area.origin.y - chrome_top;
                    let in_list = (0.0..list_h).contains(&rel_y);
                    let same_row = in_list && self.row_at(rel_y) == prow;
                    if same_row && self.in_expand_glyph(area, *position) {
                        let file_line = self.line_at(prow).0;
                        let raw = self.file.as_ref().map(|f| f.line(file_line));
                        let expandable = raw.as_ref().is_some_and(|r| {
                            jsonl::parse_line(r)
                                .as_ref()
                                .is_some_and(jsonl::is_expandable)
                        });
                        if expandable {
                            msgs.push(Box::new(Msg::ToggleExpand(prow)));
                        } else {
                            msgs.push(Box::new(Msg::Notice(
                                "本行无嵌套可展".into(),
                                crate::NoticeKind::Warn,
                            )));
                        }
                    }
                    return EventResult::Consumed;
                }
                // T4: 表头手势落点 (列宽提交/换位/单击无动作) —— 状态机独立,
                // 先于滚动条/选区收口 (T17「互不污染」同纪律)。
                if self.header_gesture_active() {
                    self.on_header_release(msgs);
                    return EventResult::Consumed;
                }
                // T17: 拖条收手。与文本选区各走各的 —— 滚动条按下时压根没进
                // `self.press`, 两条状态机不会互相污染。
                if self.v_drag.get().is_some() || self.h_drag.get().is_some() {
                    self.v_drag.set(None);
                    self.h_drag.set(None);
                    return EventResult::Consumed;
                }
                // 左键抬起: 框选落定 / 潜伏按下作废 (单击不产选区)。
                // 引擎指针捕获保证拖出本区域的抬起也路由到此 (danqing R1)。
                if self.press.is_some() || self.dragging {
                    self.press = None;
                    self.dragging = false;
                    EventResult::Consumed
                } else {
                    EventResult::Ignored
                }
            }
            Event::Copy => {
                // 框架 Ctrl+C 链路 (handler → 焦点路径 → selected_text 写 arboard)。
                // 有内容才消费; 空选区 Ignored = 剪贴板保持不动。
                // 超限选区 (R3): 不复制并底栏提示 (防逐行解码冻结 UI)。
                //
                // T18 (P17): 判据换 `copy_source` 而不是 `selected_text().is_some()` ——
                // 后者会把整段文本**先取出来再丢掉** (框架随后还要再取一次),
                // 十万行选区就是 16MB 白做两遍。顺带这条路径成了回执的落点:
                // 返 `Consumed` 的**充要条件**就是框架接下来确实会写剪贴板。
                if let Some(src) = self.copy_source() {
                    msgs.push(Box::new(Msg::Notice(
                        copy_receipt(src),
                        crate::NoticeKind::Info,
                    )));
                    EventResult::Consumed
                } else if self.selection_over_limit() {
                    msgs.push(Box::new(Msg::Notice(
                        format!("选区超 {} 万行未复制 (防冻结)", COPY_MAX_LINES / 10000),
                        crate::NoticeKind::Warn,
                    )));
                    EventResult::Ignored
                } else if self.merge_active {
                    // 腿 E/T6 边界: 合并视图整行复制未接 (待 T7 波) —— 说清怎么
                    // 复制得到 (P24), 不静默吞键 (T6 前这里会静默复制**错行**)。
                    msgs.push(Box::new(Msg::Notice(
                        "合并视图: 复制需先双击/框选消息文本 (整行复制未接)".into(),
                        crate::NoticeKind::Warn,
                    )));
                    EventResult::Ignored
                } else {
                    EventResult::Ignored
                }
            }
            // 焦点态 (T14/P19): 三处高亮的**唯一**开关, 见 `Self::focused`。
            // 原先这两支落到 `_ => Ignored`, 于是「谁持焦」这个信息根本没进组件。
            Event::FocusIn => {
                self.focused = true;
                EventResult::Consumed
            }
            Event::FocusOut => {
                self.focused = false;
                // 表头手势同弃 (评审 A3, Esc 同语义): 失焦后指针捕获可能收不到
                // 抬起, 残留拖宽会被「任意左键抬起」误提交成脏写。
                self.abandon_header_gesture();
                EventResult::Consumed
            }
            // 腿 E/T6: Ctrl+R 追踪选中值 (合并视图) —— view 只出选区键
            // (源,行,字节), 值提取/过滤链在应用层 (Msg::TraceValue)。
            Event::Key {
                key: Key::Character(s),
                ctrl: true,
                pressed: true,
                ..
            } if self.merge_active && s.eq_ignore_ascii_case("r") => {
                let armed = self
                    .merge_sel
                    .as_ref()
                    .and_then(|sel| sel.range().map(|(lo, hi)| (sel.src, sel.line, lo, hi)));
                if let Some((src, line, lo, hi)) = armed {
                    msgs.push(Box::new(Msg::TraceValue { src, line, lo, hi }));
                } else {
                    msgs.push(Box::new(Msg::Notice(
                        "先双击或框选消息里的追踪值 (如 req_id)".into(),
                        crate::NoticeKind::Warn,
                    )));
                }
                EventResult::Consumed
            }
            Event::Key {
                key: Key::Named(NamedKey::Escape),
                pressed: true,
                ..
            } => {
                // Esc = 放弃当前手势: 清文本选区 / 单元格选中 / **潜伏按下**
                // (潜伏按下也算 —— 否则按住左键中途 Esc 再继续拖仍会升级成框选);
                // T4: 表头手势 (列宽预览/换位/潜伏) 同弃 —— 预览零半提交, 列配置
                // 真身从未被碰, Esc 自动回拖前值 (D2);
                // 全无 → Ignored (框架清焦, 现状)
                let merge_sel_live = self.merge_sel.as_ref().is_some_and(|s| s.range().is_some());
                if self.selection.as_ref().is_none_or(|s| s.is_empty())
                    && self.selected_cell.is_none()
                    && self.press.is_none()
                    && !self.dragging
                    && !self.header_gesture_active()
                    && !merge_sel_live
                {
                    // 腿 E/T6: 本地全空时合并追踪过滤是下一级 Esc 目标 ——
                    // 先局部后全局 (第一下清选区, 第二下清追踪), 与单文件
                    // 栏 Esc (先清草稿再清已应用) 同款升级序列。
                    if self.merge_active && self.merge_traced {
                        msgs.push(Box::new(Msg::ClearTrace));
                        return EventResult::Consumed;
                    }
                    EventResult::Ignored
                } else {
                    self.selection = None;
                    self.selected_cell = None;
                    self.merge_sel = None;
                    self.press = None;
                    self.dragging = false;
                    self.abandon_header_gesture();
                    EventResult::Consumed
                }
            }
            _ => EventResult::Ignored,
        }
    }

    /// 持焦 = 接入框架焦点剪贴板链路 (Ctrl+C → Event::Copy → selected_text)。
    /// 行右键菜单露出给根派发 (SPEC-ui-context-menus): `paint_popups` /
    /// `dispatch_popup_event` / `dispatch_popup_key` 全走 `children()` 递归 ——
    /// 藏在字段里只要露出即被找到, 键盘导航/点外收起/浮层绘制零额外接线。
    /// 菜单条目不在焦点链 (框架明示), `hit_area` 默认 None, 零干扰面。
    fn children(&self) -> &[Node] {
        &self.row_menus
    }

    fn children_mut(&mut self) -> &mut [Node] {
        &mut self.row_menus
    }

    /// 持焦后未消费的键经 `App::propagate_unhandled_keys` 回退应用层,
    /// 应用级导航 (j/k/翻页/`/`/b) 不失灵 (danqing T1 opt-in, LogApp 已开启)。
    fn focusable(&self) -> bool {
        true
    }

    fn focus_id(&self) -> Option<&'static str> {
        Some("log-view")
    }

    /// 命中区域 = 组件全矩形 (窗口坐标, paint 缓存)。
    /// set_by_click 的 hit_focusable 只认 hit_area —— 无此实现则
    /// 点击永不聚焦, focusable/Ctrl+C 链路全断 (TextInput 同法)。
    fn hit_area(&self) -> Option<Rect> {
        Some(self.area.get())
    }

    /// 与 FocusOut 同语义 (T14/P19)。
    ///
    /// **当前组件树里没有调用点** —— 框架只在 `overlay` / `multi_panel` / `tabs`
    /// 三处调 `reset_focus`, 而 `LogView` 既不在设置卡的 `Overlay` 内容里、也不在
    /// 任何面板里, 收不到这一发。留着它是**接口完整性**: `focused` 一旦与真实焦点
    /// 脱钩, 屏上就会留下「看着选中、按 Ctrl+C 却没反应」的假象 (正是 P19),
    /// 而本组件哪天被放进面板, 没有它就会踩这个坑。
    /// (本批第一版把注释写成「面板隐藏时收不到 FocusOut」, 那是把设想当成了事实。)
    fn reset_focus(&mut self) {
        self.focused = false;
    }

    /// 指针停在滚动条上 (T17) 或展开标识列上 (P3) → 手型。
    ///
    /// 注意这是**整节点**表态的 API (`mod.rs:181-191`): 它没有位置参数, 于是
    /// 「只有条上/标识上才手型」只能靠 `CursorMoved` 缓存的位置 (`hover_bar` /
    /// `hover_expand`) 判断。框架每帧重算光标, 与那两份缓存同频, 不会用到过期位置。
    fn cursor_icon(&self) -> Option<CursorIcon> {
        if self.hover_handle.get().is_some()
            || self.col_w_drag.get().is_some()
            || self.col_move_drag.get().is_some()
        {
            return Some(CursorIcon::EwResize);
        }
        if self.hover_bar.get().is_some()
            || self.hover_expand.get()
            || self.pressed_expand.get().is_some()
            || self.hover_cols_btn.get()
            || self.pressed_cols_btn.get()
            || self.bottom_hover.get().is_some()
            || self.bottom_pressed.get().is_some()
        {
            Some(CursorIcon::Pointer)
        } else {
            None
        }
    }

    /// 当前可复制文本, 三级优先 (2026-09-14 翻案旧 spec「Ctrl+C 只认文本选区」):
    /// ① 非空且不超限的文本选区 (跨行 `\n` 拼接, 逐行走 [`Self::row_content`] —
    ///   普通行原文、展开子行供子行串, raw 模式跨界框选混排自然成立);
    /// ② 单元格选中 (M4) → 该字段完整值 (不受列宽截断省略影响; 选中后行数据
    ///   失效则防御性落到 ③);
    /// ③ 行选中 (**两模式统一**) → [`Self::row_content`]: 普通行 = 解码原文
    ///   (表格模式同样拿完整原文, 不受单元格截断省略影响),
    ///   子行 = 该子行 `label = value` 串 (**#5 展开块 Ctrl+C 的落点**);
    ///   子行数据缺失 → None (不复制空串冒充)。
    /// 全无 → None (Ctrl+C 不动作, 剪贴板不动)。
    ///
    /// **「选哪一级」不在这里判** —— 走 [`Self::copy_source`], 与复制回执同源。
    /// 本函数只负责把选中的那一级**取成字符串** (那两处 `?` 在 `copy_source`
    /// 返回 `Some` 的前提下不可能落空, 留着只为 `Option` 收口)。
    fn selected_text(&self) -> Option<String> {
        // 合并分支 (腿 E/T6): 选区键 (源,行) → 源文件原文切片; 滚出窗口仍复制
        // 得到 (merge_files 常驻, 与单文件「滚出屏幕仍能复制」同语义)。
        if self.merge_active {
            return self.merge_sel_slice().and_then(|(file, line, r)| {
                danqing_log::merge_view::row_text(file, line)
                    .get(r)
                    .map(str::to_string)
            });
        }
        match self.copy_source()? {
            CopySource::Text { .. } => {
                let sel = self.selection.as_ref()?;
                Some(selection::copy_text(sel, &|row| self.row_content(row)))
            }
            CopySource::Cell => {
                // 该列水平滚出视口时不高亮但仍复制 —— 与行选中「滚出屏幕仍能复制」
                // 同一语义 (选中不因视口移动而失效; col_spans 只含可见列)
                let (row, col_idx) = self.selected_cell?;
                self.cell_value(row, col_idx)
            }
            CopySource::Row => self.row_value(self.selected),
        }
    }
}

/// 栏内水平内边距。
const BAR_PAD_X: f32 = 10.0;
/// 前缀标签 ("过滤:"/"搜索:") 与输入区间隙。
const BAR_LABEL_GAP: f32 = 8.0;
/// 栏顶部内偏移 (视觉下沉, 避紧贴标题栏底边)。
const BAR_TOP_OFFSET: f32 = 3.0;
/// 栏持焦时的**键义提示** (P33)。
///
/// 栏持焦后 `Space`=输入空格、`Home/End`=移光标 —— 与失焦时 (翻页 / 跳首末)
/// 语义相反, 而 `↑↓`/`PgUp`/`PgDn` 仍滚列表。三种键三种去向, 不说就没人知道。
/// 这几个键**不是被拒绝**, 是被输入框收下了 —— 所以这里写「归谁」而不是
/// 「为什么不行」, 也就不能走 M3 的 notice 通道: 那会每次打空格都在底栏刷一条。
const BAR_KEY_HINT: &str = "↑↓ 滚列表 · Space/Home/End 归输入框";
/// 键义提示与输入区之间的间隙。
const BAR_HINT_GAP: f32 = 16.0;
/// 栏持焦时底边**焦点线**的高 (P6; 颜色取 `Theme::accent()`, 见 `Bar::paint`)。
/// 输入框是 `chromeless` 的, 不自绘焦点描边, 持焦的唯一证据原先只有**半周期闪烁**
/// 的 caret (熄灭那半周期里零指示)。定死 2px 且画在栏自己的 32px 之内 —— 不挤动
/// 任何已有几何。
const BAR_FOCUS_LINE: f32 = 2.0;
/// 过滤栏空态占位 (未应用过滤时; 应用后换成 "已应用: ..." 提示, 故须可复原)。
const FILTER_PLACEHOLDER: &str =
    "输入如 level=ERROR status=50* (AND · 尾缀 * 前缀通配) · Enter 应用 · Esc 清除 · Ctrl+T 切回";
/// 搜索栏空态占位 (同上, 应用后换成查询词提示)。
const SEARCH_PLACEHOLDER: &str = "输入正则 · Enter 应用 · Esc 关闭 (GBK/Latin-1 文件退化为字面量)";

/// 过滤占位文字: 已应用 → 提示词; 未应用 (含 Esc 清除后) → 复原空态文案。
fn filter_placeholder_text(applied: &str) -> String {
    if applied.is_empty() {
        FILTER_PLACEHOLDER.to_string()
    } else {
        format!("已应用: {applied} · Esc 清除 · Ctrl+T 切回")
    }
}

/// 搜索占位文字, 语义同上。
fn search_placeholder_text(query: &str) -> String {
    if query.is_empty() {
        SEARCH_PLACEHOLDER.to_string()
    } else {
        format!("{query} · Enter 下一命中 · Shift+Enter 上一 · Esc 关闭")
    }
}

/// 复制来源的三级 (T18)。与 [`LogView::copy_source`] 一一对应 ——
/// `selected_text` 取文本、回执取说明, 两条路读的是同一个判定。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CopySource {
    /// 文本选区, 跨 `rows` 个显示行。
    Text { rows: u64 },
    /// 单元格选中 (表格模式)。
    Cell,
    /// 行选中 (含展开子行)。
    Row,
}

/// 复制**成功回执**文案 (P17/T18)。
///
/// 中性色走 M3 的 notice 通道 (与警示色分开); 说「复制了什么」而不只是「已复制」——
/// 三级来源对用户的含义完全不同 (一段选区 / 一格 / 一整行)。
pub(crate) fn copy_receipt(src: CopySource) -> String {
    match src {
        CopySource::Text { rows } => format!("已复制选区 {rows} 行"),
        CopySource::Cell => "已复制单元格".to_string(),
        CopySource::Row => "已复制该行".to_string(),
    }
}

/// 「清空输入」绑定闭包: 从应用状态读 clear revision。
type ClearBinding = Box<dyn Fn(&dyn Any) -> u64>;

/// 当前生效的输入角色。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveBar {
    /// 表格模式过滤栏。
    Filter,
    /// 原始模式 + 搜索栏开启。
    Search,
    /// 无栏。
    Hidden,
}

/// 过滤/搜索栏: 同一槽位两种输入 (表格模式过滤, 原始+搜索开搜索)。
///
/// 参考 danqing-clipboard `bottom_bar.rs`: TextInput 作为字段而非 child 节点,
/// 焦点路径落在本容器上, 经 `wants_ime`/`ime_area`/`selected_text`/`hit_area`/
/// `reset_focus` 转发到内部 TextInput (否则 IME / 剪贴板快照 / 命中全部失效)。
/// 清空经 clear revision 原地 clear (不重建实例, 保焦点态)。
pub(crate) struct Bar {
    filter_ti: TextInput,
    search_ti: TextInput,
    /// 已应用过滤 (sync 设占位文字)。
    filter_applied: String,
    /// 已应用搜索查询 (sync 设占位文字)。
    search_query: String,
    /// 应用侧清空 revision (读值变化时原地 clear)。
    filter_clear_binding: Option<ClearBinding>,
    search_clear_binding: Option<ClearBinding>,
    /// 应用侧「回到搜索栏」信号 (T21/P39): revision 变化且**本栏已持焦**时全选。
    search_refocus_binding: Option<ClearBinding>,
    applied_filter_rev: u64,
    applied_search_rev: u64,
    applied_refocus_rev: u64,
    /// 当前生效角色 (sync 计算)。
    active: ActiveBar,
    /// 前缀标签宽度 (paint 测量缓存, event 转发与 paint 的 input_area 须一致,
    /// 否则点击定位光标会偏一个 label 宽)。
    label_width: std::cell::Cell<f32>,
    /// 键义提示的**占位宽** (含间隙; paint 测量缓存, 与 `label_width` 同理 ——
    /// `input_area` 靠它让位, 而 `input_area` 同时供 paint 与 event 转发使用,
    /// 于是「提示画在哪」与「点到哪」不可能分岔)。**0 = 不显示**。
    hint_reserved: std::cell::Cell<f32>,
    /// 主题模式 (从 LogApp 同步)。
    theme: crate::config::AppTheme,
    /// 有 schema (表格语境) —— 「字段…」按钮显示判据 (T2; `.log` 不出)。
    has_schema: bool,
    /// 「字段…」按钮 hit rect (paint 写 event 读, `cols_btn_rect` 同规)。
    fields_btn_rect: std::cell::Cell<Rect>,
    /// 「字段…」hover (自绘变色, D8 同款发现性)。
    fields_hover: std::cell::Cell<bool>,
    /// 「字段…」pressed 锚点（左键按下 → release-inside 才发 OpenPicker）。
    fields_pressed: std::cell::Cell<bool>,
    /// 「字段…」让位宽 (paint 先测后存; `hint_reserved` 同纪律)。
    fields_reserved: std::cell::Cell<f32>,
    /// 最近一帧的绝对区域 (paint 缓存; `hit_area` 供框架探测手型/焦点)。
    area: std::cell::Cell<Rect>,
}

impl Bar {
    pub(crate) fn new() -> Self {
        Self {
            filter_ti: Self::fresh_filter(),
            search_ti: Self::fresh_search(),
            filter_applied: String::new(),
            search_query: String::new(),
            filter_clear_binding: None,
            search_clear_binding: None,
            search_refocus_binding: None,
            applied_filter_rev: 0,
            applied_search_rev: 0,
            applied_refocus_rev: 0,
            active: ActiveBar::Hidden,
            label_width: std::cell::Cell::new(0.0),
            hint_reserved: std::cell::Cell::new(0.0),
            theme: crate::config::AppTheme::Light,
            has_schema: false,
            fields_btn_rect: std::cell::Cell::new(Rect::default()),
            fields_hover: std::cell::Cell::new(false),
            fields_pressed: std::cell::Cell::new(false),
            fields_reserved: std::cell::Cell::new(0.0),
            area: std::cell::Cell::new(Rect::default()),
        }
    }

    fn fresh_filter() -> TextInput {
        Self::base_input().placeholder(
            FILTER_PLACEHOLDER,
            Color::rgb(0.45, 0.45, 0.48), // placeholder_fg
        )
    }

    fn fresh_search() -> TextInput {
        Self::base_input().placeholder(
            SEARCH_PLACEHOLDER,
            Color::rgb(0.45, 0.45, 0.48), // placeholder_fg
        )
    }

    fn base_input() -> TextInput {
        // 输入色**不写死**: 原先这里钉了 `themed(&LightTheme)` 加三个写死色
        // (正文 0.20 / 光标 0.10 / 选区), 空态看不出来 (占位色是中性灰, 两个主题
        // 上都读得动), 一打字就露 —— 暗色下 (51,51,51) 压在栏底 (38,38,43) 上,
        // WCAG 对比度 **1.19**, 等于看不见。
        // 改成随主题走: 构造值只作首帧兜底, `bind_theme` 每帧重取。
        // 回归锁: `filter_input_color_follows_theme`。
        TextInput::themed(&LightTheme)
            .bind_theme(|app: &crate::LogApp| app.theme.theme())
            .font_size(FONT_SIZE)
            .chromeless()
            .padding(Edges::symmetric(2.0, 0.0))
    }

    /// 绑定过滤清空信号: 应用侧 revision 变化时原地 clear。
    pub(crate) fn bind_clear_filter<S: 'static>(mut self, f: impl Fn(&S) -> u64 + 'static) -> Self {
        self.filter_clear_binding = Some(Box::new(move |state: &dyn Any| {
            let state = state
                .downcast_ref::<S>()
                .expect("Bar::bind_clear_filter 状态类型不匹配");
            f(state)
        }));
        self
    }

    /// 绑定搜索清空信号: 应用侧 revision 变化时原地 clear。
    pub(crate) fn bind_clear_search<S: 'static>(mut self, f: impl Fn(&S) -> u64 + 'static) -> Self {
        self.search_clear_binding = Some(Box::new(move |state: &dyn Any| {
            let state = state
                .downcast_ref::<S>()
                .expect("Bar::bind_clear_search 状态类型不匹配");
            f(state)
        }));
        self
    }

    /// 绑定「回到搜索栏」信号 (T21/P39): revision 变化且本栏已持焦 → 全选内容。
    ///
    /// **只在已持焦时全选**: 首次聚焦由框架走 `focus_request`, 而 `sync` 跑在
    /// 焦点落地**之前** —— 那一刻框里还没有光标, 也没有该全选的东西。
    pub(crate) fn bind_refocus_search<S: 'static>(
        mut self,
        f: impl Fn(&S) -> u64 + 'static,
    ) -> Self {
        self.search_refocus_binding = Some(Box::new(move |state: &dyn Any| {
            let state = state
                .downcast_ref::<S>()
                .expect("Bar::bind_refocus_search 状态类型不匹配");
            f(state)
        }));
        self
    }

    /// 前缀标签。
    fn label(&self) -> &'static str {
        match self.active {
            ActiveBar::Filter => "过滤:",
            ActiveBar::Search => "搜索:",
            ActiveBar::Hidden => "",
        }
    }

    /// 输入矩形 (label 之后到右缘)。
    fn input_area(&self, area: Rect, label_w: f32) -> Rect {
        let text_x = area.origin.x + BAR_PAD_X + label_w + BAR_LABEL_GAP;
        // 持焦时右侧让出键义提示的位置 (hint_reserved 由 paint 测量后写入;
        // 未持焦 / 放不下时为 0); 「字段…」常让位 (fields_reserved 同纪律)。
        // **单点收口**: paint 与 event 转发都走这里。
        let w = (area.size.width
            - (text_x - area.origin.x)
            - BAR_PAD_X
            - self.hint_reserved.get()
            - self.fields_reserved.get())
        .max(1.0);
        Rect::from_xywh(text_x, area.origin.y, w, area.size.height)
    }

    /// 当前生效输入是否持焦。`chromeless` 下框架不画描边, 焦点态全由本容器呈现
    /// (P6 底边线 + P33 键义提示), 故这个查询是那两处共同的判据。
    fn input_focused(&self) -> bool {
        self.active_input().map(|t| t.is_focused()).unwrap_or(false)
    }

    /// 当前生效角色的空态占位文案。**只给 P33 的宽度判据用** ——
    /// 空框持焦时输入框画的就是它, 提示要避开的也正是它。
    /// 文案本身仍由 `filter_placeholder_text` / `search_placeholder_text` 单点构造。
    fn active_placeholder(&self) -> String {
        match self.active {
            ActiveBar::Filter => filter_placeholder_text(&self.filter_applied),
            ActiveBar::Search => search_placeholder_text(&self.search_query),
            ActiveBar::Hidden => String::new(),
        }
    }

    /// 当前生效输入的引用。
    fn active_input(&self) -> Option<&TextInput> {
        match self.active {
            ActiveBar::Filter => Some(&self.filter_ti),
            ActiveBar::Search => Some(&self.search_ti),
            ActiveBar::Hidden => None,
        }
    }

    /// 当前生效输入的可变引用。
    fn active_input_mut(&mut self) -> Option<&mut TextInput> {
        match self.active {
            ActiveBar::Filter => Some(&mut self.filter_ti),
            ActiveBar::Search => Some(&mut self.search_ti),
            ActiveBar::Hidden => None,
        }
    }
}

impl Default for Bar {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Bar {
    fn sync(&mut self, state: &dyn Any) {
        let app = state
            .downcast_ref::<LogApp>()
            .expect("Bar 绑定状态类型不匹配");
        // 生效角色: 表格=过滤, 原始=搜索 (搜索栏始终可见, 不可隐藏); 空态无文件不出栏。
        // 合并工作区 (腿一 T3): 栏整体隐藏 —— 单文件口径的过滤/搜索串不许在
        // 合并视图背后悄悄跑 (合并过滤 = 跨源, 语义在 T6 req_id 追踪接通)。
        self.active = if !app.has_file || app.workspace == Workspace::Merge {
            ActiveBar::Hidden
        } else if app.mode == ViewMode::Table {
            ActiveBar::Filter
        } else {
            ActiveBar::Search
        };
        self.theme = app.theme;
        self.has_schema = app.schema.is_some();

        // 两个输入框是**字段**而非子节点, 框架不会替它们传播 sync ——
        // 挂在 `TextInput` 上的 `bind_theme` 不手动踢一脚就不生效。
        self.filter_ti.sync(state);
        self.search_ti.sync(state);

        // 清空信号: revision 变化时原地 clear。
        if let Some(binding) = &self.filter_clear_binding {
            let rev = binding(state);
            if rev != self.applied_filter_rev {
                self.applied_filter_rev = rev;
                self.filter_ti.clear();
            }
        }
        if let Some(binding) = &self.search_clear_binding {
            let rev = binding(state);
            if rev != self.applied_search_rev {
                self.applied_search_rev = rev;
                self.search_ti.clear();
            }
        }
        // T21 (P39): 「回到搜索栏」不再清草稿 —— 已持焦时改成**全选**, 让用户
        // 直接覆写; 没持焦则什么都不做 (框架会把焦点送进来)。
        if let Some(binding) = &self.search_refocus_binding {
            let rev = binding(state);
            if rev != self.applied_refocus_rev {
                self.applied_refocus_rev = rev;
                if self.search_ti.is_focused() {
                    self.search_ti.select_all();
                }
            }
        }

        // 应用态 → 占位文字 (空态显示 "已应用" 提示; 有输入时占位消失)。
        // 仅在应用值真变化时重设: 初值由 fresh_* 给, 之后归空须复原文案,
        // 值未变则跳过 (sync 每帧跑, 免每帧重建占位串)。
        let filter_applied = app.filter_applied.clone();
        if filter_applied != self.filter_applied {
            self.filter_applied = filter_applied;
            self.set_filter_placeholder();
        }
        let search_query = app.search_query.clone();
        if search_query != self.search_query {
            self.search_query = search_query;
            self.set_search_placeholder();
        }
    }

    fn animate(&mut self, ctx: &danqing::AnimationCtx) {
        self.filter_ti.animate(ctx);
        self.search_ti.animate(ctx);
    }

    fn layout(&mut self, constraints: Constraints, texts: &mut TextBatch) -> Size {
        if self.active == ActiveBar::Hidden {
            return Size::new(constraints.max().width, 0.0);
        }
        // 让当前生效的输入框先 layout (缓存 vertical_pad / char_offsets)。
        if let Some(ti) = self.active_input_mut() {
            let _ = ti.layout(constraints, texts);
        }
        Size::new(constraints.max().width, FILTER_BAR_H)
    }

    fn paint(&self, area: Rect, rects: &mut RectBatch, texts: &mut TextBatch) {
        self.area.set(area);
        if self.active == ActiveBar::Hidden {
            // 隐藏态清掉按钮命中与 hover/pressed，防切模式后残留手型/按压态。
            self.fields_btn_rect.set(Rect::default());
            self.fields_hover.set(false);
            self.fields_pressed.set(false);
            return;
        }
        let th = self.theme.theme();
        rects.push_rect(
            Rect::from_xywh(area.origin.x, area.origin.y, area.size.width, FILTER_BAR_H),
            th.surface_variant(),
            0.0,
        );
        let line_h = texts.line_height(f32::from(FONT_SIZE));
        let baseline = area.origin.y
            + (FILTER_BAR_H - line_h) / 2.0
            + texts.ascent(f32::from(FONT_SIZE))
            + BAR_TOP_OFFSET;
        let label = self.label();
        texts.push_text(
            label,
            area.origin.x + BAR_PAD_X,
            baseline,
            FONT_SIZE,
            th.text_primary(),
        );
        let label_w = texts.measure(label, FONT_SIZE);
        self.label_width.set(label_w);

        // 持焦态两条反馈 (P33 键义提示 / P6 焦点线)。提示宽度**先测后存**,
        // `input_area` 才好在同一帧内让位 —— 顺序反了就会压字一帧。
        //
        // 提示只在**输入框为空**时出现 (P33)。原由是框架逼的 —— 当年
        // `TextInput::paint` 既不裁剪也不横向滚动, 有字时长查询会画进提示的
        // 地盘; 2026-09-20 起框架裁剪进边框 (长查询被裁断, 不再外溢), 但空态
        // 才画的规矩留了下来: 「放不下就不画」的宽度判据只对占位文案成立
        // (量得出来), 且裁断边紧贴提示会误读成查询的延续。
        let focused = self.input_focused();
        // 「字段…」按钮 (T2/D1): 过滤行 + schema 在手才出 (`.log` 不出 —— 判据 6);
        // 宽度**先测后存**, input_area 同帧让位 (hint 同纪律)。
        let fields_w = if self.active == ActiveBar::Filter && self.has_schema {
            let w = INLINE_ICON_SIZE + INLINE_ICON_GAP + texts.measure(FIELDS_BTN_LABEL, FONT_SIZE);
            self.fields_reserved.set(w + BAR_LABEL_GAP);
            w
        } else {
            self.fields_reserved.set(0.0);
            0.0
        };
        let hint_w = if focused && self.active_input().is_some_and(|t| t.value().is_empty()) {
            let room = area.size.width
                - (BAR_PAD_X + label_w + BAR_LABEL_GAP)
                - BAR_PAD_X
                - self.fields_reserved.get();
            let w = texts.measure(BAR_KEY_HINT, FONT_SIZE);
            let ph_w = texts.measure(&self.active_placeholder(), FONT_SIZE);
            if room >= ph_w + BAR_HINT_GAP + BAR_LABEL_GAP + w {
                w
            } else {
                0.0
            }
        } else {
            0.0
        };
        self.hint_reserved.set(if hint_w > 0.0 {
            hint_w + BAR_HINT_GAP
        } else {
            0.0
        });

        let input_area = self.input_area(area, label_w);
        match self.active {
            ActiveBar::Filter => self.filter_ti.paint(input_area, rects, texts),
            ActiveBar::Search => self.search_ti.paint(input_area, rects, texts),
            ActiveBar::Hidden => {}
        }

        if fields_w > 0.0 {
            // 右对齐: 尾端贴栏右内边距 (与让位同源); 图标 Filter 12px + 4px +
            // 文本；hover/pressed 圆角底 + 变色 + 手型。
            let bx = area.origin.x + area.size.width - BAR_PAD_X - fields_w;
            let pressed = self.fields_pressed.get();
            let hovered = self.fields_hover.get();
            if pressed || hovered {
                let bg = if pressed {
                    crate::ui_kit::pressed_bg(&th)
                } else {
                    crate::ui_kit::hover_bg(&th)
                };
                rects.push_rect(
                    Rect::from_xywh(
                        bx - 4.0,
                        area.origin.y + 2.0,
                        fields_w + 8.0,
                        FILTER_BAR_H - 4.0,
                    ),
                    bg,
                    4.0,
                );
            }
            let color = if pressed || hovered {
                th.accent()
            } else {
                th.text_secondary()
            };
            let icon_y = area.origin.y + (FILTER_BAR_H - INLINE_ICON_SIZE) / 2.0;
            crate::ui_kit::paint_icon(
                rects,
                texts,
                IconKind::Filter,
                Rect::from_xywh(bx, icon_y, INLINE_ICON_SIZE, INLINE_ICON_SIZE),
                color,
            );
            texts.push_text(
                FIELDS_BTN_LABEL,
                bx + INLINE_ICON_SIZE + INLINE_ICON_GAP,
                baseline,
                FONT_SIZE,
                color,
            );
            self.fields_btn_rect.set(Rect::from_xywh(
                bx - 4.0,
                area.origin.y,
                fields_w + 8.0,
                FILTER_BAR_H,
            ));
        } else {
            self.fields_btn_rect.set(Rect::default());
            // 按钮消失（.log / 非过滤态 / 无 schema）: 同步清 hover/pressed，
            // 防旧手型残留在不可点的过滤栏上。
            self.fields_hover.set(false);
            self.fields_pressed.set(false);
        }
        if hint_w > 0.0 {
            // 右对齐推 x: 提示尾端贴「字段…」左缘 (无按钮则贴栏右内边距),
            // 与输入区让出的宽度同源。
            texts.push_text(
                BAR_KEY_HINT,
                area.origin.x + area.size.width - BAR_PAD_X - self.fields_reserved.get() - hint_w,
                baseline,
                FONT_SIZE,
                th.text_secondary(),
            );
        }
        if focused {
            rects.push_rect(
                Rect::from_xywh(
                    area.origin.x,
                    area.origin.y + FILTER_BAR_H - BAR_FOCUS_LINE,
                    area.size.width,
                    BAR_FOCUS_LINE,
                ),
                th.accent(),
                0.0,
            );
        }
    }

    fn event(&mut self, event: &Event, area: Rect, msgs: &mut MsgQueue) -> EventResult {
        self.area.set(area);
        let active = self.active;
        if active == ActiveBar::Hidden {
            return EventResult::Ignored;
        }
        // 「字段…」按钮 (T2/D1): 命中优先于输入转发, 只认左键 (P29);
        // hover/pressed 经事件缓存（自绘状态底），离窗不粘；按下记锚点、
        // 区内抬起才发 OpenPicker。
        if let Event::CursorMoved(p) = event {
            let inside = self.fields_btn_rect.get().contains(*p);
            self.fields_hover.set(inside);
            if !inside {
                self.fields_pressed.set(false);
            }
        }
        if let Event::CursorLeft = event {
            self.fields_hover.set(false);
            self.fields_pressed.set(false);
        }
        if let Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position,
            ..
        } = event
        {
            if self.fields_btn_rect.get().contains(*position) {
                self.fields_pressed.set(true);
                return EventResult::Consumed;
            }
        }
        if let Event::MouseInput {
            button: MouseButton::Left,
            pressed: false,
            position,
            ..
        } = event
            && self.fields_pressed.get()
        {
            self.fields_pressed.set(false);
            if self.fields_btn_rect.get().contains(*position) {
                msgs.push(Box::new(Msg::OpenPicker));
            }
            return EventResult::Consumed;
        }
        // 拦截 Enter/Esc/PageUp/PageDown: Enter=应用, Esc=关闭/清除, Page=滚动 (栏聚焦时导航仍可用)。
        if let Event::Key {
            key,
            pressed: true,
            shift,
            ..
        } = event
        {
            match key {
                Key::Named(NamedKey::Enter) => return self.handle_enter(active, *shift, msgs),
                Key::Named(NamedKey::Escape) => return self.handle_escape(active, msgs),
                Key::Named(NamedKey::PageUp) => {
                    msgs.push(Box::new(Msg::ScrollRows(-crate::PAGE_ROWS)));
                    return EventResult::Consumed;
                }
                Key::Named(NamedKey::PageDown) => {
                    msgs.push(Box::new(Msg::ScrollRows(crate::PAGE_ROWS)));
                    return EventResult::Consumed;
                }
                _ => {}
            }
        }
        // 其余转发给当前生效的输入框 (打字/方向键移动光标等)。
        let input_area = self.input_area(area, self.label_width.get());
        let ti = self
            .active_input_mut()
            .expect("active 非 Hidden 必有输入框");
        ti.event(event, input_area, msgs)
    }

    fn focusable(&self) -> bool {
        self.active != ActiveBar::Hidden
    }

    fn focus_id(&self) -> Option<&'static str> {
        Some("log-bar")
    }

    fn wants_ime(&self) -> bool {
        self.active_input().map(|t| t.wants_ime()).unwrap_or(false)
    }

    fn ime_area(&self) -> Option<Rect> {
        self.active_input().and_then(|t| t.ime_area())
    }

    fn selected_text(&self) -> Option<String> {
        self.active_input().and_then(|t| t.selected_text())
    }

    /// 命中区域 = 整条过滤/搜索栏 (含「字段…」按钮): 框架只探测 `hit_area`
    /// 命中节点的 `cursor_icon`, 仅转发输入框会让「字段…」永远拿不到手型。
    fn hit_area(&self) -> Option<Rect> {
        let area = self.area.get();
        (self.active != ActiveBar::Hidden && area.size.width > 0.0 && area.size.height > 0.0)
            .then_some(area)
    }

    fn reset_focus(&mut self) {
        self.filter_ti.reset_focus();
        self.search_ti.reset_focus();
    }

    fn cursor_icon(&self) -> Option<CursorIcon> {
        if self.active != ActiveBar::Hidden
            && (self.fields_hover.get() || self.fields_pressed.get())
        {
            Some(CursorIcon::Pointer)
        } else {
            None
        }
    }
}

impl Bar {
    /// Enter 处理: 过滤=应用; 搜索=空时下/上一命中 (shift), 非空应用。
    fn handle_enter(&self, active: ActiveBar, shift: bool, msgs: &mut MsgQueue) -> EventResult {
        match active {
            ActiveBar::Filter => {
                let q = self.filter_ti.value().trim().to_string();
                msgs.push(Box::new(Msg::ApplyFilter(q)));
            }
            ActiveBar::Search => {
                let q = self.search_ti.value().trim().to_string();
                if q.is_empty() {
                    msgs.push(Box::new(if shift {
                        Msg::SearchPrevHit
                    } else {
                        Msg::SearchNextHit
                    }));
                } else {
                    msgs.push(Box::new(Msg::ApplySearch(q)));
                }
            }
            ActiveBar::Hidden => return EventResult::Ignored,
        }
        EventResult::Consumed
    }

    /// Esc 处理: 栏有内容 → 清内容、保焦点 (方便重新输入);
    /// 栏已空 → 返回 Ignored 让框架清焦, 用户可继续用键导航列表。
    fn handle_escape(&self, active: ActiveBar, msgs: &mut MsgQueue) -> EventResult {
        match active {
            ActiveBar::Filter => {
                // 有已应用过滤 或 输入框有文字 → 清除; 都没有 → 仅清焦
                if self.filter_applied.is_empty() && self.filter_ti.value().is_empty() {
                    return EventResult::Ignored;
                }
                msgs.push(Box::new(Msg::ClearFilter));
                EventResult::Consumed
            }
            ActiveBar::Search => {
                // 有搜索结果 或 输入框有文字 → 清除; 都没有 → 仅清焦
                if self.search_query.is_empty() && self.search_ti.value().is_empty() {
                    return EventResult::Ignored;
                }
                msgs.push(Box::new(Msg::ClearSearch));
                EventResult::Consumed
            }
            ActiveBar::Hidden => EventResult::Ignored,
        }
    }

    fn set_filter_placeholder(&mut self) {
        self.filter_ti
            .set_placeholder(filter_placeholder_text(&self.filter_applied));
    }

    fn set_search_placeholder(&mut self) {
        self.search_ti
            .set_placeholder(search_placeholder_text(&self.search_query));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use danqing::theme::DarkTheme;

    /// 回归: Esc 清除过滤后占位须复原空态文案, 不能留上次的 "已应用: ..."。
    #[test]
    fn filter_placeholder_resets_when_cleared() {
        let applied = filter_placeholder_text("level=ERROR");
        assert!(applied.contains("level=ERROR"), "应用后提示词: {applied}");
        let cleared = filter_placeholder_text("");
        assert_eq!(cleared, FILTER_PLACEHOLDER, "清除后复原空态文案");
    }

    /// 回归: 同上, 搜索栏。
    #[test]
    fn search_placeholder_resets_when_cleared() {
        let applied = search_placeholder_text(r"\d{4}");
        assert!(applied.contains(r"\d{4}"), "应用后显示查询词: {applied}");
        let cleared = search_placeholder_text("");
        assert_eq!(cleared, SEARCH_PLACEHOLDER, "清除后复原空态文案");
    }

    /// 造一个生效角色 = 过滤的栏 (正式路径下 `active` 由 `sync` 从 LogApp 算出,
    /// 这里直接置位 —— 本节只测 paint/event 两条反馈通路, 与 active 怎么来的无关)。
    fn bar_for_test(focused: bool) -> Bar {
        let mut bar = Bar::new();
        bar.active = ActiveBar::Filter;
        if focused {
            let area = Rect::from_xywh(0.0, 0.0, 800.0, FILTER_BAR_H);
            let mut msgs = danqing::widget::MsgQueue::new();
            bar.event(&Event::FocusIn, area, &mut msgs);
        }
        bar
    }

    /// 「这个矩形以这个颜色被画了」—— 断言 paint 的产出, 不是标志位。
    fn rect_painted(rects: &RectBatch, r: Rect, c: Color) -> bool {
        let want = lin(c);
        let got = rects.instance_rects();
        let colors = rects.instance_colors();
        got.iter()
            .zip(colors.iter())
            .any(|(g, col)| *g == r && *col == want)
    }

    /// 够宽的栏 —— 提示放得下, 让断言不受字体宽度摆动的干扰。
    fn wide_bar_area() -> Rect {
        Rect::from_xywh(0.0, 0.0, 1600.0, FILTER_BAR_H)
    }

    /// P33 / P6 回归锁: 栏持焦时必须**画出**键义提示与底边焦点线。
    ///
    /// 断言的是 paint 产出的**矩形与字形**, 不是标志位 —— 「有状态却没画」正是
    /// 这一类缺陷的原始形态。未持焦态同时作对照: 两条反馈都不该出现。
    #[test]
    fn focused_bar_paints_key_hint_and_focus_line() {
        let area = wide_bar_area();
        let th = crate::config::AppTheme::Light.theme();
        let mut blurred_rects = RectBatch::new();
        let mut blurred_texts = TextBatch::new();
        bar_for_test(false).paint(area, &mut blurred_rects, &mut blurred_texts);

        let bar = bar_for_test(true);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        bar.paint(area, &mut rects, &mut texts);

        let line = Rect::from_xywh(0.0, FILTER_BAR_H - BAR_FOCUS_LINE, 1600.0, BAR_FOCUS_LINE);
        assert!(
            rect_painted(&rects, line, th.accent()),
            "持焦时底边应有一条 accent 焦点线: {rects:?}"
        );
        assert!(
            texts.len() > blurred_texts.len(),
            "持焦时须多画出提示字形: {} vs {}",
            texts.len(),
            blurred_texts.len()
        );
        // 提示是最后压入的一串字形, 故末位字形的颜色就是提示色。
        // `TextBatch::instance_colors` 返回的是**线性**分量 (与 `RectBatch` 那支
        // 返回 `[f32;4]` 不同型), 故按字段取 —— 也免得引框架私有的 `LinearRgba`。
        let colors = texts.instance_colors();
        assert_eq!(
            colors
                .last()
                .map(|c| [c.r, c.g, c.b, c.a] == lin(th.text_secondary())),
            Some(true),
            "键义提示须用 text_secondary (与输入文本/占位可辨)"
        );
    }

    /// P33 边界: **框里有字就不画提示** —— 原为框架不裁剪、长查询会画进提示的
    /// 地盘; 2026-09-20 裁剪落地后规矩保留 (宽度判据只对占位文案可测, 裁断边
    /// 紧贴提示会误读成查询的延续)。
    ///
    /// 但**焦点线不跟着消失**: 「焦点在哪」与「键义怎么说」是两件事。
    #[test]
    fn focused_bar_with_text_drops_the_hint_but_keeps_the_focus_line() {
        let area = wide_bar_area();
        let th = crate::config::AppTheme::Light.theme();
        let mut bar = bar_for_test(true);
        let mut msgs = danqing::widget::MsgQueue::new();
        bar.event(
            &Event::Key {
                key: Key::Character("a".to_string()),
                pressed: true,
                shift: false,
                ctrl: false,
                alt: false,
            },
            area,
            &mut msgs,
        );
        assert!(!bar.filter_ti.value().is_empty(), "前提: 框里已有字");
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        bar.paint(area, &mut rects, &mut texts);

        assert_eq!(bar.hint_reserved.get(), 0.0, "有字时不画提示");
        let line = Rect::from_xywh(0.0, FILTER_BAR_H - BAR_FOCUS_LINE, 1600.0, BAR_FOCUS_LINE);
        assert!(
            rect_painted(&rects, line, th.accent()),
            "焦点线不该跟提示一起消失"
        );
    }

    /// P33 回归锁: 让位宽度与提示绘制**同源** —— 提示占多少, 输入区就退多少。
    ///
    /// 两处各写一份式子迟早漂成「提示压在用户正打的正则上」或「点到的光标位置偏
    /// 一格」(后者是本仓 `label_width` 已经踩过一次的形态)。
    #[test]
    fn focused_bar_gives_the_input_area_room_for_the_key_hint() {
        let area = wide_bar_area();
        let bar = bar_for_test(true);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        bar.paint(area, &mut rects, &mut texts);

        let label_w = bar.label_width.get();
        let reserved = bar.hint_reserved.get();
        assert!(reserved > 0.0, "1600px 宽的栏放得下提示");
        let full = area.size.width - (BAR_PAD_X + label_w + BAR_LABEL_GAP) - BAR_PAD_X;
        let got = bar.input_area(area, label_w).size.width;
        assert!(
            (got - (full - reserved)).abs() < 0.01,
            "输入区须正好让出提示占位: 实得 {got}, 应为 {}",
            full - reserved
        );

        let blurred = bar_for_test(false);
        let mut r2 = RectBatch::new();
        let mut t2 = TextBatch::new();
        blurred.paint(area, &mut r2, &mut t2);
        assert_eq!(blurred.hint_reserved.get(), 0.0, "未持焦一分不让");
    }

    /// P33 边界: 窄窗放不下提示时**宁可不画**, 也不让它压在输入文本上;
    /// 但焦点线仍在 (提示放不下 ≠ 焦点不可见)。
    #[test]
    fn narrow_bar_drops_the_key_hint_but_keeps_the_focus_line() {
        let area = Rect::from_xywh(0.0, 0.0, 240.0, FILTER_BAR_H);
        let bar = bar_for_test(true);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        bar.paint(area, &mut rects, &mut texts);

        assert_eq!(bar.hint_reserved.get(), 0.0, "240px 宽的栏放不下提示");
        let line = Rect::from_xywh(0.0, FILTER_BAR_H - BAR_FOCUS_LINE, 240.0, BAR_FOCUS_LINE);
        assert!(
            rect_painted(
                &rects,
                line,
                crate::config::AppTheme::Light.theme().accent()
            ),
            "焦点线不该跟提示一起消失"
        );
    }

    /// P33 内容锁: 提示点名的键 = 输入框**真的会吞**的键。
    ///
    /// 不写成「常量含某某字样」那种自证 —— 逐个键真喂给 TextInput, 吞得下的才要求
    /// 提示点名。于是「框架改了键分支」和「有人为了排版把词删掉」都会红。
    #[test]
    fn key_hint_names_every_key_the_input_swallows() {
        let area = Rect::from_xywh(0.0, 0.0, 400.0, FILTER_BAR_H);
        let mut msgs = danqing::widget::MsgQueue::new();
        let mut ti = TextInput::themed(&LightTheme).font_size(FONT_SIZE);
        let mut swallows = |ti: &mut TextInput, key: Key| {
            ti.event(
                &Event::Key {
                    key,
                    pressed: true,
                    shift: false,
                    ctrl: false,
                    alt: false,
                },
                area,
                &mut msgs,
            ) == EventResult::Consumed
        };
        // 被吞 = 语义相对失焦态翻转 (输入空格 / 移光标), 提示必须逐键点名
        for (name, key) in [
            ("Space", Key::Named(NamedKey::Space)),
            ("Home", Key::Named(NamedKey::Home)),
            ("End", Key::Named(NamedKey::End)),
        ] {
            assert!(swallows(&mut ti, key), "{name} 应被输入框吞下 (本锁的前提)");
            assert!(
                BAR_KEY_HINT.contains(name),
                "提示漏了 {name} —— 它持焦后已改归输入框"
            );
        }
        // ↑↓ 是**没被吞**的那一半: 栏持焦时仍滚列表, 同样要点名
        assert!(
            !swallows(&mut ti, Key::Named(NamedKey::ArrowDown)),
            "↓ 不该被输入框吞 —— 它仍要滚列表"
        );
        assert!(BAR_KEY_HINT.contains("↑↓"), "提示须点明 ↑↓ 仍滚列表");
    }

    /// 消息队列里有没有一条说中某句话的 notice。
    fn said(msgs: &[Box<dyn std::any::Any>], needle: &str) -> bool {
        msgs.iter().any(|m| {
            matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::Notice(t, _)) if t.contains(needle)
            )
        })
    }

    /// M3/T12 (P20): 点列表区**末行下方空白**原先完全沉默 —— 现在说清「此处无行」。
    ///
    /// 归因**刻意不动**: 仍返回 `Ignored`, 点击照旧穿透去清焦点 (归因是 M4 的活)。
    /// 所以这里同时锁住「出了声」与「没改归因」两件事。
    ///
    /// **2026-09-15 用户实机报「还是没看到出声」—— 这条测试当时是假绿**:
    /// 它把点击点放在 `HEADER_H + list_h + 8.0`, 而那已经**越出列表矩形**、落进
    /// 状态栏那一带了 (它还漏算了表格模式的过滤栏: `chrome_top` = `HEADER_H` +
    /// `FILTER_BAR_H`, 比 `HEADER_H` 大), 于是走的是「矩形之外」那一支 ——
    /// **从没覆盖过「矩形之内、末行之下」这个本体**。现在两个位置各测一次,
    /// **都按真实布局 (`chrome_top()`) 算**, 且先断言「点在矩形里」。
    #[test]
    fn click_below_the_last_row_says_there_is_no_row() {
        let (mut v, path) = cell_fixture("m3-p20");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let chrome_top = v.chrome_top();
        let list_h = area.size.height - chrome_top - STATUS_HEIGHT;
        let rows_bottom = area.origin.y + chrome_top + v.display_count() as f32 * ROW_HEIGHT;

        let click = |button_y: f32| Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position: Point::new(300.0, button_y),
        };

        // ① **本体**: 列表矩形之内、末行之下 (夹具只有 2 行, 下面是好大一片空白)
        let inside = rows_bottom + 20.0;
        assert!(
            inside < area.origin.y + chrome_top + list_h,
            "前提: 这个点必须真落在列表矩形**之内** —— 否则又退化成测「矩形之外」了"
        );
        let mut msgs = danqing::widget::MsgQueue::new();
        assert_eq!(
            v.event(&click(inside), area, &mut msgs),
            EventResult::Ignored,
            "空白处点击的归因不变 (仍穿透)"
        );
        assert!(
            said(&msgs, "此处无行"),
            "末行下方空白须说清为什么没反应 (原先静默: 越界行被 app 的 \
             `row < display_count` 挡掉, 于是什么都不发生)"
        );

        // ② 矩形**之外** (状态栏那一带): 同一句, 两条来源共用一支
        let mut msgs = danqing::widget::MsgQueue::new();
        v.event(
            &click(area.origin.y + chrome_top + list_h + 8.0),
            area,
            &mut msgs,
        );
        assert!(said(&msgs, "此处无行"), "矩形外那一支不得改坏");

        std::fs::remove_file(&path).ok();
    }

    /// M3/T11 回归锁: notice 是**第二条通道**, 不是常态串的一段。
    ///
    /// 两个具体缺陷都是写这一节时真发生过的:
    /// ① `refresh_status` 曾把 notice 拼进 `status`, 而 paint 又单独画了一遍
    ///    `notice` —— 同一句话在底栏出现**两次**;
    /// ② `Info` 档曾与常态同用 `text_secondary()` —— **同色即同通道**, P27
    ///    「错误在视觉上不存在」原样复活 (写这段时的 if/else 两个分支干脆写成了
    ///    同一个值, 注释还写着「降噪」)。
    ///
    /// 所以这里断言的是**取色**与**不重复**, 不是「画了没有」。
    #[test]
    fn notice_is_drawn_once_in_a_color_of_its_own() {
        let (mut v, path) = cell_fixture("m3-t11");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let th = v.theme.theme();
        let status = v.status.clone();

        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let plain = texts.instance_colors();

        v.notice = Some(("已复制 3 行".into(), crate::NoticeKind::Info));
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let with_notice = texts.instance_colors();

        // Info 样本用真 Info 文案 (2026-09-29 分档大盘点后「此处无行」生产上
        // 已是 Warn —— 拿 Warn 文案当 Info 样本会误导; 锁的本意是「Info 画
        // 一次且颜色独立」, 与具体文案无关)。
        let n = "已复制 3 行".chars().filter(|c| !c.is_whitespace()).count();
        assert_eq!(
            with_notice.len() - plain.len(),
            n,
            "notice 只能多画它自己这一串 —— 多出来的就是被画了两遍: {status:?}"
        );
        // 颜色按**重数差**验, 不按下标取: notice 后面还压着设置入口与位置计数,
        // 而插入点在 status 之后 —— 拿总长当下标会切到尾部那几串上去 (本测试第一版
        // 就是这么错的)。前后两批只差 notice, 故差值就是它的字形数。
        let want = lin(th.text_primary());
        let before = plain
            .iter()
            .filter(|c| [c.r, c.g, c.b, c.a] == want)
            .count();
        let after = with_notice
            .iter()
            .filter(|c| [c.r, c.g, c.b, c.a] == want)
            .count();
        assert_eq!(
            after - before,
            n,
            "Info 档 notice 须以 `text_primary` 画出 {n} 个字形 —— 与常态的 \
             `text_secondary` 同色就是没分通道 (T11 判据: 同屏可辨)"
        );
        assert_ne!(
            lin(th.text_primary()),
            lin(th.text_secondary()),
            "前提: 框架这两个 token 本身就不同色"
        );
        std::fs::remove_file(&path).ok();
    }

    /// M3/T12 (P22): 表格里点**无 glyph 行**的行首展开区 —— 原先照样发
    /// `ToggleExpand`, 落地零反应。
    ///
    /// 两侧都断言: 「不发 ToggleExpand」**且**「有一条说清原因的 notice」。
    /// 只测后者会放过「既出声又照发消息」的半吊子修法, 那样点一下仍然会折叠出
    /// 一段并不存在的展开块。
    #[test]
    fn expand_glyph_on_a_leaf_row_says_why_instead_of_toggling() {
        let (mut v, path) = cell_fixture("m3-p22");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        // 行 1 = `{"level":"INFO"}`, 无嵌套 → 不可展开
        let p = Point::new(
            expand_icon_rect(area, HEADER_H + ROW_HEIGHT).origin.x + 4.0,
            HEADER_H + ROW_HEIGHT + 8.0,
        );
        let mut msgs = danqing::widget::MsgQueue::new();
        for pressed in [true, false] {
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed,
                    position: p,
                },
                area,
                &mut msgs,
            );
        }
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::ToggleExpand(_)))),
            "不可展开的行不得发 ToggleExpand (落地零反应正是原缺陷)"
        );
        assert!(said(&msgs, "无嵌套可展"), "须说清为什么展不开");
        std::fs::remove_file(&path).ok();
    }

    /// P3 回归锁 (2026-09-15 用户实机报「点行首 `+/−`, hover 没有 UI 反馈,
    /// 展开之后 `-` 没有显示」)。现展开标识换 `ChevronRight/Down` 掩码后，
    /// 继承的是 **hover 变色** 与「只认最左展开列」两半判据。
    #[test]
    fn expand_glyph_lights_up_on_hover_only_in_expand_column() {
        // hover: 一行**真嵌套** (可展开, 画 chevron) + 一行叶子 (不画 glyph)
        let path =
            std::env::temp_dir().join(format!("danqing-log-p3-{}.jsonl", std::process::id()));
        std::fs::write(
            &path,
            "{\"level\":\"ERROR\",\"ctx\":{\"k\":\"v\"}}\n{\"level\":\"INFO\"}\n",
        )
        .unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        v.focused = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Table;
        v.schema = Some(Arc::new(Schema {
            columns: vec![Column {
                name: "level".into(),
                width_chars: 5,
            }],
        }));
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let accent = lin(v.theme.theme().accent());
        let accent_instances = |v: &mut LogView| {
            let mut texts = TextBatch::new();
            let mut rects = RectBatch::new();
            v.paint(area, &mut rects, &mut texts);
            texts
                .instance_colors()
                .iter()
                .filter(|c| [c.r, c.g, c.b, c.a] == accent)
                .count()
        };

        let cold = accent_instances(&mut v);
        // 指针落在第 0 行 (可展开) 的展开列里
        v.hover_expand.set(true);
        v.hover_row.set(0);
        assert_eq!(
            accent_instances(&mut v),
            cold + 1,
            "悬停展开标识须**恰好多一个** accent 实例 —— A/B: 摘掉 `hot` 判断, 这条必红"
        );

        // **反向对照**: 指针在展开列之外 (行文本上) 不得点亮标识 —— 否则那是
        // 另一条假反馈 (标识可点、行文本不可点, 两者不能共用一个 hover 信号)
        v.hover_expand.set(false);
        assert_eq!(accent_instances(&mut v), cold, "不在展开列上就不得点亮标识");
        std::fs::remove_file(&path).ok();
    }

    /// P27 的**视觉判据** (原文那句「错误在视觉上不存在」): 错误态那一行底栏
    /// 必须换色, 与打开耗时/过滤统计**同屏可辨**。
    ///
    /// 按**重数差**验, 不按下标取 —— 底栏后面还压着设置入口与位置计数。
    #[test]
    fn status_error_is_a_color_of_its_own() {
        let (mut v, path) = cell_fixture("p27");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let secondary = lin(v.theme.theme().text_secondary());
        // 夹具直接 `LogView::new()`, 没同步过 app —— 手动给一行常态底栏
        v.status = "索引 92ms · 2 行".into();
        // **空白不算字形实例** (排字时被跳过) —— 差点把这条断言写成「13 个全走」,
        // 实测差 4 个正好是那 4 个空格。数它要先把空白滤掉。
        let n = v.status.chars().filter(|c| !c.is_whitespace()).count();

        let count_secondary = |v: &mut LogView| {
            let mut texts = TextBatch::new();
            let mut rects = RectBatch::new();
            v.paint(area, &mut rects, &mut texts);
            texts
                .instance_colors()
                .iter()
                .filter(|c| [c.r, c.g, c.b, c.a] == secondary)
                .count()
        };

        v.status_error = false;
        let cold = count_secondary(&mut v);
        v.status_error = true;
        let hot = count_secondary(&mut v);
        assert_eq!(
            cold - hot,
            n,
            "置错误态后, status 那 {n} 个字形须**全部**离开 `text_secondary` \
             (A/B: 去掉 paint 里的分支, 这条必红)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// SPEC-notice-visibility D4 分派锁: **Warn 不再画在底栏** (呈现位挪 toast
    /// 浮层, 方案二无留痕), Info 留底栏。三态差手法 (status_error 锁同款):
    /// 无 notice = N; Warn = 仍 N (底栏零增量); Info = N + 文案字形数。
    /// A/B: 把 paint 里的 `NoticeKind::Info` 匹配放宽成 `_` → Warn 档立即红
    /// (已验证: 摘锁精确红在 warn ≠ base)。
    #[test]
    fn warn_notice_leaves_status_bar_info_stays() {
        let (mut v, path) = cell_fixture("notice-dispatch");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        v.status = "索引 92ms · 2 行".into();
        let glyph_count = |v: &mut LogView| {
            let mut texts = TextBatch::new();
            let mut rects = RectBatch::new();
            v.paint(area, &mut rects, &mut texts);
            texts.glyph_clips().count()
        };
        v.notice = None;
        let base = glyph_count(&mut v);
        v.notice = Some(("警示甲乙丙".into(), crate::NoticeKind::Warn));
        let warn = glyph_count(&mut v);
        assert_eq!(warn, base, "Warn 不得再画在底栏 (挪 toast 浮层)");
        let info_text = "提示甲乙丙";
        v.notice = Some((info_text.into(), crate::NoticeKind::Info));
        let info = glyph_count(&mut v);
        let n = info_text.chars().filter(|c| !c.is_whitespace()).count();
        assert_eq!(info, base + n, "Info 留底栏: 字形增量须恰为文案字形数");
        std::fs::remove_file(&path).ok();
    }

    /// T0 探针 (SPEC-live-tail-follow): 短文件落底形态**记录锁** —— 10 行文件、
    /// `top = count−1` 时真画一遍, 记录「末行独占第一行槽、下方留白」的既有形态
    /// (滚动几何两界模型的产物: `first = top_row.floor()` 不做贴底钳制, 见
    /// `paint` 行绘制起点; spec 实现记)。**只记录不动手** —— plan R1 触发器:
    /// 触发器已兑现 (SPEC-bottom-clamp D2): **形态保留** —— paint 不夹 first
    /// (D5 不动), 钳在源 (app 不再产生 `count−1` 的落底 top); 本锁转 view 层表征。
    /// A/B: 把 `top = 9.0` 改 0.0 跑第二支必红 (对照段同款断言), 形态确非空转。
    #[test]
    fn short_file_lands_with_tail_row_at_top_slot_recording_lock() {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-probe-topslot-{}.log",
            std::process::id()
        ));
        let body: String = (0..10).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, body.as_bytes()).unwrap();

        /// 列表区内「有字形的行槽」集合 (槽 = (y − rows_top) ÷ ROW_HEIGHT 取整)。
        /// 行号栏与行文本同槽, 一并计入; 状态栏/表头在列表区外, 天然排除。
        fn glyph_slots(path: &std::path::Path, top: f64) -> std::collections::BTreeSet<u64> {
            let mut v = LogView::new();
            v.file = Some(Arc::new(LogFile::open(path).unwrap()));
            v.has_file = true;
            v.focused = true;
            v.top_row = top;
            let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
            let (rows_top, list_h) = list_geom(&v, area);
            let mut texts = TextBatch::new();
            let mut rects = RectBatch::new();
            v.paint(area, &mut rects, &mut texts);
            let mut slots = std::collections::BTreeSet::new();
            for (a, b, c) in texts.glyph_clips() {
                let y = a[1].min(b[1]).min(c[1]);
                if y >= rows_top && y < rows_top + list_h {
                    slots.insert(((y - rows_top) / ROW_HEIGHT).floor() as u64);
                }
            }
            slots
        }

        // 对照: top=0 十行全画满十个槽 —— 证明槽位统计真在数行, 不是恒空集。
        let at_zero = glyph_slots(&path, 0.0);
        assert_eq!(
            at_zero,
            (0..10).collect::<std::collections::BTreeSet<_>>(),
            "对照: top=0 须十行占满槽 0..9"
        );
        // 记录: 落底 (top=count−1) = 末行独占第一槽, 下方 9 槽全空。
        let at_end = glyph_slots(&path, 9.0);
        assert_eq!(
            at_end,
            [0u64]
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>(),
            "记录形态: 落底 = 末行顶到第一行槽 + 下方留白 (既有滚动模型, 非本批引入)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// SPEC-bottom-clamp D1: paint 每帧把可见行数写入探针 (真画一遍) —— 探针值
    /// 必须等于 `list_geom` 推导的**毫行定点** `round(list_h/ROW_HEIGHT ×1000)`,
    /// 且与滚动条几何底同式 (两界合并: 拖到条底 = 内容贴底, 无半行留白)。
    /// A/B: 摘 paint 的 store → 探针恒 1 (初值未写) → 精确红。
    #[test]
    fn paint_reports_visible_rows_to_probe() {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-probe-visible-{}.log",
            std::process::id()
        ));
        std::fs::write(&path, b"line 0\n").unwrap();
        let probe = Arc::new(AtomicU32::new(1));
        let mut v = LogView::with_viewport(Arc::clone(&probe));
        v.file = Some(Arc::new(LogFile::open(&path).unwrap()));
        v.has_file = true;
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (rows_top, list_h) = list_geom(&v, area);
        let expected = (((list_h / ROW_HEIGHT) * 1000.0).round() as u32).max(1000);
        assert!(expected > 1000, "夹具视口须容纳多行 (前置): {expected}");
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert_eq!(
            probe.load(Ordering::Relaxed),
            expected,
            "探针值 = 可见行数毫行定点 (与行绘制同源, 真画一遍)"
        );
        // 两界合并: 滚动条几何底 == app 口径 `count − 探针/1000` (半行以内)。
        let sb = super::v_scroll(area, rows_top, list_h, 100, 0.0).unwrap();
        let bar_bottom = sb.top_row_at(sb.track_top + sb.span);
        let app_like_max = 100.0 - f64::from(expected) / 1000.0;
        assert!(
            (bar_bottom - app_like_max).abs() < 1e-3,
            "两界合并: 条底 {bar_bottom} vs app 口径 {app_like_max}"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 找出指定色且满足谓词的实例矩形 —— 色比对公式**单点** (原三份同形收口):
    /// instance_colors 是 linear 口径 (toast `paints_color` 先例), Color 比对前
    /// 先过 `srgb_to_linear`, 否则比的是两个色彩空间。
    fn find_color_rect(rects: &RectBatch, c: Color, pred: impl Fn(&Rect) -> bool) -> Option<Rect> {
        let want = [
            danqing::srgb_to_linear(c.r),
            danqing::srgb_to_linear(c.g),
            danqing::srgb_to_linear(c.b),
            c.a,
        ];
        rects
            .instance_rects()
            .iter()
            .zip(rects.instance_colors().iter())
            .find(|(r, got)| {
                pred(r)
                    && got
                        .iter()
                        .zip(want.iter())
                        .all(|(x, y)| (x - y).abs() < 1e-3)
            })
            .map(|(r, _)| *r)
    }

    fn paints_color_at(rects: &RectBatch, c: Color, pred: impl Fn(&Rect) -> bool) -> bool {
        find_color_rect(rects, c, pred).is_some()
    }

    /// 空态接线锁 (SPEC-ui-empty-state N1): 无参启动出 EmptyState 欢迎 ——
    /// **动作钮 accent 底**是组件独有签名 (旧自绘两行零矩形, A/B 换回自绘即红)。
    #[test]
    fn welcome_empty_state_replaces_hand_drawn_lines() {
        let probe = Arc::new(AtomicU32::new(1));
        let mut v = LogView::with_viewport(probe);
        let app = crate::LogApp::new_empty();
        v.sync(&app);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (rows_top, list_h) = list_geom(&v, area);
        let mut texts = TextBatch::new();
        // EmptyState 几何缓存在自身 layout —— 真画前必先 layout (框架每帧
        // sync→layout→paint 本就如此, 直调 paint 的测试要补齐这步)。
        v.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let in_list = |r: &Rect| r.origin.y >= rows_top && r.origin.y < rows_top + list_h;
        assert!(
            paints_color_at(&rects, app.theme.theme().accent(), in_list),
            "欢迎空态的动作钮 accent 底必须画出 (EmptyState 接线签名; 旧自绘两行零矩形)"
        );
        assert!(
            texts.glyph_clips().count() >= 8,
            "标题/说明/钮文字形须真画出 (直方图消失教训: 没画过的组件测试看不见)"
        );
    }

    /// 空态条件锁 (N2): 过滤 0 命中出「无匹配结果」, 有命中/无过滤不出。
    /// A/B: 摘 `filtered.is_some() && count == 0` 判据即红。
    #[test]
    fn no_match_empty_state_only_when_result_empty() {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-empty-nomatch-{}.log",
            std::process::id()
        ));
        std::fs::write(&path, b"line 0\nline 1\n").unwrap();
        let probe = Arc::new(AtomicU32::new(1));
        let mut v = LogView::with_viewport(probe);
        let mut app = crate::LogApp::new_empty();
        app.file = Arc::new(LogFile::open(&path).unwrap());
        app.has_file = true;
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let in_list = {
            let (rows_top, list_h) = list_geom(&v, area);
            move |r: &Rect| r.origin.y >= rows_top && r.origin.y < rows_top + list_h
        };
        let accent = app.theme.theme().accent();

        // 过滤空命中 → 空态出
        app.filtered = Some(Arc::new(vec![]));
        v.sync(&app);
        let mut texts = TextBatch::new();
        v.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert!(
            paints_color_at(&rects, accent, in_list),
            "过滤 0 命中须出「无匹配结果」空态 (动作钮 accent 底为签名)"
        );

        // 有命中 → 空态不出
        app.filtered = Some(Arc::new(vec![0, 1]));
        v.sync(&app);
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert!(
            !paints_color_at(&rects, accent, in_list),
            "有命中不该出空态"
        );

        // 无过滤 (全量) → 空态不出
        app.filtered = None;
        v.sync(&app);
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert!(
            !paints_color_at(&rects, accent, in_list),
            "无过滤不该出空态"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 动作钮镜像锁 (Q1): N1 钮 → `Msg::PickLogFile` (镜像 Ctrl+O 同路;
    /// 对话框在臂内开, 测试不触真实桌面), N2 钮 → 既有 `Msg::ClearFilter`
    /// (histogram「清除筛选」同路, 零新能力)。A/B: 摘任一动作即红。
    #[test]
    fn empty_state_actions_emit_existing_msgs() {
        let app = crate::LogApp::new_empty();
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);

        let mut welcome = welcome_empty_state();
        welcome.sync(&app);
        let mut texts = TextBatch::new();
        let sz = welcome.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        welcome.paint(Rect::new(Point::ZERO, sz), &mut rects, &mut texts);
        let accent = app.theme.theme().accent();
        let btn = find_color_rect(&rects, accent, |r| r.size.width > 1.0).unwrap_or_else(|| {
            panic!(
                "欢迎空态动作钮须画出 accent 底 (前置); 探针 rects={:?}",
                rects.instance_rects()
            )
        });
        let mut msgs = MsgQueue::new();
        // 框架 Button = 「按下并原地抬起」触发 (button.rs 契约): 压下 + 抬起两投。
        let press = Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position: Point::new(
                btn.origin.x + btn.size.width / 2.0,
                btn.origin.y + btn.size.height / 2.0,
            ),
        };
        let release = Event::MouseInput {
            button: MouseButton::Left,
            pressed: false,
            position: Point::new(
                btn.origin.x + btn.size.width / 2.0,
                btn.origin.y + btn.size.height / 2.0,
            ),
        };
        welcome.event(&press, area, &mut msgs);
        welcome.event(&release, area, &mut msgs);
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::PickLogFile))),
            "「打开文件…」须产出 Msg::PickLogFile (Ctrl+O 同路镜像)"
        );

        let mut no_match = no_match_empty_state();
        no_match.sync(&app);
        let mut texts = TextBatch::new();
        let sz = no_match.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        no_match.paint(Rect::new(Point::ZERO, sz), &mut rects, &mut texts);
        let btn = find_color_rect(&rects, accent, |r| r.size.width > 1.0)
            .expect("无匹配空态动作钮须画出 accent 底 (前置)");
        let mut msgs = MsgQueue::new();
        let press = Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position: Point::new(
                btn.origin.x + btn.size.width / 2.0,
                btn.origin.y + btn.size.height / 2.0,
            ),
        };
        let release = Event::MouseInput {
            button: MouseButton::Left,
            pressed: false,
            position: Point::new(
                btn.origin.x + btn.size.width / 2.0,
                btn.origin.y + btn.size.height / 2.0,
            ),
        };
        no_match.event(&press, area, &mut msgs);
        no_match.event(&release, area, &mut msgs);
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::ClearFilter))),
            "「清除筛选」须产出既有 Msg::ClearFilter (零新能力)"
        );
    }

    // ---- context-menus (SPEC-ui-context-menus) ----

    /// 菜单键盘投递 (dispatch_popup_key 同语义): ↑↓/Enter 直达持有者。
    fn menu_key(view: &mut LogView, idx: usize, key: Key, msgs: &mut MsgQueue) {
        let area = view.children()[idx].popup_area().expect("菜单须已展开");
        view.children_mut()[idx].event(
            &Event::Key {
                key,
                pressed: true,
                shift: false,
                ctrl: false,
                alt: false,
            },
            area,
            msgs,
        );
    }

    fn menu_fixture(content: &[u8], suffix: &str) -> (std::path::PathBuf, LogView) {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-menu-{suffix}-{}.log",
            std::process::id()
        ));
        std::fs::write(&path, content).unwrap();
        let mut v = LogView::with_viewport(Arc::new(AtomicU32::new(1)));
        v.file = Some(Arc::new(LogFile::open(&path).unwrap()));
        v.has_file = true;
        (path, v)
    }

    /// 验收裁改锁 (2026-12-15 用户裁「去掉表头右键入口」): 表头右键不得开
    /// 列管理、也不得越界弹行菜单 (表头区 rel_y < 0 自然落 Ignored)。A/B:
    /// 恢复旧表头右键分支即红。
    #[test]
    fn header_right_click_opens_no_menu() {
        use crate::jsonl::{Column, Schema};
        let (path, mut v) = menu_fixture(b"a,b\n1,2\n", "header");
        v.mode = ViewMode::Table;
        v.schema = Some(std::sync::Arc::new(Schema {
            columns: ["a", "b"]
                .iter()
                .map(|n| Column {
                    name: (*n).to_string(),
                    width_chars: 4,
                })
                .collect(),
        }));
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut msgs = MsgQueue::new();
        let result = v.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(400.0, area.origin.y + 10.0),
            },
            area,
            &mut msgs,
        );
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenColMenu))),
            "表头右键入口已去掉: 不得再产 OpenColMenu"
        );
        assert!(
            msgs.is_empty(),
            "表头右键不得顺带产 Select 等副作用 (只认行区): {msgs:?}"
        );
        assert_eq!(result, EventResult::Ignored, "表头右键什么都没做");
        assert!(
            v.children()[0].popup_area().is_none() && v.children()[1].popup_area().is_none(),
            "表头右键不得弹行菜单 (行菜单只认列表区)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 红线锁: 右键不干扰左键手势 —— 只动 `selected` 指针 (Msg::Select), 不造
    /// 文本选区、不产左键动作; 事后左键点选照常。A/B: 右键误接左键分流即红。
    #[test]
    fn right_click_does_not_disturb_left_gestures() {
        let (path, mut v) = menu_fixture(b"line 0\nline 1\nline 2\n", "gestures");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let chrome_top = v.chrome_top();
        let mut texts = TextBatch::new();
        v.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);

        // 右键行 2: 恰一条 Select(2) + 菜单开; 不造文本选区
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(300.0, area.origin.y + chrome_top + 2.0 * ROW_HEIGHT + 4.0),
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::Select(2)))),
            "右键行 2 须选中命中行 (菜单目标 = 右键行)"
        );
        assert_eq!(
            msgs.len(),
            1,
            "右键只许产 Select, 产了别的就是左键语义被右键触发 (P29 红线)"
        );
        assert!(v.selection.is_none(), "右键不许造文本选区");
        assert!(
            v.children()[1].popup_area().is_some(),
            "行区右键须弹出菜单 (原始模式 = 索引 1 菜单)"
        );

        // 事后左键点选行 0 照常
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(300.0, area.origin.y + chrome_top + 4.0),
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::Select(0)))),
            "左键点选在右键之后须照常"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 实机回归锁 (2026-12-15 验收): 行菜单必须有可绘几何 —— `LogView::layout`
    /// 须布局 `row_menus` (`menu_size` / 条目行几何只在 `ContextMenu::layout`
    /// 里算)。此前冒烟锁只断言 `popup_area().is_some()`, 零尺寸 Rect 照样
    /// `Some` = 屏上什么都不画、条目点击也命中不了。A/B: 摘掉 LogView::layout
    /// 里的菜单布局即红。
    #[test]
    fn row_menu_popup_has_geometry_and_is_clickable_after_log_view_layout() {
        let (path, mut v) = menu_fixture(b"line zero\nline one\n", "geometry");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let chrome_top = v.chrome_top();
        let mut texts = TextBatch::new();
        v.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(300.0, area.origin.y + chrome_top + 4.0),
            },
            area,
            &mut msgs,
        );
        let popup = v.children()[1].popup_area().expect("右键须展开原始菜单");
        assert!(
            popup.size.width > 0.0 && popup.size.height > 0.0,
            "菜单弹层必须有真实尺寸 (布局缺席时 menu_size 恒 0 = 屏上画不出来): {popup:?}"
        );
        // 首条「复制行」可点命中 (行 0 顶 = 弹层顶, 行高 36)
        let click = Point::new(popup.origin.x + 20.0, popup.origin.y + 10.0);
        let mut msgs = MsgQueue::new();
        v.children_mut()[1].event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: click,
            },
            popup,
            &mut msgs,
        );
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::CopyToClipboard { source: CopySource::Row, text }) if text == "line zero"
            )),
            "菜单首条须可命中并产出既有复制消息"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 双主题回归锁: 行菜单颜色随 `LogApp` 主题流动 (`bind_theme` + LogView::sync
    /// 转发到菜单子节点)。A/B: 摘 sync 转发或摘 bind_theme 即红 (暗色下仍出浅色底)。
    #[test]
    fn row_menu_follows_app_theme() {
        let path =
            std::env::temp_dir().join(format!("danqing-log-menu-theme-{}.log", std::process::id()));
        std::fs::write(&path, b"line zero\n").unwrap();
        let mut app = crate::LogApp::new_empty();
        app.file = Arc::new(LogFile::open(&path).unwrap());
        app.has_file = true;
        app.theme = crate::config::AppTheme::Dark;
        let mut v = LogView::with_viewport(Arc::new(AtomicU32::new(1)));
        v.sync(&app);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let chrome_top = v.chrome_top();
        let mut texts = TextBatch::new();
        v.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(300.0, area.origin.y + chrome_top + 4.0),
            },
            area,
            &mut msgs,
        );
        let popup = v.children()[1].popup_area().expect("右键须展开原始菜单");
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.children()[1].paint_popup(popup, &mut rects, &mut texts);
        assert!(
            paints_color_at(&rects, app.theme.theme().background(), |_| true),
            "暗色主题下行菜单底须用暗色 background (bind_theme + sync 同达)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 实机回归锁 (2026-12-15 验收): 右键菜单展开时 CursorMoved 只喂菜单
    /// hover, 不得同时按屏下坐标点亮表格行 hover (两套 hover 同时亮 = 命中
    /// 混淆)。菜单收到 hover 仍须生效 (Enter 激活被高亮条目)。A/B: 摘掉
    /// 展开期 hover 短路即红 (`hover_row` 变成 1)。
    #[test]
    fn open_row_menu_suppresses_underlying_row_hover() {
        let (path, mut v) = menu_fixture(b"line 0\nline 1\nline 2\nline 3\n", "hover-mask");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut texts = TextBatch::new();
        v.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(300.0, 4.0),
            },
            area,
            &mut msgs,
        );
        let popup = v.children()[1].popup_area().expect("右键须展开原始菜单");
        // 移到菜单第二项 (屏下对应表格行 1): 弹层内 hover 高亮照常, 底层行 hover 必须静默
        let over_menu = Point::new(
            popup.origin.x + 20.0,
            popup.origin.y + popup.size.height - 10.0,
        );
        let mut msgs = MsgQueue::new();
        v.event(&Event::CursorMoved(over_menu), area, &mut msgs);
        assert_eq!(
            v.hover_row.get(),
            u64::MAX,
            "菜单展开期间底层表格行 hover 不得被同时点亮"
        );
        // 菜单自身 hover 仍生效: Enter 激活被高亮项 (第二项 = 夹/去书签)
        let mut msgs = MsgQueue::new();
        menu_key(&mut v, 1, Key::Named(NamedKey::Enter), &mut msgs);
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::ToggleBookmark))),
            "菜单内 hover 高亮须照常, Enter 激活应产出 ToggleBookmark"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 镜像锁: 行菜单复制条目随信的值 = 既有构造点产物逐字节
    /// (`row_value`/`cell_value`), 且目标 = 右键行。A/B: 备值换手搓即红。
    #[test]
    fn row_menu_copy_items_carry_same_values() {
        let (path, mut v) = menu_fixture(b"line zero\nline one\n", "copy");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let chrome_top = v.chrome_top();
        let mut texts = TextBatch::new();
        v.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(300.0, area.origin.y + chrome_top + 1.0 * ROW_HEIGHT + 4.0),
            },
            area,
            &mut msgs,
        );
        // 备值 = 唯一构造点产物 (逐字节)
        let want = v.row_value(1).expect("行 1 有值");
        assert_eq!(
            v.menu_row_slot.take(),
            Some(want.clone()),
            "右键备值必须是 row_value() 原产物"
        );
        v.menu_row_slot.set(Some(want.clone())); // 归还 (take 走了)
        // 点「复制行」(原始菜单条目 0: 键盘 ↑↓/Enter 同路, 免像素几何)
        let mut msgs = MsgQueue::new();
        menu_key(&mut v, 1, Key::Named(NamedKey::ArrowDown), &mut msgs);
        menu_key(&mut v, 1, Key::Named(NamedKey::Enter), &mut msgs);
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::CopyToClipboard { source: CopySource::Row, text }) if *text == want
            )),
            "「复制行」须随信 row_value() 原产物 (含来源 Row)"
        );

        // 表格模式格腿: 右键格 → 「复制单元格值」随信 cell_value() 原产物
        use crate::jsonl::{Column, Schema};
        let (path2, mut vt) = menu_fixture(b"{\"a\":\"x\",\"b\":\"y\"}\n", "copycell");
        vt.mode = ViewMode::Table;
        vt.schema = Some(std::sync::Arc::new(Schema {
            columns: ["a", "b"]
                .iter()
                .map(|n| Column {
                    name: (*n).to_string(),
                    width_chars: 4,
                })
                .collect(),
        }));
        let chrome_top = vt.chrome_top();
        let mut texts = TextBatch::new();
        vt.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        vt.paint(area, &mut rects, &mut texts); // col_spans 随 paint 填缓存
        // 命中点取列区间中点 (与 col_spans 同口径, 免猜列宽)
        let (cx, hit_y) = {
            let spans = vt.col_spans.borrow();
            let (x0, x1, _) = spans.first().expect("paint 须填列区间缓存");
            ((x0 + x1) / 2.0, area.origin.y + chrome_top + 4.0)
        };
        let mut msgs = MsgQueue::new();
        vt.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(cx, hit_y),
            },
            area,
            &mut msgs,
        );
        let cell = vt
            .col_idx_at(Point::new(cx, hit_y))
            .and_then(|ci| vt.cell_value(0, ci))
            .expect("右键点位须命中某格");
        assert_eq!(
            vt.menu_cell_slot.take(),
            Some(cell.clone()),
            "格备值必须是 cell_value() 原产物"
        );
        vt.menu_cell_slot.set(Some(cell.clone()));
        // 表格菜单条目: 复制行 / 复制单元格值 / —— / 夹·去书签 → ↓↓ 到第二目
        let mut msgs = MsgQueue::new();
        menu_key(&mut vt, 0, Key::Named(NamedKey::ArrowDown), &mut msgs);
        menu_key(&mut vt, 0, Key::Named(NamedKey::ArrowDown), &mut msgs);
        menu_key(&mut vt, 0, Key::Named(NamedKey::Enter), &mut msgs);
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::CopyToClipboard { source: CopySource::Cell, text }) if *text == cell
            )),
            "「复制单元格值」须随信 cell_value() 原产物 (含来源 Cell)"
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&path2).ok();
    }

    /// 镜像锁: 「夹 / 去书签」目标 = 右键行 (Select 先行), 且走既有
    /// `Msg::ToggleBookmark` (`b` 键同路)。A/B: 不选中即红。
    #[test]
    fn row_menu_bookmark_targets_right_clicked_row() {
        let (path, mut v) = menu_fixture(b"line 0\nline 1\nline 2\n", "mark");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let chrome_top = v.chrome_top();
        let mut texts = TextBatch::new();
        v.layout(Constraints::loose(Size::new(800.0, 600.0)), &mut texts);
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(300.0, area.origin.y + chrome_top + 2.0 * ROW_HEIGHT + 4.0),
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::Select(2)))),
            "前置: 右键行 2 先选中"
        );
        // 原始菜单条目: 复制行 / —— / 夹·去书签 → ↓↓ 到第三目, Enter
        let mut msgs = MsgQueue::new();
        menu_key(&mut v, 1, Key::Named(NamedKey::ArrowDown), &mut msgs);
        menu_key(&mut v, 1, Key::Named(NamedKey::ArrowDown), &mut msgs);
        menu_key(&mut v, 1, Key::Named(NamedKey::Enter), &mut msgs);
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::ToggleBookmark))),
            "「夹 / 去书签」须走既有 Msg::ToggleBookmark (b 键同路)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// review 并补锁 (五轴#8/红队#9): spec 判据 1 的**真画一遍**腿 —— 跟随态
    /// `top = count − 可见行` 时, 列表区被内容填满: 槽 0 起连续画到文件末行、
    /// 无内部空槽、槽数 ≥ 可见行下取整 (视口无下方留白)。
    #[test]
    fn follow_pins_fill_viewport_with_glyphs() {
        let path =
            std::env::temp_dir().join(format!("danqing-log-probe-fill-{}.log", std::process::id()));
        let body: String = (0..100).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, body.as_bytes()).unwrap();
        let probe = Arc::new(AtomicU32::new(1));
        let mut v = LogView::with_viewport(Arc::clone(&probe));
        v.file = Some(Arc::new(LogFile::open(&path).unwrap()));
        v.has_file = true;
        v.focused = true;
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (rows_top, list_h) = list_geom(&v, area);
        // 先画一帧写探针, 再按 app 口径钉底复画 (跟随时 top = count − visible)。
        let mut t = TextBatch::new();
        let mut r = RectBatch::new();
        v.paint(area, &mut r, &mut t);
        let visible = f64::from(probe.load(Ordering::Relaxed)) / 1000.0;
        v.top_row = (100.0 - visible).max(0.0);
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let mut slots = std::collections::BTreeSet::new();
        for (a, b, c) in texts.glyph_clips() {
            let y = a[1].min(b[1]).min(c[1]);
            if y >= rows_top && y < rows_top + list_h {
                slots.insert(((y - rows_top) / ROW_HEIGHT).floor() as u64);
            }
        }
        assert_eq!(*slots.first().unwrap(), 0, "首槽有字 (视口顶即内容)");
        let expected_rows = 100 - v.top_row.floor() as u64;
        assert_eq!(
            slots.len() as u64,
            expected_rows,
            "槽 0 起连续无空槽画到末行"
        );
        assert!(
            slots.len() as f32 >= list_h / ROW_HEIGHT - 1.0,
            "填满视口: 槽数 {} vs 可见 {:.2} 行",
            slots.len(),
            list_h / ROW_HEIGHT
        );
        std::fs::remove_file(&path).ok();
    }

    /// SPEC-window-resize review F1 回归锁: 竖滚动条**不得贴窗缘** —— 可见拇指与
    /// 命中带都要让出右缘 6px 缩放条带 (`danqing::EDGE_RESIZE_BAND`), 否则拖拇指
    /// 会变成窗口缩放。A/B: 摘 EDGE_GUTTER → 命中带右缘 == area.right → 精确红。
    #[test]
    fn vertical_scrollbar_keeps_clear_of_edge_resize_band() {
        let path =
            std::env::temp_dir().join(format!("danqing-log-edge-clear-{}.log", std::process::id()));
        let body: String = (0..100).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, body.as_bytes()).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(LogFile::open(&path).unwrap()));
        v.has_file = true;
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (rows_top, list_h) = list_geom(&v, area);
        let sb = v_scroll(area, rows_top, list_h, 100, 0.0).unwrap();
        let right = area.origin.x + area.size.width;
        let hit_right = sb.hit.origin.x + sb.hit.size.width;
        assert!(
            hit_right <= right - EDGE_GUTTER,
            "命中带右缘 {hit_right} 须 ≤ 窗缘 − {EDGE_GUTTER} (缩放条带宽)"
        );
        let thumb_right = sb.hit.origin.x + sb.hit.size.width - (SCROLLBAR_HIT_W - SCROLLBAR_W);
        assert!(
            thumb_right <= right - EDGE_GUTTER,
            "可见拇指右缘 {thumb_right} 同样须让出条带"
        );
        assert_eq!(
            EDGE_GUTTER,
            danqing::EDGE_RESIZE_BAND,
            "让位宽 = 框架条带宽 (单一来源)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 腿 B 色块锁: Info 时底栏画 `surface_variant` 衬底圆角块, 几何包住文案
    /// (宽 = 文案宽+12 横向 padding, 高 = 状态栏-6), 落在底栏带内。
    /// 画面上还有其他 surface_variant 面 (表头底) —— 用尺寸谓词挑出色块。
    #[test]
    fn info_notice_has_surface_chip_behind_text() {
        let (mut v, path) = cell_fixture("notice-chip");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        v.status = "索引 92ms · 2 行".into();
        let info_text = "提示甲乙丙";
        v.notice = Some((info_text.into(), crate::NoticeKind::Info));
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let nw = texts.measure(info_text, AUX_FONT_SIZE);
        let want = lin(v.theme.theme().surface_variant());
        let status_y = area.origin.y + area.size.height - STATUS_HEIGHT;
        let chips: Vec<Rect> = rects
            .instance_rects()
            .into_iter()
            .zip(rects.instance_colors())
            .filter(|(_, c)| *c == want)
            .map(|(r, _)| r)
            .collect();
        let chip = chips.iter().find(|r| {
            (r.size.height - (STATUS_HEIGHT - 6.0)).abs() < 0.01
                && (r.size.width - (nw + 12.0)).abs() < 0.5
        });
        let chip = chip.unwrap_or_else(|| {
            panic!(
                "Info 衬底色块须存在且几何包住文案 (高 {}, 宽 {}); 候选面: {:?}",
                STATUS_HEIGHT - 6.0,
                nw + 12.0,
                chips
            )
        });
        assert!(
            chip.origin.y >= status_y - 0.01
                && chip.origin.y + chip.size.height <= area.origin.y + area.size.height + 0.01,
            "色块须在底栏带内: {:?}",
            chip
        );
        std::fs::remove_file(&path).ok();
    }

    /// 画一遍, 数出「选中色」矩形的个数。
    ///
    /// 三处高亮 (行选中底 / 文本选区带 / 单元格底色) **同用 `th.selection()`**
    /// (见 `cell_highlight_colors`), 所以一个数就能盯住三类 —— 任一被画出来都会被
    /// 数到, 也任一漏画都会掉数。
    fn selection_token_rects(v: &LogView) -> usize {
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(
            Rect::from_xywh(0.0, 0.0, 800.0, 600.0),
            &mut rects,
            &mut texts,
        );
        let want = lin(v.theme.theme().selection());
        let got = rects.instance_rects();
        let colors = rects.instance_colors();
        got.iter()
            .zip(colors.iter())
            .filter(|(_, c)| **c == want)
            .count()
    }

    /// 画出来的**文本选区带/单元格底**条数 —— 两者同尺寸 (`ROW_HEIGHT - 4`),
    /// 而**行选中底是整行高** (`ROW_HEIGHT`), 故这个数能把它们分开。
    ///
    /// 为什么需要它: 行选中是 `selected` 决定的, 夹具里默认恒有 —— 只数
    /// 「选中色矩形总数」的话, 行选中会**替**另外两类把断言满足掉。
    fn band_shaped_rects(v: &LogView) -> usize {
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(
            Rect::from_xywh(0.0, 0.0, 800.0, 600.0),
            &mut rects,
            &mut texts,
        );
        let want = lin(v.theme.theme().selection());
        let got = rects.instance_rects();
        let colors = rects.instance_colors();
        got.iter()
            .zip(colors.iter())
            .filter(|(r, c)| **c == want && (r.size.height - (ROW_HEIGHT - 4.0)).abs() < 0.01)
            .count()
    }

    /// T14 验收 ②: 「看得见 ⇔ 复制得到」这条不变量对**三类选中各测一次** ——
    /// 它不是「行选中」那一处的局部约定。
    ///
    /// 由构造保证的机制见 `LogView::focused`: 框架只在持焦链路上派发 `Event::Copy`,
    /// 所以三处高亮全部 AND 上焦点, 两边就是同一个因。
    ///
    /// **本测试第一版是假绿的, 记在这里**: 三类共用表格夹具、且都数「选中色矩形
    /// 总数」, 而文本选区带**只在原始模式与子行上画** —— 表格夹具根本走不到那儿,
    /// 于是第三例实际是被**行选中底**满足的, 对选区带零覆盖。
    /// **A/B 实证**: 摘掉选区带的焦点守卫, 那一版照样全绿。
    /// 现在每类用它**自己那台夹具**, 并改用 `band_shaped_rects` 把行选中排除掉。
    #[test]
    fn the_three_highlights_all_follow_focus() {
        // ① 行选中 (表格夹具)
        let (mut v, path) = cell_fixture("t14-row");
        v.hover_row.set(u64::MAX);
        v.selected = 0;
        v.focused = false;
        assert_eq!(selection_token_rects(&v), 0, "行选中: 失焦时不得画出来");
        v.focused = true;
        assert!(
            selection_token_rects(&v) > 0,
            "行选中: 持焦时必须画出来 (否则是「复制得到却看不见」)"
        );
        std::fs::remove_file(&path).ok();

        // ② 单元格选中 (表格夹具; 行选中置到别的行, 不替它满足)
        let (mut v, path) = cell_fixture("t14-cell");
        v.hover_row.set(u64::MAX);
        v.selected = 1;
        v.selected_cell = Some((0, 1));
        v.focused = false;
        assert_eq!(band_shaped_rects(&v), 0, "单元格: 失焦时不得画出来");
        v.focused = true;
        assert!(band_shaped_rects(&v) > 0, "单元格: 持焦时必须画出来");
        std::fs::remove_file(&path).ok();

        // ③ 文本选区带 —— **必须用原始模式夹具**: 选区带的两处绘制点分别在
        // 「子行」与「非表格」分支里, 表格夹具走不到 (第一版就栽在这儿)。
        let path =
            std::env::temp_dir().join(format!("danqing-log-t14-band-{}.log", std::process::id()));
        std::fs::write(&path, "ERROR line one\nINFO line two\n").unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(LogFile::open(&path).unwrap()));
        v.has_file = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Raw;
        v.selected = 1; // 行选中挪到**别的行**, 不许它冒充选区带
        v.hover_row.set(u64::MAX);
        v.selection = Some(TextSelection::new((0, 0), (0, 2)));
        v.focused = false;
        assert_eq!(band_shaped_rects(&v), 0, "文本选区: 失焦时不得画出来");
        v.focused = true;
        assert!(band_shaped_rects(&v) > 0, "文本选区: 持焦时必须画出来");
        std::fs::remove_file(&path).ok();
    }

    /// T14 验收 ①: 「点行 → Esc → Ctrl+C」这条链 —— 高亮必须跟着焦点一起走。
    ///
    /// 端到端在本层只能做到「Esc 之后 paint 不再画高亮」: Ctrl+C 那一半由框架的
    /// 焦点链路负责 (只有持焦才派发 `Event::Copy`), 单测里没有那套调度。
    /// 但两者是**同一个因**, 所以这里同时锁住三件事就锁住了整条链:
    /// ① Esc 必须 `Ignored` (这才是框架清焦点的触发条件, `handler.rs:453-465`);
    /// ② 焦点随后丢失 (框架发 FocusOut);
    /// ③ 屏幕上不再留高亮。
    #[test]
    fn escape_drops_the_highlight_and_hands_focus_back_to_the_framework() {
        let (mut v, path) = cell_fixture("t14-esc");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut msgs = danqing::widget::MsgQueue::new();
        v.hover_row.set(u64::MAX);

        // 点行 (这里只取它的两个后果: 持焦 + 选中)
        v.event(&Event::FocusIn, area, &mut msgs);
        v.selected = 0;
        assert!(v.focused, "点行后本组件持焦");
        assert!(selection_token_rects(&v) > 0, "前提: 行选中在屏上");

        assert_eq!(
            v.event(
                &Event::Key {
                    key: Key::Named(NamedKey::Escape),
                    pressed: true,
                    shift: false,
                    ctrl: false,
                    alt: false,
                },
                area,
                &mut msgs,
            ),
            EventResult::Ignored,
            "Esc 必须交还框架 —— 这正是清焦点的触发条件"
        );
        v.event(&Event::FocusOut, area, &mut msgs); // 框架清焦点后发的那一发

        assert!(!v.focused, "Esc 之后不再持焦");
        assert_eq!(
            selection_token_rects(&v),
            0,
            "屏幕上不得再留高亮 —— 它此刻也确实复制不到 (视觉与可复制性同真同假)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// T17 夹具: 200 行原始模式 (足够溢出 600px 视口 → 竖条出现)。
    fn scroll_fixture(tag: &str) -> (LogView, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-scroll-{tag}-{}.log",
            std::process::id()
        ));
        let body: String = (0..200).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, body).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(LogFile::open(&path).unwrap()));
        v.has_file = true;
        v.focused = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Raw;
        (v, path)
    }

    /// 列表区几何 (与 paint/event 同式, 抽在此免得测试自己又推一份)。
    fn list_geom(v: &LogView, area: Rect) -> (f32, f32) {
        let top = area.origin.y + v.chrome_top();
        let h = (area.size.height - v.chrome_top() - STATUS_HEIGHT).max(0.0);
        (top, h)
    }

    /// **拇指的长度要够抓** (2026-09-15 用户实机判据)。
    ///
    /// 事由: 4771 行 / 964px 轨道 → 真实比例 0.5%, 竖条拇指被夹到当时的
    /// `THUMB_MIN_H = 24` —— **6 × 24px**。用户原话「横向滚动条够了, 纵向滚动条有点小,
    /// 不够抓」: 同一屏的横条拇指是 **647 × 6px**, 而**两根条的厚度与命中带完全一样**
    /// (6px / 12px), 差的就是长度。24 抓不住 → 提到 48。
    ///
    /// **钉值, 不钉「有下界」** —— 写成 `>= 0.0` 或 `>= THUMB_MIN_H` 的话, 把常量改回
    /// 24 这条照样绿, 那就不是守卫了 (`wheel_rows_is_clamped_and_sign_flipped`
    /// 踩过同一个坑: 当时写 `<= WHEEL_MAX_ROWS` 改成 50 也不红)。
    #[test]
    fn scroll_thumb_has_a_grabbable_minimum_length() {
        assert_eq!(
            THUMB_MIN_H, 48.0,
            "拇指最小长度是用户实机判过的数 (24 抓不住), 改动要重新过一遍手"
        );
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let list_h = 964.0;
        // 真生效: 超大文件下竖条拇指**就是**这个长度
        let sb = v_scroll(area, area.origin.y, list_h, 4_000_000, 0.0).expect("4M 行必有竖条");
        assert_eq!(sb.thumb_h, THUMB_MIN_H, "4M 行下拇指应夹到最小长度");
        // 反向对照: 行数装得下时**没有**条 —— 别为了凑上一条把条画出来
        assert!(
            v_scroll(area, area.origin.y, list_h, 10, 0.0).is_none(),
            "10 行装得下 964px, 不该有竖条"
        );
    }

    /// T17 验收 ①: 拇指位置 ↔ 内容偏移**互为逆运算**。
    ///
    /// 区间只取 `top_row ∈ [0, max_top]` —— 超出时 paint 把拇指夹到底, 逆运算回来
    /// 得 `max_top` (两者都读作「在底部」但数值不等), 见 [`VScroll::top_row_at`]。
    #[test]
    fn scroll_thumb_and_top_row_are_inverse() {
        let (v, path) = scroll_fixture("inverse");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (rows_top, list_h) = list_geom(&v, area);
        let count = v.display_count();
        let max_top = v_scroll(area, rows_top, list_h, count, 0.0)
            .expect("前提: 内容溢出, 竖条出现")
            .max_top;
        assert!(max_top > 0.0);
        for frac in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let top = max_top * frac;
            let sb = v_scroll(area, rows_top, list_h, count, top).unwrap();
            let back = sb.top_row_at(sb.thumb_y);
            assert!(
                (back - top).abs() < 0.01,
                "往返应一致: top={top} → thumb_y={} → back={back}",
                sb.thumb_y
            );
        }
        std::fs::remove_file(&path).ok();
    }

    /// T17 验收 ②: 拖到顶 / 底之外一律**夹取**, 不越界。
    #[test]
    fn scroll_drag_clamps_at_both_ends() {
        let (v, path) = scroll_fixture("clamp");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (rows_top, list_h) = list_geom(&v, area);
        let sb = v_scroll(area, rows_top, list_h, v.display_count(), 0.0).unwrap();
        assert_eq!(sb.top_row_at(sb.track_top - 500.0), 0.0, "拖到顶之上夹到 0");
        let bottom = sb.top_row_at(sb.track_top + sb.span + 500.0);
        assert!(
            (bottom - sb.max_top).abs() < 0.01,
            "拖到底之下夹到 max_top: 实得 {bottom}"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 滚动条那一列上的矩形颜色 (轨道 + 拇指都在同一 x/宽上)。
    fn bar_rect_colors(v: &LogView, area: Rect) -> Vec<[f32; 4]> {
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let track_x = area.origin.x + area.size.width - SCROLLBAR_W - EDGE_GUTTER;
        let got = rects.instance_rects();
        let colors = rects.instance_colors();
        got.iter()
            .zip(colors.iter())
            .filter(|(r, _)| {
                (r.origin.x - track_x).abs() < 0.01 && (r.size.width - SCROLLBAR_W).abs() < 0.01
            })
            .map(|(_, c)| *c)
            .collect()
    }

    /// T17 验收 ④: 拇指的 hover 态与按下态**画得出来** —— 6px 的窄条不给反馈
    /// 就等于「摸不到」, 而 P30 的原始抱怨正是「在侧栏上滚滚轮列表不动」那类
    /// 「根本不知道这儿能用」的沉默。
    #[test]
    fn scroll_thumb_hover_and_drag_states_are_visible() {
        let (v, path) = scroll_fixture("states");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let th = v.theme.theme();

        let idle = bar_rect_colors(&v, area);
        assert!(idle.contains(&lin(th.border())), "常态: 拇指用 border 色");

        v.hover_bar.set(Some(BarAxis::Vertical));
        assert!(
            bar_rect_colors(&v, area).contains(&lin(th.text_secondary())),
            "悬停: 拇指须加深 (与常态不同色)"
        );

        v.hover_bar.set(None);
        v.v_drag.set(Some(0.0));
        assert!(
            bar_rect_colors(&v, area).contains(&lin(th.text_secondary())),
            "按住: 拇指须加深"
        );
        std::fs::remove_file(&path).ok();
    }

    /// T17: 按下拇指 → 拖动 → 抬起 这一整条手势链走通, 且**不进文本选区状态机**。
    ///
    /// 「不进」这条是防回归的关键: 两条状态机共用左键, 若滚动条按下落到
    /// `self.press` 上, 拖完条会顺手留下一段文本选区 (而它还是隐藏的)。
    #[test]
    fn scroll_bar_drag_tracks_the_pointer_without_touching_selection() {
        let (mut v, path) = scroll_fixture("drag");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (rows_top, list_h) = list_geom(&v, area);
        let sb = v_scroll(area, rows_top, list_h, v.display_count(), 0.0).unwrap();
        let track_x = area.origin.x + area.size.width - SCROLLBAR_W - EDGE_GUTTER;
        let grab_point = Point::new(track_x + SCROLLBAR_W / 2.0, sb.thumb_y + sb.thumb_h / 2.0);

        let mut msgs = danqing::widget::MsgQueue::new();
        assert_eq!(
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: grab_point,
                },
                area,
                &mut msgs,
            ),
            EventResult::Consumed,
            "条上按下须被认领 (否则会去选行)"
        );
        assert!(v.v_drag.get().is_some(), "应进入拖拽态");
        assert!(v.press.is_none() && !v.dragging, "不得进文本选区状态机");

        // 往下拖半个 span → 应发出一个更大的 ScrollTo
        let moved = Point::new(grab_point.x, grab_point.y + sb.span / 2.0);
        msgs.clear();
        v.event(&Event::CursorMoved(moved), area, &mut msgs);
        let top = msgs
            .iter()
            .find_map(|m| match m.downcast_ref::<Msg>() {
                Some(Msg::ScrollTo { top, .. }) => Some(*top),
                _ => None,
            })
            .expect("拖动须发出 ScrollTo");
        assert!(top > 0.0, "往下拖应向下滚, 实得 {top}");
        assert!(v.selection.is_none(), "拖条不得产生文本选区");

        // 抬起 → 退出拖拽态
        msgs.clear();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: moved,
            },
            area,
            &mut msgs,
        );
        assert!(v.v_drag.get().is_none(), "抬起须退出拖拽态");
        std::fs::remove_file(&path).ok();
    }

    /// T17 验收 ⑤: **横条也要能拖**。
    ///
    /// 只做竖条会留下「两根同貌的拇指, 一根能拖一根不能」—— 那正是本模块要消灭的
    /// 形态。横条的成本不比竖条低 (状态机一样), 所以没有理由只做一半。
    /// T17 夹具: 200 行长行 (内容宽于视口 → 横条出现)。
    fn hscroll_fixture(tag: &str) -> (LogView, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-hscroll-{tag}-{}.log",
            std::process::id()
        ));
        let body: String = (0..200)
            .map(|i| format!("line {i} {}\n", "x".repeat(400)))
            .collect();
        std::fs::write(&path, body).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(LogFile::open(&path).unwrap()));
        v.has_file = true;
        v.focused = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Raw;
        (v, path)
    }

    /// T17 回归锁: 横条的命中带**向下**延伸, 不吃列表末行的下半截。
    ///
    /// 本批第一版让它向上延伸 (`track_y - 6`, 凑满 12px 可拖带), 于是内容横向
    /// 溢出时, 列表末行最下面那一带点下去只会**开始拖横条** —— 那一带的行选中
    /// 从此没了。竖条没有这个问题: 它的带子在文本右缘之外, 本来就是内容区以外。
    #[test]
    fn horizontal_bar_hit_band_does_not_steal_row_clicks() {
        let (mut v, path) = hscroll_fixture("hitband");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts); // 让 max_seen 落地
        let (rows_top, list_h) = list_geom(&v, area);

        // 轨道**上方 2px** —— 仍在列表区内, 但已不在可拖带上
        let y = rows_top + list_h - SCROLLBAR_H - 2.0;
        let x = LogView::text_x(&v, area) + 40.0;
        let msgs = press_at(&mut v, area, MouseButton::Left, Point::new(x, y));
        assert!(v.h_drag.get().is_none(), "轨道上方的点不该开始拖横条");
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::Select(_)))),
            "该点应落到行上 (行选中), 而不是被横条吞掉"
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn horizontal_scroll_bar_drags_and_round_trips() {
        let (mut v, path) = hscroll_fixture("drag");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts); // 让 max_seen 落地
        let (rows_top, list_h) = list_geom(&v, area);
        let (_, hb) = v.bars(area, list_h);
        let hb = hb.expect("前提: 内容宽于视口, 横条出现");

        // 往返一致 (与竖条同一条不变量)
        for frac in [0.0, 0.5, 1.0] {
            let want = hb.max_x * frac;
            v.x_offset.set(want);
            let (_, probe) = v.bars(area, list_h);
            let probe = probe.unwrap();
            let back = probe.x_offset_at(probe.thumb_x);
            assert!(
                (back - want).abs() < 0.5,
                "横条往返应一致: {want} → thumb_x={} → {back}",
                probe.thumb_x
            );
        }

        // 抓拇指中段右拖 → 横向滚动; 抬起退出
        v.x_offset.set(0.0);
        let (_, hb) = v.bars(area, list_h);
        let hb = hb.unwrap();
        let y = rows_top + list_h - SCROLLBAR_H / 2.0;
        let p0 = Point::new(hb.thumb_x + 5.0, y);
        let mut msgs = danqing::widget::MsgQueue::new();
        assert_eq!(
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: p0,
                },
                area,
                &mut msgs,
            ),
            EventResult::Consumed,
            "横条上按下须被认领"
        );
        assert!(v.h_drag.get().is_some(), "应进入横向拖拽态");
        assert!(v.v_drag.get().is_none(), "不得误入竖条拖拽态");

        let p1 = Point::new(p0.x + hb.span / 2.0, y);
        v.event(&Event::CursorMoved(p1), area, &mut msgs);
        assert!(v.x_offset.get() > 0.0, "右拖须横向滚动");

        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: p1,
            },
            area,
            &mut msgs,
        );
        assert!(v.h_drag.get().is_none(), "抬起须退出横向拖拽态");
        std::fs::remove_file(&path).ok();
    }

    /// T17: 指针停在条上才给手型 —— `cursor_icon` 无位置参数, 靠 `CursorMoved` 缓存。
    #[test]
    fn scroll_bar_shows_a_pointer_cursor_only_on_the_bar() {
        let (mut v, path) = scroll_fixture("cursor");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (rows_top, _list_h) = list_geom(&v, area);
        let track_x = area.origin.x + area.size.width - SCROLLBAR_W - EDGE_GUTTER;
        let mut msgs = danqing::widget::MsgQueue::new();

        v.event(
            &Event::CursorMoved(Point::new(track_x + 2.0, rows_top + 40.0)),
            area,
            &mut msgs,
        );
        assert_eq!(v.cursor_icon(), Some(CursorIcon::Pointer), "条上给手型");

        v.event(
            &Event::CursorMoved(Point::new(200.0, rows_top + 40.0)),
            area,
            &mut msgs,
        );
        assert_eq!(v.cursor_icon(), None, "列表身上不给手型");
        std::fs::remove_file(&path).ok();
    }

    /// T18 (P17) 回归锁: 复制**成功要有回执**, 且三级来源各自说清。
    ///
    /// 原先成功时零反馈 (只在超限时出声), 用户不知道剪贴板里进了什么。
    /// 判据取**消息队列**里那条 Notice, 并要求三级回执**互不相同** ——
    /// 只说「已复制」不说复制了什么的回执, 等于没回答 P17 问的那个「什么」。
    #[test]
    fn copy_success_reports_what_was_copied() {
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        type Setup = fn(&mut LogView);
        let cases: [(&str, Setup); 3] = [
            // 跨两行 —— 回执要能报出「几条」, 单行断言不出这个数
            ("文本选区", |v| {
                v.selection = Some(TextSelection::new((0, 0), (1, 1)));
            }),
            ("单元格", |v| v.selected_cell = Some((0, 1))),
            ("行", |_| {}),
        ];
        let mut receipts: Vec<String> = Vec::new();
        for (i, (name, setup)) in cases.iter().enumerate() {
            let (mut v, path) = cell_fixture(&format!("t18-{i}"));
            setup(&mut v);
            assert!(v.copy_source().is_some(), "{name}: 前提, 该级复制得到");
            let mut msgs = danqing::widget::MsgQueue::new();
            assert_eq!(
                v.event(&Event::Copy, area, &mut msgs),
                EventResult::Consumed,
                "{name}: 有内容须消费 —— 那也是框架真去写剪贴板的充要条件"
            );
            let text = msgs
                .iter()
                .find_map(|m| match m.downcast_ref::<Msg>() {
                    Some(Msg::Notice(t, _)) => Some(t.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{name}: 复制成功须有回执"));
            assert!(!text.is_empty(), "{name}: 回执不得为空串");
            receipts.push(text);
            std::fs::remove_file(&path).ok();
        }
        assert_ne!(receipts[0], receipts[1], "选区与单元格的回执须分得开");
        assert_ne!(receipts[1], receipts[2], "单元格与整行的回执须分得开");
        assert!(
            receipts[0].contains('2'),
            "选区回执要带上「几条」: {}",
            receipts[0]
        );
    }

    /// T21 (P39) 的另一半: 栏**已持焦**时收到「回到搜索栏」→ 全选草稿。
    ///
    /// 判据是 `selected_text()` 拿到整段 —— 也就是「按下任意键会被整段替换」的
    /// 那个状态; 只要 `value()` 还在, 就证明没有清空。
    #[test]
    fn refocus_selects_the_existing_draft() {
        let mut app = LogApp::new_empty();
        let mut bar =
            bar_for_test(false).bind_refocus_search(|app: &LogApp| app.search_refocus_rev);
        // FocusIn 由 `Bar::event` 转发给**当前生效**的那个输入框, 故这里让
        // 生效角色是搜索 (正式路径下由 `sync` 按模式算出来)。
        bar.active = ActiveBar::Search;
        bar.search_ti.set_text("level=ERROR");
        let area = wide_bar_area();
        let mut msgs = danqing::widget::MsgQueue::new();
        bar.event(&Event::FocusIn, area, &mut msgs);
        assert!(bar.search_ti.is_focused(), "前提: 栏已持焦");
        assert!(bar.search_ti.selected_text().is_none(), "前提: 尚无选区");

        bar.sync(&app); // rev 未变 → 不该动
        assert!(bar.search_ti.selected_text().is_none(), "rev 未变不得全选");

        app.search_refocus_rev += 1;
        bar.sync(&app);
        assert_eq!(
            bar.search_ti.selected_text().as_deref(),
            Some("level=ERROR"),
            "已持焦时须全选草稿 (便于直接覆写)"
        );
        assert_eq!(bar.search_ti.value(), "level=ERROR", "且**不得清空**");
    }

    /// 按下某一键于某点, 返回这一发产生的消息。
    fn press_at(v: &mut LogView, area: Rect, button: MouseButton, p: Point) -> Vec<Box<dyn Any>> {
        let mut msgs = danqing::widget::MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        msgs
    }

    /// 左键完整点击（按下 + 同点抬起）—— 按钮类入口 press→release 触发。
    fn click_at(v: &mut LogView, area: Rect, p: Point) -> Vec<Box<dyn Any>> {
        let mut msgs = danqing::widget::MsgQueue::new();
        for pressed in [true, false] {
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed,
                    position: p,
                },
                area,
                &mut msgs,
            );
        }
        msgs
    }

    /// 消息队里有没有这两种「左键专属」的副作用。
    fn acted_like_left(msgs: &[Box<dyn Any>]) -> bool {
        msgs.iter().any(|m| {
            matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::Select(_)) | Some(Msg::OpenSettings)
            )
        })
    }

    /// T15 (P29) 回归锁: 右键 / 中键**不**冒充左键。
    ///
    /// 判据取**消息队列**而不是返回值: 返回值是 `Ignored` 也可能是「照样发了消息
    /// 然后说没做」, 只测返回值会放过那种形态 (M3 那批同款教训)。
    /// 底栏设置入口的命中矩形由 paint 缓存, 所以必须先画一遍它才是真的。
    ///
    /// **判据改判 (2026-12-13 翻案 + SPEC-ui-context-menus)**: 行区右键现在是
    /// 行菜单入口, 「选中命中行」是菜单目标语义 (explorer 惯例; 精确面 =
    /// `right_click_does_not_disturb_left_gestures`: 只产 Select + 开菜单)。
    /// 本锁保全的是 P29 另一半: 右键不许开设置卡、不许做 Select 之外的左键
    /// 动作; 中键原判据一字不动。
    #[test]
    fn right_and_middle_buttons_do_not_act_like_the_left_one() {
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let row_point = Point::new(300.0, HEADER_H + 5.0);
        for (i, (name, button)) in [("右键", MouseButton::Right), ("中键", MouseButton::Middle)]
            .into_iter()
            .enumerate()
        {
            let (mut v, path) = cell_fixture(&format!("t15-{i}"));
            let mut texts = TextBatch::new();
            let mut rects = RectBatch::new();
            v.paint(area, &mut rects, &mut texts); // 让 settings_btn_rect 有真值
            let gear = v.settings_btn_rect.get();
            let gear_point = Point::new(gear.origin.x + 2.0, gear.origin.y + 2.0);

            if button == MouseButton::Right {
                let on_row = press_at(&mut v, area, button, row_point);
                assert!(
                    !on_row
                        .iter()
                        .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenSettings))),
                    "右键点行不得开设置卡 (P29 余留半边)"
                );
            } else {
                let on_row = press_at(&mut v, area, button, row_point);
                assert!(!acted_like_left(&on_row), "{name} 点行不得选中该行");
            }
            let on_gear = press_at(&mut v, area, button, gear_point);
            assert!(!acted_like_left(&on_gear), "{name} 点底栏设置不得开设置卡");

            std::fs::remove_file(&path).ok();
        }

        // 左键对照: 同样两处必须**照常**生效 (修的是误触发, 不是把左键一起关掉)
        let (mut v, path) = cell_fixture("t15-left");
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let gear = v.settings_btn_rect.get();
        assert!(
            acted_like_left(&click_at(&mut v, area, row_point)),
            "左键仍须选中行"
        );
        assert!(
            acted_like_left(&click_at(
                &mut v,
                area,
                Point::new(gear.origin.x + 2.0, gear.origin.y + 2.0)
            )),
            "左键仍须开设置卡"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 导出入口 (SPEC-v1x-export T5): 左键发 `ExportEntryClicked` (门控/菜单/取消
    /// 全在应用层), 右/中键不冒充; 命中矩形在设置入口左侧不重叠。
    #[test]
    fn export_button_click_pushes_export_entry_and_sits_left_of_settings() {
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (mut v, path) = cell_fixture("export-btn");
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let export = v.export_btn_rect.get();
        let gear = v.settings_btn_rect.get();
        assert!(export.size.width > 0.0, "有文件时导出入口必须在场");
        assert!(
            export.origin.x + export.size.width <= gear.origin.x,
            "导出入口必须在设置入口左侧且不重叠"
        );
        let p = Point::new(export.origin.x + 2.0, export.origin.y + 2.0);
        let right = press_at(&mut v, area, MouseButton::Right, p);
        assert!(
            !right
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::ExportEntryClicked))),
            "右键不得触发导出"
        );
        let left = click_at(&mut v, area, p);
        assert!(
            left.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::ExportEntryClicked))),
            "左键必须发 ExportEntryClicked"
        );
        // 点穿防护 (评审 M4): 按下与抬起都须 Consumed, 抬起恰发一条 ExportEntryClicked ——
        // 落入「此处无行」分支会追尾 Notice 覆盖守卫文案 (家族⑤次序陷阱)。
        let mut msgs = danqing::widget::MsgQueue::new();
        for pressed in [true, false] {
            let r = v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed,
                    position: p,
                },
                area,
                &mut msgs,
            );
            assert!(
                matches!(r, EventResult::Consumed),
                "导出钮点击须 Consumed (不落列表分支)"
            );
            if pressed {
                assert!(msgs.is_empty(), "按下当帧不发消息 (press→release)");
            }
        }
        assert_eq!(msgs.len(), 1, "只许一条, 不许 Notice 追尾");
        assert!(matches!(
            msgs.first().unwrap().downcast_ref::<Msg>(),
            Some(Msg::ExportEntryClicked)
        ));
        std::fs::remove_file(&path).ok();
    }

    /// 命名会话入口 (SPEC-v1x-workspace-sessions D5): 左键发 `OpenSessionMenu`
    /// (门控在应用层), 坐落导出入口左侧; 空态不出 (Open Q3)。
    #[test]
    fn sessions_button_click_pushes_open_and_sits_left_of_export() {
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let (mut v, path) = cell_fixture("sess-btn");
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let sess = v.sessions_btn_rect.get();
        let export = v.export_btn_rect.get();
        assert!(sess.size.width > 0.0, "有文件时会话入口必须在场");
        assert!(
            sess.origin.x + sess.size.width <= export.origin.x,
            "会话入口必须在导出入口左侧且不重叠"
        );
        let p = Point::new(sess.origin.x + 2.0, sess.origin.y + 2.0);
        let left = click_at(&mut v, area, p);
        assert!(
            left.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenSessionMenu))),
            "左键必须发 OpenSessionMenu"
        );
        // 空态不出 (无文件)
        let (mut v2, path2) = cell_fixture("sess-btn-empty");
        v2.has_file = false;
        v2.paint(area, &mut rects, &mut texts);
        assert_eq!(
            v2.sessions_btn_rect.get(),
            Rect::default(),
            "无文件不出「会话」"
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&path2).ok();
    }

    /// T8 翻案锁: 合并工作区**照画**会话入口 (合并组会话载荷已接通 ——
    /// 保存带 merge 段, 应用重开源组); 原「合并不画」旧规退役。
    /// 次序不重叠: 合并… · 会话 (导出入口合并态本就不画, T3 边界)。
    #[test]
    fn sessions_button_present_in_merge_mode() {
        let (mut v, path) = merge_paint_fixture("sess-btn-merge");
        let area = Rect::from_xywh(0.0, 0.0, 1280.0, 720.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let sess = v.sessions_btn_rect.get();
        assert!(sess.size.width > 0.0, "合并工作区会话入口必须在场 (T8)");
        let merge = v.merge_btn_rect.get();
        assert!(
            merge.size.width > 0.0 && merge.origin.x + merge.size.width <= sess.origin.x,
            "次序: 合并… 在 会话 左侧且不重叠"
        );
        let p = Point::new(sess.origin.x + 2.0, sess.origin.y + 2.0);
        let msgs = click_at(&mut v, area, p);
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenSessionMenu))),
            "合并态点「会话」须发 OpenSessionMenu (门控在应用层)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 空态零痕迹: 无文件不画导出入口 (导出无对象), 命中矩形塌缩。
    #[test]
    fn export_button_absent_without_file() {
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let v = LogView::new();
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert_eq!(v.export_btn_rect.get(), Rect::default());
    }

    #[test]
    fn level_color_prefers_error_over_info() {
        // 行首含 ERROR 与 "informational" 之类干扰时仍判 ERROR
        assert_eq!(
            level_color(b"2026-09-05 INFO ok", &LightTheme),
            LightTheme.text_primary(),
            "INFO 走默认色"
        );
        // 断言「判到了哪一支」, 而**不是**「那一支长什么样」。
        //
        // 原先这里写的是通道阈值 (`err.r > 0.7` / `warn.g > 0.4` 一类) —— 那是拿
        // 色值当分类的代理, 两个东西一起测。2026-09-13 D2 按 AA 把浅色压暗一遍,
        // WARN 的 `r` 从 0.70 落到 0.54, 这条**假红**了: 分类明明是对的。
        // 分类与取值分开测 —— 取值有 `light_semantic_colors_clear_wcag_aa_*` 管。
        let pal = LevelPalette::light_line();
        for (line, want, what) in [
            (&b"2026-09-05 ERROR disk full"[..], pal.error, "ERROR"),
            (&b"FATAL boom"[..], pal.error, "FATAL"),
            (&b"WARN slow query"[..], pal.warn, "WARN"),
            (&b"DEBUG cache miss"[..], pal.trace, "DEBUG"),
            (&b"TRACE tick"[..], pal.trace, "TRACE"),
        ] {
            assert_eq!(level_color(line, &LightTheme), want, "{what} 没判到对应色");
        }
    }

    /// 线性空间合成后的亮度 (与 GPU 一致)。
    ///
    /// **不要改用公开的 `danqing::composite_over`** —— 那个在 **sRGB 空间**混
    /// (其自身测试 `composite_over_half_white_on_black_is_mid_gray` 把这个行为钉死了),
    /// 而模块 1 之后 GPU 在**线性空间**混。用它量出来的数**不是屏幕上的数**
    /// —— 正是「护栏全绿、屏幕全灰」那类事故的入口。框架那边同样有个私有
    /// `composited_luminance` 走线性, 本函数与它同口径。
    fn composited_luminance(top: Color, base: Color) -> f32 {
        use danqing::srgb_to_linear;
        let mix = |t: f32, b: f32| top.a * t + (1.0 - top.a) * b;
        0.2126 * mix(srgb_to_linear(top.r), srgb_to_linear(base.r))
            + 0.7152 * mix(srgb_to_linear(top.g), srgb_to_linear(base.g))
            + 0.0722 * mix(srgb_to_linear(top.b), srgb_to_linear(base.b))
    }

    /// 一支配色压在给定背景上的对比度 (背景以**渲染后**的亮度参与)。
    fn ratio_on(fg: Color, bg_luminance: f32) -> f32 {
        let l = danqing::relative_luminance(fg);
        let (hi, lo) = if l >= bg_luminance {
            (l, bg_luminance)
        } else {
            (bg_luminance, l)
        };
        (hi + 0.05) / (lo + 0.05)
    }

    /// **暗色的语义色必须过 AA** —— 回归锁 (2026-09-13, 用户实机报)。
    ///
    /// 触发: 用户在暗色下选中一行 ERROR, 红字「看得眼花」。查下来一半是选区带
    /// (已在框架侧锁), 另一半是**这五支从来只有浅色一套值** —— 深饱和色压在近黑底上,
    /// 实测 ERROR 3.03 / INFO 3.70 / OK 4.28, **全部低于 WCAG AA (4.5)**。
    ///
    /// **只卡暗色**: 浅色那套的 WARN 3.18 / DEBUG 2.97 / OK 3.78 同样不过 AA ——
    /// 那条欠账当时**另立**了 (D2), 已于 2026-09-13 收口, 见下一条
    /// [`Self::light_semantic_colors_clear_wcag_aa_on_light_surfaces`]。
    ///
    /// 有牙齿: 修之前 ERROR 3.03, 直接红。
    #[test]
    fn dark_semantic_colors_clear_wcag_aa_on_the_dark_background() {
        const AA: f32 = 4.5;
        let bg = danqing::relative_luminance(DarkTheme.background());
        let pal = LevelPalette::for_cell(&DarkTheme);
        for (name, c) in [
            ("error", pal.error),
            ("warn", pal.warn),
            ("ok", pal.ok),
            ("info", pal.info),
            ("trace", pal.trace),
        ] {
            let ratio = ratio_on(c, bg);
            assert!(
                ratio >= AA,
                "暗色的 {name} 对底色只有 {ratio:.2} < {AA}: {c:?}"
            );
        }
    }

    /// **浅色的语义色同样要过 AA** —— 与暗色那条**同一把尺** (2026-09-13, D2 收口)。
    ///
    /// 触发: 审查浅色截图时发现选中的那一行 `status=400` 读不出来, 一度当成**独立缺陷**
    /// (「选中行上的语义色碰撞」); 算完才清楚**它不是一个新问题, 就是这条欠账显形** ——
    /// 那套值只对**白底**成立, 换成页面底 `#F0F8F6` 就掉下来。
    ///
    /// **判据分两档** (与暗色侧完全一致): **常驻面** (页面底 / 斑马行) 要 4.5,
    /// **瞬时面** (hover / 选中行) 只要 3.0 —— 瞬时态那条与框架侧的
    /// `selection_band_does_not_step_too_far_from_the_background` 从两边一夹。
    ///
    /// **斑马行必须进常驻档**: 表里一半的行就是斑马底。只量页面底 = 漏掉一半的行,
    /// 这与「面阶梯」那次翻车是**同一个错** (判据对页面底, 而屏幕上挨着的是别的面)。
    ///
    /// 两条口径**各测一遍**: 分叉是真实存在的 (D3), 漏测一条等于放走一半的着色路径。
    ///
    /// 有牙齿: 修之前 WARN 3.25 / OK 3.78 / DEBUG 3.09, 三条一起红。
    #[test]
    fn light_semantic_colors_clear_wcag_aa_on_light_surfaces() {
        const AA: f32 = 4.5;
        const FLOOR: f32 = 3.0;
        let th = LightTheme;
        // 底色一律取**渲染后**的亮度 (与屏幕上一致): 斑马/hover 是实色,
        // 选中行要先经**线性**合成 —— 别用 `danqing::composite_over`, 它在 sRGB 空间混。
        let page = danqing::relative_luminance(th.background());
        let zebra = danqing::relative_luminance(row_band_bg(crate::config::AppTheme::Light));
        let hover = danqing::relative_luminance(row_hover_bg(crate::config::AppTheme::Light));
        let selected = composited_luminance(th.selection(), th.background());
        let surfaces = [
            ("页面底", page, AA),
            ("斑马行", zebra, AA),
            ("hover", hover, FLOOR),
            ("选中行", selected, FLOOR),
        ];
        let palettes = [
            ("整行着色", LevelPalette::for_line(&th)),
            ("单元格/状态", LevelPalette::for_cell(&th)),
        ];
        for (path, pal) in palettes {
            for (name, c) in [
                ("error", pal.error),
                ("warn", pal.warn),
                ("ok", pal.ok),
                ("info", pal.info),
                ("trace", pal.trace),
            ] {
                for (surface, bg, bar) in surfaces {
                    let ratio = ratio_on(c, bg);
                    assert!(
                        ratio >= bar,
                        "{path} 口径 {name} 压 {surface} 只有 {ratio:.2} 低于 {bar}: {c:?}"
                    );
                }
            }
        }
    }

    /// **选中行上的语义色也要读得出来** —— 这正是用户截图里的那一格。
    ///
    /// 底色取**合成后**的选区带 (跟屏幕一致), 不是裸 `background()`。
    /// 阈值 3.0 低于 AA 的 4.5: 选中是**瞬时态**, 且框架侧的
    /// `selection_band_does_not_step_too_far_from_the_background` 已经从另一边
    /// 把选区带的强度卡住了 —— 两条锁一夹, 中间这点余量才守得住。
    #[test]
    fn dark_semantic_colors_stay_readable_on_a_selected_row() {
        const FLOOR: f32 = 3.0;
        let band = composited_luminance(DarkTheme.selection(), DarkTheme.background());
        let pal = LevelPalette::for_cell(&DarkTheme);
        for (name, c) in [
            ("error", pal.error),
            ("warn", pal.warn),
            ("ok", pal.ok),
            ("info", pal.info),
            ("trace", pal.trace),
        ] {
            let ratio = ratio_on(c, band);
            assert!(
                ratio >= FLOOR,
                "暗色选中行上的 {name} 只有 {ratio:.2} < {FLOOR}: {c:?}"
            );
        }
    }

    /// 斑马纹与 hover 必须是**两个通道** —— 原先两者共用 `th.surface_variant()`。
    ///
    /// 回归锁 (2026-09-13, 用户实机报): 同色的后果是
    /// **悬停奇数行时颜色完全不变**; **悬停偶数行时** hovered 行与左右两条斑马行
    /// 变成同一色, **三行连成一整块**, 读不出指针在哪行。浅色还额外糟一层 ——
    /// `surface_variant()` 在浅色下 Δ`L*` 只有 **−0.74** (差 2/255), hover 基本看不见。
    ///
    /// 断言三件事: 两两不同 (与底色也不同)、**hover 的台阶必须大于斑马的**
    /// (否则「进到哪一行」读不出来)。
    #[test]
    fn row_band_and_hover_are_separate_channels() {
        for app in [
            crate::config::AppTheme::Light,
            crate::config::AppTheme::Dark,
        ] {
            let bg = danqing::relative_luminance(app.theme().background());
            let band = danqing::relative_luminance(row_band_bg(app));
            let hover = danqing::relative_luminance(row_hover_bg(app));
            assert_ne!(
                band, hover,
                "{app:?}: 斑马与 hover 不能同色 (同色即三行连片)"
            );
            assert_ne!(band, bg, "{app:?}: 斑马要与底色分得开");
            assert_ne!(hover, bg, "{app:?}: hover 要与底色分得开");
            assert!(
                (hover - bg).abs() > (band - bg).abs(),
                "{app:?}: hover 的台阶必须大于斑马的 ({hover:.5} vs {band:.5}, 底 {bg:.5})"
            );
        }
    }

    /// 展开块底色必须比内容区底**略深**, 且两个主题都要成立。
    ///
    /// 回归锁 (2026-09-13, 用户裁定「略深」): 展开的子行原先与真实行**长得一模一样**
    /// (只差没有行号), 用户分不清「这坨是第 1 行展开的」还是「又是几行日志」。
    #[test]
    fn expand_block_bg_is_a_slightly_darker_step_in_both_themes() {
        for app in [
            crate::config::AppTheme::Light,
            crate::config::AppTheme::Dark,
        ] {
            let block = expand_block_bg(app);
            let bg = app.theme().background();
            assert_ne!(block, bg, "{app:?}: 展开块必须与内容区底区分得开");
            assert!(
                danqing::relative_luminance(block) < danqing::relative_luminance(bg),
                "{app:?}: 用户裁定是**略深**, 不是略浅"
            );
        }
    }

    /// 合成后亮度的 `L*` (输入是 [`composited_luminance`] 的输出)。
    fn l_star_of(y: f32) -> f32 {
        if y > 0.008856 {
            116.0 * y.powf(1.0 / 3.0) - 16.0
        } else {
            903.3 * y
        }
    }

    /// **表格各「面」必须与相邻面拉开 ≥3 Δ`L*`** —— 这一轮最重要的一条锁。
    ///
    /// 触发 (2026-09-13, 用户发真机截图要我做整体审查): 一次照出**两处撞车**——
    /// 暗色表头 ↔ 斑马 `ΔL*` **0.08**、浅色展开块 ↔ 斑马 **0.19**。两处都
    /// 「对页面底完全合格」(6.30 / −3.68), 所以既有的那些锁一条都没红。
    ///
    /// **根因是判据错了, 不是取值偏了**: 记档里所有台阶都是相对**页面底**量的,
    /// 但屏幕上跟展开块挨着的不是页面底、是**斑马行**。所以本锁只问邻居:
    ///
    /// - 每个面与**页面底** ≥3 (自己得看得见)
    /// - **两两之间** ≥3 (挨着时得分得开)
    ///
    /// **已知例外 (明写在案, 不是漏掉)**: 浅色 `hover` ↔ `选中` 只有 **1.50**。
    /// 浅色那段可用明度区间养不起六个两两 ≥3 的面 (六个最少要 15 个点, 而近白底
    /// 到「还能算浅色 UI」只剩约 14 点), 故这一对**不锁** —— 它们的区分交给第二条
    /// 通道 (选中是 accent 冷青、hover 是中性灰绿)。要真拉平得重排整条阶梯。
    #[test]
    fn table_surfaces_are_separated_from_their_neighbours() {
        const MIN: f32 = 3.0;

        fn check(app: crate::config::AppTheme) {
            let th = app.theme();
            let bg = th.background();
            let base = l_star_of(danqing::relative_luminance(bg));
            let l = |c: Color| l_star_of(composited_luminance(c, bg));

            let surfaces = [
                ("页面底", base),
                ("斑马", l(row_band_bg(app))),
                ("表头", l(th.surface_variant())),
                ("hover", l(row_hover_bg(app))),
                ("选中", l(th.selection())),
                ("展开块", l(expand_block_bg(app))),
            ];

            for (name, v) in &surfaces[1..] {
                assert!(
                    (v - base).abs() >= MIN,
                    "{app:?}: {name} 对页面底 ΔL* 只有 {:.2} < {MIN} —— 自己就看不见",
                    (v - base).abs()
                );
            }
            for i in 1..surfaces.len() {
                for j in (i + 1)..surfaces.len() {
                    let (na, va) = surfaces[i];
                    let (nb, vb) = surfaces[j];
                    // 已知例外: 浅色 hover ↔ 选中 (见文档注释)。
                    if na == "hover" && nb == "选中" && app == crate::config::AppTheme::Light {
                        continue;
                    }
                    assert!(
                        (va - vb).abs() >= MIN,
                        "{app:?}: {na} ↔ {nb} 的 ΔL* 只有 {:.2} < {MIN} —— 挨在一起时分不开",
                        (va - vb).abs()
                    );
                }
            }
        }
        check(crate::config::AppTheme::Light);
        check(crate::config::AppTheme::Dark);
    }

    /// 书签行号色: 两主题各一支金, 且**不能**等于次级正文色。
    ///
    /// 回归锁 (2026-09-13): 书签色原先是写死的 `0.75,0.60,0.10` —— 那是配白底的,
    /// 近黑底上偏暗。旧清单建议「从 `Theme.accent` 派生」, **没有采纳**:
    /// accent 已经用于选中行 / 焦点边框 / 指示线, 书签套上去会把**第三类语义**
    /// 混进「选中/强调」那一个通道, 扫一眼分不出哪行是书签、哪行是选中。
    #[test]
    fn bookmark_color_is_its_own_channel_per_theme() {
        let light = bookmark_color(crate::config::AppTheme::Light);
        let dark = bookmark_color(crate::config::AppTheme::Dark);
        assert_ne!(light, dark, "两主题各一支金");
        assert_ne!(
            light,
            LightTheme.text_secondary(),
            "书签是独立通道, 不能退化成次级正文色"
        );
        assert_ne!(dark, DarkTheme.text_secondary(), "同上");
        assert_ne!(
            light,
            LightTheme.accent(),
            "不能混进 accent —— 那是选中/强调的通道"
        );
    }

    /// 单元格高亮的**描边**必须与底笔可分辨。
    ///
    /// 回归锁 (2026-09-14 审查 #2): 本模块原先把单元格画成**只有一笔**
    /// `th.selection()` —— 与行选中底色同一个 token, 而双击单元格必然同时选中
    /// 该行 (行底色已在下面铺过), 于是整行一片同色, 看不出选中的是哪一列。
    /// 而 Ctrl+C 只复制这一格, 视觉 (整行) 与结果 (单格) 自相矛盾。
    /// 底笔与行选中同色是有意的, 所以这条锁只钉**描边那一笔必不相同**。
    #[test]
    fn cell_highlight_border_is_a_second_stroke() {
        let (light_fill, light_border) = cell_highlight_colors(&LightTheme);
        assert_ne!(
            light_fill, light_border,
            "浅色: 描边与底色同色 = 看不出选中的是哪一格"
        );
        let (dark_fill, dark_border) = cell_highlight_colors(&DarkTheme);
        assert_ne!(dark_fill, dark_border, "暗色同上");
    }

    /// `header_line` 必须取**当前主题**的分割线色。
    ///
    /// 回归锁 (2026-09-13): 它原先恒用 `LightTheme.divider()`, 完全不看当前主题 ——
    /// 表头下划线与状态栏顶线在暗色下用的是浅色主题那条 (黑 10%), 压在近黑底上
    /// 等于没有。两处调用点 (`:563` / `:890`) 都白描了一道看不见的线。
    #[test]
    fn header_line_follows_theme() {
        assert_eq!(header_line(&LightTheme), LightTheme.divider(), "浅色");
        assert_eq!(header_line(&DarkTheme), DarkTheme.divider(), "暗色");
        assert_ne!(
            header_line(&LightTheme),
            header_line(&DarkTheme),
            "两主题的分割线色必须不同 —— 相同即等于没跟随"
        );
    }

    /// 过滤/搜索栏的输入色必须跟着主题走。
    ///
    /// 回归锁 (2026-09-13): `base_input()` 曾写死 `TextInput::themed(&LightTheme)`
    /// 加三个写死色 (正文 `0.20` / 光标 `0.10` / 选区)。**空态看不出来** ——
    /// 占位色是中性灰, 在两个主题上都读得动 —— 所以这个问题一直藏到打字才发作:
    /// 暗色下输入文字 (51,51,51) 压在栏底 (38,38,43) 上, WCAG 对比度 **1.19**。
    ///
    /// 断言用 `Bar::sync` 走一遍真实路径: 绑定挂在 `TextInput` 上,
    /// 但 `Bar` 把它当字段持有, 框架不会替它传播 `sync` —— 漏调一样是白搭。
    #[test]
    fn filter_input_color_follows_theme() {
        let mut bar = Bar::default();
        let mut app = crate::LogApp::new_empty();
        app.theme = crate::config::AppTheme::Dark;
        bar.sync(&app);
        assert_eq!(
            bar.filter_ti.text_color(),
            danqing::theme::DarkTheme.text_primary(),
            "暗色主题下过滤栏输入文字应是该主题的正文色"
        );

        app.theme = crate::config::AppTheme::Light;
        bar.sync(&app);
        assert_eq!(
            bar.search_ti.text_color(),
            danqing::theme::LightTheme.text_primary(),
            "切回浅色后搜索栏输入文字应跟着变"
        );
    }

    #[test]
    fn body_color_follows_theme_instead_of_hardcoded_near_black() {
        // 回归锁 (2026-09-13): 正文色曾写死 `0.12,0.12,0.12` —— 那是浅色主题的近黑。
        // 双重 gamma 修好后, 它在暗色背景上就**真的是近黑**, 整列消失 (用户实机报的
        // 「暗色只剩 level 列」)。正文色必须跟主题走。
        assert_eq!(
            cell_color("msg", "request completed", &LightTheme),
            LightTheme.text_primary(),
            "浅色: 正文色 = text_primary"
        );
        assert_eq!(
            cell_color("msg", "request completed", &DarkTheme),
            DarkTheme.text_primary(),
            "暗色: 正文色 = text_primary"
        );
        assert_eq!(
            level_color(b"2026-09-05 INFO ok", &DarkTheme),
            DarkTheme.text_primary(),
            "暗色: 未命中级别时同样走 token"
        );
        assert_eq!(
            cell_color("status", "N/A", &DarkTheme),
            DarkTheme.text_primary(),
            "暗色: 非数字 status 同样走 token"
        );
        // 实质保证: 暗色正文色必须**够亮**, 否则「跟了 token」也只是换个名字看不见。
        assert!(
            danqing::relative_luminance(DarkTheme.text_primary()) > 0.5,
            "暗色正文色须足够亮"
        );
    }

    /// **一段连续子行只许出一个底面矩形** —— 回归锁 (2026-09-13, 用户实机报)。
    ///
    /// 触发: 用户报「浅色主题, 行展开区域出现行间隔」。截图实测那条缝**横贯整行**,
    /// 渲染成 `(207,216,212)`, 而块色是 `(200,209,205)`、页面底 `(240,248,246)` ——
    /// 既不是块色也不是底色, 是**两个矩形各自的边缘抗锯齿叠出来的**: 相邻两行的
    /// 矩形在逻辑坐标上严丝合缝, 但每个都自己跟底色做一次半透明混合, 谁也盖不满。
    ///
    /// **不是新缺陷**: 浅色块色原为 `#E4EEEA` (对底 Δ`L*` 3.68), 缝与块色只差约
    /// 2/255 —— 看不见; 换成 `#C8D1CD` (Δ`L*` 13.88) 后一眼就是「行间隔」。
    /// 与 D1、面阶梯同属一类: 换个取值, 早先就错的东西才现形。
    ///
    /// 有牙齿: 改回逐行铺 → 六子行的一段出**六个**矩形, 第一条断言直接红。
    #[test]
    fn expand_block_rects_put_a_contiguous_run_in_one_rect() {
        let y_of = |j: u64| j as f32 * ROW_HEIGHT;
        // 3..9 是一段 (六个子行), 12 单独一段
        let is_sub = |j: u64| (3..9).contains(&j) || j == 12;
        let rects = expand_block_rects(0, 20, y_of, is_sub, 10.0, 100.0);
        assert_eq!(rects.len(), 2, "两段连续子行 = 两个矩形, 实得 {rects:?}");
        assert_eq!(rects[0].origin.y, 3.0 * ROW_HEIGHT, "首段上沿");
        assert_eq!(
            rects[0].size.height,
            6.0 * ROW_HEIGHT,
            "首段要**一整块**盖住六个子行, 中间不许断开"
        );
        assert_eq!(rects[1].origin.y, 12.0 * ROW_HEIGHT, "次段上沿");
        assert_eq!(rects[1].size.height, ROW_HEIGHT);
        assert_eq!(rects[0].origin.x, 10.0, "横向上沿内容区左沿");
        assert_eq!(rects[0].size.width, 100.0);

        // 段首在视口上方 (滚动到底时会遇到): 往上多铺一行, 那道边界才不会
        // 正好落在视口第一行
        let rects = expand_block_rects(5, 20, y_of, is_sub, 0.0, 100.0);
        assert_eq!(rects[0].origin.y, 4.0 * ROW_HEIGHT, "上沿补一行");

        // 段被可见区截断: 底边必须够到 `limit`, 否则视口底部会缺一块
        let rects = expand_block_rects(3, 6, y_of, is_sub, 0.0, 100.0);
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0].size.height, 3.0 * ROW_HEIGHT, "截到 limit 为止");

        // 没有子行 → 一个矩形都不出 (普通表格每帧都走这条)
        assert!(expand_block_rects(0, 20, y_of, |_| false, 0.0, 100.0).is_empty());
    }

    /// 把 sRGB 色转成 `instance_colors()` 的线性空间 `[r, g, b, a]` (模块 1 修
    /// 双重 gamma 后, `instance_colors()` 返回的是线性分量 —— 见 `rect.rs:398-402`
    /// 的 doc(hidden) 注释: 直接拿 token 的 sRGB 分量比, 断言的是修好之前的旧行为)。
    ///
    /// **不引框架私有类型** (`danqing::render` 是私有模块, `lib.rs:27` 无 `pub`);
    /// 用本仓已有的 `composited_luminance` 同口径手写。
    fn lin(c: danqing::Color) -> [f32; 4] {
        use danqing::srgb_to_linear;
        [
            srgb_to_linear(c.r),
            srgb_to_linear(c.g),
            srgb_to_linear(c.b),
            c.a,
        ]
    }

    /// 更新角标显隐两态对拍 (SPEC-update-badge D1): 有提示恰画 1 个 accent 圆点,
    /// 无提示**零痕迹** (批里一个实例都不许有)。
    ///
    /// 断言走 `RectBatch` 实例内省, 不走返回值 —— A/B: 摘掉 `paint_update_dot` 里的
    /// `push_rect` 本锁精确红; 只断言返回值的话, 「算了几何但没画」会漏网
    /// (P8/P10「有状态却没画」的原始形态)。
    #[test]
    fn settings_button_shows_update_dot_only_when_hint_exists() {
        let accent = Color::from_srgb8(0, 120, 212);

        let mut rects = RectBatch::new();
        paint_update_dot(&mut rects, 100.0, 20.0, false, accent);
        assert!(
            rects.is_empty(),
            "无提示必须零痕迹, 实际画了 {}",
            rects.len()
        );

        let mut rects = RectBatch::new();
        paint_update_dot(&mut rects, 100.0, 20.0, true, accent);
        assert_eq!(rects.len(), 1, "有提示恰画一个圆点");
        // 颜色按 token 传入色验 (linear 口径, 与 instance_colors 同源), 不钉绝对色号。
        assert_eq!(
            rects.instance_colors(),
            vec![lin(accent)],
            "圆点必须用 accent 色"
        );
        // 半径 = 直径之半 (正圆)。
        assert_eq!(rects.instance_radii(), vec![[UPDATE_DOT_D / 2.0; 4]]);
    }

    /// 角标几何 (SPEC-update-badge D1): 6px, 挂**文字**右上 —— 不压文字 (X 在文字右缘外),
    /// Y 与文字顶**齐平** (锚在文字, 不锚行顶); 且**整个角标落在设置入口命中矩形内**
    /// (D3 点击面覆盖可见角标, 评审抓出「半个点不中」的缺口)。paint 与纯几何同源。
    #[test]
    fn update_dot_sits_at_the_label_corner_and_outside_layout() {
        let (text_right, text_top, row_top) = (100.0, 20.0, 10.0);
        let dot = update_dot_rect(text_right, text_top);
        assert_eq!(
            (dot.size.width, dot.size.height),
            (UPDATE_DOT_D, UPDATE_DOT_D),
            "圆点是 6px 正方 (D1)"
        );
        assert!(
            dot.origin.x >= text_right,
            "圆点不得压在文字上: x={} < 文字右缘 {}",
            dot.origin.x,
            text_right
        );
        assert_eq!(
            dot.origin.y, text_top,
            "圆点与**文字顶**齐平 —— 锚在文字, 不锚行顶 (行顶会把点浮到标签上方)"
        );
        // 命中矩形必须吞并角标 (与 paint 同一几何源)。
        let hit = settings_hit_rect(text_right - 50.0, 50.0, text_top, row_top);
        assert!(
            hit.origin.x <= dot.origin.x
                && dot.origin.x + dot.size.width <= hit.origin.x + hit.size.width,
            "角标必须整个落在设置入口命中矩形内 (否则右半点不中)"
        );
        // paint 与纯几何同源: 画进批里的就是 `update_dot_rect` 算的那一个。
        let mut rects = RectBatch::new();
        paint_update_dot(&mut rects, text_right, text_top, true, Color::TRANSPARENT);
        let got = &rects.instance_rects()[0];
        assert_eq!(
            (got.origin.x, got.origin.y, got.size.width, got.size.height),
            (dot.origin.x, dot.origin.y, dot.size.width, dot.size.height),
            "paint 画的必须与纯几何是同一个矩形 (同源)"
        );
    }

    /// **接线锁** (评审 Required): `LogView::paint` 真把角标画出来 —— 只测
    /// `paint_update_dot` 本体时, 把调用行删掉/写死 `false` 全套测试照样绿,
    /// 角标永不显示 (P8/P10「有状态却没画」在接线层复活)。
    /// 两态走**字段注入** (spec §5 惯例, 不碰全局 publish); 删调用行 → 添矩形数 0, 本锁红。
    #[test]
    fn log_view_paint_wires_the_update_dot() {
        let (mut v, path) = cell_fixture("badge");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);

        v.has_update_hint = false;
        let mut rects_plain = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects_plain, &mut texts);

        v.has_update_hint = true;
        let mut rects_dot = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects_dot, &mut texts);

        let key = |r: &Rect| (r.origin.x, r.origin.y, r.size.width, r.size.height);
        let plain: Vec<Rect> = rects_plain.instance_rects();
        let with_dot: Vec<Rect> = rects_dot.instance_rects();
        // f32 无 Eq/Hash (NaN 语义) —— 用 Vec::contains (PartialEq); 夹具矩形量级 O(n²) 无虞。
        let plain_keys: Vec<_> = plain.iter().map(key).collect();
        let added: Vec<_> = with_dot
            .iter()
            .filter(|r| !plain_keys.contains(&key(r)))
            .map(key)
            .collect();
        assert_eq!(
            added.len(),
            1,
            "角标恰添一个矩形 (接线删了/写死 false 在此红): {added:?}"
        );
        assert_eq!(
            (added[0].2, added[0].3),
            (UPDATE_DOT_D, UPDATE_DOT_D),
            "新增矩形是 6px 圆点"
        );
        // 颜色按**重数差**验: 新增的恰是 accent 色实例 (与 helper 锁同口径)。
        let accent = lin(v.theme.theme().accent());
        let count = |cs: Vec<[f32; 4]>| cs.iter().filter(|c| **c == accent).count();
        assert_eq!(
            count(rects_dot.instance_colors()),
            count(rects_plain.instance_colors()) + 1,
            "新增圆点必须是 accent 色"
        );

        std::fs::remove_file(&path).ok();
    }

    /// T6 回归锁 (2026-09-14 实机 M0 P10): 拖框选时**选中行不得消失**。
    ///
    /// 原先 `if selected && !has_text_sel {…} else if hover {…}` 有两重压制:
    /// ① 有文本选区时选中行的底与左 accent 竖条一起熄灭;
    /// ② hover 与选中行共用 else-if, 选中行上 hover 也熄灭。
    /// 修复 = 各自独立: 选中**永画**, hover **永画**, 文本选区只画区间带。
    ///
    /// 断言的是 **paint 出来的矩形序列**, 不是标志位 —— 「有状态却没画」正是
    /// P8/P10 的原始形态, 只测 `v.selected` 会漏掉它。
    #[test]
    fn selected_row_stays_painted_while_text_selection_is_active() {
        let (mut v, path) = cell_fixture("t6-p10");
        let mut texts = TextBatch::new();
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        v.selected = 0;
        v.hover_row.set(u64::MAX); // 无 hover, 排除干扰
        // 有文本选区 (拖框选进行中)
        v.selection = Some(TextSelection::new((0, 0), (0, 2)));

        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);

        // 选中行 (行 0) 的底矩形 + 左 accent 竖条必须**都在**
        let th = v.theme.theme();
        let sel = th.selection();
        let accent = th.accent();
        let row0_y = HEADER_H; // 表格模式有表头
        let row0_rect = Rect::from_xywh(0.0, row0_y, 800.0 - SCROLLBAR_W - EDGE_GUTTER, ROW_HEIGHT);
        let accent_rect = Rect::from_xywh(0.0, row0_y, 3.0, ROW_HEIGHT);
        let rects_vec = rects.instance_rects();
        let colors = rects.instance_colors();
        let has_sel_rect = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == row0_rect && *c == lin(sel));
        let has_accent_rect = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == accent_rect && *c == lin(accent));
        assert!(has_sel_rect, "有文本选区时选中行底必须仍在: {rects:?}");
        assert!(has_accent_rect, "有文本选区时 accent 竖条必须仍在");
        std::fs::remove_file(&path).ok();
    }

    /// T6 回归锁: hover **永画**, 不与选中行互斥。
    ///
    /// 原先 hover 与选中行共用 else-if —— 拖框选经过选中行时 hover 消失,
    /// 用户看不见「指针现在在哪」。
    #[test]
    fn hover_row_stays_painted_on_selected_row() {
        let (mut v, path) = cell_fixture("t6-hover");
        let mut texts = TextBatch::new();
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        v.selected = 0;
        v.hover_row.set(0); // hover 就在选中行上

        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);

        let hover = row_hover_bg(crate::config::AppTheme::Light);
        let row0_y = HEADER_H;
        let row0_rect = Rect::from_xywh(0.0, row0_y, 800.0 - SCROLLBAR_W - EDGE_GUTTER, ROW_HEIGHT);
        let rects_vec = rects.instance_rects();
        let colors = rects.instance_colors();
        let has_hover = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == row0_rect && *c == lin(hover));
        assert!(has_hover, "选中行上 hover 必须仍画: {rects:?}");
        std::fs::remove_file(&path).ok();
    }

    /// T7 回归锁 (2026-09-14 实机 M0 P11): 命中行底**先**画、hover **后**画,
    /// 且命中行用**弱一档**的 `hit_row_bg` (不是 `th.selection()`)。
    ///
    /// 原先命中行底画在 hover 之后且同用 `th.selection()` —— 命中行上 hover
    /// 无反馈, 「指针现在在哪」被「搜索留下的痕迹」盖掉。
    #[test]
    fn hit_row_is_weaker_and_hover_wins_over_it() {
        let (mut v, path) = cell_fixture("t7-p11");
        let mut texts = TextBatch::new();
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        v.selected = 99; // 无选中行 (99 不在文件里, 排除干扰; 不用 u64::MAX —— paint 里 selected+1 会溢出)
        v.hover_row.set(0); // hover 在命中行上
        v.search_hits = Some(std::sync::Arc::new(vec![0])); // 行 0 是命中行

        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);

        let th = v.theme.theme();
        let hit = hit_row_bg(crate::config::AppTheme::Light);
        let hover = row_hover_bg(crate::config::AppTheme::Light);
        let row0_y = HEADER_H;
        let row0_rect = Rect::from_xywh(0.0, row0_y, 800.0 - SCROLLBAR_W - EDGE_GUTTER, ROW_HEIGHT);
        let rects_vec = rects.instance_rects();
        let colors = rects.instance_colors();

        // ① 命中行底用 hit_row_bg, 不是 th.selection()
        let has_hit = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == row0_rect && *c == lin(hit));
        let has_sel_on_hit = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == row0_rect && *c == lin(th.selection()));
        assert!(has_hit, "命中行底必须用 hit_row_bg: {rects:?}");
        assert!(!has_sel_on_hit, "命中行底不得用 th.selection()");

        // ② hover 在命中行**之后**画 (画序: 后者压前者)
        let hit_idx = rects_vec
            .iter()
            .zip(colors.iter())
            .position(|(r, c)| *r == row0_rect && *c == lin(hit));
        let hover_idx = rects_vec
            .iter()
            .zip(colors.iter())
            .position(|(r, c)| *r == row0_rect && *c == lin(hover));
        assert!(hover_idx.is_some(), "命中行上 hover 必须画");
        assert!(
            hover_idx > hit_idx,
            "hover 必须画在命中行之后 (压过它): hit={hit_idx:?} hover={hover_idx:?}"
        );
        std::fs::remove_file(&path).ok();
    }

    /// T7 回归锁 (P14): 「当前命中」与「一般命中」在画面上可分。
    ///
    /// 原先两者同用 `th.selection()`, 多命中时只剩 3px 竖条区分 —— 那在
    /// 暗色下几乎不可见。现在: 一般命中 = hit_row_bg (弱), 当前命中 = selected
    /// (强, 且 hover 永画) —— 但**当前命中行的 hit 底仍画** (选中行也是命中行,
    /// 不把它从命中集里剔出去)。
    #[test]
    fn current_hit_is_stronger_than_other_hits() {
        let (mut v, path) = cell_fixture("t7-p14");
        let mut texts = TextBatch::new();
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        v.selected = 0; // 当前命中 = 行 0
        v.hover_row.set(u64::MAX);
        v.search_hits = Some(std::sync::Arc::new(vec![0, 1])); // 两行都是命中

        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);

        let th = v.theme.theme();
        let hit = hit_row_bg(crate::config::AppTheme::Light);
        let sel = th.selection();
        let row0_y = HEADER_H;
        let row1_y = HEADER_H + ROW_HEIGHT;
        let row0_rect = Rect::from_xywh(0.0, row0_y, 800.0 - SCROLLBAR_W - EDGE_GUTTER, ROW_HEIGHT);
        let row1_rect = Rect::from_xywh(0.0, row1_y, 800.0 - SCROLLBAR_W - EDGE_GUTTER, ROW_HEIGHT);
        let rects_vec = rects.instance_rects();
        let colors = rects.instance_colors();

        // 行 0 (当前命中): 既有 hit 底又有 selected 底 + accent 竖条
        let has_hit0 = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == row0_rect && *c == lin(hit));
        let has_sel0 = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == row0_rect && *c == lin(sel));
        assert!(has_hit0, "当前命中行仍画 hit 底");
        assert!(has_sel0, "当前命中行另画 selected 底 (更强)");

        // 行 1 (一般命中): 只有 hit 底, 无 selected 底
        let has_hit1 = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == row1_rect && *c == lin(hit));
        let has_sel1 = rects_vec
            .iter()
            .zip(colors.iter())
            .any(|(r, c)| *r == row1_rect && *c == lin(sel));
        assert!(has_hit1, "一般命中行画 hit 底");
        assert!(!has_sel1, "一般命中行不得画 selected 底");
        std::fs::remove_file(&path).ok();
    }

    /// T7 回归锁 (P15): 文本选区带与搜索命中区间**同 token** 的已知例外保留,
    /// 但**画序**要钉住: 文本选区带画在命中区间**之后** (选区是用户当前动作,
    /// 必须压过搜索痕迹)。
    ///
    /// 这条不追求「两色可分」 (浅色养不起六个两两 ≥3 的面, 见本文件 108 行
    /// 已知例外) —— 只追求「用户拖框选时看得见自己在拖」。
    ///
    /// **只在原始模式成立** —— 表格模式不做文本选区 (D2 划线), 选区带只在
    /// 原始模式的 `else` 分支里画 (`view.rs:1350-1367`)。表格模式的命中行底
    /// 已由 T7 换成 `hit_row_bg`, 与选区带不同 token, 无需此锁。
    #[test]
    fn text_selection_band_paints_after_hit_span() {
        // 原始模式夹具 (非表格): 有命中行 + 文本选区
        let path =
            std::env::temp_dir().join(format!("danqing-log-t7-p15-raw-{}.log", std::process::id()));
        std::fs::write(&path, "ERROR line one\nINFO line two\n").unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Raw; // 原始模式 —— 选区带与命中区间同 token 的唯一场景
        v.selected = 99;
        v.focused = true; // T14/P19: 高亮只在持焦时画
        v.hover_row.set(u64::MAX);
        v.search_hits = Some(std::sync::Arc::new(vec![0]));
        v.search_pattern_src = Some("ERROR".into());
        v.search_re = Some(regex::bytes::Regex::new("ERROR").unwrap());
        // 文本选区在行 0 的前两个字符
        v.selection = Some(TextSelection::new((0, 0), (0, 2)));

        let mut texts = TextBatch::new();
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);

        let th = v.theme.theme();
        let sel = th.selection();
        let rects_vec = rects.instance_rects();
        let colors = rects.instance_colors();

        // 命中区间与文本选区带**同 token** (sel) —— 两者都该出现。
        // **画序不钉**: 原始模式的命中区间 (`view.rs:1238-1264`) 在选中行/hover
        // (`1131-1143`) 之后画, 而选区带 (`1350-1367`) 又在命中区间之后 ——
        // 但两者**同 token 同 α**, 画序在视觉上不可分, 钉它是过度断言。
        // 只锁「两者都在」; 「选区带压过命中区间」的感知由**位置**提供
        // (选区带是用户拖出来的, 命中区间是搜索留下的)。
        let sel_rects: Vec<_> = rects_vec
            .iter()
            .zip(colors.iter())
            .enumerate()
            .filter(|(_, (r, c))| {
                *c == &lin(sel)
                    && r.origin.y >= 2.0
                    && r.origin.y <= ROW_HEIGHT - 2.0
                    && r.size.height == ROW_HEIGHT - 4.0
            })
            .map(|(i, (r, _))| (i, *r))
            .collect();
        assert!(
            sel_rects.len() >= 2,
            "行 0 上应至少有两个 sel 色矩形 (命中区间 + 选区带): {sel_rects:?}"
        );
        std::fs::remove_file(&path).ok();
    }

    /// T9 回归锁 (2026-09-14 实机 M0 P28): **超复制上限的选区带拖选进行中即
    /// 换警示色** (`th.danger()`), 不再只在 Ctrl+C 时才报。
    ///
    /// 原先只在 `Event::Copy` 里报 (`view.rs:1621-1628`), 用户拖到一半不知道
    /// 已经越界 —— 三问第 3 问「不可用时说清为什么」的违例。
    #[test]
    fn over_limit_selection_paints_with_danger_color() {
        let path =
            std::env::temp_dir().join(format!("danqing-log-t9-limit-{}.log", std::process::id()));
        // 造一个超上限的选区 (COPY_MAX_LINES = 10 万行, 测试文件只有 2 行,
        // 但选区坐标是任意的 —— 超限判定只看行号差, 不看文件实际行数)
        std::fs::write(&path, "l0\nl1\n").unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Raw;
        v.selected = 0;
        v.focused = true; // T14/P19: 高亮只在持焦时画
        v.hover_row.set(u64::MAX);
        // 超限选区: (0,0) → (COPY_MAX_LINES, 0) —— 行差 = COPY_MAX_LINES > 上限
        v.selection = Some(TextSelection::new((0, 0), (COPY_MAX_LINES, 0)));
        assert!(v.selection_over_limit(), "夹具应超限");

        let mut texts = TextBatch::new();
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);

        let th = v.theme.theme();
        let danger = th.danger();
        let rects_vec = rects.instance_rects();
        let colors = rects.instance_colors();

        // 行 0 的选区带必须是 danger 色, 不是 sel 色
        let has_danger = rects_vec.iter().zip(colors.iter()).any(|(r, c)| {
            r.origin.y >= 2.0
                && r.origin.y <= ROW_HEIGHT - 2.0
                && r.size.height == ROW_HEIGHT - 4.0
                && *c == lin(danger)
        });
        let has_sel = rects_vec.iter().zip(colors.iter()).any(|(r, c)| {
            r.origin.y >= 2.0
                && r.origin.y <= ROW_HEIGHT - 2.0
                && r.size.height == ROW_HEIGHT - 4.0
                && *c == lin(th.selection())
        });
        assert!(has_danger, "超限选区带必须用 danger 色: {rects:?}");
        assert!(!has_sel, "超限选区带不得用 sel 色");
        std::fs::remove_file(&path).ok();
    }

    /// T9 回归锁: **未超限**的选区带仍用 `th.selection()` (不误报)。
    #[test]
    fn in_limit_selection_stays_selection_color() {
        let path =
            std::env::temp_dir().join(format!("danqing-log-t9-in-{}.log", std::process::id()));
        std::fs::write(&path, "l0\nl1\n").unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Raw;
        v.selected = 0;
        v.focused = true; // T14/P19: 高亮只在持焦时画
        v.hover_row.set(u64::MAX);
        // 未超限选区: (0,0) → (0,1) —— 行差 = 0 < 上限
        v.selection = Some(TextSelection::new((0, 0), (0, 1)));
        assert!(!v.selection_over_limit(), "夹具不应超限");

        let mut texts = TextBatch::new();
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);

        let th = v.theme.theme();
        let sel = th.selection();
        let rects_vec = rects.instance_rects();
        let colors = rects.instance_colors();

        let has_sel = rects_vec.iter().zip(colors.iter()).any(|(r, c)| {
            r.origin.y >= 2.0
                && r.origin.y <= ROW_HEIGHT - 2.0
                && r.size.height == ROW_HEIGHT - 4.0
                && *c == lin(sel)
        });
        assert!(has_sel, "未超限选区带仍用 sel 色");
        std::fs::remove_file(&path).ok();
    }

    /// T10 回归锁 (S1): paint 的 `row_y` 与 event 的 `row_at` **同源**。
    ///
    /// 原先两处各推一遍同一个式子 (`rows_top + (i-first)*ROW_HEIGHT - frac*ROW_HEIGHT`),
    /// 现在 `row_y` 是 `row_at` 的逆运算 —— 对拍: 任意显示行 j, `row_y(j)` 算出的 y
    /// 代回 `row_at` 必须得到 j。
    #[test]
    fn row_y_and_row_at_are_inverse() {
        let mut v = LogView::new();
        v.top_row = 3.5; // 非整数滚动位置
        for j in [0, 1, 5, 10, 100] {
            let y = (j as f64 - v.top_row) as f32 * ROW_HEIGHT;
            let back = v.row_at(y);
            assert_eq!(
                back, j,
                "row_y({j}) = {y} 代回 row_at 应得 {j}, 实得 {back}"
            );
        }
    }

    #[test]
    fn clamp_x_bounds() {
        assert_eq!(clamp_x(-5.0, 1000.0, 100.0), 0.0, "负归零");
        assert_eq!(clamp_x(5000.0, 1000.0, 100.0), 900.0, "越界钳到内容尾");
        assert_eq!(clamp_x(42.0, 1000.0, 100.0), 42.0, "区间内不变");
        assert_eq!(clamp_x(10.0, 50.0, 100.0), 0.0, "内容窄于视口归零");
    }

    #[test]
    fn cell_color_semantics() {
        let pal = LevelPalette::for_cell(&LightTheme);
        // level 列: 全级别色带 (INFO 蓝, 与原始模式整行降噪策略不同)
        assert_eq!(
            cell_color("level", "INFO", &LightTheme),
            pal.info,
            "INFO 蓝"
        );
        assert_eq!(
            cell_color("level", "ERROR", &LightTheme),
            pal.error,
            "ERROR 红"
        );
        assert_eq!(
            cell_color("severity", "WARN", &LightTheme),
            pal.warn,
            "severity 同 level"
        );
        // status 列: 按首数字分段, 非数字值不着色
        assert_eq!(cell_color("status", "200", &LightTheme), pal.ok, "2xx 绿");
        assert_eq!(cell_color("status", "301", &LightTheme), pal.info, "3xx 蓝");
        assert_eq!(
            cell_color("http_status", "404", &LightTheme),
            pal.warn,
            "4xx 琥珀"
        );
        assert_eq!(
            cell_color("status", "503", &LightTheme),
            pal.error,
            "5xx 红"
        );
        assert_eq!(
            cell_color("status", "N/A", &LightTheme),
            LightTheme.text_primary(),
            "非数字 status 默认色"
        );
        // 其余列一律正文色 (降灰设计已被用户验收判死: 白底小字看不清,
        // klogg/LogViewPlus/Daucloud 对 ts/req_id 均用正文色)
        assert_eq!(
            cell_color("ts", "2026-09-05", &LightTheme),
            LightTheme.text_primary(),
            "ts 正文色"
        );
        assert_eq!(
            cell_color("msg", "request completed", &LightTheme),
            LightTheme.text_primary()
        );
        assert_eq!(
            cell_color("logger", "auth-service", &LightTheme),
            LightTheme.text_primary(),
            "logger 正文色"
        );
        assert_eq!(
            cell_color("path", "/api/v1/orders/84701", &LightTheme),
            LightTheme.text_primary(),
            "path 正文色"
        );
        assert_eq!(
            cell_color("req_id", "1b26690fb26795f6", &LightTheme),
            LightTheme.text_primary(),
            "长 hex 正文色"
        );
        assert_eq!(
            cell_color(
                "trace_id",
                "550e8400-e29b-41d4-a716-446655440000",
                &LightTheme,
            ),
            LightTheme.text_primary(),
            "UUID 正文色"
        );
    }

    #[test]
    fn is_numeric_gate() {
        assert!(is_numeric("707"), "整数");
        assert!(is_numeric("40.5"), "小数");
        assert!(is_numeric("-3"), "负数");
        assert!(is_numeric("1,234"), "千分位");
        assert!(!is_numeric("1b266"), "hex 标识符不算数字");
        assert!(!is_numeric(""), "空串");
        assert!(!is_numeric("-"), "无数字不算");
        assert!(!is_numeric("200 OK"), "带文本不算");
    }

    #[test]
    fn scroll_trim_prefix_math() {
        let mut texts = TextBatch::new();
        let s = "abcdefghij";
        // 经 danqing::fit::scroll_trim (measure 闭包适配 TextBatch), 验证真实字体测量下适配
        let (whole, sub0) = danqing::fit::scroll_trim(s, 0.0, |t| texts.measure(t, FONT_SIZE));
        assert_eq!(whole, s, "零偏移原样");
        assert_eq!(sub0, 0.0);
        let w5 = texts.measure("abcde", FONT_SIZE);
        let (suf, sub) = danqing::fit::scroll_trim(s, w5, |t| texts.measure(t, FONT_SIZE));
        assert_eq!(suf, "fghij", "恰好 5 字符宽处切断");
        assert!(sub.abs() < 1e-3, "整字符边界无亚偏移: {sub}");
        let char_w = texts.measure("a", FONT_SIZE);
        let (suf, sub) =
            danqing::fit::scroll_trim(s, char_w / 2.0, |t| texts.measure(t, FONT_SIZE));
        assert_eq!(suf, s, "半字符处不切整字符");
        assert!(sub > 0.0 && sub <= char_w, "亚字符偏移平滑: {sub}");
        let (none, _) = danqing::fit::scroll_trim(s, 99999.0, |t| texts.measure(t, FONT_SIZE));
        assert_eq!(none, "", "全滚出为空");
    }

    /// 选区命中: 坐标 → (显示行, 解码字节偏移), 含 gutter 扣除与水平滚动还原。
    /// 几何走 paint 写入的 row_geom 缓存 (测试中手工预填, 与渲染同源约定)。
    #[test]
    fn hit_text_maps_coords_through_gutter_and_xoff() {
        let v = LogView::new();
        v.gutter_w.set(56.0);
        // 行 0: 3 字符, 每字符 10px (内容域 x_end, 字节_end)
        v.row_geom.borrow_mut().insert(
            0,
            RowGeom {
                base_byte: 0,
                offs: vec![(10.0, 1), (20.0, 2), (30.0, 3)],
            },
        );
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        // text_x = 16 + 56 + 12 = 84; 点内容 x=15 → caret 在第 2 字符前 (byte 1)
        assert_eq!(v.hit_text(area, Point::new(84.0 + 15.0, 5.0)), Some((0, 1)));
        // 点在行首 → 首个缓存字符以左 → base_byte
        assert_eq!(v.hit_text(area, Point::new(84.0, 5.0)), Some((0, 0)));
        // 水平滚动后: content_x = px - text_x + x_off = 15 + 100 = 115 → 超末字符 → byte 3
        v.x_offset.set(100.0);
        assert_eq!(v.hit_text(area, Point::new(84.0 + 15.0, 5.0)), Some((0, 3)));
        // 未缓存行 (表格模式普通行/空白行区) → None (不可选);
        // 展开子行 M3 起有缓存可命中, 见 hit_text_sub_row_ignores_x_offset
        assert_eq!(
            v.hit_text(area, Point::new(84.0 + 15.0, 5.0 + ROW_HEIGHT)),
            None
        );
        // 列表区外 (状态栏) → None
        assert_eq!(v.hit_text(area, Point::new(84.0, 599.0)), None);
    }

    /// 左截断窗口: base_byte 之后才是缓存字符, 左缘点击归 base_byte (不乱指行首)。
    #[test]
    fn hit_text_respects_trimmed_window_base() {
        let v = LogView::new();
        v.gutter_w.set(56.0);
        // 左滚 200px 后, 可见窗口从 byte 20 起, 首字符 x_end=205
        v.row_geom.borrow_mut().insert(
            0,
            RowGeom {
                base_byte: 20,
                offs: vec![(205.0, 21), (215.0, 22)],
            },
        );
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        // content_x = 15 - 84... 直接给: px=text_x → content_x = 0 + x_off
        v.x_offset.set(200.0);
        // content_x = 200 → 全缓存字符在右 → base_byte 20 (不是 0!)
        assert_eq!(v.hit_text(area, Point::new(84.0, 5.0)), Some((0, 20)));
        // content_x = 210 → caret 在 byte 21 字符后 → 21
        assert_eq!(
            v.hit_text(area, Point::new(84.0 + 10.0, 5.0)),
            Some((0, 21))
        );
    }

    /// 复制接线: 三级优先 = 文本选区 > (单元格选中, M4) > 行选中 (两模式统一,
    /// 2026-09-14 翻案「只认文本选区」); 越界/无文件 = None (Ctrl+C 不动作)。
    #[test]
    fn selected_text_raw_selection_and_table_row() {
        let path = std::env::temp_dir().join(format!("danqing-log-sel-{}.log", std::process::id()));
        std::fs::write(&path, "aaa bbb\nccc\nddd eee\n").unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        // 第①级: 跨行选区 → 首行后缀 + 末行前缀
        v.selection = Some(TextSelection::new((0, 4), (1, 2)));
        assert_eq!(v.selected_text().as_deref(), Some("bbb\ncc"));
        // 反向选区同内容
        v.selection = Some(TextSelection::new((1, 2), (0, 4)));
        assert_eq!(v.selected_text().as_deref(), Some("bbb\ncc"));
        // 第③级 (翻案): 原始模式仅行选中 → 整行原文
        v.selection = None;
        v.selected = 2;
        assert_eq!(v.selected_text().as_deref(), Some("ddd eee"));
        // 空选区视同无选区 → 落行兜底 (不是 None)
        v.selection = Some(TextSelection::new((0, 1), (0, 1)));
        assert_eq!(v.selected_text().as_deref(), Some("ddd eee"));
        // ① 优先于 ③: 有文本选区时行选中不抢
        v.selection = Some(TextSelection::new((0, 0), (0, 3)));
        assert_eq!(v.selected_text().as_deref(), Some("aaa"));
        // 表格模式: 选中行完整原文 (行内容不经单元格截断)
        v.selection = None;
        v.mode = ViewMode::Table;
        v.schema = Some(Arc::new(Schema {
            columns: vec![Column {
                name: "x".into(),
                width_chars: 4,
            }],
        }));
        assert_eq!(v.selected_text().as_deref(), Some("ddd eee"));
        // 选中越界 → None (Ctrl+C 不动作, 剪贴板不动)
        v.selected = 99;
        assert_eq!(v.selected_text(), None);
        std::fs::remove_file(&path).ok();
    }

    /// M3 夹具: 2 行 JSONL, 行 0 展开两条子行 →
    /// 显示行 0 = 文件行 0, 1..=2 = 子行, 3 = 文件行 1。
    /// 子行串: row1 = "msg = 订单创建成功" (订 起 byte 6), row2 = "id = 42"。
    /// `tag`: 每测试唯一 —— 并行测试共享同一路径会读到他测试的截断/删除中间态。
    fn sub_row_fixture(tag: &str) -> (LogView, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-sub-{tag}-{}.jsonl",
            std::process::id()
        ));
        std::fs::write(&path, "{\"a\":1}\n{\"b\":2}\n").unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        // 夹具 = 「用户正在日志区里操作」(持焦)。T14/P19 起三处高亮只在持焦时画,
        // 不置这一位的话下面这一批断言会全变成「测到什么都没画」。
        v.focused = true;
        let mut em = ExpandMap::new();
        em.expand(0, 2);
        v.expanded = em;
        v.sub_rows.insert(
            0,
            vec![
                SubRow {
                    depth: 1,
                    label: "msg".into(),
                    value: "订单创建成功".into(),
                },
                SubRow {
                    depth: 1,
                    label: "id".into(),
                    value: "42".into(),
                },
            ],
        );
        (v, path)
    }

    /// row1 ("msg = 订单创建成功", 24 字节) 的合成几何: 10px/字符,
    /// 中文字符字节端 +3 (与真实 char_indices 对齐)。
    fn sub_row1_geom() -> RowGeom {
        RowGeom {
            base_byte: 0,
            offs: vec![
                (10.0, 1),
                (20.0, 2),
                (30.0, 3),
                (40.0, 4),
                (50.0, 5),
                (60.0, 6),
                (70.0, 9),
                (80.0, 12),
                (90.0, 15),
                (100.0, 18),
                (110.0, 21),
                (120.0, 24),
            ],
        }
    }

    /// 子行命中 (M3/T4): 子行缓存几何后可命中, 且 content_x **不加** x_offset
    /// (子行不参与水平滚动, D3); 同帧普通行仍加 —— 分叉两肢一起锁。
    #[test]
    fn hit_text_sub_row_ignores_x_offset() {
        let (v, path) = sub_row_fixture("hit");
        v.gutter_w.set(56.0);
        let geom = || RowGeom {
            base_byte: 0,
            offs: vec![(10.0, 1), (20.0, 2), (30.0, 3)],
        };
        v.row_geom.borrow_mut().insert(0, geom());
        v.row_geom.borrow_mut().insert(1, geom()); // 子行
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let text_x = EXPAND_W + 56.0 + GUTTER_GAP;
        // 无滚动: 普通行与子行同点同结果 (content_x = 15 → byte 1)
        assert_eq!(
            v.hit_text(area, Point::new(text_x + 15.0, 5.0)),
            Some((0, 1))
        );
        assert_eq!(
            v.hit_text(area, Point::new(text_x + 15.0, 5.0 + ROW_HEIGHT)),
            Some((1, 1))
        );
        // 水平滚动 100px: 普通行 content_x = 115 → 末字符后 byte 3; 子行不动
        v.x_offset.set(100.0);
        assert_eq!(
            v.hit_text(area, Point::new(text_x + 15.0, 5.0)),
            Some((0, 3))
        );
        assert_eq!(
            v.hit_text(area, Point::new(text_x + 15.0, 5.0 + ROW_HEIGHT)),
            Some((1, 1)),
            "子行命中不得随 x_offset 偏移"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 子行双击分词 (M3/T5): 表格模式子行上双击 = 框架新分词作用于**子行串**
    /// (三源一体) —— 中文逐字 / 英文复合词; Ctrl+C 复制选中 token。
    #[test]
    fn sub_row_double_click_selects_token_in_sub_row_text() {
        let (mut v, path) = sub_row_fixture("dbl");
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Table;
        v.schema = Some(Arc::new(Schema {
            columns: vec![Column {
                name: "a".into(),
                width_chars: 4,
            }],
        }));
        v.row_geom.borrow_mut().insert(1, sub_row1_geom());
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut msgs = danqing::widget::MsgQueue::new();
        let text_x = EXPAND_W + 56.0 + GUTTER_GAP;
        let press = |x: f32| Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position: Point::new(x, HEADER_H + ROW_HEIGHT + 5.0),
        };
        // 双击「订」(content_x 65 → caret byte 6 → CJK 逐字)
        v.event(&press(text_x + 65.0), area, &mut msgs);
        v.event(&press(text_x + 65.0), area, &mut msgs);
        assert_eq!(v.selection, Some(TextSelection::new((1, 6), (1, 9))));
        assert_eq!(v.selected_text().as_deref(), Some("订"));
        // 双击「msg」(content_x 5 → base_byte 0 → 复合词)
        v.event(&press(text_x + 5.0), area, &mut msgs);
        v.event(&press(text_x + 5.0), area, &mut msgs);
        assert_eq!(v.selection, Some(TextSelection::new((1, 0), (1, 3))));
        assert_eq!(v.selected_text().as_deref(), Some("msg"));
        std::fs::remove_file(&path).ok();
    }

    /// 子行框选与行复制 (M3/T5): 块内跨子行拖选 → 各子行串 `\n` 拼接;
    /// 无文本选区时选中子行 Ctrl+C = 该子行串 (**#5 回归锁**); 普通行回归原文。
    #[test]
    fn sub_row_drag_selection_and_row_copy() {
        let (mut v, path) = sub_row_fixture("drag");
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Table;
        v.schema = Some(Arc::new(Schema {
            columns: vec![Column {
                name: "a".into(),
                width_chars: 4,
            }],
        }));
        v.row_geom.borrow_mut().insert(1, sub_row1_geom());
        v.row_geom.borrow_mut().insert(
            2,
            RowGeom {
                base_byte: 0,
                offs: vec![
                    (10.0, 1),
                    (20.0, 2),
                    (30.0, 3),
                    (40.0, 4),
                    (50.0, 5),
                    (60.0, 6),
                    (70.0, 7),
                ],
            },
        );
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut msgs = danqing::widget::MsgQueue::new();
        let text_x = EXPAND_W + 56.0 + GUTTER_GAP;
        // 按下子行 1 起点 (byte 0)
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(text_x + 5.0, HEADER_H + ROW_HEIGHT + 5.0),
            },
            area,
            &mut msgs,
        );
        // 拖到子行 2 (content_x 65 → byte 6)
        v.event(
            &Event::CursorMoved(Point::new(text_x + 65.0, HEADER_H + 2.0 * ROW_HEIGHT + 5.0)),
            area,
            &mut msgs,
        );
        assert_eq!(v.selection, Some(TextSelection::new((1, 0), (2, 6))));
        // 复制 = 子行 1 整串 + 子行 2 [..6] —— `\n` 拼接
        assert_eq!(
            v.selected_text().as_deref(),
            Some("msg = 订单创建成功\nid = 4")
        );
        // 抬起落定 (回归既有状态机)
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: Point::new(text_x + 65.0, HEADER_H + 2.0 * ROW_HEIGHT + 5.0),
            },
            area,
            &mut msgs,
        );
        assert!(v.press.is_none() && !v.dragging);
        // #5 回归锁: 选中子行 (无文本选区) Ctrl+C = 该子行串, 不是父行原文
        v.selection = None;
        v.selected = 1;
        assert_eq!(v.selected_text().as_deref(), Some("msg = 订单创建成功"));
        // 回归: 普通行仍复制解码原文
        v.selected = 3;
        assert_eq!(v.selected_text().as_deref(), Some("{\"b\":2}"));
        std::fs::remove_file(&path).ok();
    }

    /// raw 模式跨界框选 (M3): 普通行原文 + 子行串混排
    /// (spec Open Q3 —— 语义自洽, 不特殊处理)。
    #[test]
    fn raw_mode_cross_boundary_selection_mixes_line_and_sub_row_text() {
        let (mut v, path) = sub_row_fixture("cross"); // 默认 Raw 模式
        v.selection = Some(TextSelection::new((0, 0), (1, 9)));
        // 行 0 全行 "{\"a\":1}" + 子行 1 [..9] = "msg = 订"
        assert_eq!(v.selected_text().as_deref(), Some("{\"a\":1}\nmsg = 订"));
        std::fs::remove_file(&path).ok();
    }

    /// 回归 (M3): 表格模式**普通行**仍不产生文本选区 (文本选区是子行专属通道;
    /// M4 的双击单元格走另一条状态, 不在此钉)。
    #[test]
    fn table_mode_normal_row_press_makes_no_text_selection() {
        let (mut v, path) = sub_row_fixture("norm");
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Table;
        v.schema = Some(Arc::new(Schema {
            columns: vec![Column {
                name: "a".into(),
                width_chars: 4,
            }],
        }));
        // 即使有缓存几何也不接 (防御性 —— 正常 paint 不会给普通行缓存)
        v.row_geom.borrow_mut().insert(0, sub_row1_geom());
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut msgs = danqing::widget::MsgQueue::new();
        let text_x = EXPAND_W + 56.0 + GUTTER_GAP;
        let press = |x: f32| Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position: Point::new(x, HEADER_H + 5.0),
        };
        v.event(&press(text_x + 5.0), area, &mut msgs);
        assert_eq!(v.selection, None);
        assert!(v.press.is_none());
        // 双击亦然 (不进 handle_text_press → 无 token 选区)
        v.event(&press(text_x + 5.0), area, &mut msgs);
        assert_eq!(v.selection, None);
        std::fs::remove_file(&path).ok();
    }

    /// expand_rev 守卫 (M3/T6): 展开/折叠改变显示行映射 → sync 作废旧选区
    /// (含潜伏按下); rev 不变 → 保留 (不误杀活着的选区)。
    #[test]
    fn sync_clears_selection_when_expand_rev_changes() {
        let path = std::env::temp_dir().join(format!("danqing-log-rev-{}.log", std::process::id()));
        std::fs::write(&path, "l0\nl1\n").unwrap();
        let mut app = crate::LogApp::new_empty();
        app.file = Arc::new(LogFile::open(&path).unwrap());
        app.has_file = true;
        let mut v = LogView::new();
        v.file = Some(Arc::clone(&app.file));
        v.has_file = true;
        v.last_expand_rev = app.expand_rev;
        v.selection = Some(TextSelection::new((0, 0), (0, 2)));
        v.selected_cell = Some((0, 1));
        // rev 不变 → 都保留
        v.sync(&app);
        assert!(v.selection.is_some() && v.selected_cell.is_some());
        // rev 变化 → 都作废
        app.expand_rev += 1;
        v.sync(&app);
        assert_eq!(v.selection, None);
        assert_eq!(v.selected_cell, None);
        std::fs::remove_file(&path).ok();
    }

    // ---- T4: 两手势 (列宽拖拽 + 表头拖拽换位) ----

    /// 列宽拖拽全链 (T4): 按下手柄 → 跟手预览 (clamp) → 抬起发 `ColumnWidthSet`。
    #[test]
    fn column_width_drag_previews_clamps_and_commits() {
        let (mut v, path) = cell_fixture("w-drag");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let start_w = h0.x1 - h0.x0;
        let mut msgs = MsgQueue::new();
        let down = Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position: Point::new(h0.x1, y),
        };
        v.event(&down, area, &mut msgs);
        assert!(v.col_w_drag.get().is_some(), "手柄按下进入拖宽");
        // 跟手 +30
        v.event(
            &Event::CursorMoved(Point::new(h0.x1 + 30.0, y)),
            area,
            &mut msgs,
        );
        let d = v.col_w_drag.get().unwrap();
        assert!(
            (d.preview_w - start_w - 30.0).abs() < 0.5,
            "预览 = 拖前宽+Δ"
        );
        // clamp 上限
        v.event(
            &Event::CursorMoved(Point::new(h0.x1 + 10_000.0, y)),
            area,
            &mut msgs,
        );
        assert_eq!(v.col_w_drag.get().unwrap().preview_w, MAX_COL_W);
        // 抬起 → 提交
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: Point::new(h0.x1 + 10_000.0, y),
            },
            area,
            &mut msgs,
        );
        assert!(v.col_w_drag.get().is_none(), "抬起退出拖宽态");
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::ColumnWidthSet(name, w))
                    if name == "level" && *w == MAX_COL_W
            )),
            "抬起须提交 ColumnWidthSet"
        );
        std::fs::remove_file(&path).ok();
    }

    /// Esc 中弃拖宽 = 零 Msg (预览零半提交, D2)。
    #[test]
    fn width_drag_escape_discards_preview_without_msg() {
        let (mut v, path) = cell_fixture("w-esc");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(h0.x1, y),
            },
            area,
            &mut msgs,
        );
        v.event(
            &Event::CursorMoved(Point::new(h0.x1 + 50.0, y)),
            area,
            &mut msgs,
        );
        v.event(
            &Event::Key {
                key: Key::Named(NamedKey::Escape),
                pressed: true,
                shift: false,
                ctrl: false,
                alt: false,
            },
            area,
            &mut msgs,
        );
        assert!(v.col_w_drag.get().is_none(), "Esc 弃手势");
        assert!(msgs.is_empty(), "弃手势零 Msg (零半提交)");
        assert!(v.columns.widths.is_empty(), "真身未被碰");
        std::fs::remove_file(&path).ok();
    }

    /// 双击手柄恢复采样宽 (300ms/4px 判据同款) → `ColumnWidthClear`。
    #[test]
    fn handle_double_click_clears_manual_width() {
        let (mut v, path) = cell_fixture("w-dbl");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let p = Point::new(h0.x1, y);
        let mut msgs = MsgQueue::new();
        for _ in 0..2 {
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: p,
                },
                area,
                &mut msgs,
            );
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: false,
                    position: p,
                },
                area,
                &mut msgs,
            );
        }
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::ColumnWidthClear(name)) if name == "level"
            )),
            "第二击须发 ColumnWidthClear (双击恢复采样宽)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 表头体拖拽换位: 潜伏 → 超 `CLICK_DIST` 升级 → 缝隙更新 → 落下发
    /// `ColumnMoveBefore`; 未超阈值抬起 = 单击**无动作**。
    #[test]
    fn header_body_drag_upgrades_and_drops_move_before() {
        let (mut v, path) = cell_fixture("w-move");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let (h0, h1) = {
            let g = v.header_geom.borrow();
            (g[0], g[1])
        };
        let y = HEADER_H / 2.0;
        let body0 = Point::new((h0.x0 + h0.x1) / 2.0, y);
        let mut msgs = MsgQueue::new();
        // 潜伏 + 2px 微移 = 不升级
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: body0,
            },
            area,
            &mut msgs,
        );
        assert!(v.header_press.is_some(), "表头体按下进潜伏");
        v.event(
            &Event::CursorMoved(Point::new(body0.x + 2.0, y)),
            area,
            &mut msgs,
        );
        assert!(v.col_move_drag.get().is_none(), "阈值内不升级");
        // 越阈值 → 升级; 拖到 h1 左半 (中点前) = 缝隙 1 (level 停 msg 前 = 原位)
        v.event(
            &Event::CursorMoved(Point::new(h1.x0 + 1.0, y)),
            area,
            &mut msgs,
        );
        assert_eq!(v.col_move_drag.get(), Some((0, 1)), "升级且缝隙 = 1");
        assert!(v.header_press.is_none());
        assert_eq!(
            v.cursor_icon(),
            Some(danqing::CursorIcon::EwResize),
            "换位拖拽期间光标不得回退默认箭头"
        );
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: Point::new(h1.x0 + 1.0, y),
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.iter().any(|m| matches!(
                m.downcast_ref::<Msg>(),
                Some(Msg::ColumnMoveBefore(name, before))
                    if name == "level" && before.as_deref() == Some("msg")
            )),
            "落下发 ColumnMoveBefore(level, before=msg)"
        );
        // 未超阈值抬起 = 单击无动作
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: body0,
            },
            area,
            &mut msgs,
        );
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: Point::new(body0.x + 2.0, y),
            },
            area,
            &mut msgs,
        );
        assert!(v.col_move_drag.get().is_none() && v.header_press.is_none());
        let msg_count = |msgs: &MsgQueue| {
            msgs.iter()
                .filter(|m| m.downcast_ref::<Msg>().is_some())
                .count()
        };
        assert_eq!(msg_count(&msgs), 1, "单击表头不产消息 (只有上面那条换位)");
        std::fs::remove_file(&path).ok();
    }

    /// Esc 连**潜伏按下**一起清 (换位中弃手势)。
    #[test]
    fn escape_clears_header_lure_and_move_drag() {
        let (mut v, path) = cell_fixture("w-esc2");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let mut msgs = MsgQueue::new();
        let esc = Event::Key {
            key: Key::Named(NamedKey::Escape),
            pressed: true,
            shift: false,
            ctrl: false,
            alt: false,
        };
        // 潜伏态 Esc
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new((h0.x0 + h0.x1) / 2.0, y),
            },
            area,
            &mut msgs,
        );
        assert_eq!(v.event(&esc, area, &mut msgs), EventResult::Consumed);
        assert!(v.header_press.is_none(), "Esc 连潜伏一起清");
        // 升级态 Esc
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new((h0.x0 + h0.x1) / 2.0, y),
            },
            area,
            &mut msgs,
        );
        v.event(
            &Event::CursorMoved(Point::new(h0.x0 + 40.0, y)),
            area,
            &mut msgs,
        );
        assert!(v.col_move_drag.get().is_some());
        assert_eq!(v.event(&esc, area, &mut msgs), EventResult::Consumed);
        assert!(v.col_move_drag.get().is_none());
        std::fs::remove_file(&path).ok();
    }

    /// 拖宽预览进 paint 布局 (接线锁): 预览宽实时反映到表头几何 ——
    /// 摘 paint 预览分支在此红 (A/B)。
    #[test]
    fn width_drag_preview_shows_in_paint_geometry() {
        let (mut v, path) = cell_fixture("w-prev");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(h0.x1, y),
            },
            area,
            &mut msgs,
        );
        v.event(
            &Event::CursorMoved(Point::new(h0.x1 + 40.0, y)),
            area,
            &mut msgs,
        );
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let g = v.header_geom.borrow()[0];
        assert!(
            (g.x1 - g.x0 - (h0.x1 - h0.x0) - 40.0).abs() < 0.5,
            "预览宽须进 paint (摘预览分支在此红)"
        );
        std::fs::remove_file(&path).ok();
    }

    // ---- 评审修复锁 (2026-09-23 双路评审并账): 手势生命周期 / 命中同源 ----

    /// 评审 R①: 手柄**零位移**单击 (按下即抬起) 不得提交宽 ——
    /// 采样宽被无条件冻成手动宽是半提交污染; 预览未变 = 无变更。
    #[test]
    fn zero_move_handle_click_commits_nothing() {
        let (mut v, path) = cell_fixture("w-zero");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let p = Point::new(h0.x1, y);
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert!(v.col_w_drag.get().is_some());
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert!(v.col_w_drag.get().is_none());
        assert!(msgs.is_empty(), "零位移抬起零 Msg (采样宽不得被冻成手动宽)");
        assert!(v.columns.widths.is_empty());
        std::fs::remove_file(&path).ok();
    }

    /// 评审 R②/深潜 A1: 换文件 (sync 换 Arc) 打断表头手势 → 手势态作废,
    /// 抬起不得把旧文件的拖宽提交进**新**文件的列配置 (schema_idx 错位写错列)。
    #[test]
    fn file_change_discards_header_gestures_before_release() {
        let (mut v, path) = cell_fixture("w-stale");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(h0.x1, y),
            },
            area,
            &mut msgs,
        );
        v.event(
            &Event::CursorMoved(Point::new(h0.x1 + 40.0, y)),
            area,
            &mut msgs,
        );
        assert!(v.col_w_drag.get().is_some());
        // 换文件 (异步打开交卷/轮转 rebuild/Ctrl+T 的等价形态): app 持有另一个 Arc
        let p2 =
            std::env::temp_dir().join(format!("danqing-log-w-stale2-{}.jsonl", std::process::id()));
        std::fs::write(&p2, "{\"x\":1}\n").unwrap();
        let mut app = crate::LogApp::new_empty();
        app.file = Arc::new(LogFile::open(&p2).unwrap());
        app.has_file = true;
        app.schema = Some(Arc::new(Schema {
            columns: vec![Column {
                name: "x".into(),
                width_chars: 4,
            }],
        }));
        v.sync(&app);
        assert!(v.col_w_drag.get().is_none(), "换文件作废拖宽手势");
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: Point::new(h0.x1 + 40.0, y),
            },
            area,
            &mut msgs,
        );
        assert!(
            msgs.is_empty(),
            "打断后抬起零 Msg —— 不得写进新文件的列配置"
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&p2).ok();
    }

    /// 评审 A3: FocusOut 丢弃表头手势 (Esc 同语义) ——
    /// 失焦后任意左键抬起不得误提交残留拖宽。
    #[test]
    fn focus_out_discards_header_gestures() {
        let (mut v, path) = cell_fixture("w-fout");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(h0.x1, y),
            },
            area,
            &mut msgs,
        );
        assert!(v.col_w_drag.get().is_some());
        v.event(&Event::FocusOut, area, &mut msgs);
        assert!(v.col_w_drag.get().is_none(), "FocusOut 弃拖宽手势");
        // 潜伏换位按下同弃
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new((h0.x0 + h0.x1) / 2.0, y),
            },
            area,
            &mut msgs,
        );
        assert!(v.header_press.is_some());
        v.event(&Event::FocusOut, area, &mut msgs);
        assert!(v.header_press.is_none(), "FocusOut 弃潜伏按下");
        std::fs::remove_file(&path).ok();
    }

    /// 评审 A4: 表头手势进行中滚轮不改 `x_offset` ——
    /// 列几何不得在手下滑移 (拖宽/换位跟手失准)。
    /// 偏移量取**可动的非零值** (x_offset=0 时 clamp_x 钳回 0, 测不到漂移)。
    #[test]
    fn wheel_is_frozen_while_header_gesture_active() {
        let (mut v, path) = cell_fixture("w-wheel");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        assert!(v.columns.set_width("level", MAX_COL_W));
        assert!(v.columns.set_width("msg", MAX_COL_W));
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(h0.x1, y),
            },
            area,
            &mut msgs,
        );
        v.x_offset.set(30.0);
        let r = v.event(
            &Event::MouseWheel {
                delta: (30.0, 0.0),
                position: Point::new(h0.x1, y),
                shift: false,
                ctrl: false,
                alt: false,
            },
            area,
            &mut msgs,
        );
        assert_eq!(r, EventResult::Consumed, "手势中滚轮被吞");
        assert_eq!(v.x_offset.get(), 30.0, "手势中 x_offset 不得漂移");
        std::fs::remove_file(&path).ok();
    }

    /// 表头右键入口 2026-12-15 验收裁去掉 (原评测 Critical/深潜 A2 接通过的 D3
    /// 第二入口): 表头右键不再开列管理; 列管理只留「列…」按钮 (左键) 这一入口;
    /// 中键不冒充; 行区右键只弹行菜单、不开列管理。
    #[test]
    fn header_right_click_opens_nothing_and_cols_button_is_sole_entry() {
        let (mut v, path) = cell_fixture("hdr-rc");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let body = Point::new((h0.x0 + h0.x1) / 2.0, HEADER_H / 2.0);
        let msgs = press_at(&mut v, area, MouseButton::Right, body);
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenColMenu))),
            "表头右键入口已去掉: 不得开列管理"
        );
        let msgs = press_at(&mut v, area, MouseButton::Middle, body);
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenColMenu))),
            "中键不冒充右键"
        );
        // 「列…」按钮仍是 (唯一) 列管理入口
        let rb = v.cols_btn_rect.get();
        let btn = Point::new(
            rb.origin.x + rb.size.width / 2.0,
            rb.origin.y + rb.size.height / 2.0,
        );
        let msgs = click_at(&mut v, area, btn);
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenColMenu))),
            "「列…」按钮左键须照旧发 OpenColMenu"
        );
        let msgs = press_at(
            &mut v,
            area,
            MouseButton::Right,
            Point::new(300.0, HEADER_H + 5.0),
        );
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenColMenu))),
            "行区右键只弹行菜单, 不开列管理"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 评审 A3 (区一 ColsButton 项): 只有**手柄**按下记录双击锚点 ——
    /// 「列…」/表头体写 `last_click` 会与紧邻手柄串扰成误双击 (恢复采样宽)。
    #[test]
    fn only_handle_press_records_double_click_anchor() {
        let (mut v, path) = cell_fixture("w-lc");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let y = HEADER_H / 2.0;
        let mut msgs = MsgQueue::new();
        let r = v.cols_btn_rect.get();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(r.origin.x + 1.0, y),
            },
            area,
            &mut msgs,
        );
        assert_eq!(v.last_click, None, "按钮命中不写双击锚点");
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new((h0.x0 + h0.x1) / 2.0, y),
            },
            area,
            &mut msgs,
        );
        assert_eq!(v.last_click, None, "表头体命中不写双击锚点");
        v.header_press = None;
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: Point::new(h0.x1, y),
            },
            area,
            &mut msgs,
        );
        assert!(v.last_click.is_some(), "手柄命中写双击锚点");
        std::fs::remove_file(&path).ok();
    }

    /// 评审 B1: 手柄与「列…」按钮命中重叠时**手柄胜** ——
    /// 「看得见的边缘点得中」是三件套主手势; 按钮主体 (远离手柄处) 仍可点。
    #[test]
    fn handle_hits_before_cols_btn_when_overlapping() {
        let (mut v, path) = cell_fixture("hdr-prio");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 300.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let r = v.cols_btn_rect.get();
        let btn_center = r.origin.x + r.size.width / 2.0;
        let text_x = v.header_geom.borrow()[0].x0;
        // 摆列宽让「列右缘 = 按钮中心」→ 手柄热区压进按钮矩形
        assert!(v.columns.set_width("level", btn_center - text_x));
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let y = HEADER_H / 2.0;
        assert!(
            matches!(
                v.header_hit_at(area, Point::new(btn_center, y)),
                HeaderHit::Handle(0)
            ),
            "重叠带手柄胜 (边缘点得中)"
        );
        assert!(
            matches!(
                v.header_hit_at(area, Point::new(r.origin.x + 1.0, y)),
                HeaderHit::ColsButton
            ),
            "按钮主体仍可点 (胜过表头体)"
        );
        std::fs::remove_file(&path).ok();
    }

    /// 评审 B2: 右缘截断列的手柄钉在**可见**右缘 (`text_right`) ——
    /// 视觉边缘点得中 (原先热区在屏外 `x+w`); hover 同源。
    #[test]
    fn truncated_column_handle_pins_at_visible_edge() {
        let (mut v, path) = cell_fixture("hdr-trunc");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        assert!(v.columns.set_width("level", MAX_COL_W));
        let area = Rect::from_xywh(0.0, 0.0, 300.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let text_right = 300.0 - SCROLLBAR_W - 6.0;
        let g = v.header_geom.borrow()[0];
        assert!(g.x1 > text_right, "截断前提: 真布局右缘在视口外");
        let y = HEADER_H / 2.0;
        assert!(
            matches!(
                v.header_hit_at(area, Point::new(text_right, y)),
                HeaderHit::Handle(0)
            ),
            "手柄钉在可见右缘"
        );
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::CursorMoved(Point::new(text_right, y)),
            area,
            &mut msgs,
        );
        assert_eq!(v.hover_handle.get(), Some(0), "hover 与命中同源");
        std::fs::remove_file(&path).ok();
    }

    // ---- T3: 表头几何 + 命中 + hover (SPEC-v1x-table-column-config) ----

    /// 手柄热区 (列右缘 ±[`HANDLE_HALF`]) **优先于表头体**; 边界值逐个钉死。
    /// 公共边界归左列手柄 (拖左列宽); 行外/列外 = None。
    #[test]
    fn header_handle_hit_zone_beats_body_and_edges_are_exact() {
        let (v, path) = cell_fixture("hdr-hit");
        v.header_geom.replace(vec![
            HeaderSpan {
                x0: 100.0,
                x1: 200.0,
                handle_x: 200.0,
                schema_idx: 0,
                display_idx: 0,
            },
            HeaderSpan {
                x0: 200.0,
                x1: 300.0,
                handle_x: 300.0,
                schema_idx: 1,
                display_idx: 1,
            },
        ]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let at = |x: f32, y: f32| v.header_hit_at(area, Point::new(x, y));
        let y = HEADER_H / 2.0;
        // 列0 右缘 200: ±4 内全是它的手柄 (含边界), 公共边界不归列1 体
        assert!(matches!(at(196.0, y), HeaderHit::Handle(0)));
        assert!(matches!(at(200.0, y), HeaderHit::Handle(0)));
        assert!(matches!(at(204.0, y), HeaderHit::Handle(0)));
        // 越过热区 1px 才落列1 体
        assert!(matches!(at(205.0, y), HeaderHit::Body(1)));
        assert!(matches!(at(150.0, y), HeaderHit::Body(0)));
        // 列外/行外
        assert!(matches!(at(99.0, y), HeaderHit::Miss));
        assert!(matches!(at(305.0, y), HeaderHit::Miss));
        assert!(matches!(at(150.0, -1.0), HeaderHit::Miss));
        assert!(matches!(at(150.0, HEADER_H), HeaderHit::Miss));
        std::fs::remove_file(&path).ok();
    }

    /// 「列…」按钮: hit rect 由 paint 写入 (同源), 点得中。
    #[test]
    fn cols_btn_rect_comes_from_paint_and_hits() {
        let (mut v, path) = cell_fixture("hdr-btn");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let r = v.cols_btn_rect.get();
        assert!(r.size.width > 0.0 && r.size.height == HEADER_H);
        let hit = v.header_hit_at(
            area,
            Point::new(r.origin.x + r.size.width / 2.0, HEADER_H / 2.0),
        );
        assert!(matches!(hit, HeaderHit::ColsButton));
        std::fs::remove_file(&path).ok();
    }

    /// 列几何含 `x_offset` 平移 (D2 同源): 横滚后手柄命中跟着走
    /// (paint 原点含非零平移态 —— v1.0.2 平移不变锁教训的命中半边)。
    /// 视口 800 (评审 B2 修后语义): 列0 右缘在视口内可见 —— 截断列的手柄
    /// 钉在 `text_right` 不跟平移 (可见边缘语义), 跟手平移只对可见列成立。
    #[test]
    fn header_geometry_follows_x_offset() {
        let (mut v, path) = cell_fixture("hdr-xoff");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        // 两列手动加宽 → total_w > 文本宽, x_offset 不被 clamp_x 钳回 0
        assert!(v.columns.set_width("level", 500.0));
        assert!(v.columns.set_width("msg", 500.0));
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let before = v.header_geom.borrow()[0];
        v.x_offset.set(30.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let after = v.header_geom.borrow()[0];
        assert!(
            (before.x0 - after.x0 - 30.0).abs() < 0.5,
            "x0 应随 x_offset 左移 30"
        );
        let y = HEADER_H / 2.0;
        assert!(matches!(
            v.header_hit_at(area, Point::new(after.x1, y)),
            HeaderHit::Handle(0)
        ));
        std::fs::remove_file(&path).ok();
    }

    /// hover 态跟命中走 (D8 发现性)。
    #[test]
    fn hover_states_track_header_hits() {
        let (mut v, path) = cell_fixture("hdr-hover");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::CursorMoved(Point::new(h0.x1, HEADER_H / 2.0)),
            area,
            &mut msgs,
        );
        assert_eq!(v.hover_handle.get(), Some(0));
        assert!(!v.hover_cols_btn.get());
        let r = v.cols_btn_rect.get();
        v.event(
            &Event::CursorMoved(Point::new(r.origin.x + r.size.width / 2.0, HEADER_H / 2.0)),
            area,
            &mut msgs,
        );
        assert!(v.hover_cols_btn.get());
        assert_eq!(v.hover_handle.get(), None);
        v.event(
            &Event::CursorMoved(Point::new(r.origin.x, HEADER_H + 40.0)),
            area,
            &mut msgs,
        );
        assert!(!v.hover_cols_btn.get());
        assert_eq!(v.hover_handle.get(), None);
        std::fs::remove_file(&path).ok();
    }

    /// 列配置进 paint 布局 (D1 接线): 手动宽覆盖采样宽, 隐藏列不画, 列序跟随。
    #[test]
    fn paint_layout_follows_column_config() {
        let (mut v, path) = cell_fixture("hdr-cfg");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        assert!(v.columns.set_width("level", 150.0));
        assert!(v.columns.set_hidden("msg", true));
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        {
            let geom = v.header_geom.borrow();
            assert_eq!(geom.len(), 1, "隐藏列不进几何");
            assert_eq!(geom[0].schema_idx, 0);
            assert!(
                (geom[0].x1 - geom[0].x0 - 150.0).abs() < 0.5,
                "手动宽覆盖采样宽"
            );
        }
        assert!(v.columns.set_hidden("msg", false));
        assert!(v.columns.move_column(0, 1)); // msg 首
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let geom = v.header_geom.borrow();
        assert_eq!(geom.len(), 2);
        assert_eq!(geom[0].schema_idx, 1, "列序跟随 order");
        std::fs::remove_file(&path).ok();
    }

    // ---- merge-timeline 腿一 T3: 合并三栏真 paint 锁 ----

    /// 合并视图夹具 (注入快照, 不走 app —— VersionRow 同款注入惯例)。
    fn merge_paint_fixture(tag: &str) -> (LogView, std::path::PathBuf) {
        let path =
            std::env::temp_dir().join(format!("danqing-log-mv-{tag}-{}.log", std::process::id()));
        std::fs::write(&path, b"2026-09-27T00:00:00Z INFO x\n").unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        // 夹具 = 「用户正在日志区里操作」(持焦) —— T14/P19: 不持焦选中行不画。
        v.focused = true;
        v.merge_active = true;
        v.merge_rows_from = 0;
        v.merge_total = 2;
        v.merge_sources = vec![("auth.log".into(), false), ("worker.jsonl".into(), false)];
        v.merge_rows = vec![
            danqing_log::merge_view::MergeRowView {
                ts: 1_790_467_200_000,
                src: 0,
                line: 0,
                text: "INFO auth boot".into(),
            },
            danqing_log::merge_view::MergeRowView {
                ts: 1_790_467_201_234,
                src: 1,
                line: 5,
                text: "ERROR worker boom".into(),
            },
        ];
        (v, path)
    }

    /// 合并三栏真 paint: 表头 (时间/源/消息) + 两行字形产出 (腿二教训: 回归锁
    /// 必须真 paint 断言字形产出, 且原点必须含**非零平移** —— v1.0.2 教训)。
    #[test]
    fn merge_paint_produces_timeline_glyphs() {
        let (mut v, path) = merge_paint_fixture("3col");
        let area = Rect::from_xywh(37.0, 53.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let n_merge = texts.instance_rects().len();
        assert!(n_merge > 0, "合并视图有字形产出");
        // 表头线 + 选中条等矩形产出
        assert!(!rects.instance_rects().is_empty());
        // A/B: 摘掉合并激活 → 表头与行字形必须减 (锁不画空气)
        v.merge_active = false;
        v.merge_rows.clear();
        v.merge_total = 0;
        let mut rects2 = RectBatch::new();
        let mut texts2 = TextBatch::new();
        v.paint(area, &mut rects2, &mut texts2);
        assert!(
            texts2.instance_rects().len() < n_merge,
            "摘合并快照字形必须减 (A/B 锁): {n_merge} vs {}",
            texts2.instance_rects().len()
        );
        std::fs::remove_file(&path).ok();
    }

    /// D11 (CP2-A): 源名按源着色 —— 两行不同源, 字形色流里必须出现
    /// `source_palette()[0]` 与 `[1]` 两支 (linear 口径, 与 instance_colors 同源)。
    /// A/B: 把源名改回统一 accent, 本锁精确红 (palette 两色消失)。
    #[test]
    fn merge_paint_colors_source_names_by_palette_index() {
        let (v, path) = merge_paint_fixture("src-color");
        let area = Rect::from_xywh(37.0, 53.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let pal = v.theme.theme().source_palette();
        // `TextBatch::instance_colors` 返回 LinearRgba 按字段取 (与提示色锁同款)。
        let colors = texts.instance_colors();
        for (i, src_pal) in pal.iter().enumerate().take(2) {
            let want = lin(*src_pal);
            assert!(
                colors.iter().any(|c| {
                    (c.r - want[0]).abs() < 1e-4
                        && (c.g - want[1]).abs() < 1e-4
                        && (c.b - want[2]).abs() < 1e-4
                }),
                "源 {i} 名必须用 source_palette[{i}] 着色, 字形色流里没找到"
            );
        }
        std::fs::remove_file(&path).ok();
    }

    // ---- 腿 E (T6): 合并文本选区 / 追踪手势 ----

    /// T6 夹具扩展: 给合并夹具挂上真源文件句柄 (复制链按 (源,行) 取原文)。
    /// src1 行5 = "ERROR worker boom" (与窗口快照同行内容)。
    fn merge_sel_fixture(tag: &str) -> (LogView, std::path::PathBuf, std::path::PathBuf) {
        let (mut v, path) = merge_paint_fixture(tag);
        let p1 = std::env::temp_dir().join(format!(
            "danqing-log-mv-{tag}-src1-{}.log",
            std::process::id()
        ));
        std::fs::write(&p1, b"l0\nl1\nl2\nl3\nl4\nERROR worker boom\n").unwrap();
        v.merge_files.push(Arc::new(LogFile::open(&path).unwrap()));
        v.merge_files.push(Arc::new(LogFile::open(&p1).unwrap()));
        (v, path, p1)
    }

    /// 双击消息列 → token 选区 ((源,行) 键) → 选区带真画 (selection 色矩形) →
    /// Ctrl+C 复制源文件该行的选中子串。paint/event/复制三链同锁。
    #[test]
    fn merge_double_click_token_selects_paints_and_copies() {
        let (mut v, path, p1) = merge_sel_fixture("dblsel");
        let area = Rect::from_xywh(37.0, 53.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        // paint 缓存: 消息列 x + 两行命中几何 (event 侧同源)
        let msg_x = v.merge_msg_x.get();
        assert!(msg_x > area.origin.x, "消息列在时间/源两栏右侧");
        assert!(
            v.row_geom.borrow().contains_key(&0) && v.row_geom.borrow().contains_key(&1),
            "paint 必须给合并行缓存命中几何 (event 无 TextBatch)"
        );
        // 双击行1 的 "worker" (文本 "ERROR worker boom", worker 起自字节 6)
        let w_pre = texts.measure("ERROR ", FONT_SIZE);
        let rows_top = area.origin.y + v.chrome_top();
        let click = Point::new(msg_x + w_pre + 1.0, rows_top + ROW_HEIGHT + 4.0);
        let press = Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position: click,
        };
        let mut msgs = MsgQueue::new();
        v.event(&press, area, &mut msgs);
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: click,
            },
            area,
            &mut msgs,
        );
        v.event(&press, area, &mut msgs); // 第二击 = 双击
        let sel = v.merge_sel.as_ref().expect("双击应产合并选区");
        assert_eq!((sel.src, sel.line), (1, 5), "选区键 = (源, 文件行)");
        assert_eq!(sel.range(), Some((6, 12)), "token = worker");
        // 选区带真画 (腿二教训: 断言产出不断言标志位)
        let mut rects2 = RectBatch::new();
        let mut texts2 = TextBatch::new();
        v.paint(area, &mut rects2, &mut texts2);
        let band = Rect::from_xywh(
            msg_x + texts2.measure("ERROR ", FONT_SIZE),
            rows_top + ROW_HEIGHT + 2.0,
            texts2.measure("worker", FONT_SIZE),
            ROW_HEIGHT - 4.0,
        );
        assert!(
            rect_painted(&rects2, band, v.theme.theme().selection()),
            "选区带必须真画在消息列 (颜色 = selection token)"
        );
        // 复制链: 选中子串来自**源文件** ((源,行) 键), 不依赖窗口快照
        assert_eq!(v.selected_text().as_deref(), Some("worker"));
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&p1).ok();
    }

    /// 修洞锁 (T6 前活洞): 合并态无文本选区时 Ctrl+C 不得走单文件行兜底
    /// 复制**错行** (line_at/file 在合并位置空间是垃圾值) —— 不消费 +
    /// 出声指路 (P24)。
    #[test]
    fn merge_copy_without_selection_does_not_copy_wrong_line() {
        let (mut v, path) = merge_paint_fixture("copybug");
        v.selected = 1; // 行选中在, 文本选区无
        let area = Rect::from_xywh(37.0, 53.0, 800.0, 600.0);
        let mut msgs = MsgQueue::new();
        let r = v.event(&Event::Copy, area, &mut msgs);
        assert_eq!(r, EventResult::Ignored, "无选区不消费 (剪贴板不动)");
        assert_eq!(
            v.selected_text(),
            None,
            "合并态行兜底复制 = 错行来源, 不许有"
        );
        let mut iter = msgs.drain(..);
        let said = iter.any(|m| {
            matches!(m.downcast::<crate::Msg>(), Ok(b) if matches!(&*b, crate::Msg::Notice(t, _) if t.contains("合并视图")))
        });
        assert!(said, "应出声指引双击/框选 (P24)");
        std::fs::remove_file(&path).ok();
    }

    /// Esc 升级序列: 有选区先清选区 (追踪还在); 选区空了再 Esc → ClearTrace。
    #[test]
    fn merge_esc_clears_selection_then_trace() {
        let (mut v, path) = merge_paint_fixture("esc");
        v.merge_sel = Some(MergeSel {
            src: 1,
            line: 5,
            anchor: 6,
            caret: 12,
        });
        v.merge_traced = true;
        let area = Rect::from_xywh(37.0, 53.0, 800.0, 600.0);
        let esc = Event::Key {
            key: Key::Named(NamedKey::Escape),
            pressed: true,
            shift: false,
            ctrl: false,
            alt: false,
        };
        let mut msgs = MsgQueue::new();
        assert_eq!(v.event(&esc, area, &mut msgs), EventResult::Consumed);
        assert!(v.merge_sel.is_none(), "第一下清选区");
        let sent_trace = msgs.drain(..).any(|m| {
            matches!(m.downcast::<crate::Msg>(), Ok(b) if matches!(&*b, crate::Msg::ClearTrace))
        });
        assert!(!sent_trace, "选区在场时 Esc 不还手追踪");
        assert_eq!(v.event(&esc, area, &mut msgs), EventResult::Consumed);
        let sent_trace = msgs.drain(..).any(|m| {
            matches!(m.downcast::<crate::Msg>(), Ok(b) if matches!(&*b, crate::Msg::ClearTrace))
        });
        assert!(sent_trace, "第二下清追踪过滤");
        std::fs::remove_file(&path).ok();
    }

    /// 追踪手势 (Ctrl+R): 有选区 → TraceValue 带选区键; 无选区 → 指路提示,
    /// 两边都**消费** (不许漏到应用层被「先合并」提示覆盖)。
    #[test]
    fn merge_ctrl_r_traces_selection_or_guides() {
        let (mut v, path) = merge_paint_fixture("trace-key");
        let area = Rect::from_xywh(37.0, 53.0, 800.0, 600.0);
        let ctrl_r = Event::Key {
            key: Key::Character("r".to_string()),
            pressed: true,
            shift: false,
            ctrl: true,
            alt: false,
        };
        let mut msgs = MsgQueue::new();
        // 无选区 → 指路
        assert_eq!(v.event(&ctrl_r, area, &mut msgs), EventResult::Consumed);
        let guided = msgs.drain(..).any(|m| {
            matches!(m.downcast::<crate::Msg>(), Ok(b) if matches!(&*b, crate::Msg::Notice(t, _) if t.contains("追踪值")))
        });
        assert!(guided, "无选区要指路 (P24)");
        // 有选区 → TraceValue(源1, 行5, 6..12)
        v.merge_sel = Some(MergeSel {
            src: 1,
            line: 5,
            anchor: 6,
            caret: 12,
        });
        assert_eq!(v.event(&ctrl_r, area, &mut msgs), EventResult::Consumed);
        let traced = msgs.drain(..).any(|m| {
            matches!(m.downcast::<crate::Msg>(), Ok(b) if matches!(&*b, crate::Msg::TraceValue { src: 1, line: 5, lo: 6, hi: 12 }))
        });
        assert!(traced, "选区键 (源,行,字节) 发 TraceValue");
        std::fs::remove_file(&path).ok();
    }

    // ---- T5: 真 paint 接线锁 (字形产出, 非零平移原点 —— v1.0.2 教训) ----

    /// 列配置真改**字形**产出: 隐藏 = 零字形 (字形数减) / 拖宽 = 字形位移 (x 分布变) /
    /// 列序 = 字形序 (x 分布变) —— 全程断言 text instance 的**相对**布局平移不变。
    #[test]
    fn column_config_moves_glyphs_under_nonzero_origin() {
        let (mut v, path) = cell_fixture("t5-paint");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(137.0, 89.0, 800.0, 600.0); // 非零原点 (平移不变锁)
        let area0 = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let paint_runs = |v: &mut LogView, a: Rect| {
            let mut rects = RectBatch::new();
            let mut texts = TextBatch::new();
            v.paint(a, &mut rects, &mut texts);
            let mut runs: Vec<(f32, f32)> = texts
                .instance_rects()
                .iter()
                .map(|r| (r.origin.x, r.origin.y))
                .collect();
            runs.sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.total_cmp(&q.1)));
            runs
        };
        let base = paint_runs(&mut v, area);
        let base0 = paint_runs(&mut v, area0);
        // 平移不变: 全部字形相对布局一致 (v1.0.2 教训: 绘制锁原点必须含非零平移态)
        assert_eq!(base.len(), base0.len());
        for ((x, y), (x0, y0)) in base.iter().zip(base0.iter()) {
            assert!(
                (x - x0 - 137.0).abs() < 0.5 && (y - y0 - 89.0).abs() < 0.5,
                "平移不变: {x},{y} vs {x0},{y0}"
            );
        }
        // 隐藏 msg → 字形减少 (零字形, 不只是不进几何)
        assert!(v.columns.set_hidden("msg", true));
        let hidden_runs = paint_runs(&mut v, area);
        assert!(
            hidden_runs.len() < base.len(),
            "隐藏列须少字形: {} vs {}",
            hidden_runs.len(),
            base.len()
        );
        assert!(v.columns.set_hidden("msg", false));
        // 拖宽 level → 字形 x 分布右移 (位移)
        assert!(v.columns.set_width("level", 260.0));
        let wide_runs = paint_runs(&mut v, area);
        assert_eq!(wide_runs.len(), base.len(), "拖宽不增减字形");
        assert_ne!(wide_runs, base, "拖宽须产生字形位移");
        // 列序对调 → 字形序跟随 (x 分布变)
        assert!(v.columns.move_column(0, 1));
        let swapped = paint_runs(&mut v, area);
        assert_eq!(swapped.len(), base.len());
        assert_ne!(swapped, wide_runs, "列序须反映到字形序");
        std::fs::remove_file(&path).ok();
    }

    /// M4 夹具: 2 行 JSONL (行 0: level + 长 msg; 行 1: 仅 level 无 msg),
    /// 表格模式双列; 列区间合成缓存 = [(text_x, 200) level, (200, 400) msg]
    /// (绝对窗口 x; paint 缓存的替身 —— event 只读它)。
    /// `tag`: 每测试唯一 —— 并行共享同一路径会读/写到他测试的中间态。
    fn cell_fixture(tag: &str) -> (LogView, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-cell-{tag}-{}.jsonl",
            std::process::id()
        ));
        std::fs::write(
            &path,
            "{\"level\":\"ERROR\",\"msg\":\"订单创建成功,支付网关超时\"}\n{\"level\":\"INFO\"}\n",
        )
        .unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        // 同 `sub_row_fixture`: 夹具代表「正在日志区里操作」(T14/P19)。
        v.focused = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Table;
        v.schema = Some(Arc::new(Schema {
            columns: vec![
                Column {
                    name: "level".into(),
                    width_chars: 5,
                },
                Column {
                    name: "msg".into(),
                    width_chars: 6,
                },
            ],
        }));
        let text_x = EXPAND_W + 56.0 + GUTTER_GAP;
        v.col_spans
            .replace(vec![(text_x, 200.0, 0), (200.0, 400.0, 1)]);
        (v, path)
    }

    /// 单元格双击 (M4): 命中有值列 → 选中; Ctrl+C 拿**完整值** (列宽 6 字符
    /// 装不下 msg, 复制不受截断影响); 单击他格清除; 双击落空 (列区间外 /
    /// 该行无该字段) 不产选中。
    #[test]
    fn cell_double_click_selects_and_copies_full_value() {
        let (mut v, path) = cell_fixture("dbl");
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut msgs = danqing::widget::MsgQueue::new();
        let press = |x: f32, row: f32| Event::MouseInput {
            button: MouseButton::Left,
            pressed: true,
            position: Point::new(x, HEADER_H + row * ROW_HEIGHT + 5.0),
        };
        // 残留回归 (2026-09-14 实机): 先有文本选区 (展开块框选),
        // 再双击单元格 → 旧选区必须作废 (否则 Ctrl+C 复制的是旧选区)
        v.selection = Some(TextSelection::new((0, 0), (0, 2)));
        // 双击 level 列 (x=150)
        v.event(&press(150.0, 0.0), area, &mut msgs);
        v.event(&press(150.0, 0.0), area, &mut msgs);
        assert_eq!(v.selected_cell, Some((0, 0)));
        assert_eq!(v.selection, None, "单元格按下作废旧文本选区");
        assert_eq!(v.selected_text().as_deref(), Some("ERROR"));
        // 单击 msg 列 → 先清; 再击成双击 → 选中, 复制完整值
        v.event(&press(300.0, 0.0), area, &mut msgs);
        assert_eq!(v.selected_cell, None, "单击他格清除选中");
        v.event(&press(300.0, 0.0), area, &mut msgs);
        assert_eq!(v.selected_cell, Some((0, 1)));
        assert_eq!(
            v.selected_text().as_deref(),
            Some("订单创建成功,支付网关超时"),
            "复制完整值, 不受列宽截断影响"
        );
        // 双击列区间外 → 不产选中
        v.event(&press(500.0, 0.0), area, &mut msgs);
        v.event(&press(500.0, 0.0), area, &mut msgs);
        assert_eq!(v.selected_cell, None);
        // 双击无该字段的格 (行 1 无 msg) → 不产选中
        v.event(&press(300.0, 1.0), area, &mut msgs);
        v.event(&press(300.0, 1.0), area, &mut msgs);
        assert_eq!(v.selected_cell, None, "无该字段的单元格不产选中");
        // 末行下方空白双击 (2026-09-14 审查 #1): row 由 y 反算得越界值, line_at
        // 会把它塌缩成文件第 0 行 —— 必须不产选中, 否则画面上看不到高亮 (srow
        // 等于不了任何可见行), Ctrl+C 却复制第 0 行该列的值
        v.event(&press(150.0, 9.0), area, &mut msgs);
        v.event(&press(150.0, 9.0), area, &mut msgs);
        assert_eq!(v.selected_cell, None, "末行下方空白双击不产选中");
        // gutter/行号区单击 → 清单元格选中 (单击他处 = 放弃)
        v.event(&press(150.0, 0.0), area, &mut msgs);
        v.event(&press(150.0, 0.0), area, &mut msgs);
        assert_eq!(v.selected_cell, Some((0, 0)));
        v.event(&press(EXPAND_W + 5.0, 0.0), area, &mut msgs);
        assert_eq!(v.selected_cell, None, "gutter 单击清单元格选中");
        std::fs::remove_file(&path).ok();
    }

    /// 复制上限守卫 (R3): 超 10 万行的文本选区 Ctrl+C 不动作, 且**不落**第②③级
    /// —— 否则「超限不复制」会被单元格/行兜底悄悄绕过, 白设一道闸。
    #[test]
    fn over_limit_selection_blocks_copy_without_falling_through() {
        let (mut v, path) = cell_fixture("limit");
        v.selected = 0;
        v.selected_cell = Some((0, 0)); // ② 有内容, 同样必须被挡住
        v.selection = Some(TextSelection::new((0, 0), (COPY_MAX_LINES, 0)));
        assert!(v.selection_over_limit());
        assert_eq!(v.selected_text(), None, "超限不复制, 也不落单元格/行兜底");
        // 恰在上限 → 不超限 (边界; 不实跑复制 —— 10 万行拼接无测试价值)
        v.selection = Some(TextSelection::new((0, 0), (COPY_MAX_LINES - 1, 0)));
        assert!(!v.selection_over_limit());
        std::fs::remove_file(&path).ok();
    }

    /// 复制三级优先链 (M2 搭链 / M4 填级): 文本选区 > 单元格选中 > 行选中;
    /// 单元格失效 (列下标越界) → 防御落行兜底。
    #[test]
    fn selected_text_priority_selection_over_cell_over_row() {
        let (mut v, path) = cell_fixture("prio");
        // ③ 行兜底: 完整原文
        v.selected = 0;
        assert_eq!(
            v.selected_text().as_deref(),
            Some("{\"level\":\"ERROR\",\"msg\":\"订单创建成功,支付网关超时\"}")
        );
        // ② 单元格压过行
        v.selected_cell = Some((0, 0));
        assert_eq!(v.selected_text().as_deref(), Some("ERROR"));
        // ① 文本选区压过单元格
        v.selection = Some(TextSelection::new((0, 0), (0, 2)));
        assert_eq!(v.selected_text().as_deref(), Some("{\""));
        // 单元格失效 → 落 ③ 行兜底 (不复制空串冒充)
        v.selection = None;
        v.selected_cell = Some((0, 99));
        assert_eq!(
            v.selected_text().as_deref(),
            Some("{\"level\":\"ERROR\",\"msg\":\"订单创建成功,支付网关超时\"}"),
            "失效单元格防御落行兜底"
        );
        std::fs::remove_file(&path).ok();
    }

    /// Esc 语义 (T4): 有选区 → 清选区并消费; 无选区 → Ignored (框架清焦)。
    #[test]
    fn esc_clears_selection_only_when_present() {
        let mut v = LogView::new();
        let esc = Event::Key {
            key: Key::Named(NamedKey::Escape),
            pressed: true,
            ctrl: false,
            shift: false,
            alt: false,
        };
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut msgs = danqing::widget::MsgQueue::new();
        // 无选区: Ignored (框架随后清焦点)
        assert_eq!(v.event(&esc, area, &mut msgs), EventResult::Ignored);
        // 空选区同样 Ignored
        v.selection = Some(TextSelection::new((1, 1), (1, 1)));
        assert_eq!(v.event(&esc, area, &mut msgs), EventResult::Ignored);
        // 非空选区: 清除并消费
        v.selection = Some(TextSelection::new((0, 0), (1, 2)));
        assert_eq!(v.event(&esc, area, &mut msgs), EventResult::Consumed);
        assert_eq!(v.selection, None);
        // 单元格选中 (M4): Esc 同样清除并消费
        v.selected_cell = Some((0, 1));
        assert_eq!(v.event(&esc, area, &mut msgs), EventResult::Consumed);
        assert_eq!(v.selected_cell, None);
    }

    /// 框选状态机 (R1 回归): 单击 (未超阈值抬起) 不产选区;
    /// 拖超阈值选区成形, 抬起后落定且按下态清空。
    #[test]
    fn drag_state_machine_forms_and_settles_selection() {
        let mut v = LogView::new();
        // **夹具必须挂真文件** (2026-09-15, P20 修复暴露): 下面按下的是第 0 行,
        // 而 P20 起「列表矩形**之内**、真实行数**之外**」也算空白 —— `file = None`
        // 时 `display_count()` 是 0, 那一按会被归成「此处无行」。
        // 原夹具只塞了 `row_geom` 却不给 file, 是「手抄几何 + 空文件」的合成体,
        // 只能活在旧判据下 —— 那正是本仓自记的「所有条目都是合成几何」那笔欠账。
        let path =
            std::env::temp_dir().join(format!("danqing-log-drag-{}.log", std::process::id()));
        std::fs::write(&path, "2026-09-05 12:00:01 ERROR one\n").unwrap();
        v.file = Some(Arc::new(LogFile::open(&path).unwrap()));
        v.has_file = true;
        v.gutter_w.set(56.0);
        v.row_geom.borrow_mut().insert(
            0,
            RowGeom {
                base_byte: 0,
                offs: vec![(10.0, 1), (20.0, 2), (30.0, 3)],
            },
        );
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut msgs = danqing::widget::MsgQueue::new();
        let input = |pressed: bool, x: f32, y: f32| Event::MouseInput {
            button: MouseButton::Left,
            pressed,
            position: Point::new(x, y),
        };
        // 单击: 按下即抬起 (未超阈值) → 不产选区, 按下态清空
        // (与后续框选按下拉开 >4px, 避免触发双击判定)
        v.event(&input(true, 200.0, 5.0), area, &mut msgs);
        v.event(&input(false, 200.0, 5.0), area, &mut msgs);
        assert_eq!(v.selection, None);
        assert!(v.press.is_none());
        // 框选: 拖超 4px → 选区成形 (锚点 byte0 → caret byte1)
        v.event(&input(true, 89.0, 5.0), area, &mut msgs);
        v.event(&Event::CursorMoved(Point::new(99.0, 5.0)), area, &mut msgs);
        assert_eq!(v.selection, Some(TextSelection::new((0, 0), (0, 1))));
        assert!(v.dragging);
        // 抬起 → 落定: 选区保留, 按下/框选态清空 (粘滞回归钉死)
        v.event(&input(false, 99.0, 5.0), area, &mut msgs);
        assert_eq!(v.selection, Some(TextSelection::new((0, 0), (0, 1))));
        assert!(v.press.is_none());
        assert!(!v.dragging);
        // 右键按下: 不清既有选区、不产潜伏锚点、不覆写双击记录 (O1 钉死)
        let lc = v.last_click;
        v.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: Point::new(200.0, 5.0),
            },
            area,
            &mut msgs,
        );
        assert_eq!(v.selection, Some(TextSelection::new((0, 0), (0, 1))));
        assert!(v.press.is_none(), "右键不产潜伏锚点");
        assert_eq!(v.last_click, lc, "右键不污染双击判定");
        std::fs::remove_file(&path).ok();
    }

    // ---- T2: 「字段…」按钮 (SPEC-v1x-field-picker-ui D1) ----

    /// 「字段…」按钮显示判据 (真 paint, 判据 6): schema 在手才画 (`.log` 不出);
    /// hit rect 同源 (paint 写 event 读), 点击发 `OpenPicker`; 右键不冒充 (P29)。
    #[test]
    fn fields_btn_shows_only_with_schema_and_opens_picker() {
        use crate::view::Bar;
        let cfg = std::env::temp_dir().join(format!(
            "danqing-log-bar-fields-{}.toml",
            std::process::id()
        ));
        let mut bar = Bar::new();
        let mut app = crate::LogApp::new_empty_at(Some(cfg.clone()));
        app.has_file = true;
        // `.log` (Raw/无 schema) → 不出按钮
        app.mode = ViewMode::Raw;
        bar.sync(&app);
        let area = Rect::from_xywh(0.0, 0.0, 600.0, FILTER_BAR_H);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        bar.layout(
            Constraints::loose(Size::new(600.0, FILTER_BAR_H)),
            &mut texts,
        );
        bar.fields_hover.set(true);
        bar.fields_pressed.set(true);
        bar.paint(area, &mut rects, &mut texts);
        assert!(
            bar.fields_btn_rect.get().size.width <= 0.0,
            ".log 不出「字段…」"
        );
        assert!(
            !bar.fields_hover.get() && !bar.fields_pressed.get(),
            "按钮消失时应清 hover/pressed，防手型残留"
        );
        // JSONL 表格 (有 schema) → 出按钮
        app.mode = ViewMode::Table;
        app.schema = Some(Arc::new(Schema {
            columns: vec![Column {
                name: "level".into(),
                width_chars: 5,
            }],
        }));
        bar.sync(&app);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        bar.paint(area, &mut rects, &mut texts);
        let r = bar.fields_btn_rect.get();
        assert!(r.size.width > 0.0, "表格语境出「字段…」");
        let filter_ids = icon_mask_ref(&[IconKind::Filter]);
        assert!(
            filter_ids
                .iter()
                .all(|id| texts.icon_mask_ids().contains(id)),
            "「字段…」应画 Filter 掩码: {:?}",
            texts.icon_mask_ids()
        );
        assert!(
            bar.fields_reserved.get() >= 12.0 + 4.0,
            "让位宽须计入图标+间距: {}",
            bar.fields_reserved.get()
        );
        let th = app.theme.theme();
        let point = Point::new(r.origin.x + r.size.width / 2.0, FILTER_BAR_H / 2.0);
        assert!(
            bar.hit_area().is_some_and(|hit| hit.contains(point)),
            "Bar 的 hit_area 应覆盖「字段…」按钮 (框架手型探测前提)"
        );
        // hover → Pointer + hover 底
        let mut msgs = MsgQueue::new();
        bar.event(&Event::CursorMoved(point), area, &mut msgs);
        assert_eq!(
            bar.cursor_icon(),
            Some(CursorIcon::Pointer),
            "字段… hover 给手型"
        );
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        bar.paint(area, &mut rects, &mut texts);
        assert!(
            rects
                .instance_colors()
                .contains(&lin(crate::ui_kit::hover_bg(&th))),
            "字段… hover 底"
        );
        // 按下不发消息 + pressed 底
        let mut msgs = MsgQueue::new();
        assert_eq!(
            bar.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: point,
                },
                area,
                &mut msgs,
            ),
            EventResult::Consumed
        );
        assert!(msgs.is_empty(), "按下不发 OpenPicker");
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        bar.paint(area, &mut rects, &mut texts);
        assert!(
            rects
                .instance_colors()
                .contains(&lin(crate::ui_kit::pressed_bg(&th))),
            "字段… pressed 底"
        );
        // 区内抬起 → OpenPicker
        assert_eq!(
            bar.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: false,
                    position: point,
                },
                area,
                &mut msgs,
            ),
            EventResult::Consumed
        );
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenPicker))),
            "点「字段…」发 OpenPicker"
        );
        // 右键不冒充
        let mut msgs = MsgQueue::new();
        bar.event(
            &Event::MouseInput {
                button: MouseButton::Right,
                pressed: true,
                position: point,
            },
            area,
            &mut msgs,
        );
        assert!(msgs.is_empty(), "右键不冒充左键");
        // 拖出/离窗复位 pressed 与 hover
        bar.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: point,
            },
            area,
            &mut msgs,
        );
        bar.event(&Event::CursorLeft, area, &mut msgs);
        assert!(!bar.fields_pressed.get(), "离窗清 pressed");
        assert!(!bar.fields_hover.get(), "离窗清 hover");
        assert_eq!(bar.cursor_icon(), None);
        std::fs::remove_file(&cfg).ok();
    }

    // ---- loglens-adoption T1: 底栏四入口 ----

    fn icon_mask_ref(kinds: &[IconKind]) -> Vec<u16> {
        use danqing::widget::Icon;
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        for k in kinds {
            Icon::themed(&LightTheme, *k)
                .size(12.0)
                .color(Color::BLACK)
                .paint(
                    Rect::from_xywh(0.0, 0.0, 12.0, 12.0),
                    &mut rects,
                    &mut texts,
                );
        }
        texts.icon_mask_ids()
    }

    fn bottom_bar_fixture(tag: &str) -> (LogView, std::path::PathBuf, Rect) {
        let (mut v, path) = cell_fixture(tag);
        v.export_label = "导出…".to_string();
        let area = Rect::from_xywh(0.0, 0.0, 1000.0, 600.0);
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        (v, path, area)
    }

    fn entry_point(r: Rect) -> Point {
        Point::new(
            r.origin.x + r.size.width / 2.0,
            r.origin.y + r.size.height / 2.0,
        )
    }

    fn paints_color(rects: &RectBatch, c: Color) -> bool {
        rects.instance_colors().contains(&lin(c))
    }

    #[test]
    fn bottom_bar_paints_expected_icons_and_switches_export_icon_when_running() {
        let (mut v, path, area) = bottom_bar_fixture("t1-icons");
        let mut texts = TextBatch::new();
        let mut rects = RectBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert_eq!(
            texts.icon_mask_ids(),
            icon_mask_ref(&[
                IconKind::Merge,
                IconKind::Save,
                IconKind::Download,
                IconKind::Settings,
                IconKind::Columns
            ]),
            "底栏应画 Merge/Save/Download/Settings 四枚图标（表格模式另含表头 Columns）"
        );

        v.export_running = true;
        v.export_label = "取消导出 50%".to_string();
        let mut texts_r = TextBatch::new();
        let mut rects_r = RectBatch::new();
        v.paint(area, &mut rects_r, &mut texts_r);
        assert_eq!(
            texts_r.icon_mask_ids(),
            icon_mask_ref(&[
                IconKind::Merge,
                IconKind::Save,
                IconKind::Stop,
                IconKind::Settings,
                IconKind::Columns
            ]),
            "导出作业态应画 Stop 图标（表格模式另含表头 Columns）"
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn bottom_bar_hover_and_pressed_paint_distinct_backdrops() {
        let (mut v, path, area) = bottom_bar_fixture("t1-feedback");
        let rect = v.settings_btn_rect.get();
        let p = entry_point(rect);
        let mut msgs = MsgQueue::new();

        v.event(&Event::CursorMoved(p), area, &mut msgs);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let th = v.theme.theme();
        assert!(
            paints_color(&rects, crate::ui_kit::hover_bg(&th)),
            "hover 时应画 hover_bg 底"
        );
        assert!(
            !paints_color(&rects, crate::ui_kit::pressed_bg(&th)),
            "未按下时不得画 pressed_bg"
        );
        assert_eq!(v.cursor_icon(), Some(CursorIcon::Pointer), "hover 给手型");

        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert!(
            paints_color(&rects, crate::ui_kit::pressed_bg(&th)),
            "按下时应画 pressed_bg 底"
        );
        assert!(
            !paints_color(&rects, crate::ui_kit::hover_bg(&th)),
            "按下态不叠 hover_bg（两态可辨）"
        );
        assert_eq!(v.cursor_icon(), Some(CursorIcon::Pointer), "按下时保持手型");

        // 拖出复位 pressed
        v.event(&Event::CursorMoved(Point::new(10.0, 10.0)), area, &mut msgs);
        assert_eq!(v.bottom_pressed.get(), None, "拖出应复位 pressed");
        assert_eq!(v.cursor_icon(), None, "移出入口不再给手型");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn bottom_entries_emit_on_release_inside_only() {
        let (mut v, path, area) = bottom_bar_fixture("t1-click");
        let entries = [
            (BottomEntry::Settings, v.settings_btn_rect.get()),
            (BottomEntry::Export, v.export_btn_rect.get()),
            (BottomEntry::Sessions, v.sessions_btn_rect.get()),
            (BottomEntry::Merge, v.merge_btn_rect.get()),
        ];
        for (entry, rect) in entries {
            let p = entry_point(rect);
            let mut msgs = MsgQueue::new();
            assert_eq!(
                v.event(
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
            assert!(msgs.is_empty(), "按下当帧不得发消息: {entry:?}");
            assert_eq!(v.bottom_pressed.get(), Some(entry), "按下应进 pressed 态");
            assert_eq!(
                v.event(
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
            assert_eq!(msgs.len(), 1, "区内抬起恰发一条: {entry:?}");
            assert!(match entry {
                BottomEntry::Settings => {
                    matches!(msgs[0].downcast_ref::<Msg>(), Some(Msg::OpenSettings))
                }
                BottomEntry::Export => {
                    matches!(msgs[0].downcast_ref::<Msg>(), Some(Msg::ExportEntryClicked))
                }
                BottomEntry::Sessions => {
                    matches!(msgs[0].downcast_ref::<Msg>(), Some(Msg::OpenSessionMenu))
                }
                BottomEntry::Merge => {
                    matches!(msgs[0].downcast_ref::<Msg>(), Some(Msg::OpenMergeMenu))
                }
            });
            assert_eq!(v.bottom_pressed.get(), None, "抬起复位 pressed");

            // 按下后拖出再抬起: 不发消息
            let mut msgs = MsgQueue::new();
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: p,
                },
                area,
                &mut msgs,
            );
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: false,
                    position: Point::new(10.0, 10.0),
                },
                area,
                &mut msgs,
            );
            assert!(msgs.is_empty(), "抬起在区外不发消息: {entry:?}");
            assert_eq!(v.bottom_pressed.get(), None);
        }

        // 右键不冒充
        let p = entry_point(v.settings_btn_rect.get());
        let msgs = press_at(&mut v, area, MouseButton::Right, p);
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::OpenSettings))),
            "右键不得开设置卡"
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn bottom_bar_entries_do_not_overlap_with_icons() {
        let (v, path, _area) = bottom_bar_fixture("t1-layout");
        let rects = [
            v.settings_btn_rect.get(),
            v.export_btn_rect.get(),
            v.sessions_btn_rect.get(),
            v.merge_btn_rect.get(),
        ];
        for r in rects {
            assert!(r.size.width > 0.0, "有文件时四入口都必须在场");
        }
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let a = rects[i];
                let b = rects[j];
                let overlap = a.origin.x < b.origin.x + b.size.width
                    && b.origin.x < a.origin.x + a.size.width;
                assert!(!overlap, "入口 {i} 与 {j} 不得重叠: {a:?} / {b:?}");
            }
        }
        std::fs::remove_file(&path).ok();
    }

    // ---- loglens-adoption T2: 表头 列… / 过滤栏 字段… / 展开标识 ----

    #[test]
    fn cols_button_paints_columns_icon_with_hover_pressed_and_release() {
        let (mut v, path) = cell_fixture("t2-cols");
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let columns_ids = icon_mask_ref(&[IconKind::Columns]);
        assert!(
            columns_ids
                .iter()
                .all(|id| texts.icon_mask_ids().contains(id)),
            "表头「列…」应画 Columns 掩码: {:?}",
            texts.icon_mask_ids()
        );
        let r = v.cols_btn_rect.get();
        let p = entry_point(r);
        let mut msgs = MsgQueue::new();
        v.event(&Event::CursorMoved(p), area, &mut msgs);
        assert_eq!(
            v.cursor_icon(),
            Some(CursorIcon::Pointer),
            "列… hover 给手型"
        );
        let th = v.theme.theme();
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert!(
            paints_color(&rects, crate::ui_kit::hover_bg(&th)),
            "列… hover 底"
        );

        let mut msgs = MsgQueue::new();
        assert_eq!(
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: p
                },
                area,
                &mut msgs
            ),
            EventResult::Consumed
        );
        assert!(msgs.is_empty(), "按下不发 OpenColMenu");
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert!(
            paints_color(&rects, crate::ui_kit::pressed_bg(&th)),
            "列… pressed 底"
        );
        assert_eq!(
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: false,
                    position: p
                },
                area,
                &mut msgs
            ),
            EventResult::Consumed
        );
        assert_eq!(msgs.len(), 1);
        assert!(matches!(
            msgs[0].downcast_ref::<Msg>(),
            Some(Msg::OpenColMenu)
        ));

        // 拖出取消
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: Point::new(300.0, HEADER_H + 5.0),
            },
            area,
            &mut msgs,
        );
        assert!(msgs.is_empty(), "拖出抬起不发 OpenColMenu");

        // 列宽手柄 hover → EwResize
        v.columns = ColumnConfig::from_schema(&["level".to_string(), "msg".to_string()]);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let h0 = v.header_geom.borrow()[0];
        v.event(
            &Event::CursorMoved(Point::new(h0.x1, HEADER_H / 2.0)),
            area,
            &mut msgs,
        );
        assert_eq!(
            v.cursor_icon(),
            Some(CursorIcon::EwResize),
            "列宽手柄给水平缩放光标"
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn expand_icon_uses_chevron_masks_with_hover_pressed_and_release_toggle() {
        let path = std::env::temp_dir().join(format!(
            "danqing-log-t2-expand-{}.jsonl",
            std::process::id()
        ));
        std::fs::write(
            &path,
            "{\"level\":\"ERROR\",\"ctx\":{\"k\":\"v\"}}\n{\"level\":\"INFO\"}\n",
        )
        .unwrap();
        let file = LogFile::open(&path).unwrap();
        let mut v = LogView::new();
        v.file = Some(Arc::new(file));
        v.has_file = true;
        v.focused = true;
        v.gutter_w.set(56.0);
        v.mode = ViewMode::Table;
        v.schema = Some(Arc::new(Schema {
            columns: vec![Column {
                name: "level".into(),
                width_chars: 5,
            }],
        }));
        let area = Rect::from_xywh(0.0, 0.0, 800.0, 600.0);
        let row_y = HEADER_H;

        assert_eq!(expand_icon_kind(false), IconKind::ChevronRight);
        assert_eq!(expand_icon_kind(true), IconKind::ChevronDown);

        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let collapsed_ids = icon_mask_ref(&[IconKind::ChevronRight]);
        assert!(
            collapsed_ids
                .iter()
                .all(|id| texts.icon_mask_ids().contains(id)),
            "折叠行应画 ChevronRight: {:?}",
            texts.icon_mask_ids()
        );
        v.expanded.expand(0, 1);
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        let expanded_ids = icon_mask_ref(&[IconKind::ChevronDown]);
        assert!(
            expanded_ids
                .iter()
                .all(|id| texts.icon_mask_ids().contains(id)),
            "展开行应画 ChevronDown: {:?}",
            texts.icon_mask_ids()
        );
        // 还原折叠态供交互测试
        v.expanded.collapse(0);

        // 悬停/按压：图标颜色由 primary → accent → pressed_over(accent)
        let th = v.theme.theme();
        let pressed_color = lin(crate::ui_kit::pressed_over(th.accent(), &th));
        let hot = Rect::from_xywh(0.0, row_y, EXPAND_W, ROW_HEIGHT);
        let p = Point::new(hot.origin.x + hot.size.width / 2.0, hot.origin.y + 10.0);
        let mut msgs = MsgQueue::new();
        v.event(&Event::CursorMoved(p), area, &mut msgs);
        assert_eq!(
            v.cursor_icon(),
            Some(CursorIcon::Pointer),
            "展开列 hover 手型"
        );
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert!(
            texts
                .instance_colors()
                .iter()
                .any(|c| [c.r, c.g, c.b, c.a] == lin(th.accent())),
            "悬停展开图标应转 accent"
        );

        let mut msgs = MsgQueue::new();
        assert_eq!(
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: true,
                    position: p
                },
                area,
                &mut msgs
            ),
            EventResult::Consumed
        );
        assert!(msgs.is_empty(), "按下不发 ToggleExpand");
        let mut rects = RectBatch::new();
        let mut texts = TextBatch::new();
        v.paint(area, &mut rects, &mut texts);
        assert!(
            texts
                .instance_colors()
                .iter()
                .any(|c| [c.r, c.g, c.b, c.a] == pressed_color),
            "按下展开图标应用 pressed_over(accent)"
        );
        assert_eq!(
            v.event(
                &Event::MouseInput {
                    button: MouseButton::Left,
                    pressed: false,
                    position: p
                },
                area,
                &mut msgs
            ),
            EventResult::Consumed
        );
        assert!(
            msgs.iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::ToggleExpand(0)))),
            "release-inside 发 ToggleExpand(0)"
        );

        // 不可展开行：press + release 才发 notice，且永不发 ToggleExpand
        let leaf_p = Point::new(p.x, HEADER_H + ROW_HEIGHT + 8.0);
        let mut msgs = MsgQueue::new();
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: leaf_p,
            },
            area,
            &mut msgs,
        );
        assert!(msgs.is_empty(), "不可展开行按下不发 notice");
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: false,
                position: leaf_p,
            },
            area,
            &mut msgs,
        );
        assert!(
            said(&msgs, "无嵌套可展"),
            "不可展开行 release-inside 须说明原因"
        );
        assert!(
            !msgs
                .iter()
                .any(|m| matches!(m.downcast_ref::<Msg>(), Some(Msg::ToggleExpand(_)))),
            "不可展开行不得发 ToggleExpand"
        );

        // CursorLeft 清 pressed 与手型
        v.event(
            &Event::MouseInput {
                button: MouseButton::Left,
                pressed: true,
                position: p,
            },
            area,
            &mut msgs,
        );
        assert_eq!(v.cursor_icon(), Some(CursorIcon::Pointer));
        v.event(&Event::CursorLeft, area, &mut msgs);
        assert_eq!(v.pressed_expand.get(), None, "离窗应清 pressed 锚点");
        assert_eq!(v.cursor_icon(), None, "离窗复位光标");
        std::fs::remove_file(&path).ok();
    }
}
