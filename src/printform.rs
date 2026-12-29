//! 打印页面里的表单本体：打印机、份数、页码范围、缩放。
//!
//! 阅读器里（`Ctrl+P` / 工具栏）是一个模态，资源管理器右键「批量打印」唤起的是
//! 一个**独立小窗口**——两处共用同一份表单 UI 与校验，避免出现两套打印页。

use eframe::egui::{self, Align, Color32, Layout, vec2};

use crate::print;
use crate::theme::{self, TEXT, TEXT_WEAK};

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
    pub copies: String,
    pub range: RangeMode,
    pub from: String,
    pub to: String,
    pub scale: print::Scale,
    pub error: Option<String>,
}

impl PrintForm {
    /// 新建一份表单：枚举打印机、选中默认打印机、范围回到「全部页」
    pub fn new(batch: bool, doc_pages: usize) -> Self {
        let printers = print::printers();
        // 默认打印机不在列表里（比如刚被删掉）时退回第一台
        let printer = print::default_printer()
            .filter(|name| printers.iter().any(|candidate| candidate == name))
            .or_else(|| printers.first().cloned())
            .unwrap_or_default();

        Self {
            printers,
            printer,
            copies: "1".to_owned(),
            range: RangeMode::All,
            from: "1".to_owned(),
            // 批量打印时留空 = 每个文件都打到最后一页
            to: if batch {
                String::new()
            } else {
                doc_pages.max(1).to_string()
            },
            scale: print::Scale::FitPage,
            error: None,
        }
    }

    /// 份数（非法输入回落到 1）
    pub fn copies(&self) -> u16 {
        self.copies.trim().parse::<u16>().unwrap_or(1).clamp(1, 999)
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

    /// 打印前的汇总文案
    pub fn summary(&self, scope: &FormScope) -> String {
        let copies = self.copies();
        if scope.batch {
            return format!(
                "将按文件名顺序打印 {} 个文件，每个 {copies} 份",
                scope.file_count
            );
        }
        let (from, to) = self.resolve(scope.doc_pages, scope.current_page);
        let pages = to.saturating_sub(from) + 1;
        format!(
            "将输出第 {from}-{to} 页 · {pages} 页 × {copies} 份 = {} 张",
            pages * copies as usize
        )
    }

    /// 画表单（不含标题/副标题），返回用户点了哪个按钮
    pub fn ui(&mut self, ui: &mut egui::Ui, scope: &FormScope) -> FormAction {
        let batch_mode = scope.batch;
        let current_page = scope.current_page;
        let mut action = FormAction::None;

        // 固定宽度的左对齐字段名，四行才能对齐成一条线
        let field_label = |ui: &mut egui::Ui, text: &str| {
            ui.allocate_ui_with_layout(
                vec2(62.0, 26.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(egui::RichText::new(text).size(13.0));
                },
            );
        };

        // 打印机
        ui.horizontal(|ui| {
            field_label(ui, "打印机");
            let selected = if self.printer.is_empty() {
                "（未检测到打印机）".to_owned()
            } else {
                self.printer.clone()
            };
            egui::ComboBox::from_id_salt("print-printer")
                .width(300.0)
                .selected_text(truncate(&selected, 32))
                .show_ui(ui, |ui| {
                    if self.printers.is_empty() {
                        ui.weak("未检测到可用打印机");
                    }
                    for index in 0..self.printers.len() {
                        let name = self.printers[index].clone();
                        if ui.selectable_label(self.printer == name, &name).clicked() {
                            self.printer = name.clone();
                        }
                    }
                });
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
            ui.radio_value(&mut self.range, RangeMode::All, "全部");
            if !batch_mode {
                ui.radio_value(
                    &mut self.range,
                    RangeMode::CurrentPage,
                    format!("当前页（{current_page}）"),
                );
            }
            ui.radio_value(&mut self.range, RangeMode::Custom, "自定义");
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

        // 缩放
        ui.horizontal(|ui| {
            field_label(ui, "缩放");
            ui.radio_value(&mut self.scale, print::Scale::FitPage, "适合页面");
            ui.radio_value(&mut self.scale, print::Scale::Actual, "实际大小 1:1");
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
                .corner_radius(egui::CornerRadius::same(6));
            if ui.add(cancel_button).clicked() {
                action = FormAction::Cancel;
            }
            if theme::primary_button(ui, "打印").clicked() {
                action = FormAction::Print;
            }
        });

        action
    }
}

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
