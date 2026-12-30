//! 资源管理器右键「打印」唤起的**独立打印窗口**。
//!
//! 为什么单独一个窗口：右键打印时用户根本没打算看 PDF 内容，所以这里既不起阅读器
//! 主窗口、也不加载页面画布，只显示「要打印哪些文件 + 打印设置」。
//!
//! 多选打印的进程模型：
//! - `MultiSelectModel=Player` 时 Explorer 会把所有选中文件塞进**一个**进程；
//! - 个别场景（按文件逐个调用、拖到 exe 上）会变成**每个文件一个进程**。
//!
//! 为了两种情况都只出现一个窗口、且按文件名排序打印：
//! 1. 每个进程先把自己那批文件写进队列文件（`%LOCALAPPDATA%\rust-pdf-reader\print-queue`）；
//! 2. 再用命名互斥量选出一个「汇总者」，它在**配置阶段一直持有**这个互斥量，
//!    所以后来的进程只会把文件塞进队列就退出，不会再开第二个窗口；
//! 3. 汇总窗口在用户还没点「打印」之前，每 [SCAN_INTERVAL] 扫一次队列，
//!    把后到的文件并进列表并重新排序；
//! 4. 一点「打印」就释放互斥量，并按列表顺序（= 文件名自然序）逐个输出。

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use eframe::egui::{self, Margin, vec2};

use crate::engine::{Engine, PdfDoc};
use crate::print;
use crate::printform::{self, FormAction, FormScope, PrintForm};
use crate::theme::{self, TEXT, TEXT_WEAK};

/// 窗口标题
const WINDOW_TITLE: &str = "打印 — 咻DO";
/// 开窗默认宽度：预览 236 + 间距 14 + 表单 366 + 两侧边距
const WINDOW_WIDTH: f32 = 650.0;
/// 标题栏高度（标题 + 文件名）：首帧估算值，之后用实测值
const HEADER_H: f32 = 62.0;
/// 底部按钮条高度：首帧估算值，之后用实测值
const BOTTOM_H: f32 = 53.0;
/// 配置区上下内边距合计
const CENTRAL_PAD: f32 = 16.0;
/// 预览与表单之间的间距
const COLUMN_GAP: f32 = 14.0;
/// 预览面板的最小高度（单文件、表单也矮时的基准）
const MIN_WINDOW: [f32; 2] = [560.0, 300.0];
/// 开窗口前先等这么久没新文件，抓「同一批几乎同时触发」的其他进程
const COLLECT_QUIET: Duration = Duration::from_millis(120);
/// 这段等待的总超时，兜住极端情况
const COLLECT_MAX: Duration = Duration::from_millis(500);
/// 配置阶段扫队列的间隔（后到的文件会并进列表）
const SCAN_INTERVAL: Duration = Duration::from_millis(180);
/// 队列文件超过这个年龄还没人收，视为上次崩溃的残留，直接丢掉
const QUEUE_STALE: Duration = Duration::from_secs(60);
/// 打印成功后停留多久自动关窗（有失败则保持打开，让用户看到原因）
const AUTO_CLOSE: Duration = Duration::from_millis(1400);

/// `--print` 入口：整理文件 → 选汇总者 → 收队列 → 开窗口打印。
///
/// 阅读器里的「打印」（`Ctrl+P` / 工具栏）也走这里：它用同一个可执行文件再起一个
/// `--print` 进程，所以两个入口看到的是**同一个打印窗口**，只有一份实现。
pub fn launch(args: &[String]) {
    let mut files: Vec<PathBuf> = Vec::new();
    // 阅读器传进来的「当前页」：页面范围选「当前页」时打的就是它
    let mut current_page = 1usize;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--page" => {
                if let Some(page) = iter.next().and_then(|value| value.parse::<usize>().ok()) {
                    current_page = page.max(1);
                }
            }
            other => {
                let path = PathBuf::from(other);
                if path.is_file() && crate::is_pdf(&path) {
                    files.push(path);
                }
            }
        }
    }

    if files.is_empty() {
        eprintln!("用法：rust-pdf-reader --print <a.pdf> [b.pdf ...] [--page N]");
        std::process::exit(1);
    }

    // 先把本次拿到的文件落盘：汇总者（可能是别的进程）会把它们一起收上来
    if let Err(err) = enqueue(&files) {
        eprintln!("写入打印队列失败：{err:#}");
    }

    // 汇总者一直持有互斥量到用户点「打印」/关窗口，保证同一时刻只有一个打印窗口
    let Some(collector) = Collector::acquire() else {
        // 已经有打印窗口在等着，文件已进队列，本次静默退出
        std::process::exit(0);
    };

    let mut paths = collect_all(COLLECT_QUIET, COLLECT_MAX);
    if paths.is_empty() {
        // 队列读写失败时，至少把本次命令行里的文件打出来
        paths.append(&mut files);
    }
    normalize(&mut paths);

    if paths.is_empty() {
        eprintln!("没有可打印的 PDF");
        std::process::exit(1);
    }

    let height = window_height(initial_rows_h(), paths.len());
    let options = eframe::NativeOptions {
        viewport: crate::appicon::apply(
            egui::ViewportBuilder::default()
                .with_inner_size([WINDOW_WIDTH, height])
                .with_min_inner_size(MIN_WINDOW)
                .with_resizable(true)
                .with_title(WINDOW_TITLE),
        ),
        ..Default::default()
    };

    let result = eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            Ok(Box::new(PrintWindow::new(cc, paths, current_page, collector))
                as Box<dyn eframe::App>)
        }),
    );
    if let Err(err) = result {
        eprintln!("打开打印窗口失败：{err:#}");
        std::process::exit(1);
    }
}

/// 开窗时的表单高度估计：彩色打印机多一条「色彩」选项
fn initial_rows_h() -> f32 {
    let printer = print::default_printer().unwrap_or_default();
    printform::BASE_ROWS_H
        + if print::supports_color(&printer) {
            printform::EXTRA_ROW_H
        } else {
            0.0
        }
}

/// 文件列表统一处理：去重 + 按文件名自然序（第2章 在 第10章 之前）
fn normalize(paths: &mut Vec<PathBuf>) {
    paths.sort_by(|a, b| crate::natural_cmp(&crate::file_label(a), &crate::file_label(b)));
    paths.dedup();
}

/// 文件列表占的高度（多文件才展开）
fn list_height(count: usize) -> f32 {
    if count > 1 {
        // 列表外框 12px 内边距 + 每行 30px，最多露 6 行，再多就在列表内部滚动，末尾留 10px
        34.0 + (count.min(6) as f32) * 30.0
    } else {
        0.0
    }
}

/// 配置区的实际高度：预览与表单左右并排，取两者更高的一边
fn content_height(rows_h: f32, count: usize) -> f32 {
    (rows_h + list_height(count)).max(printform::PREVIEW_H)
}

/// 窗口高度跟着文件数与表单行数走，单文件时不留下大块空白
fn window_height(rows_h: f32, count: usize) -> f32 {
    HEADER_H + CENTRAL_PAD + content_height(rows_h, count) + BOTTOM_H
}

/// 待打印的文件列表：多文件才画。
///
/// 列表高度跟着窗口走（`max_height` 是这一列能分给它的高度），最多露 14 行，
/// 再多就在框内滚动，不会把下面的设置项顶掉。
fn show_file_list(ui: &mut egui::Ui, paths: &[PathBuf], max_height: f32) {
    if paths.len() <= 1 {
        return;
    }
    egui::Frame::NONE
        .fill(theme::FIELD_BG)
        .stroke(egui::Stroke::new(1.0, theme::DIVIDER))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            let rows = ((max_height - 12.0) / 22.0).floor().clamp(2.0, 14.0);
            egui::ScrollArea::vertical()
                .max_height(rows * 22.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (index, path) in paths.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("{}.", index + 1))
                                    .size(12.0)
                                    .color(theme::TEXT_DISABLED),
                            );
                            ui.label(
                                egui::RichText::new(crate::file_label(path))
                                    .size(12.5)
                                    .color(TEXT),
                            );
                        });
                    }
                });
        });
    ui.add_space(10.0);
}

/// 打印进度（每帧推进一个文件，和阅读器里的批量打印同一个套路）
struct Run {
    engine: Option<Engine>,
    engine_error: Option<String>,
    index: usize,
    sheets: usize,
    failures: Vec<String>,
}

/// 打印结束后的结果
struct Report {
    sheets: usize,
    total: usize,
    failures: Vec<String>,
    since: Instant,
}

struct PrintWindow {
    paths: Vec<PathBuf>,
    form: PrintForm,
    /// 阅读器带过来的「当前页」（1 基），页面范围选「当前页」时打这一页
    current_page: usize,
    /// 上一帧量出来的表单自然高度，窗口高度靠它保持贴合
    rows_h: f32,
    /// 实测的标题栏高度
    header_h: f32,
    /// 实测的底部按钮条高度
    bottom_h: f32,
    /// 还允不允许自动改窗口尺寸（用户手动拖过之后就交给他）
    auto_size: bool,
    /// 上一次请求过的窗口内高
    requested_h: f32,
    /// 请求尺寸后等视口生效的帧数，避免把自己的改动误判成用户拖动
    settle: u8,
    run: Option<Run>,
    report: Option<Report>,
    /// 预览用的页面缩略图（左栏）
    preview: printform::Preview,
    /// 预览当前打开的那份文档，换文件/开打时释放
    preview_doc: Option<PdfDoc>,
    /// pdfium 引擎：预览要它，打印也复用它，只加载一次
    engine: Option<Engine>,
    engine_tried: bool,
    engine_error: Option<String>,
    /// 配置阶段持有：保证只有一个打印窗口，并让后来的进程只能排队
    collector: Option<Collector>,
    /// 下次扫队列的时间点
    next_scan: Instant,
}

impl PrintWindow {
    fn new(
        cc: &eframe::CreationContext<'_>,
        paths: Vec<PathBuf>,
        current_page: usize,
        collector: Collector,
    ) -> Self {
        crate::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        crate::icons::init(&cc.egui_ctx);

        let batch_count = paths.len();
        let batch = batch_count > 1;
        Self {
            form: PrintForm::new(batch, 1),
            paths,
            current_page,
            rows_h: initial_rows_h(),
            header_h: HEADER_H,
            bottom_h: BOTTOM_H,
            auto_size: true,
            requested_h: window_height(initial_rows_h(), batch_count),
            settle: 4,
            run: None,
            report: None,
            preview: printform::Preview::default(),
            preview_doc: None,
            engine: None,
            engine_tried: false,
            engine_error: None,
            collector: Some(collector),
            next_scan: Instant::now() + SCAN_INTERVAL,
        }
    }

    /// 用户自己拉过窗口吗：拉过就不再自动改高度，布局跟着他的手走
    fn track_resize(&mut self, ctx: &egui::Context) {
        if self.settle > 0 {
            self.settle -= 1;
            return;
        }
        let Some(inner) = ctx.input(|input| input.viewport().inner_rect) else {
            return;
        };
        if (inner.height() - self.requested_h).abs() > 3.0 {
            self.auto_size = false;
        }
    }

    /// 内容变了就把窗口调到「刚好够看」；用户手动调过尺寸后不再插手
    fn auto_fit(&mut self, ctx: &egui::Context, content: f32) {
        if !self.auto_size {
            return;
        }
        let needed = self.header_h + CENTRAL_PAD + content + self.bottom_h;
        if (needed - self.requested_h).abs() > 1.0 {
            self.requested_h = needed;
            self.settle = 4;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(WINDOW_WIDTH, needed)));
        }
    }

    /// 懒加载 pdfium：预览一打开就要用，失败也不影响后面报错
    fn ensure_engine(&mut self) {
        if self.engine.is_some() || self.engine_tried {
            return;
        }
        self.engine_tried = true;
        match Engine::load() {
            Ok(engine) => self.engine = Some(engine),
            Err(err) => self.engine_error = Some(format!("{err:#}")),
        }
    }

    /// 预览「这次要打的第一页」——多文件时预览列表里的第一个文件
    fn ensure_preview(&mut self, ctx: &egui::Context) {
        let first_page = self.form.first_page(self.current_page);
        let Some(path) = self.paths.first().cloned() else {
            return;
        };

        if self.preview_doc.as_ref().map(|doc| doc.path.as_path()) != Some(path.as_path()) {
            self.preview_doc = None;
            self.ensure_engine();
            if let Some(engine) = self.engine.as_ref() {
                self.preview_doc = engine.open(&path).ok();
            }
            self.preview.reset();
        }
        if let Some(doc) = self.preview_doc.as_ref() {
            self.preview.ensure(ctx, doc, first_page);
        }
    }

    /// 副标题只用来标出「要打哪个文件」；多文件时列表已经说明了，就不再写提示
    fn subtitle(&self) -> Option<String> {
        if self.paths.len() > 1 {
            return None;
        }
        self.paths.first().map(|path| crate::file_label(path))
    }

    fn scope(&self) -> FormScope {
        FormScope {
            batch: self.paths.len() > 1,
        }
    }

    /// 配置阶段扫队列：把后到的文件并进来（第二个进程走的就是这条路）
    fn scan_queue(&mut self, ctx: &egui::Context) {
        if self.run.is_some() || self.report.is_some() {
            return;
        }
        let now = Instant::now();
        if now < self.next_scan {
            ctx.request_repaint_after(self.next_scan - now);
            return;
        }
        self.next_scan = now + SCAN_INTERVAL;

        let incoming = drain_queue();
        if incoming.is_empty() {
            ctx.request_repaint_after(SCAN_INTERVAL);
            return;
        }

        let before = self.paths.len();
        for path in incoming {
            if !self.paths.contains(&path) {
                self.paths.push(path);
            }
        }
        if self.paths.len() != before {
            normalize(&mut self.paths);
            self.form = PrintForm::new(self.paths.len() > 1, 1);
            self.preview_doc = None;
            self.preview.reset();
            // 新文件会让文件列表变高，交给 auto_fit 去调窗口尺寸
        }
        ctx.request_repaint();
    }

    fn start(&mut self, ctx: &egui::Context) {
        if self.form.printer.trim().is_empty() {
            self.form.error =
                Some("没有可用打印机，请先在 Windows 设置里安装或连接打印机。".to_owned());
            return;
        }
        self.form.error = None;
        // 开打了就不再收新文件，同时放开互斥量，别挡住下一次打印
        self.collector = None;
        let _ = ctx;
        // 释放预览打开的文档句柄，别和打印抢文件
        self.preview_doc = None;

        // pdfium 是进程级单例：预览已经加载过就直接复用
        self.ensure_engine();
        let engine = self.engine.take();
        let engine_error = if engine.is_none() {
            self.engine_error
                .clone()
                .or_else(|| Some("pdfium 动态库未加载，无法打开 PDF".to_owned()))
        } else {
            None
        };

        self.run = Some(Run {
            engine,
            engine_error,
            index: 0,
            sheets: 0,
            failures: Vec::new(),
        });
    }

    /// 每帧调用：处理一个文件后请求重绘，界面不会假死
    fn tick(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.run.take() else {
            return;
        };

        if run.index >= self.paths.len() {
            self.report = Some(Report {
                sheets: run.sheets,
                total: self.paths.len(),
                failures: run.failures,
                since: Instant::now(),
            });
            return;
        }

        let path = self.paths[run.index].clone();
        let outcome = match (&run.engine, &run.engine_error) {
            (Some(engine), _) => engine.open(&path).and_then(|doc| {
                let (from, to) = self.form.resolve(doc.page_count, self.current_page);
                let job = print::PrintJob {
                    printer: self.form.printer.clone(),
                    copies: self.form.copies(),
                    from,
                    to,
                    scale: self.form.scale,
                    percent: self.form.percent(),
                    orientation: self.form.orientation,
                    color: self.form.color_mode(),
                };
                print::print(&doc, &job)
            }),
            (None, Some(message)) => Err(anyhow!("{message}")),
            (None, None) => Err(anyhow!("pdfium 动态库未加载，无法打开 PDF")),
        };

        match outcome {
            Ok(sheets) => run.sheets += sheets,
            Err(err) => run
                .failures
                .push(format!("{}：{err:#}", crate::file_label(&path))),
        }
        run.index += 1;

        self.run = Some(run);
        ctx.request_repaint();
    }

    fn show_header(&mut self, ui: &mut egui::Ui) {
        let subtitle = self.subtitle();
        let header = egui::Panel::top(egui::Id::new("print-header"))
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ui, |ui| {
                ui.label(egui::RichText::new("打印").size(18.0).strong().color(TEXT));
                if let Some(text) = subtitle {
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(text).size(12.0).color(TEXT_WEAK));
                }
            });
        self.header_h = header.response.rect.height();
    }

    /// 底部按钮条：配置阶段是「取消 / 打印」，打印完是「关闭」，打印中不放按钮
    fn show_bottom(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> FormAction {
        // 打印进行中：底部整条都不画，进度页面占满窗口
        if self.run.is_some() && self.report.is_none() {
            return FormAction::None;
        }

        let mut action = FormAction::None;
        let report = self.report.is_some();

        let bar = egui::Panel::bottom(egui::Id::new("print-buttons"))
            .frame(egui::Frame::NONE.fill(theme::SURFACE).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 8,
                bottom: 10,
            }))
            .show(ui, |ui| {
                ui.separator();
                ui.add_space(6.0);
                // 从右往左排：最右边是主按钮，和 Windows 对话框一致
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if report {
                        if theme::secondary_button(ui, "关闭").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    } else {
                        if theme::primary_button(ui, "打印").clicked() {
                            action = FormAction::Print;
                        }
                        ui.add_space(10.0);
                        if theme::secondary_button(ui, "取消").clicked() {
                            action = FormAction::Cancel;
                        }
                    }
                });
            });
        self.bottom_h = bar.response.rect.height();
        action
    }
}

impl eframe::App for PrintWindow {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // 后到的文件并进列表（配置阶段）
        self.scan_queue(&ctx);
        // 每帧推进一个文件
        self.tick(&ctx);

        self.show_header(ui);
        let action = self.show_bottom(&ctx, ui);
        self.track_resize(&ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ui, |ui| {
                if let Some(report) = &self.report {
                    let ok = report.failures.is_empty();
                    ui.add_space(6.0);
                    if ok {
                        ui.label(
                            egui::RichText::new(format!(
                                "已发送 {} 张纸到「{}」",
                                report.sheets, self.form.printer
                            ))
                            .size(14.0)
                            .color(TEXT),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(format!(
                                "成功 {}/{} 个文件，其余打印失败",
                                report.total.saturating_sub(report.failures.len()),
                                report.total
                            ))
                            .size(14.0)
                            .color(TEXT),
                        );
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .max_height(240.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for failure in &report.failures {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(0xC4, 0x2B, 0x1C),
                                        failure,
                                    );
                                }
                            });
                    }

                    // 成功时留一小会儿让人看清结果，再自动关窗
                    if ok {
                        let elapsed = report.since.elapsed();
                        if elapsed >= AUTO_CLOSE {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        } else {
                            ctx.request_repaint_after(AUTO_CLOSE - elapsed);
                        }
                    }
                    return;
                }

                if let Some(run) = &self.run {
                    let total = self.paths.len();
                    let position = (run.index + 1).min(total);
                    let name = self
                        .paths
                        .get(run.index)
                        .map(|path| crate::file_label(path))
                        .unwrap_or_default();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(format!("正在打印 {position}/{total}：{name}"))
                                .size(13.0)
                                .color(TEXT),
                        );
                    });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "已发送 {} 张 → {}",
                            run.sheets, self.form.printer
                        ))
                        .size(12.0)
                        .color(TEXT_WEAK),
                    );
                    ui.add_space(10.0);
                    ui.add(
                        egui::ProgressBar::new(position as f32 / total.max(1) as f32)
                            .desired_width(f32::INFINITY)
                            .show_percentage(),
                    );
                    ctx.request_repaint();
                    return;
                }

                // 配置阶段：左预览、右侧列表 + 表单
                self.ensure_preview(&ctx);
                // 表单自然高度用上一帧的实测值：色彩行出现、范围展开时会跟着变
                if self.form.natural_height() > 0.0 {
                    self.rows_h = self.form.natural_height();
                }
                let count = self.paths.len();
                let content = content_height(self.rows_h, count);
                // 内容变了就把窗口调到刚好够（用户手动拖过尺寸后不再插手）
                self.auto_fit(&ctx, content);

                // 窗口多大就用多大：预览吃掉剩余宽度和全部高度，表单列固定宽。
                // 窗口被拖得比内容还小时整块可滚动，按钮永远钉在窗口底部不会丢。
                let avail = ui.available_size();
                let height = avail.y.max(content);

                let scope = self.scope();
                let preview = &self.preview;
                let paths = &self.paths;
                let form = &mut self.form;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // 宽度在滚动区里量：需要竖向滚动条时会自动扣掉它的宽度
                        let row_w = ui.available_width();
                        let form_w = printform::FORM_W.min((row_w - COLUMN_GAP - 140.0).max(180.0));
                        let preview_w = (row_w - COLUMN_GAP - form_w).max(120.0);
                        ui.set_min_height(height);
                        ui.horizontal_top(|ui| {
                            // 两栏之间只用下面那个 add_space 控制间距，别叠加默认 item 间距
                            ui.spacing_mut().item_spacing.x = 0.0;
                            preview.show(ui, vec2(preview_w, height), form);
                            ui.add_space(COLUMN_GAP);
                            ui.allocate_ui_with_layout(
                                vec2(form_w, height),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(form_w);
                                    let list_max = (height * 0.45).max(66.0);
                                    show_file_list(ui, paths, list_max);
                                    form.ui(ui, &scope);
                                },
                            );
                        });
                    });
            });

        match action {
            FormAction::Print => self.start(&ctx),
            FormAction::Cancel => {
                // 取消时把还没打的文件从队列里丢掉，免得下次突然冒出来
                let _ = drain_queue();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            FormAction::None => {}
        }
    }
}

// ---------- 打印队列 ----------

/// 队列目录：`%LOCALAPPDATA%\rust-pdf-reader\print-queue`
fn queue_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rust-pdf-reader").join("print-queue")
}

/// 把本次进程拿到的文件写成一个队列文件
fn enqueue(files: &[PathBuf]) -> Result<()> {
    let dir = queue_dir();
    std::fs::create_dir_all(&dir)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = format!("{}-{stamp}.txt", std::process::id());
    let body = files
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(dir.join(name), body)?;
    Ok(())
}

/// 开窗前收一轮队列：一直收到「连续 `quiet` 没有新文件」为止（总超时 `max_wait`）
fn collect_all(quiet: Duration, max_wait: Duration) -> Vec<PathBuf> {
    let start = Instant::now();
    let mut last_change = Instant::now();
    let mut paths = Vec::new();

    loop {
        let batch = drain_queue();
        if batch.is_empty() {
            if last_change.elapsed() >= quiet {
                break;
            }
        } else {
            paths.extend(batch);
            last_change = Instant::now();
        }
        if start.elapsed() >= max_wait {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    paths
}

/// 收走队列里所有文件（读一个删一个）
fn drain_queue() -> Vec<PathBuf> {
    let dir = queue_dir();
    let mut paths = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return paths;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.extension().map(|ext| ext == "txt").unwrap_or(false) {
            continue;
        }
        // 上次崩溃留下的老队列文件不参与本次打印，免得突然打出不相干的东西
        let stale = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.elapsed().ok())
            .map(|age| age > QUEUE_STALE)
            .unwrap_or(false);

        if !stale {
            if let Ok(text) = std::fs::read_to_string(&path) {
                for line in text.lines() {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let candidate = PathBuf::from(line);
                    if candidate.is_file() {
                        paths.push(candidate);
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&path);
    }
    paths
}

/// 「汇总者」身份：靠命名互斥量保证同一时刻只有一个打印窗口。
///
/// 互斥量随进程结束自动释放，不会像锁文件那样在崩溃后留下死锁。
struct Collector {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl Collector {
    #[cfg(windows)]
    fn acquire() -> Option<Self> {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        let name: Vec<u16> = "Local\\XiuduBatchPrint\0".encode_utf16().collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            // 拿不到互斥量时直接用本进程的文件，别把打印功能搞没了
            return Some(Self { handle });
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
            return None;
        }
        Some(Self { handle })
    }

    #[cfg(not(windows))]
    fn acquire() -> Option<Self> {
        Some(Self {})
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}
