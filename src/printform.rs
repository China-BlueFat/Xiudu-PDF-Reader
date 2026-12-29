//! 打印页面里的表单本体：打印机、份数、页面范围、方向、缩放、彩色/黑白。
//!
//! 阅读器里（`Ctrl+P` / 工具栏）和资源管理器右键「打印」唤起的是**同一个**独立打印窗口
//! （[`crate::printwin`]），表单与校验只有这一份实现。

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Sense, Stroke,
    StrokeKind, pos2, vec2,
};

use crate::print::{self, ColorMode, Orientation, Scale};
use crate::theme::{self, ACCENT, ACCENT_SOFT, DIVIDER, FIELD_BG, SURFACE, TEXT, TEXT_WEAK};

/// 页码范围选项
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RangeMode {
    All,
    CurrentPage,
    Custom,
}

/// 表单上的按钮
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FormAction {
    None,
    Cancel,
    Print,
}

/// 这次打印针对的范围：批量模式下没有「当前页」这一说
#[derive(Clone, Copy)]
pub struct FormScope {
    /// 是否是多文件批量打印
    pub batch: bool,
}

/// 预览图的渲染宽度（像素）：比显示尺寸大一截，高 DPI 下依然清晰
const PREVIEW_RENDER_PX: f32 = 560.0;
/// 预览区底板颜色
const PREVIEW_BG: Color32 = Color32::from_rgb(0xF2, 0xF2, 0xF2);
/// 预览面板宽度（printwin 与阅读器模态共用）
pub const PREVIEW_W: f32 = 236.0;
/// 预览面板高度：单文件时的基准高度，多文件窗口会被文件列表撑高
pub const PREVIEW_H: f32 = 300.0;
/// 表单列宽度（字段名 62 + 下拉 300）
pub const FORM_W: f32 = 366.0;

/// 打印页左侧的页面预览：把「这次要打的第一页」栅格化成缩略图，
/// 套上纸白底和投影，效果对齐 WPS 打印 PDF 时的那块预览。
pub struct Preview {
    texture: Option<egui::TextureHandle>,
    /// 页面尺寸（pt），用来让纸张保持原有比例
    page: egui::Vec2,
    /// 当前预览的（文件，0 基页码），用来判断要不要重新渲染
    key: Option<(std::path::PathBuf, usize)>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            texture: None,
            page: vec2(595.0, 842.0),
            key: None,
        }
    }
}

impl Preview {
    /// 预览已经跟不上表单了（换了文件、换了起始页）就重新渲染一页
    pub fn ensure(&mut self, ctx: &egui::Context, doc: &crate::engine::PdfDoc, page_index: usize) {
        let index = page_index.min(doc.page_count.saturating_sub(1));
        let key = (doc.path.clone(), index);
        if self.key.as_ref() == Some(&key) {
            return;
        }

        let (width, height) = doc.page_size(index);
        self.page = vec2(width.max(1.0), height.max(1.0));

        match doc.render(index, [PREVIEW_RENDER_PX, PREVIEW_RENDER_PX]) {
            Ok(rendered) => {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [rendered.width_px, rendered.height_px],
                    &rendered.rgba,
                );
                self.texture = Some(ctx.load_texture(
                    format!("print-preview:{}:{}", doc.path.display(), index),
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
            Err(_) => {
                // 渲染不出来就留一块空底板，不弹错误——打印页只放操作项
                self.texture = None;
            }
        }
        // 渲染失败也记下 key，避免每帧重试把界面卡住
        self.key = Some(key);
    }

    /// 丢掉缓存：每次重新打开打印页都重新取一页
    pub fn reset(&mut self) {
        self.key = None;
    }


    /// 画预览面板，`size` 由调用方决定（要和右侧表单同高）。
    ///
    /// 和 WPS 的打印预览一个逻辑：**显示的是这次真正会印出来的那一张纸**——方向和
    /// 缩放一变，纸面比例、内容在纸上的大小跟着变，超出纸面的部分照样被裁掉。
    pub fn show(&self, ui: &mut egui::Ui, size: egui::Vec2, form: &PrintForm) {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(8),
            PREVIEW_BG,
            Stroke::NONE,
            StrokeKind::Inside,
        );

        let inner = rect.shrink(14.0);
        if inner.width() < 8.0 || inner.height() < 8.0 {
            return;
        }

        // 纸张：选「横向」时预览里的纸也跟着横过来
        let fit = form.sheet_fit(self.page);
        let scale = (inner.width() / fit.paper.x).min(inner.height() / fit.paper.y);
        let paper = egui::Rect::from_center_size(inner.center(), fit.paper * scale);

        theme::paint_page_shadow(painter, paper);
        painter.rect_filled(paper, CornerRadius::same(2), SURFACE);

        let Some(texture) = &self.texture else {
            return;
        };

        // 内容按「缩放」摆进纸里，纸张四边之外一律裁掉
        let printable = paper.shrink2(vec2(paper.width() * 0.02, paper.height() * 0.02));
        let content = egui::Rect::from_center_size(paper.center(), fit.content * scale);
        let painter = painter.with_clip_rect(printable);
        let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

        if fit.rotate {
            // 纸和页比例不符：内容顺时针转 90°（和打印时 rotate_90_cw 一个方向）
            let mut mesh = egui::Mesh::with_texture(texture.id());
            for (position, uv) in [
                (content.left_top(), pos2(0.0, 1.0)),
                (content.right_top(), pos2(0.0, 0.0)),
                (content.right_bottom(), pos2(1.0, 0.0)),
                (content.left_bottom(), pos2(1.0, 1.0)),
            ] {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: position,
                    uv,
                    color: Color32::WHITE,
                });
            }
            mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
            painter.add(egui::Shape::mesh(mesh));
        } else {
            painter.image(texture.id(), content, uv, Color32::WHITE);
        }
    }
}

/// 打印时「纸」和「内容」的几何关系，预览照这个画
pub struct SheetFit {
    /// 纸张尺寸（pt），已经按方向摆正
    pub paper: egui::Vec2,
    /// 内容在纸上实际占的尺寸（pt），已经按缩放放大/缩小
    pub content: egui::Vec2,
    /// 内容要不要在纸上转 90°（横向纸 + 纵向页）
    pub rotate: bool,
}

pub struct PrintForm {
    pub printers: Vec<String>,
    pub printer: String,
    pub default_printer: Option<String>,
    pub copies: String,
    pub range: RangeMode,
    pub from: String,
    pub to: String,
    pub orientation: Orientation,
    pub scale: Scale,
    pub percent: String,
    /// 彩色还是黑白（打印机不支持彩色时这一行不出现）
    pub color: ColorMode,
    /// 当前选中的打印机支不支持彩色
    pub color_supported: bool,
    pub error: Option<String>,
    /// 上一帧量出来的表单自然高度（不含把按钮压到底部的留白），窗口据此算高度
    pub last_height: f32,
}

impl PrintForm {
    /// 新建一份表单：枚举打印机、选中默认打印机、范围回到「全部页」
    pub fn new(batch: bool, doc_pages: usize) -> Self {
        let printers = print::printers();
        let default_printer = print::default_printer()
            .filter(|name| printers.iter().any(|candidate| candidate == name));
        // 默认打印机不在列表里（比如刚被删掉）时退回第一台
        let printer = default_printer
            .clone()
            .or_else(|| printers.first().cloned())
            .unwrap_or_default();
        let color_supported = print::supports_color(&printer);

        Self {
            printers,
            printer,
            default_printer,
            copies: "1".to_owned(),
            range: RangeMode::All,
            from: "1".to_owned(),
            // 批量打印时留空 = 每个文件都打到最后一页
            to: if batch {
                String::new()
            } else {
                doc_pages.max(1).to_string()
            },
            orientation: Orientation::Auto,
            scale: Scale::FitPage,
            percent: "100".to_owned(),
            color: ColorMode::Color,
            color_supported,
            error: None,
            last_height: 0.0,
        }
    }

    /// 份数（非法输入回落到 1）
    pub fn copies(&self) -> u16 {
        self.copies.trim().parse::<u16>().unwrap_or(1).clamp(1, 999)
    }

    /// 自定义缩放的百分比
    pub fn percent(&self) -> u16 {
        self.percent
            .trim()
            .parse::<u16>()
            .unwrap_or(100)
            .clamp(Scale::PERCENT_MIN, Scale::PERCENT_MAX)
    }

    /// 页码范围 → 1 基的 `(from, to)`，按 `page_count` 裁剪。
    ///
    /// 批量打印没有「当前页」概念，`CurrentPage` 退化成整份文件；
    /// 自定义范围的 `to` 留空表示打到最后一页（每个文件按自己的页数算）。
    pub fn resolve(&self, page_count: usize, current_page: usize) -> (usize, usize) {
        let page_count = page_count.max(1);
        match self.range {
            RangeMode::All => (1, page_count),
            RangeMode::CurrentPage => {
                let page = current_page.clamp(1, page_count);
                (page, page)
            }
            RangeMode::Custom => {
                let mut from = self
                    .from
                    .trim()
                    .parse::<usize>()
                    .unwrap_or(1)
                    .clamp(1, page_count);
                let mut to = match self.to.trim() {
                    "" => page_count,
                    text => text.parse::<usize>().unwrap_or(page_count).clamp(1, page_count),
                };
                if to < from {
                    std::mem::swap(&mut from, &mut to);
                }
                (from, to)
            }
        }
    }

    /// 这次打印的第一页（0 基），用来决定预览显示哪一页
    pub fn first_page(&self, current_page: usize) -> usize {
        match self.range {
            RangeMode::All => 0,
            RangeMode::CurrentPage => current_page.saturating_sub(1),
            RangeMode::Custom => self
                .from
                .trim()
                .parse::<usize>()
                .unwrap_or(1)
                .max(1)
                .saturating_sub(1),
        }
    }

    /// 表单真正画出来要多高（到分隔线的高度 + 按钮行）；还没画过时返回 0
    pub fn natural_height(&self) -> f32 {
        if self.last_height > 0.0 {
            self.last_height + BUTTON_H
        } else {
            0.0
        }
    }

    /// 实际交给打印机的色彩模式：黑白打印机不用管这一项
    pub fn color_mode(&self) -> ColorMode {
        if self.color_supported {
            self.color
        } else {
            ColorMode::Color
        }
    }

    /// 纸和内容怎么摆：把「方向」和「缩放」换算成纸张比例 + 内容占用尺寸，
    /// 预览靠它跟设置联动（和真正打印时的计算一一对应）
    pub fn sheet_fit(&self, page: egui::Vec2) -> SheetFit {
        let width = page.x.max(1.0);
        let height = page.y.max(1.0);

        // 纸张：方向决定长短边朝哪
        let landscape = match self.orientation {
            Orientation::Auto => width > height,
            Orientation::Portrait => false,
            Orientation::Landscape => true,
        };
        let (long, short) = (width.max(height), width.min(height));
        let paper = if landscape {
            vec2(long, short)
        } else {
            vec2(short, long)
        };

        // 纸和页比例不符 → 内容在纸上转 90° 才铺得开
        let square = (width - height).abs() < 1.0;
        let rotate = !square && (width > height) != landscape;
        let upright = if rotate {
            vec2(height, width)
        } else {
            vec2(width, height)
        };

        // 可打印区按纸面缩 4%（和驱动给的可打印区域差不多）
        let printable = vec2(paper.x * 0.96, paper.y * 0.96);
        let factor = match self.scale {
            Scale::FitPage => (printable.x / upright.x).min(printable.y / upright.y),
            Scale::Actual => 1.0,
            Scale::Custom => self.percent() as f32 / 100.0,
        };

        SheetFit {
            paper,
            content: upright * factor,
            rotate,
        }
    }

    /// 画表单（不含标题/副标题），返回用户点了哪个按钮。
    ///
    /// min_height 是这一列的目标高度（= 旁边预览面板的高度），按钮会压到它的底部。
    pub fn ui(&mut self, ui: &mut egui::Ui, scope: &FormScope, min_height: f32) -> FormAction {
        let batch_mode = scope.batch;
        let mut action = FormAction::None;
        let top = ui.cursor().top();

        // 固定宽度的左对齐字段名，各行才能对齐成一条线
        let field_label = |ui: &mut egui::Ui, text: &str| {
            ui.allocate_ui_with_layout(
                vec2(62.0, 30.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(egui::RichText::new(text).size(13.0));
                },
            );
        };

        // 打印机：自绘下拉框（默认 ComboBox 在浅色主题里太「毛坯」）
        ui.horizontal(|ui| {
            field_label(ui, "打印机");
            self.printer_picker(ui, 300.0);
        });

        // 份数
        ui.horizontal(|ui| {
            field_label(ui, "份数");
            theme::field(ui, 52.0, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.copies)
                        .frame(egui::Frame::NONE)
                        .horizontal_align(Align::Center)
                        .desired_width(52.0),
                );
            });
        });

        // 页码范围
        ui.horizontal(|ui| {
            field_label(ui, "页面范围");
            if batch_mode {
                segmented(
                    ui,
                    &[(RangeMode::All, "全部"), (RangeMode::Custom, "自定义")],
                    &mut self.range,
                );
                if self.range == RangeMode::CurrentPage {
                    self.range = RangeMode::All;
                }
            } else {
                segmented(
                    ui,
                    &[
                        (RangeMode::All, "全部"),
                        (RangeMode::CurrentPage, "当前页"),
                        (RangeMode::Custom, "自定义"),
                    ],
                    &mut self.range,
                );
            }
        });
        if self.range == RangeMode::Custom {
            ui.horizontal(|ui| {
                ui.add_space(62.0);
                ui.label(egui::RichText::new("第").size(13.0));
                theme::field(ui, 46.0, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.from)
                            .frame(egui::Frame::NONE)
                            .horizontal_align(Align::Center)
                            .desired_width(46.0),
                    );
                });
                ui.label(egui::RichText::new("页 到 第").size(13.0));
                theme::field(ui, 46.0, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.to)
                            .frame(egui::Frame::NONE)
                            .horizontal_align(Align::Center)
                            .desired_width(46.0),
                    );
                });
                ui.label(egui::RichText::new("页").size(13.0));
            });
        }

        // 方向
        ui.horizontal(|ui| {
            field_label(ui, "方向");
            segmented(
                ui,
                &[
                    (Orientation::Auto, "自动"),
                    (Orientation::Portrait, "纵向"),
                    (Orientation::Landscape, "横向"),
                ],
                &mut self.orientation,
            );
        });

        // 缩放
        ui.horizontal(|ui| {
            field_label(ui, "缩放");
            segmented(
                ui,
                &[
                    (Scale::FitPage, "适合页面"),
                    (Scale::Actual, "实际大小"),
                    (Scale::Custom, "自定义"),
                ],
                &mut self.scale,
            );
            if self.scale == Scale::Custom {
                ui.add_space(4.0);
                theme::field(ui, 52.0, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.percent)
                            .frame(egui::Frame::NONE)
                            .horizontal_align(Align::Center)
                            .desired_width(52.0),
                    );
                });
                ui.label(egui::RichText::new("%").size(12.0).color(TEXT_WEAK));
            }
        });

        // 色彩：只有彩色打印机才给这一项，黑白机不摆一条废选项
        if self.color_supported {
            ui.horizontal(|ui| {
                field_label(ui, "色彩");
                segmented(
                    ui,
                    &[(ColorMode::Color, "彩色"), (ColorMode::Mono, "黑白")],
                    &mut self.color,
                );
            });
        }

        if let Some(message) = &self.error {
            ui.add_space(4.0);
            ui.colored_label(Color32::from_rgb(0xC4, 0x2B, 0x1C), message);
        }

        ui.add_space(10.0);
        ui.separator();
        // 记下到分隔线为止用掉的高度（不含把按钮压到底部的留白、也不含按钮行），
        // 窗口高度 = 这里 + BUTTON_H，和真正画出来的高度一致
        self.last_height = ui.cursor().top() - top;
        // 把「取消 / 打印」压到内容底部：先吃掉右侧列剩下的高度，
        // 这样单文件（内容比预览矮）时按钮和预览图底边对齐，不会浮在中间
        let rest = min_height - (ui.cursor().top() - top) - BUTTON_H;
        if rest > 0.0 {
            ui.add_space(rest);
        }
        ui.add_space(8.0);
        // 右对齐的「取消 / 打印」：从右往左排，顶到上面算好的位置（垂直用 Min，
        // 否则 egui 会把按钮在这片剩余高度里垂直居中，位置就飘了）
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if theme::primary_button(ui, "打印").clicked() {
                action = FormAction::Print;
            }
            ui.add_space(2.0);
            let cancel_button = egui::Button::new(egui::RichText::new("取消").size(14.0))
                .min_size(vec2(88.0, BUTTON_H))
                .corner_radius(CornerRadius::same(6));
            if ui.add(cancel_button).clicked() {
                action = FormAction::Cancel;
            }
        });

        action
    }

    /// 打印机下拉框：圆角输入框外观 + 自定义弹层（选中项带勾、默认打印机带标记）
    fn printer_picker(&mut self, ui: &mut egui::Ui, width: f32) {
        let shown = if self.printer.is_empty() {
            "（未检测到打印机）".to_owned()
        } else {
            truncate(&self.printer, 30)
        };
        let no_printer = self.printers.is_empty();

        let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
        let response = response.on_hover_cursor(if no_printer {
            CursorIcon::NotAllowed
        } else {
            CursorIcon::PointingHand
        });

        let popup_id = egui::Popup::default_response_id(&response);
        let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let hovered = response.hovered() && !no_printer;

        let fill = if hovered { Color32::from_rgb(0xEF, 0xEF, 0xEF) } else { FIELD_BG };
        let border = if open { ACCENT } else if hovered { Color32::from_rgb(0xD5, 0xD5, 0xD5) } else { DIVIDER };
        let border_width = if open { 1.5 } else { 1.0 };

        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(6),
            fill,
            Stroke::new(border_width, border),
            StrokeKind::Inside,
        );
        let text_color = if no_printer { theme::TEXT_DISABLED } else { TEXT };
        painter.text(
            pos2(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            &shown,
            FontId::proportional(12.5),
            text_color,
        );
        // 右侧小箭头
        let chevron = Stroke::new(1.4, if no_printer { theme::TEXT_DISABLED } else { TEXT_WEAK });
        let cx = rect.right() - 15.0;
        let cy = rect.center().y;
        painter.line_segment([pos2(cx, cy - 3.0), pos2(cx + 4.5, cy + 2.0)], chevron);
        painter.line_segment([pos2(cx + 4.5, cy + 2.0), pos2(cx + 9.0, cy - 3.0)], chevron);

        if no_printer {
            return;
        }

        let printers = self.printers.clone();
        let default_printer = self.default_printer.clone();
        let current = self.printer.clone();
        let mut picked: Option<String> = None;

        egui::Popup::menu(&response)
            .width(width)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
            .frame(
                egui::Frame::NONE
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, DIVIDER))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(egui::Margin::same(5))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 4],
                        blur: 12,
                        spread: 0,
                        color: Color32::from_black_alpha(28),
                    }),
            )
            .show(|ui| {
                ui.set_width(width - 12.0);
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for name in &printers {
                            let selected = *name == current;
                            let is_default = default_printer
                                .as_deref()
                                .map(|value| value == name.as_str())
                                .unwrap_or(false);

                            let (row_rect, row_response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 26.0),
                                Sense::click(),
                            );
                            let row_hovered = row_response.hovered();
                            let row_painter = ui.painter();
                            if row_hovered || selected {
                                row_painter.rect(
                                    row_rect,
                                    CornerRadius::same(5),
                                    if selected { ACCENT_SOFT } else { HOVER_ROW },
                                    Stroke::NONE,
                                    StrokeKind::Inside,
                                );
                            }
                            if selected {
                                // 左起一小段对勾
                                let stroke = Stroke::new(1.6, ACCENT);
                                let base = pos2(row_rect.left() + 7.0, row_rect.center().y + 1.0);
                                row_painter.line_segment(
                                    [base, pos2(base.x + 4.0, base.y + 4.0)],
                                    stroke,
                                );
                                row_painter.line_segment(
                                    [pos2(base.x + 4.0, base.y + 4.0), pos2(base.x + 10.0, base.y - 5.0)],
                                    stroke,
                                );
                            }
                            row_painter.text(
                                pos2(row_rect.left() + 24.0, row_rect.center().y),
                                Align2::LEFT_CENTER,
                                truncate(name, 34),
                                FontId::proportional(12.5),
                                if selected { ACCENT } else { TEXT },
                            );
                            if is_default {
                                row_painter.text(
                                    pos2(row_rect.right() - 8.0, row_rect.center().y),
                                    Align2::RIGHT_CENTER,
                                    "默认",
                                    FontId::proportional(11.0),
                                    theme::TEXT_DISABLED,
                                );
                            }
                            if row_response.clicked() {
                                picked = Some(name.clone());
                            }
                        }
                    });
            });

        if let Some(name) = picked {
            self.printer = name;
            // 换打印机就重新问一次「支不支持彩色」，色彩那一行跟着出现/消失
            self.color_supported = print::supports_color(&self.printer);
        }
    }
}

/// 弹层里未选中项悬停时的浅灰底
const HOVER_ROW: Color32 = Color32::from_rgb(0xF2, 0xF2, 0xF2);

/// 过长的打印机名按字符截断，避免下拉框把窗口撑开
fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut result: String = text.chars().take(max_chars).collect();
    result.push('…');
    result
}

/// 底部「取消 / 打印」这一行的高度
pub const BUTTON_H: f32 = 34.0;
/// 表单五行字段（打印机/份数/页面范围/方向/缩放）+ 分隔线 + 按钮的基准高度：
/// 开窗时先按它算初始尺寸，之后每帧用 [`PrintForm::natural_height`] 的实测值校正
pub const BASE_ROWS_H: f32 = 226.0;
/// 多一行选项（色彩、自定义范围）大约多出来的高度
pub const EXTRA_ROW_H: f32 = 32.0;

/// 分段控件：浅灰轨道里一排小按钮，选中项**纯白底** + 细边框 + 蓝字
fn segmented<T: Copy + PartialEq>(ui: &mut egui::Ui, options: &[(T, &str)], current: &mut T) {
    egui::Frame::NONE
        .fill(FIELD_BG)
        .corner_radius(CornerRadius::same(7))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (value, label) in options {
                    let selected = *current == *value;
                    let text = egui::RichText::new(*label).size(12.5).color(if selected {
                        ACCENT
                    } else {
                        TEXT
                    });
                    let button = egui::Button::new(text)
                        .min_size(vec2(78.0, 24.0))
                        .corner_radius(CornerRadius::same(5))
                        .fill(if selected { Color32::WHITE } else { Color32::TRANSPARENT })
                        .stroke(if selected {
                            Stroke::new(1.0, Color32::from_rgb(0xDA, 0xDA, 0xDA))
                        } else {
                            Stroke::NONE
                        });
                    if ui.add(button).clicked() && !selected {
                        *current = *value;
                    }
                }
            });
        });
}
