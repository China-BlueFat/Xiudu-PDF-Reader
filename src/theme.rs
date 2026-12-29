//! Windows 11 风格的浅色主题：配色、排版、矢量图标与图标按钮。
//!
//! 图标全部用 [`egui::Painter`] 画矢量线条，不依赖任何字体里的符号，
//! 因此在缺少 emoji 字体的机器上也不会出现方块。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Margin, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2, pos2, vec2,
};

// ---------- 配色（取自 Windows 11 浅色主题） ----------

/// 面板/工具栏底色
pub const SURFACE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 阅读画布底色
pub const CANVAS_BG: Color32 = Color32::from_rgb(0xEC, 0xEC, 0xEC);
/// 主文字
pub const TEXT: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1A);
/// 次要文字
pub const TEXT_WEAK: Color32 = Color32::from_rgb(0x60, 0x60, 0x60);
/// 禁用文字
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0xAC, 0xAC, 0xAC);

/// 分隔线 / 控件描边
pub const DIVIDER: Color32 = Color32::from_rgb(0xE2, 0xE2, 0xE2);

/// 系统强调色
pub const ACCENT: Color32 = Color32::from_rgb(0x00, 0x67, 0xC0);
/// 强调色的浅底（选中态）
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0xE6, 0xF1, 0xFB);
/// 输入框底色
pub const FIELD_BG: Color32 = Color32::from_rgb(0xF7, 0xF7, 0xF7);

/// 悬停底色（半透明黑，叠在任何底色上都自然）
pub const HOVER: Color32 = Color32::from_black_alpha(0x0E);
/// 按下底色
pub const PRESSED: Color32 = Color32::from_black_alpha(0x1C);

// ---------- 主题应用 ----------

/// 应用浅色主题。程序只提供浅色模式，不再跟随系统深浅色。
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Light);
    let theme_id = egui::Theme::Light;
    let mut style = (*ctx.style_of(theme_id)).clone();

    style.text_styles.insert(TextStyle::Heading, FontId::proportional(22.0));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(13.0));

    style.spacing.item_spacing = vec2(6.0, 6.0);
    style.spacing.button_padding = vec2(10.0, 5.0);
    style.spacing.interact_size = vec2(30.0, 30.0);
    style.spacing.menu_margin = Margin::same(6);

    let v = &mut style.visuals;
    v.override_text_color = Some(TEXT);
    v.panel_fill = SURFACE;
    v.window_fill = SURFACE;
    v.faint_bg_color = Color32::from_rgb(0xFA, 0xFA, 0xFA);
    v.extreme_bg_color = FIELD_BG;
    v.selection.bg_fill = ACCENT_SOFT;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(28),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(24),
    };

    // 静态元素（窗口、分隔区）
    v.widgets.noninteractive.bg_fill = SURFACE;
    v.widgets.noninteractive.weak_bg_fill = SURFACE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, DIVIDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);
    v.widgets.noninteractive.expansion = 0.0;

    // 可交互元素：平时无底色、无描边，靠悬停淡灰提示
    v.widgets.inactive.bg_fill = FIELD_BG;
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(6);
    v.widgets.inactive.expansion = 0.0;

    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = PRESSED;
    v.widgets.active.weak_bg_fill = PRESSED;
    v.widgets.active.bg_stroke = Stroke::NONE;
    v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.active.corner_radius = CornerRadius::same(6);
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = HOVER;
    v.widgets.open.weak_bg_fill = HOVER;
    v.widgets.open.bg_stroke = Stroke::NONE;
    v.widgets.open.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.open.corner_radius = CornerRadius::same(6);
    v.widgets.open.expansion = 0.0;

    ctx.set_style_of(theme_id, style);
}

// ---------- 矢量图标 ----------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icon {
    Folder,
    Document,
    /// PDF 文件夹（侧栏文件列表）
    Files,
    ChevronLeft,
    ChevronRight,
    Minus,
    Plus,
    FitWidth,
    FitPage,
    ActualSize,
    List,
    Search,
    Contrast,
    Export,
    Print,
    Close,
}

/// 在 `rect` 内居中绘制图标。
///
/// 优先用 `assets/icons` 里的 Windows 11 图标素材（见 [`crate::icons`]），
/// 素材里没有对应图形时（±、箭头、1:1、关闭 X）回落到下面的矢量绘制。
pub fn draw_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    if crate::icons::paint(painter, rect, icon, color) {
        return;
    }

    let stroke = Stroke::new(1.6, color);
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.5 - 1.0).max(4.0);
    let l = c.x - r;
    let right = c.x + r;
    let top = c.y - r;
    let bottom = c.y + r;

    let line = |a: Pos2, b: Pos2| {
        painter.line_segment([a, b], stroke);
    };
    let poly = |points: Vec<Pos2>, closed: bool| {
        if closed {
            painter.add(Shape::closed_line(points, stroke));
        } else {
            painter.add(Shape::line(points, stroke));
        }
    };

    match icon {
        Icon::Folder => {
            poly(
                vec![
                    pos2(l, bottom),
                    pos2(l, top + r * 0.35),
                    pos2(c.x - r * 0.2, top + r * 0.35),
                    pos2(c.x + r * 0.1, top),
                    pos2(right, top),
                    pos2(right, bottom),
                ],
                true,
            );
        }
        Icon::Document => {
            let page = Rect::from_min_max(pos2(l + r * 0.15, top), pos2(right - r * 0.15, bottom));
            painter.rect_stroke(page, CornerRadius::same(2), stroke, StrokeKind::Inside);
            for i in 0..3 {
                let y = top + r * (0.55 + i as f32 * 0.5);
                line(pos2(page.left() + r * 0.35, y), pos2(page.right() - r * 0.35, y));
            }
        }
        Icon::Files => {
            // 兜底：窗口边框 + 三行文件名
            let frame = Rect::from_min_max(pos2(l, top), pos2(right, bottom));
            painter.rect_stroke(frame, CornerRadius::same(2), stroke, StrokeKind::Inside);
            for i in 0..3 {
                let y = c.y + (i as f32 - 1.0) * r * 0.5;
                line(pos2(l + r * 0.35, y), pos2(right - r * 0.3, y));
            }
        }
        Icon::ChevronLeft => {
            poly(
                vec![
                    pos2(c.x + r * 0.3, c.y - r * 0.5),
                    pos2(c.x - r * 0.35, c.y),
                    pos2(c.x + r * 0.3, c.y + r * 0.5),
                ],
                false,
            );
        }
        Icon::ChevronRight => {
            poly(
                vec![
                    pos2(c.x - r * 0.3, c.y - r * 0.5),
                    pos2(c.x + r * 0.35, c.y),
                    pos2(c.x - r * 0.3, c.y + r * 0.5),
                ],
                false,
            );
        }
        Icon::Minus => {
            line(pos2(c.x - r * 0.6, c.y), pos2(c.x + r * 0.6, c.y));
        }
        Icon::Plus => {
            line(pos2(c.x - r * 0.6, c.y), pos2(c.x + r * 0.6, c.y));
            line(pos2(c.x, c.y - r * 0.6), pos2(c.x, c.y + r * 0.6));
        }
        Icon::FitWidth => {
            // 两侧页边 + 横向双向箭头
            line(pos2(l, c.y - r * 0.55), pos2(l, c.y + r * 0.55));
            line(pos2(right, c.y - r * 0.55), pos2(right, c.y + r * 0.55));
            line(pos2(l + r * 0.1, c.y), pos2(right - r * 0.1, c.y));
            line(pos2(l + r * 0.1, c.y), pos2(l + r * 0.55, c.y - r * 0.35));
            line(pos2(l + r * 0.1, c.y), pos2(l + r * 0.55, c.y + r * 0.35));
            line(pos2(right - r * 0.1, c.y), pos2(right - r * 0.55, c.y - r * 0.35));
            line(pos2(right - r * 0.1, c.y), pos2(right - r * 0.55, c.y + r * 0.35));
        }
        Icon::FitPage => {
            // 外框 + 框内的竖版页面：整页装进视口
            let outer = Rect::from_min_max(pos2(l, top), pos2(right, bottom));
            painter.rect_stroke(
                outer,
                CornerRadius::same(3),
                Stroke::new(1.2, color),
                StrokeKind::Inside,
            );
            let page = Rect::from_center_size(
                outer.center(),
                vec2(outer.width() * 0.5, outer.height() * 0.66),
            );
            painter.rect_filled(page, CornerRadius::same(1), color);
        }
        Icon::ActualSize => {
            // 页面轮廓 + 数字「1:1」，比斜箭头更直观
            let rect =
                Rect::from_min_max(pos2(l + r * 0.05, top), pos2(right - r * 0.05, bottom));
            painter.rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(1.3, color),
                StrokeKind::Inside,
            );
            painter.text(
                c,
                Align2::CENTER_CENTER,
                "1:1",
                FontId::new(r * 1.1, FontFamily::Proportional),
                color,
            );
        }
        Icon::List => {
            for i in 0..3 {
                let y = c.y + (i as f32 - 1.0) * r * 0.62;
                painter.circle_filled(pos2(l + r * 0.15, y), 1.35, color);
                line(pos2(l + r * 0.55, y), pos2(right, y));
            }
        }
        Icon::Search => {
            let center = pos2(c.x - r * 0.15, c.y - r * 0.15);
            let radius = r * 0.5;
            painter.circle_stroke(center, radius, stroke);
            let start = center + vec2(radius * 0.72, radius * 0.72);
            line(start, pos2(right + r * 0.1, bottom + r * 0.1));
        }
        Icon::Contrast => {
            // 一张纸，左半实心右半空心：页面反色
            let page = Rect::from_min_max(
                pos2(c.x - r * 0.62, c.y - r * 0.85),
                pos2(c.x + r * 0.62, c.y + r * 0.85),
            );
            let half = Rect::from_min_max(
                page.left_top(),
                pos2(c.x, page.bottom()),
            );
            painter.rect_filled(half, CornerRadius::ZERO, color);
            painter.rect_stroke(
                page,
                CornerRadius::same(2),
                Stroke::new(1.3, color),
                StrokeKind::Inside,
            );
        }
        Icon::Export => {
            line(pos2(c.x, top), pos2(c.x, c.y + r * 0.35));
            line(pos2(c.x, c.y + r * 0.35), pos2(c.x - r * 0.35, c.y));
            line(pos2(c.x, c.y + r * 0.35), pos2(c.x + r * 0.35, c.y));
            poly(
                vec![
                    pos2(l, c.y + r * 0.15),
                    pos2(l, bottom),
                    pos2(right, bottom),
                    pos2(right, c.y + r * 0.15),
                ],
                false,
            );
        }
        Icon::Print => {
            // 机身 + 上方进纸 + 下方出纸，都是开口折线，小尺寸下不会糊成一团
            let body = Rect::from_min_max(pos2(l, top + r * 0.30), pos2(right, bottom - r * 0.30));
            painter.rect_stroke(
                body,
                CornerRadius::same(2),
                Stroke::new(1.6, color),
                StrokeKind::Inside,
            );
            let thin = Stroke::new(1.3, color);
            painter.add(Shape::line(
                vec![
                    pos2(c.x - r * 0.28, top + r * 0.30),
                    pos2(c.x - r * 0.28, top + r * 0.02),
                    pos2(c.x + r * 0.28, top + r * 0.02),
                    pos2(c.x + r * 0.28, top + r * 0.30),
                ],
                thin,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(c.x - r * 0.34, bottom - r * 0.30),
                    pos2(c.x - r * 0.34, bottom - r * 0.02),
                    pos2(c.x + r * 0.34, bottom - r * 0.02),
                    pos2(c.x + r * 0.34, bottom - r * 0.30),
                ],
                thin,
            ));
        }
        Icon::Close => {
            let d = r * 0.45;
            line(pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d));
            line(pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d));
        }
    }
}

// ---------- 图标按钮 ----------

/// 30×30 的图标按钮；`on` 为真时显示强调色底和强调色图标（用于开关类按钮）
pub fn icon_toggle(ui: &mut Ui, icon: Icon, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let enabled = ui.is_enabled();
    let hovered = response.hovered() && enabled;
    let pressed = response.is_pointer_button_down_on() && enabled;

    let background = if !enabled {
        Color32::TRANSPARENT
    } else if pressed {
        PRESSED
    } else if on {
        ACCENT_SOFT
    } else if hovered {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    if background != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(6), background);
    }

    let color = if !enabled {
        TEXT_DISABLED
    } else if on {
        ACCENT
    } else {
        TEXT
    };
    draw_icon(ui.painter(), rect.shrink(7.0), icon, color);

    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// 普通图标按钮
pub fn icon_button(ui: &mut Ui, icon: Icon) -> Response {
    icon_toggle(ui, icon, false)
}

/// 竖向细分隔线
pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 18.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, DIVIDER);
    ui.add_space(2.0);
}

/// 圆角输入框容器（Win11 风格的浅灰底 + 细边）
pub fn field<R>(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(FIELD_BG)
        .stroke(Stroke::new(1.0, DIVIDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.set_width(width);
            add(ui)
        })
        .inner
}

/// 主按钮：强调色实心，用于欢迎页
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    let button = egui::Button::new(
        egui::RichText::new(text)
            .color(Color32::WHITE)
            .size(14.0)
            .strong(),
    )
    .fill(ACCENT)
    .corner_radius(CornerRadius::same(6))
    .min_size(vec2(140.0, 34.0));
    ui.add(button).on_hover_cursor(CursorIcon::PointingHand)
}

/// 页面卡片阴影（画在页面白底外侧，营造纸张浮起的感觉）
pub fn paint_page_shadow(painter: &egui::Painter, page_rect: Rect) {
    painter.rect_filled(
        page_rect.translate(vec2(0.0, 3.0)).expand(2.0),
        CornerRadius::same(3),
        Color32::from_black_alpha(18),
    );
    painter.rect_filled(
        page_rect.translate(vec2(0.0, 1.0)).expand(1.0),
        CornerRadius::same(2),
        Color32::from_black_alpha(14),
    );
}
