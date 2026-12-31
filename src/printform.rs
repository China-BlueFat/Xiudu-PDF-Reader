//! 打印页面里的表单本体：打印机、份数、页面范围、方向、缩放、彩色/黑白。
//!
//! 阅读器里（`Ctrl+P` / 工具栏）和资源管理器右键「打印」唤起的是**同一个**独立打印窗口
//! （[`crate::printwin`]），表单与校验只有这一份实现。

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Sense, Stroke,
    StrokeKind, pos2, vec2,
};

use crate::prefs;
use crate::print::{self, ColorMode, Duplex, Orientation, Scale};
use crate::theme::{self, ACCENT, ACCENT_SOFT, DIVIDER, FIELD_BG, SURFACE, TEXT, TEXT_DISABLED, TEXT_WEAK};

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
/// 预览面板高度：单文件时的基准高度，多文件窗口会被文件列表撑高
pub const PREVIEW_H: f32 = 300.0;
/// 表单列宽度（字段名 62 + 下拉 300）
pub const FORM_W: f32 = 366.0;

/// 打印页左侧的页面预览：把当前要看的那一页栅格化成缩略图，
/// 套上纸白底和投影，效果对齐 WPS 打印 PDF 时的那块预览。
pub struct Preview {
    texture: Option<egui::TextureHandle>,
    /// 页面尺寸（pt），用来让纸张保持原有比例
    page: egui::Vec2,
    /// 当前预览的（文件，0 基页码），用来判断要不要重新渲染
    key: Option<(std::path::PathBuf, usize)>,
    /// 上次用滚轮 / 点击翻页的时刻（节流，免得一次滚轮翻走好几页）
    last_nav: Option<std::time::Instant>,
}

/// 预览上点左右箭头时的切换方向（预览只显示一页，不做页内翻动）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreviewStep {
    /// 上一个文件（批量打印时才有）
    PrevFile,
    /// 下一个文件
    NextFile,
}

/// 预览面板要画的状态：现在是第几个文件、一共几个
#[derive(Clone, Copy)]
pub struct PreviewNav {
    pub file_index: usize,
    pub file_count: usize,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            texture: None,
            page: vec2(595.0, 842.0),
            key: None,
            last_nav: None,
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
                // 页面比例以**位图真实宽高**为准：pdfium 对 /Rotate、裁切框的处理
                // 最终都体现在位图上，用它算纸的方向才不会和真正打出来的纸对不上
                let bitmap = vec2(rendered.width_px as f32, rendered.height_px as f32);
                if bitmap.x > 1.0 && bitmap.y > 1.0 {
                    self.page = bitmap;
                }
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
    ///
    /// 批量打印时预览可以左右换文件，点了箭头就把方向返回给调用方。
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        size: egui::Vec2,
        form: &PrintForm,
        nav: PreviewNav,
    ) -> Option<PreviewStep> {
        let (rect, _response) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter().clone();
        painter.rect(
            rect,
            CornerRadius::same(8),
            PREVIEW_BG,
            Stroke::NONE,
            StrokeKind::Inside,
        );

        let inner = rect.shrink(14.0);
        if inner.width() < 8.0 || inner.height() < 8.0 {
            return None;
        }

        // 纸张：选「横向」时预览里的纸也跟着横过来
        let fit = form.sheet_fit(self.page);
        let scale = (inner.width() / fit.paper.x).min(inner.height() / fit.paper.y);
        let paper = egui::Rect::from_center_size(inner.center(), fit.paper * scale);

        theme::paint_page_shadow(&painter, paper);
        painter.rect_filled(paper, CornerRadius::same(2), SURFACE);

        if let Some(texture) = &self.texture {
            // 内容按「缩放」摆进纸里，纸张四边之外一律裁掉
            let printable = paper.shrink2(vec2(paper.width() * 0.02, paper.height() * 0.02));
            let content = egui::Rect::from_center_size(paper.center(), fit.content * scale);
            let clipped = painter.clone().with_clip_rect(printable);
            let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            // 内容永远正向贴进纸里，不旋转
            clipped.image(texture.id(), content, uv, Color32::WHITE);
        }

        // 预览只显示一页，左右两个悬浮箭头用来在文件之间切换
        let mut step = None;
        let edge = 5.0;
        if nav.file_count > 1 {
            let y = rect.center().y;
            let x_left = rect.left() + edge + NAV_BTN * 0.5;
            let x_right = rect.right() - edge - NAV_BTN * 0.5;
            if nav_button(ui, &painter, "prev-file", pos2(x_left, y), Chevron::Left, true) {
                step = Some(PreviewStep::PrevFile);
            }
            if nav_button(ui, &painter, "next-file", pos2(x_right, y), Chevron::Right, true) {
                step = Some(PreviewStep::NextFile);
            }
        }

        // 鼠标停在预览上时滚轮也能换文件；一次滚轮会持续好几帧，用 last_nav 节流
        if step.is_none() && nav.file_count > 1 && _response.hovered() {
            let (dx, dy, shift) = ui.input(|input| {
                let (mut dx, mut dy) = (0.0f32, 0.0f32);
                for event in &input.events {
                    if let egui::Event::MouseWheel { unit, delta, .. } = event {
                        // 行/页单位换算成像素，判断方向够用了
                        let step = match unit {
                            egui::MouseWheelUnit::Line => 50.0,
                            egui::MouseWheelUnit::Point => 1.0,
                            egui::MouseWheelUnit::Page => 400.0,
                        };
                        dx += delta.x * step;
                        dy += delta.y * step;
                    }
                }
                (dx, dy, input.modifiers.shift)
            });
            let now = std::time::Instant::now();
            let ready = self.last_nav.map_or(true, |last| {
                now.duration_since(last) >= std::time::Duration::from_millis(120)
            });
            if ready {
                let _ = shift;
                let wheel = if dy.abs() > 0.5 {
                    Some(if dy < 0.0 {
                        PreviewStep::NextFile
                    } else {
                        PreviewStep::PrevFile
                    })
                } else if dx.abs() > 0.5 {
                    Some(if dx > 0.0 {
                        PreviewStep::NextFile
                    } else {
                        PreviewStep::PrevFile
                    })
                } else {
                    None
                };
                if let Some(step) = wheel {
                    self.last_nav = Some(now);
                    return Some(step);
                }
            }
        }

        // 角标：左下角标「第几个文件 / 一共几个文件」，单文件时不出现
        if nav.file_count > 1 {
            painter.text(
                pos2(rect.left() + 10.0, rect.bottom() - 7.0),
                Align2::LEFT_BOTTOM,
                format!("{} / {}", nav.file_index + 1, nav.file_count),
                FontId::proportional(11.0),
                TEXT_WEAK,
            );
        }

        step
    }
}

/// 预览面板上悬浮的箭头按钮尺寸
const NAV_BTN: f32 = 26.0;

/// 箭头朝向
enum Chevron {
    Left,
    Right,
}

/// 画一个悬浮的小圆按钮，返回这一帧有没有被点
fn nav_button(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    key: &'static str,
    center: egui::Pos2,
    dir: Chevron,
    enabled: bool,
) -> bool {
    let rect = egui::Rect::from_center_size(center, vec2(NAV_BTN, NAV_BTN));
    let response = ui.interact(rect, ui.make_persistent_id(key), Sense::click());
    let hovered = enabled && response.hovered();

    let (bg, ink) = if !enabled {
        (Color32::from_rgba_unmultiplied(255, 255, 255, 130), TEXT_DISABLED)
    } else if hovered {
        (Color32::WHITE, TEXT)
    } else {
        (Color32::from_rgba_unmultiplied(255, 255, 255, 235), TEXT_WEAK)
    };
    painter.circle_filled(center, NAV_BTN * 0.5, bg);

    let dx = match dir {
        Chevron::Left => -2.0,
        Chevron::Right => 2.0,
    };
    // 两段线画一个尖角朝指向的 chevron
    let points = vec![
        pos2(center.x - dx * 2.0, center.y - 4.0),
        pos2(center.x + dx, center.y),
        pos2(center.x - dx * 2.0, center.y + 4.0),
    ];
    painter.add(egui::Shape::line(points, Stroke::new(1.6, ink)));

    enabled && response.clicked()
}

/// 打印时「纸」和「内容」的几何关系，预览照这个画
pub struct SheetFit {
    /// 纸张尺寸（pt），已经按方向摆正
    pub paper: egui::Vec2,
    /// 内容在纸上实际占的尺寸（pt），已经按缩放放大/缩小，方向永远是正向
    pub content: egui::Vec2,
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
    /// 单面 / 双面
    pub duplex: Duplex,
    /// 当前选中的打印机支不支持双面（不支持时只有「单面」能点）
    pub duplex_supported: bool,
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
        let duplex_supported = print::supports_duplex(&printer);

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
            duplex: Duplex::Simplex,
            duplex_supported,
            error: None,
            last_height: 0.0,
        }
    }

    /// 套用上次用过的选项：打印机还在就用它，别的项按偏好恢复
    pub fn apply_prefs(&mut self, prefs: &prefs::Prefs) {
        if let Some(name) = prefs.print_printer.as_ref() {
            if self.printers.iter().any(|candidate| candidate == name) {
                self.printer = name.clone();
                self.color_supported = print::supports_color(&self.printer);
                self.duplex_supported = print::supports_duplex(&self.printer);
            }
        }
        self.orientation = prefs.print_orientation;
        self.scale = prefs.print_scale;
        self.percent = prefs.print_percent.to_string();
        self.color = prefs.print_color;
        self.copies = prefs.print_copies.to_string();
        self.duplex = if self.duplex_supported {
            prefs.print_duplex
        } else {
            Duplex::Simplex
        };
    }

    /// 把当前这套选项写回偏好（打印成功时调用）
    pub fn store_prefs(&self, prefs: &mut prefs::Prefs) {
        prefs.print_printer = Some(self.printer.clone());
        prefs.print_orientation = self.orientation;
        prefs.print_scale = self.scale;
        prefs.print_percent = self.percent();
        prefs.print_color = self.color;
        prefs.print_duplex = self.duplex_mode();
        prefs.print_copies = self.copies();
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

    /// 表单字段区真正画出来要多高（到分隔线为止，不含底部按钮条）；还没画过时返回 0
    pub fn natural_height(&self) -> f32 {
        if self.last_height > 0.0 {
            self.last_height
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

    /// 实际生效的双面方式：不支持双面的机器一律按单面走
    pub fn duplex_mode(&self) -> Duplex {
        if self.duplex_supported {
            self.duplex
        } else {
            Duplex::Simplex
        }
    }

    /// 文件列表变了：只把页码范围打回「全部」，其余选项保留用户当前的选择
    pub fn refresh_range(&mut self, batch: bool, doc_pages: usize) {
        self.range = RangeMode::All;
        self.from = "1".to_owned();
        self.to = if batch {
            String::new()
        } else {
            doc_pages.max(1).to_string()
        };
    }

    /// 纸和内容怎么摆：把「方向」和「缩放」换算成纸张比例 + 内容占用尺寸，
    /// 预览靠它跟设置联动（和真正打印时的计算一一对应）
    pub fn sheet_fit(&self, page: egui::Vec2) -> SheetFit {
        let width = page.x.max(1.0);
        let height = page.y.max(1.0);

        // 纸张朝哪只由「方向」决定：纵向 = 竖纸，横向 = 横纸，自动 = 跟着页面走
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

        // 文件内容永远保持正向，绝不跟着纸转：纸和页比例不一致时，
        // 内容按可打印区等比缩放后居中，剩下的就是纸上的留白
        let printable = vec2(paper.x * 0.96, paper.y * 0.96);
        let factor = match self.scale {
            Scale::FitPage => (printable.x / width).min(printable.y / height),
            Scale::Actual => 1.0,
            Scale::Custom => self.percent() as f32 / 100.0,
        };

        SheetFit {
            paper,
            content: vec2(width, height) * factor,
        }
    }

    /// 画表单字段（不含标题、不含底部「取消 / 打印」，那两个按钮在窗口底部条里）。
    ///
    /// 只负责把六个字段行按顺序排好，高度由内容决定；多出来的高度由调用方分配
    /// （预览面板跟着长高、窗口太矮时整块滚动）。
    pub fn ui(&mut self, ui: &mut egui::Ui, scope: &FormScope) {
        let batch_mode = scope.batch;
        let top = ui.cursor().top();
        // 外层两栏布局把 item_spacing 归零了，这里恢复字段之间的呼吸感
        ui.spacing_mut().item_spacing.x = 6.0;

        // 固定宽度的左对齐字段名，各行才能对齐成一条线；后面再留 LABEL_GAP 的空白，
        // 让选项按钮离标题有一点间隙（原来 62 宽刚好顶到「页面范围」的字尾，看着挤）
        let field_label = |ui: &mut egui::Ui, text: &str| {
            ui.allocate_ui_with_layout(
                vec2(LABEL_W, 30.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(egui::RichText::new(text).size(13.0));
                },
            );
            ui.add_space(LABEL_GAP);
        };

        // 打印机：自绘下拉框（默认 ComboBox 在浅色主题里太「毛坯」）
        ui.horizontal(|ui| {
            field_label(ui, "打印机");
            self.printer_picker(ui, 292.0);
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
                ui.add_space(LABEL_W + LABEL_GAP);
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
        });
        // 自定义缩放：百分比另起一行，免得三段按钮 + 输入框在 366 宽的表单列里挤出来
        if self.scale == Scale::Custom {
            ui.horizontal(|ui| {
                ui.add_space(LABEL_W + LABEL_GAP);
                theme::field(ui, 52.0, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.percent)
                            .frame(egui::Frame::NONE)
                            .horizontal_align(Align::Center)
                            .desired_width(52.0),
                    );
                });
                ui.label(egui::RichText::new("%").size(12.0).color(TEXT_WEAK));
            });
        }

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

        // 双面：打印机不支持双面时后两项点不动，只留「单面」
        {
            let duplex_supported = self.duplex_supported;
            ui.horizontal(|ui| {
                field_label(ui, "双面");
                segmented_where(
                    ui,
                    &[
                        (Duplex::Simplex, "单面"),
                        (Duplex::LongEdge, "长边翻转"),
                        (Duplex::ShortEdge, "短边翻转"),
                    ],
                    &mut self.duplex,
                    |option| option == Duplex::Simplex || duplex_supported,
                );
            });
        }

        if let Some(message) = &self.error {
            ui.add_space(4.0);
            ui.colored_label(Color32::from_rgb(0xC4, 0x2B, 0x1C), message);
        }

        ui.add_space(10.0);
        // 到分隔线为止用掉的高度：窗口据此算「刚好够用」的初始/增量尺寸。
        // 表单底部那条横线不画了（底部按钮上已经有一条），这里只留空隙。
        self.last_height = ui.cursor().top() - top;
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
            // 双面也一样：新机器不支持双面就把选项退回单面
            self.duplex_supported = print::supports_duplex(&self.printer);
            if !self.duplex_supported {
                self.duplex = Duplex::Simplex;
            }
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

/// 表单六个字段行 + 分隔线的基准高度（含常驻的「双面」一行）：
/// 开窗时先按它算初始尺寸，之后每帧用 [`PrintForm::natural_height`] 的实测值校正
pub const BASE_ROWS_H: f32 = 224.0;
/// 多一行选项（色彩、自定义范围、自定义缩放的百分比）大约多出来的高度
pub const EXTRA_ROW_H: f32 = 32.0;

/// 字段名列宽（刚好放得下最长的「页面范围」）
const LABEL_W: f32 = 56.0;
/// 字段名与右侧控件之间的空白
const LABEL_GAP: f32 = 10.0;

/// 分段控件：浅灰轨道里一排小按钮，选中项**纯白底** + 细边框 + 黑字
fn segmented<T: Copy + PartialEq>(ui: &mut egui::Ui, options: &[(T, &str)], current: &mut T) {
    segmented_where(ui, options, current, |_| true);
}

/// 同上，但可以按项禁用（双面选项要靠它灰掉不支持的档位）
fn segmented_where<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    options: &[(T, &str)],
    current: &mut T,
    enabled: impl Fn(T) -> bool,
) {
    egui::Frame::NONE
        .fill(FIELD_BG)
        .corner_radius(CornerRadius::same(7))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (value, label) in options {
                    let selected = *current == *value;
                    let usable = enabled(*value);
                    let text = egui::RichText::new(*label).size(12.5).color(if !usable {
                        theme::TEXT_DISABLED
                    } else if selected {
                        ACCENT
                    } else {
                        TEXT
                    });
                    let button = egui::Button::new(text)
                        .min_size(vec2(78.0, 24.0))
                        .corner_radius(CornerRadius::same(5))
                        .fill(if selected {
                            Color32::WHITE
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(if selected {
                            Stroke::new(1.0, Color32::from_rgb(0xDA, 0xDA, 0xDA))
                        } else {
                            Stroke::NONE
                        });
                    let response = ui.add_enabled(usable, button);
                    if response.clicked() && !selected {
                        *current = *value;
                    }
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 造一份只用来算几何关系的表单（不碰打印机）
    fn form(orientation: Orientation, scale: Scale) -> PrintForm {
        let mut form = PrintForm::new(false, 1);
        form.orientation = orientation;
        form.scale = scale;
        form
    }

    fn dump(name: &str, page: egui::Vec2, orientation: Orientation) -> SheetFit {
        let fit = form(orientation, Scale::FitPage).sheet_fit(page);
        println!(
            "{name:<28} paper=({:.0},{:.0}) content=({:.0},{:.0})",
            fit.paper.x, fit.paper.y, fit.content.x, fit.content.y
        );
        fit
    }

    /// 横向页（842×595）：纸跟着方向走，内容永远正向，比例不符就留白
    #[test]
    fn landscape_page_fits_both_paper_directions() {
        let page = vec2(842.0, 595.0);

        let portrait = dump("横页 + 纵向", page, Orientation::Portrait);
        assert_eq!(portrait.paper, vec2(595.0, 842.0), "纵向纸应该是竖的");
        // 内容不旋转：按纸宽撑满，高度只占一半左右，上下是留白
        assert!((portrait.content.x / portrait.paper.x - 0.96).abs() < 0.01);
        assert!(portrait.content.y < portrait.paper.y * 0.6, "横内容在竖纸上不该铺满高度");

        let landscape = dump("横页 + 横向", page, Orientation::Landscape);
        assert_eq!(landscape.paper, vec2(842.0, 595.0));
        assert!((landscape.content.x / landscape.paper.x - 0.96).abs() < 0.01);
        assert!((landscape.content.y / landscape.paper.y - 0.96).abs() < 0.01);

        let auto = dump("横页 + 自动", page, Orientation::Auto);
        assert_eq!(auto.paper, landscape.paper);
    }

    /// 纵向页（595×842）：纵向纸铺满，横向纸按纸高撑满
    #[test]
    fn portrait_page_fits_both_paper_directions() {
        let page = vec2(595.0, 842.0);

        let portrait = dump("竖页 + 纵向", page, Orientation::Portrait);
        assert_eq!(portrait.paper, vec2(595.0, 842.0));
        assert!((portrait.content.y / portrait.paper.y - 0.96).abs() < 0.01);

        let landscape = dump("竖页 + 横向", page, Orientation::Landscape);
        assert_eq!(landscape.paper, vec2(842.0, 595.0));
        assert!((landscape.content.y / landscape.paper.y - 0.96).abs() < 0.01);
        assert!(landscape.content.x < landscape.paper.x * 0.6, "竖内容在横纸上不该铺满宽度");
    }
}
