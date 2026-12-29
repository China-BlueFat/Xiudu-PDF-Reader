//! 打印页面里的表单本体：打印机、份数、页面范围、方向、缩放。
//!
//! 阅读器里（`Ctrl+P` / 工具栏）是一个模态，资源管理器右键「打印」唤起的是一个
//! **独立小窗口**——两处共用同一份表单 UI 与校验，避免出现两套打印页。

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Sense, Stroke,
    StrokeKind, pos2, vec2,
};

use crate::print::{self, Orientation, Scale};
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

/// 这次打印针对的范围，用来算文案
#[derive(Clone, Copy)]
pub struct FormScope {
    /// 是否是多文件批量打印
    pub batch: bool,
    /// 批量打印的文件个数
    pub file_count: usize,
    /// 当前页（1 基，单文档才有意义）
    pub current_page: usize,
    /// 当前文档总页数
    pub doc_pages: usize,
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
    pub error: Option<String>,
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
            error: None,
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

    /// 「适合页面」之外，把缩放翻译成人话，放进汇总文案
    fn scale_text(&self) -> String {
        match self.scale {
            Scale::FitPage => "适合页面".to_owned(),
            Scale::Actual => "实际大小".to_owned(),
            Scale::Custom => format!("{}%", self.percent()),
        }
    }

    /// 打印前的汇总文案
    pub fn summary(&self, scope: &FormScope) -> String {
        let copies = self.copies();
        let tail = format!("{} · {}", self.orientation.label(), self.scale_text());

        if scope.batch {
            return format!(
                "将按文件名顺序打印 {} 个文件，每个 {copies} 份 · {tail}",
                scope.file_count
            );
        }
        let (from, to) = self.resolve(scope.doc_pages, scope.current_page);
        let pages = to.saturating_sub(from) + 1;
        format!(
            "将输出第 {from}-{to} 页 · {pages} 页 × {copies} 份 = {} 张 · {tail}",
            pages * copies as usize
        )
    }

    /// 画表单（不含标题/副标题），返回用户点了哪个按钮
    pub fn ui(&mut self, ui: &mut egui::Ui, scope: &FormScope) -> FormAction {
        let batch_mode = scope.batch;
        let current_page = scope.current_page;
        let mut action = FormAction::None;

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
            ui.label(
                egui::RichText::new("每一份都会完整输出所选页")
                    .size(11.0)
                    .color(theme::TEXT_DISABLED),
            );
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
            if !batch_mode && self.range == RangeMode::CurrentPage {
                ui.label(
                    egui::RichText::new(format!("第 {current_page} 页"))
                        .size(11.0)
                        .color(theme::TEXT_DISABLED),
                );
            }
        });
        if self.range == RangeMode::Custom {
            ui.horizontal(|ui| {
                ui.add_space(62.0);
                ui.label("第");
                theme::field(ui, 46.0, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.from)
                            .frame(egui::Frame::NONE)
                            .horizontal_align(Align::Center)
                            .desired_width(46.0),
                    );
                });
                ui.label("页 到 第");
                theme::field(ui, 46.0, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.to)
                            .frame(egui::Frame::NONE)
                            .horizontal_align(Align::Center)
                            .desired_width(46.0),
                    );
                });
                ui.label("页");
                if batch_mode {
                    ui.label(
                        egui::RichText::new("留空 = 到最后一页")
                            .size(11.0)
                            .color(theme::TEXT_DISABLED),
                    );
                }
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
            ui.label(
                egui::RichText::new("自动 = 跟随页面比例")
                    .size(11.0)
                    .color(theme::TEXT_DISABLED),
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
                theme::field(ui, 52.0, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.percent)
                            .frame(egui::Frame::NONE)
                            .horizontal_align(Align::Center)
                            .desired_width(52.0),
                    );
                });
                ui.label(
                    egui::RichText::new("%")
                        .size(12.0)
                        .color(TEXT_WEAK),
                );
            }
        });

        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(self.summary(scope))
                .size(12.0)
                .color(TEXT_WEAK),
        );

        if let Some(message) = &self.error {
            ui.add_space(6.0);
            ui.colored_label(Color32::from_rgb(0xC4, 0x2B, 0x1C), message);
        }

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            // 左起缩进，让「取消 / 打印」贴在右下角（Win11 对话框的习惯位置）
            let buttons_width = 88.0 + 6.0 + 140.0;
            ui.add_space((ui.available_width() - buttons_width).max(0.0));
            let cancel_button = egui::Button::new(egui::RichText::new("取消").size(14.0))
                .min_size(vec2(88.0, 34.0))
                .corner_radius(CornerRadius::same(6));
            if ui.add(cancel_button).clicked() {
                action = FormAction::Cancel;
            }
            if theme::primary_button(ui, "打印").clicked() {
                action = FormAction::Print;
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

/// 表单标题（两处共用，保证外观一致）
pub fn title(ui: &mut egui::Ui, subtitle: &str) {
    ui.label(egui::RichText::new("打印").size(18.0).strong().color(TEXT));
    ui.add_space(2.0);
    ui.label(egui::RichText::new(subtitle).size(12.0).color(TEXT_WEAK));
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);
}

/// 分段控件：一排圆角小按钮，选中项浅蓝底 + 蓝字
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
                        .fill(if selected {
                            ACCENT_SOFT
                        } else {
                            Color32::TRANSPARENT
                        });
                    if ui.add(button).clicked() && !selected {
                        *current = *value;
                    }
                }
            });
        });
}
