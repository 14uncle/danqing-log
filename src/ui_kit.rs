//! @author 十四叔
//! @date 2026/12/15
//!
//! 产品侧图标绘制与交互反馈小工具单点：颜色一律从 `Theme` token 派生（与剪贴板
//! 同口径，不写死新色），图标一律走框架 `Icon` 掩码。

use danqing::widget::{Icon, IconKind, Widget};
use danqing::{Color, Rect, RectBatch, TextBatch, Theme};

/// 悬停底：主文字色 10% 透明（亮底上清晰可辨，不抢焦）。
pub(crate) fn hover_bg(th: &impl Theme) -> Color {
    let t = th.text_primary();
    Color::rgba(t.r, t.g, t.b, 0.10)
}

/// 按压底：主文字色 18% 透明（比 hover 再深一档）。
pub(crate) fn pressed_bg(th: &impl Theme) -> Color {
    let t = th.text_primary();
    Color::rgba(t.r, t.g, t.b, 0.18)
}

/// 在已有 hover 底上再压一档：向主文字色插值 18%（浅色更深、暗色更亮，两主题均可辨）。
pub(crate) fn pressed_over(hover_fill: Color, th: &impl Theme) -> Color {
    hover_fill.lerp(th.text_primary(), 0.18)
}

/// 在 `rect` 内绘制一枚 `IconKind` 掩码（边长取 `rect` 较短边）。
pub(crate) fn paint_icon(
    rects: &mut RectBatch,
    texts: &mut TextBatch,
    kind: IconKind,
    rect: Rect,
    color: Color,
) {
    let icon = Icon::new(kind)
        .size(rect.size.width.min(rect.size.height))
        .color(color);
    icon.paint(rect, rects, texts);
}

/// 非空矩形才返回 `Some`（`hit_area` 用：隐藏/未布局时返回 `None`）。
pub(crate) fn hit_rect(rect: Rect) -> Option<Rect> {
    (rect.size.width > 0.0 && rect.size.height > 0.0).then_some(rect)
}
