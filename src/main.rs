//! 绣读 · 一个用 Rust 写的桌面 PDF 阅读器
//!
//! 分工：
//! - `engine`：pdfium 绑定，负责栅格化、文本检索、书签
//! - `prefs`：偏好持久化（上次文件、页码、主题、最近打开）
//! - 本文件：egui 界面与交互（工具栏、目录/搜索侧栏、画布绘制、快捷键）

mod engine;
mod icons;
mod prefs;
mod print;
mod theme;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Key, Layout, Margin, Rect, Sense, TextureOptions, Vec2,
    pos2, vec2,
};
use engine::{Engine, PdfDoc, SearchHit};
use theme::{Icon, TEXT, TEXT_WEAK};

const APP_TITLE: &str = "绣读 · Rust PDF 阅读器";
const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 8.0;
/// 滚轮累积超过该阈值才翻页，避免触控板轻微滑动就跳页
const SCROLL_TURN_THRESHOLD: f32 = 60.0;
/// 两次自动翻页的最小间隔
const TURN_COOLDOWN: Duration = Duration::from_millis(220);
/// 缩放后延迟栅格化，避免连续滚轮时每帧都重渲
const RENDER_DEBOUNCE: Duration = Duration::from_millis(90);

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();

    // 无界面模式：rust-pdf-reader --render <pdf> <out.png> [页码]
    if args.len() > 1 && args[1] == "--render" {
        if let Err(err) = render_to_png(&args) {
            eprintln!("渲染失败：{err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }

    // 自检模式：rust-pdf-reader --info <pdf> [关键词]
    if args.len() > 1 && args[1] == "--info" {
        if let Err(err) = print_info(&args) {
            eprintln!("读取失败：{err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1240.0, 840.0])
            .with_min_inner_size([860.0, 560.0])
            .with_title(APP_TITLE),
        ..Default::default()
    };

    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(ReaderApp::new(cc)) as Box<dyn eframe::App>)),
    )
}

/// 命令行渲染：用于自测 pdfium 是否工作正常，也可以当作「PDF 转 PNG」小工具
fn render_to_png(args: &[String]) -> Result<()> {
    let input = args
        .get(2)
        .context("用法：--render <input.pdf> <out.png> [页码]")?;
    let output = args
        .get(3)
        .context("用法：--render <input.pdf> <out.png> [页码]")?;
    let page: usize = args.get(4).and_then(|value| value.parse().ok()).unwrap_or(1);

    let engine = Engine::load()?;
    let doc = engine.open(Path::new(input))?;
    let index = page.saturating_sub(1).min(doc.page_count - 1);
    let (pw, ph) = doc.page_size(index);

    let rendered = doc.render(index, [pw * 2.0, ph * 2.0])?;
    let image = image::RgbaImage::from_raw(
        rendered.width_px as u32,
        rendered.height_px as u32,
        rendered.rgba,
    )
    .ok_or_else(|| anyhow!("渲染结果的像素数据长度不匹配"))?;

    image
        .save(output)
        .with_context(|| format!("写入图片失败：{output}"))?;

    println!(
        "已渲染第 {} 页 → {}（{}×{}）",
        index + 1,
        output,
        rendered.width_px,
        rendered.height_px
    );
    Ok(())
}

/// 命令行自检：打印页数、页面尺寸、书签与关键词命中，便于确认解析链路正常
fn print_info(args: &[String]) -> Result<()> {
    let input = args.get(2).context("用法：--info <input.pdf> [关键词]")?;
    let keyword = args.get(3);

    let engine = Engine::load()?;
    let doc = engine.open(Path::new(input))?;

    println!("文件：{}", doc.path.display());
    println!("页数：{}", doc.page_count);
    let (width, height) = doc.page_size(0);
    println!("首页尺寸：{width:.1} × {height:.1} pt");

    println!("书签：{} 条", doc.outline.len());
    for entry in doc.outline.iter().take(20) {
        let page = entry
            .page
            .map(|index| (index + 1).to_string())
            .unwrap_or_else(|| "-".to_owned());
        println!(
            "  {:width$}{}  → 第 {} 页",
            "",
            entry.title,
            page,
            width = entry.depth * 2
        );
    }

    if let Some(keyword) = keyword {
        let hits = doc.search(keyword)?;
        println!("搜索「{keyword}」：命中 {} 处", hits.len());
        for hit in hits.iter().take(5) {
            println!("  第 {} 页：{}", hit.page + 1, hit.text);
        }
    }

    let text = doc.page_text(0)?;
    println!("首页文本长度：{} 字符", text.chars().count());
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZoomMode {    Manual,
    FitWidth,
    FitPage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SidebarTab {
    Outline,
    Search,
    /// 当前文件夹里的 PDF 列表（可多选、右键批量打印）
    Files,
}

#[derive(Clone)]
enum Action {
    Open,
    PrevPage,
    NextPage,
    FirstPage,
    LastPage,
    GotoPageInput,
    GotoPage(usize),
    GotoHit(usize),
    ZoomIn,
    ZoomOut,
    ActualSize,
    FitWidth,
    FitPage,
    ToggleSidebar,
    ToggleFiles,
    ToggleSearch,
    RunSearch,
    ExportPage,
    Print,
    CopyPageText,
    Quit,
}

struct PageTexture {
    page: usize,
    /// 上次请求的渲染像素尺寸，用于判断是否需要重渲（实际纹理可能被引擎等比收缩）
    requested: [i32; 2],
    handle: egui::TextureHandle,
}

/// 打印页面（自研，不走系统打印对话框）里的页码范围选项
#[derive(Clone, Copy, PartialEq, Eq)]
enum PrintRangeMode {
    All,
    CurrentPage,
    Custom,
}

/// 这次打印针对谁：当前打开的文档，还是文件列表里多选的一批文件
#[derive(Clone, PartialEq, Eq)]
enum PrintTarget {
    Document,
    Batch(Vec<PathBuf>),
}

/// 自研打印页面的全部状态
struct PrintDialog {
    open: bool,
    target: PrintTarget,
    /// 打印机名字列表（本机 + 网络），第一次打开对话框时枚举
    printers: Vec<String>,
    printer: String,
    copies: String,
    range: PrintRangeMode,
    from: String,
    to: String,
    scale: print::Scale,
    error: Option<String>,
}

impl Default for PrintDialog {
    fn default() -> Self {
        Self {
            open: false,
            target: PrintTarget::Document,
            printers: Vec::new(),
            printer: String::new(),
            copies: "1".to_owned(),
            range: PrintRangeMode::All,
            from: "1".to_owned(),
            to: String::new(),
            scale: print::Scale::FitPage,
            error: None,
        }
    }
}

/// 侧栏「文件」页签：一个文件夹里的 PDF，支持多选
#[derive(Default)]
struct FileBrowser {
    folder: Option<PathBuf>,
    entries: Vec<PathBuf>,
    /// 与 `entries` 等长，标记每行是否被选中
    selected: Vec<bool>,
    /// Shift 区间选择的锚点
    anchor: Option<usize>,
}

impl FileBrowser {
    fn load(&mut self, folder: PathBuf) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&folder)
            .map(|read_dir| {
                read_dir
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.path())
                    .filter(|path| path.is_file() && is_pdf(path))
                    .collect()
            })
            .unwrap_or_default();
        // 按文件名自然排序，批量打印也照这个顺序走
        entries.sort_by(|a, b| natural_cmp(&file_label(a), &file_label(b)));

        self.selected = vec![false; entries.len()];
        self.entries = entries;
        self.anchor = None;
        self.folder = Some(folder);
    }
}

/// 批量打印任务：每帧推进一个文件，避免一次性卡死界面
struct BatchPrint {
    paths: Vec<PathBuf>,
    printer: String,
    copies: u16,
    scale: print::Scale,
    range: PrintRangeMode,
    /// 自定义范围的原始输入（实际页码按每个文件自己的页数裁剪）
    from: usize,
    to: usize,
    index: usize,
    sheets: usize,
    failures: Vec<String>,
}

struct ReaderApp {
    engine: Option<Engine>,
    doc: Option<PdfDoc>,

    page: usize,
    page_input: String,
    zoom: f32,
    zoom_mode: ZoomMode,
    pan: Vec2,
    pending_pan_reset: bool,
    tex: Option<PageTexture>,
    failed_render: Option<(usize, [i32; 2])>,
    render_delay_until: Option<Instant>,
    render_ms: Option<f32>,

    scroll_accum: f32,
    last_turn: Instant,

    sidebar_open: bool,
    sidebar_tab: SidebarTab,
    search_query: String,
    hits: Vec<SearchHit>,
    hit_index: Option<usize>,
    focus_search: bool,

    prefs: prefs::Prefs,
    status: String,
    error: Option<String>,
    pending_copy: Option<String>,
    pending_title: Option<String>,

    print_dialog: PrintDialog,
    files: FileBrowser,
    batch: Option<BatchPrint>,
}

impl ReaderApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);

        let prefs = prefs::Prefs::load();
        theme::apply(&cc.egui_ctx);
        // Windows 11 图标素材（.ico → 纹理），失败时自动回落到矢量图标
        icons::init(&cc.egui_ctx);

        let (engine, error) = match Engine::load() {
            Ok(engine) => (Some(engine), None),
            Err(err) => (None, Some(format!("{err:#}"))),
        };

        let mut app = Self {
            engine,
            doc: None,
            page: 0,
            page_input: "1".to_owned(),
            zoom: 1.0,
            zoom_mode: ZoomMode::FitWidth,
            pan: Vec2::ZERO,
            pending_pan_reset: true,
            tex: None,
            failed_render: None,
            render_delay_until: None,
            render_ms: None,
            scroll_accum: 0.0,
            last_turn: Instant::now(),
            sidebar_open: false,
            sidebar_tab: SidebarTab::Outline,
            search_query: String::new(),
            hits: Vec::new(),
            hit_index: None,
            focus_search: false,
            prefs,
            status: "拖入一个 PDF，或点左上角「打开」".to_owned(),
            error,
            pending_copy: None,
            pending_title: None,
            print_dialog: PrintDialog::default(),
            files: FileBrowser::default(),
            batch: None,
        };

        // 命令行传入的 PDF 优先，其次恢复上次阅读的文件与页码
        let cli_file = std::env::args()
            .nth(1)
            .filter(|arg| !arg.starts_with("--"))
            .map(PathBuf::from)
            .filter(|path| path.is_file());

        if let Some(path) = cli_file {
            app.open_path(path);
        } else if let Some(path) = app.prefs.last_file.clone() {
            if path.is_file() {
                app.open_path(path);
            }
        }

        // 恢复上次浏览的 PDF 文件夹（侧栏「文件」页签）
        if let Some(folder) = app.prefs.last_folder.clone() {
            if folder.is_dir() {
                app.files.load(folder);
            }
        }

        app
    }

    fn page_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |doc| doc.page_count)
    }

    fn open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF 文档", &["pdf"])
            .pick_file()
        {
            self.open_path(path);
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        let Some(engine) = self.engine.as_ref() else {
            self.error = Some("pdfium 动态库未加载，无法打开文件。".to_owned());
            return;
        };

        match engine.open(&path) {
            Ok(doc) => {
                let restore_page = self.prefs.last_file.as_deref() == Some(path.as_path());
                let page_count = doc.page_count;
                let mut page = if restore_page { self.prefs.last_page } else { 0 };
                page = page.min(page_count.saturating_sub(1));

                self.page = page;
                self.page_input = (page + 1).to_string();
                self.doc = Some(doc);
                self.tex = None;
                self.failed_render = None;
                self.render_delay_until = None;
                self.render_ms = None;
                self.pan = Vec2::ZERO;
                self.pending_pan_reset = true;
                self.scroll_accum = 0.0;
                self.hits.clear();
                self.hit_index = None;
                self.error = None;

                self.prefs.remember_open(&path);
                self.prefs.last_page = page;
                self.prefs.save();

                self.status = format!("{} · {page_count} 页", file_label(&path));
                self.pending_title = Some(format!("{} — {APP_TITLE}", file_label(&path)));
            }
            Err(err) => {
                self.error = Some(format!("{err:#}"));
            }
        }
    }

    fn goto_page(&mut self, index: usize) {
        let count = self.page_count();
        if count == 0 {
            return;
        }
        let index = index.min(count - 1);
        if index == self.page {
            return;
        }
        self.page = index;
        self.page_input = (index + 1).to_string();
        self.pan = Vec2::ZERO;
        self.pending_pan_reset = true;
        self.scroll_accum = 0.0;
        self.prefs.last_page = index;
        self.prefs.save();
    }

    fn next_page(&mut self) {
        let count = self.page_count();
        if count > 0 && self.page + 1 < count {
            self.goto_page(self.page + 1);
        }
    }

    fn prev_page(&mut self) {
        if self.page > 0 {
            self.goto_page(self.page - 1);
        }
    }

    fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.zoom_mode = ZoomMode::Manual;
        self.pending_pan_reset = true;
        self.render_delay_until = Some(Instant::now() + RENDER_DEBOUNCE);
    }

    fn run_search(&mut self, ctx: &egui::Context) {
        let query = self.search_query.trim().to_owned();
        if query.is_empty() {
            self.hits.clear();
            self.hit_index = None;
            return;
        }
        let Some(doc) = self.doc.as_ref() else {
            return;
        };

        ctx.set_cursor_icon(egui::CursorIcon::Wait);
        match doc.search(&query) {
            Ok(hits) => {
                let count = hits.len();
                self.hits = hits;
                self.hit_index = if count == 0 { None } else { Some(0) };
                self.status = if count == 0 {
                    format!("没有找到「{query}」")
                } else {
                    format!("「{query}」命中 {count} 处")
                };
                self.sidebar_open = true;
                self.sidebar_tab = SidebarTab::Search;
                if let Some(first) = self.hits.first().map(|hit| hit.page) {
                    self.goto_page(first);
                }
            }
            Err(err) => {
                self.error = Some(format!("{err:#}"));
            }
        }
    }

    fn export_page(&mut self) {
        let default_name = format!("第{}页.png", self.page + 1);
        let Some(doc) = self.doc.as_ref() else {
            return;
        };
        let Some(target) = rfd::FileDialog::new()
            .add_filter("PNG 图片", &["png"])
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };

        let (pw, ph) = doc.page_size(self.page);
        let result = doc.render(self.page, [pw * 2.0, ph * 2.0]).and_then(|rendered| {
            let image = image::RgbaImage::from_raw(
                rendered.width_px as u32,
                rendered.height_px as u32,
                rendered.rgba,
            )
            .ok_or_else(|| anyhow!("像素数据长度不匹配"))?;
            image
                .save(&target)
                .with_context(|| format!("写入图片失败：{}", target.display()))?;
            Ok(())
        });

        self.status = match result {
            Ok(()) => format!("已导出第 {} 页 → {}", self.page + 1, target.display()),
            Err(err) => {
                self.error = Some(format!("{err:#}"));
                "导出失败".to_owned()
            }
        };
    }

    /// 打开自研打印页面（不再调系统打印对话框）
    fn open_print_dialog(&mut self, target: PrintTarget) {
        let doc_pages = self.page_count();
        let dialog = &mut self.print_dialog;

        if dialog.printers.is_empty() {
            dialog.printers = print::printers();
        }
        if dialog.printer.is_empty() {
            dialog.printer = print::default_printer()
                .or_else(|| dialog.printers.first().cloned())
                .unwrap_or_default();
        }

        // 每次打开都回到「全部页」，自定义输入框按当前文档预填
        dialog.range = PrintRangeMode::All;
        dialog.from = "1".to_owned();
        dialog.to = match &target {
            PrintTarget::Document => doc_pages.max(1).to_string(),
            // 批量打印时留空 = 每个文件都打到最后一页
            PrintTarget::Batch(_) => String::new(),
        };
        dialog.target = target;
        dialog.error = None;
        dialog.open = true;
    }

    /// 自研打印页面：打印机、份数、页码范围、缩放全在应用内选
    fn show_print_dialog(&mut self, ctx: &egui::Context) {
        if !self.print_dialog.open {
            return;
        }

        let current_page = self.page + 1;
        let doc_pages = self.page_count().max(1);
        let target = self.print_dialog.target.clone();
        let subtitle = match &target {
            PrintTarget::Document => self
                .doc
                .as_ref()
                .map(|doc| format!("{} · 共 {} 页", file_label(&doc.path), doc.page_count))
                .unwrap_or_else(|| "当前文档".to_owned()),
            PrintTarget::Batch(paths) => {
                format!("批量打印 {} 个文件 · 按文件名顺序输出", paths.len())
            }
        };
        let batch_mode = matches!(target, PrintTarget::Batch(_));

        let mut print_now = false;
        let mut cancel = false;

        let modal = egui::Modal::new(egui::Id::new("print-dialog")).show(ctx, |ui| {
            ui.set_width(440.0);
            let dialog = &mut self.print_dialog;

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

            ui.label(egui::RichText::new("打印").size(18.0).strong().color(TEXT));
            ui.add_space(2.0);
            ui.label(egui::RichText::new(subtitle).size(12.0).color(TEXT_WEAK));
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);

            // 打印机
            ui.horizontal(|ui| {
                field_label(ui, "打印机");
                let selected = if dialog.printer.is_empty() {
                    "（未检测到打印机）".to_owned()
                } else {
                    dialog.printer.clone()
                };
                egui::ComboBox::from_id_salt("print-printer")
                    .width(300.0)
                    .selected_text(truncate(&selected, 32))
                    .show_ui(ui, |ui| {
                        if dialog.printers.is_empty() {
                            ui.weak("未检测到可用打印机");
                        }
                        for index in 0..dialog.printers.len() {
                            let name = dialog.printers[index].clone();
                            if ui
                                .selectable_label(dialog.printer == name, &name)
                                .clicked()
                            {
                                dialog.printer = name.clone();
                            }
                        }
                    });
            });

            // 份数
            ui.horizontal(|ui| {
                field_label(ui, "份数");
                theme::field(ui, 52.0, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.copies)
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
                ui.radio_value(&mut dialog.range, PrintRangeMode::All, "全部");
                if !batch_mode {
                    ui.radio_value(
                        &mut dialog.range,
                        PrintRangeMode::CurrentPage,
                        format!("当前页（{current_page}）"),
                    );
                }
                ui.radio_value(&mut dialog.range, PrintRangeMode::Custom, "自定义");
            });
            if dialog.range == PrintRangeMode::Custom {
                ui.horizontal(|ui| {
                    ui.add_space(62.0);
                    ui.label("第");
                    theme::field(ui, 46.0, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut dialog.from)
                                .frame(egui::Frame::NONE)
                                .horizontal_align(Align::Center)
                                .desired_width(46.0),
                        );
                    });
                    ui.label("页 到 第");
                    theme::field(ui, 46.0, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut dialog.to)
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
                ui.radio_value(&mut dialog.scale, print::Scale::FitPage, "适合页面");
                ui.radio_value(&mut dialog.scale, print::Scale::Actual, "实际大小 1:1");
            });

            ui.add_space(10.0);

            // 汇总
            let copies = parse_copies(&dialog.copies);
            let summary = if batch_mode {
                let count = match &dialog.target {
                    PrintTarget::Batch(paths) => paths.len(),
                    PrintTarget::Document => 0,
                };
                format!("将按文件名顺序打印 {count} 个文件，每个 {copies} 份")
            } else {
                let (from, to) = resolve_range(
                    dialog.range,
                    &dialog.from,
                    &dialog.to,
                    current_page,
                    doc_pages,
                );
                let pages = to.saturating_sub(from) + 1;
                format!("将输出第 {from}-{to} 页 · {pages} 页 × {copies} 份 = {} 张", pages * copies as usize)
            };
            ui.label(egui::RichText::new(summary).size(12.0).color(TEXT_WEAK));

            if let Some(message) = &dialog.error {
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
                    cancel = true;
                }
                if theme::primary_button(ui, "打印").clicked() {
                    print_now = true;
                }
            });
        });

        if modal.should_close() {
            cancel = true;
        }
        if cancel {
            self.print_dialog.open = false;
        }
        if print_now {
            self.start_print();
        }
    }

    /// 打印页面点了「打印」：校验表单，然后把任务交给单文档打印或批量队列
    fn start_print(&mut self) {
        let printer = self.print_dialog.printer.trim().to_owned();
        let copies = parse_copies(&self.print_dialog.copies);
        let scale = self.print_dialog.scale;
        let range_mode = self.print_dialog.range;
        let range_from = self.print_dialog.from.clone();
        let range_to = self.print_dialog.to.clone();
        let target = self.print_dialog.target.clone();
        let current_page = self.page + 1;

        if printer.is_empty() {
            self.print_dialog.error =
                Some("没有可用打印机，请先在 Windows 设置里安装或连接打印机。".to_owned());
            return;
        }

        match target {
            PrintTarget::Document => {
                let page_count = self.page_count();
                if page_count == 0 {
                    self.print_dialog.error = Some("先打开一个 PDF 再打印".to_owned());
                    return;
                }
                let (from, to) =
                    resolve_range(range_mode, &range_from, &range_to, current_page, page_count);
                let job = print::PrintJob {
                    printer: printer.clone(),
                    copies,
                    from,
                    to,
                    scale,
                };
                self.print_dialog.open = false;
                self.print_dialog.error = None;
                self.status = format!("正在打印第 {from}-{to} 页 × {copies} 份 → {printer}");

                let outcome = self.doc.as_ref().map(|doc| print::print(doc, &job));
                match outcome {
                    Some(Ok(sheets)) => {
                        self.status = format!("已发送 {sheets} 张 → {printer}");
                    }
                    Some(Err(err)) => {
                        self.status = "打印失败".to_owned();
                        self.error = Some(format!("{err:#}"));
                    }
                    None => {}
                }
            }
            PrintTarget::Batch(paths) => {
                if paths.is_empty() {
                    self.print_dialog.error = Some("没有选中任何 PDF".to_owned());
                    return;
                }
                let (from, to) =
                    resolve_range(range_mode, &range_from, &range_to, current_page, BATCH_PAGE_CAP);
                let total = paths.len();
                self.print_dialog.open = false;
                self.print_dialog.error = None;
                self.status = format!("批量打印：准备 {total} 个文件 → {printer}");
                self.batch = Some(BatchPrint {
                    paths,
                    printer: printer.clone(),
                    copies,
                    scale,
                    range: range_mode,
                    from,
                    to,
                    index: 0,
                    sheets: 0,
                    failures: Vec::new(),
                });
            }
        }
    }

    /// 批量打印：每帧推进一个文件，按文件名顺序输出，不阻塞界面
    fn tick_batch(&mut self, ctx: &egui::Context) {
        let Some(mut batch) = self.batch.take() else {
            return;
        };

        if batch.index >= batch.paths.len() {
            let total = batch.paths.len();
            let sheets = batch.sheets;
            let failures = batch.failures;
            self.status = if failures.is_empty() {
                format!("批量打印完成：{total} 个文件，共 {sheets} 张 → {}", batch.printer)
            } else {
                format!(
                    "批量打印完成：成功 {}/{} 个文件",
                    total.saturating_sub(failures.len()),
                    total
                )
            };
            if !failures.is_empty() {
                self.error = Some(failures.join("\n"));
            }
            return;
        }

        let path = batch.paths[batch.index].clone();
        let position = batch.index + 1;
        let total = batch.paths.len();
        self.status = format!("批量打印 {position}/{total}：{}", file_label(&path));

        let outcome = match self.engine.as_ref() {
            None => Err(anyhow!("pdfium 动态库未加载，无法打开文件")),
            Some(engine) => match engine.open(&path) {
                Ok(doc) => {
                    let (from, to) = resolve_batch_range(&batch, doc.page_count);
                    let job = print::PrintJob {
                        printer: batch.printer.clone(),
                        copies: batch.copies,
                        from,
                        to,
                        scale: batch.scale,
                    };
                    print::print(&doc, &job)
                }
                Err(err) => Err(err),
            },
        };

        match outcome {
            Ok(sheets) => batch.sheets += sheets,
            Err(err) => batch.failures.push(format!("{}：{err:#}", file_label(&path))),
        }
        batch.index += 1;
        self.batch = Some(batch);
        ctx.request_repaint();
    }

    fn handle(&mut self, action: Action, ctx: &egui::Context) {        match action {
            Action::Open => self.open_dialog(),
            Action::PrevPage => self.prev_page(),
            Action::NextPage => self.next_page(),
            Action::FirstPage => self.goto_page(0),
            Action::LastPage => {
                let last = self.page_count().saturating_sub(1);
                self.goto_page(last);
            }
            Action::GotoPageInput => {
                if let Ok(number) = self.page_input.trim().parse::<usize>() {
                    self.goto_page(number.saturating_sub(1));
                }
                self.page_input = (self.page + 1).to_string();
            }
            Action::GotoPage(index) => self.goto_page(index),
            Action::GotoHit(index) => {
                if let Some(hit) = self.hits.get(index) {
                    let page = hit.page;
                    self.hit_index = Some(index);
                    self.goto_page(page);
                }
            }
            Action::ZoomIn => self.set_zoom(self.zoom * 1.2),
            Action::ZoomOut => self.set_zoom(self.zoom / 1.2),
            Action::ActualSize => self.set_zoom(1.0),
            Action::FitWidth => {
                self.zoom_mode = ZoomMode::FitWidth;
                self.pan = Vec2::ZERO;
                self.pending_pan_reset = true;
                self.tex = None;
                self.failed_render = None;
            }
            Action::FitPage => {
                self.zoom_mode = ZoomMode::FitPage;
                self.pan = Vec2::ZERO;
                self.pending_pan_reset = true;
                self.tex = None;
                self.failed_render = None;
            }
            Action::ToggleSidebar => {
                self.sidebar_open = !self.sidebar_open;
            }
            Action::ToggleFiles => {
                if self.sidebar_open && self.sidebar_tab == SidebarTab::Files {
                    self.sidebar_open = false;
                } else {
                    self.sidebar_open = true;
                    self.sidebar_tab = SidebarTab::Files;
                }
            }
            Action::ToggleSearch => {
                if self.sidebar_open && self.sidebar_tab == SidebarTab::Search {
                    self.sidebar_open = false;
                } else {
                    self.sidebar_open = true;
                    self.sidebar_tab = SidebarTab::Search;
                    self.focus_search = true;
                }
            }
            Action::RunSearch => self.run_search(ctx),
            Action::ExportPage => self.export_page(),
            Action::Print => self.open_print_dialog(PrintTarget::Document),
            Action::CopyPageText => {
                if let Some(doc) = self.doc.as_ref() {
                    match doc.page_text(self.page) {
                        Ok(text) => {
                            let count = text.chars().count();
                            self.pending_copy = Some(text);
                            self.status = format!("已复制第 {} 页文字（{count} 字符）", self.page + 1);
                        }
                        Err(err) => self.error = Some(format!("{err:#}")),
                    }
                }
            }
            Action::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let mut action: Option<Action> = None;

        ctx.input(|input| {
            let command = input.modifiers.command;

            if command && input.key_pressed(Key::O) {
                action = Some(Action::Open);
            }
            if command && input.key_pressed(Key::F) {
                action = Some(Action::ToggleSearch);
            }
            if command && input.key_pressed(Key::Q) {
                action = Some(Action::Quit);
            }
            if command && input.key_pressed(Key::P) {
                action = Some(Action::Print);
            }

            if !typing {
                if command && input.key_pressed(Key::C) {
                    action = Some(Action::CopyPageText);
                }
                if command && input.key_pressed(Key::E) {
                    action = Some(Action::ExportPage);
                }
                if input.key_pressed(Key::ArrowRight)
                    || input.key_pressed(Key::PageDown)
                    || input.key_pressed(Key::Space)
                {
                    action = Some(Action::NextPage);
                }
                if input.key_pressed(Key::ArrowLeft) || input.key_pressed(Key::PageUp) {
                    action = Some(Action::PrevPage);
                }
                if input.key_pressed(Key::Home) {
                    action = Some(Action::FirstPage);
                }
                if input.key_pressed(Key::End) {
                    action = Some(Action::LastPage);
                }
                if input.key_pressed(Key::Equals) || input.key_pressed(Key::Plus) {
                    action = Some(Action::ZoomIn);
                }
                if input.key_pressed(Key::Minus) {
                    action = Some(Action::ZoomOut);
                }
                if input.key_pressed(Key::Num0) {
                    action = Some(Action::FitWidth);
                }
                if input.key_pressed(Key::Num1) {
                    action = Some(Action::ActualSize);
                }
                if input.key_pressed(Key::Escape) && self.sidebar_open {
                    action = Some(Action::ToggleSidebar);
                }
            }
        });

        if let Some(action) = action {
            self.handle(action, ctx);
        }
    }

    fn show_toolbar(&mut self, ui: &mut egui::Ui) {
        let mut action: Option<Action> = None;

        egui::Panel::top(egui::Id::new("toolbar"))
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if theme::icon_button(ui, Icon::Folder)
                        .on_hover_text("打开 PDF（Ctrl+O）")
                        .clicked()
                    {
                        action = Some(Action::Open);
                    }

                    theme::divider(ui);

                    let has_doc = self.doc.is_some();
                    ui.add_enabled_ui(has_doc, |ui| {
                        if theme::icon_button(ui, Icon::ChevronLeft)
                            .on_hover_text("上一页（← / PageUp）")
                            .clicked()
                        {
                            action = Some(Action::PrevPage);
                        }

                        theme::field(ui, 34.0, |ui| {
                            let response = ui.add(
                                egui::TextEdit::singleline(&mut self.page_input)
                                    .frame(egui::Frame::NONE)
                                    .horizontal_align(Align::Center)
                                    .desired_width(34.0),
                            );
                            if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                action = Some(Action::GotoPageInput);
                            }
                        });

                        ui.label(
                            egui::RichText::new(format!("/ {}", self.page_count()))
                                .color(TEXT_WEAK),
                        );

                        if theme::icon_button(ui, Icon::ChevronRight)
                            .on_hover_text("下一页（→ / PageDown / 空格）")
                            .clicked()
                        {
                            action = Some(Action::NextPage);
                        }

                        theme::divider(ui);

                        if theme::icon_button(ui, Icon::Minus)
                            .on_hover_text("缩小（-）")
                            .clicked()
                        {
                            action = Some(Action::ZoomOut);
                        }
                        ui.add_sized(
                            vec2(46.0, 22.0),
                            egui::Label::new(
                                egui::RichText::new(format!("{:.0}%", self.zoom * 100.0))
                                    .color(TEXT_WEAK)
                                    .small(),
                            )
                            .selectable(false),
                        );
                        if theme::icon_button(ui, Icon::Plus)
                            .on_hover_text("放大（+）")
                            .clicked()
                        {
                            action = Some(Action::ZoomIn);
                        }

                        if theme::icon_toggle(
                            ui,
                            Icon::FitWidth,
                            self.zoom_mode == ZoomMode::FitWidth,
                        )
                        .on_hover_text("适宽（Ctrl+0）")
                        .clicked()
                        {
                            action = Some(Action::FitWidth);
                        }
                        if theme::icon_toggle(ui, Icon::FitPage, self.zoom_mode == ZoomMode::FitPage)
                            .on_hover_text("整页显示")
                            .clicked()
                        {
                            action = Some(Action::FitPage);
                        }
                        if theme::icon_button(ui, Icon::ActualSize)
                            .on_hover_text("实际大小 1:1（Ctrl+1）")
                            .clicked()
                        {
                            action = Some(Action::ActualSize);
                        }

                        theme::divider(ui);

                        if theme::icon_toggle(ui, Icon::List, self.sidebar_open)
                            .on_hover_text("书签目录 / 搜索结果")
                            .clicked()
                        {
                            action = Some(Action::ToggleSidebar);
                        }
                    });

                    // 文件列表：在文件夹里多选 PDF，右键批量打印（不依赖已打开的文档）
                    if theme::icon_toggle(
                        ui,
                        Icon::Files,
                        self.sidebar_open && self.sidebar_tab == SidebarTab::Files,
                    )
                    .on_hover_text("PDF 文件夹：多选后右键批量打印")
                    .clicked()
                    {
                        action = Some(Action::ToggleFiles);
                    }

                    // 右侧：搜索框 + 夜间反色
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // RTL 布局下先加的项贴右边，所以顺序是「反色 | 放大镜 | 输入框」
                        theme::field(ui, 168.0, |ui| {
                            let response = ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .frame(egui::Frame::NONE)
                                    .hint_text("搜索全文")
                                    .desired_width(168.0),
                            );
                            if self.focus_search {
                                response.request_focus();
                                self.focus_search = false;
                            }
                            if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                action = Some(Action::RunSearch);
                            }
                        });

                        if theme::icon_button(ui, Icon::Search)
                            .on_hover_text("搜索全文（Ctrl+F）")
                            .clicked()
                        {
                            action = Some(Action::RunSearch);
                        }

                        if theme::icon_toggle(ui, Icon::Contrast, self.prefs.invert)
                            .on_hover_text("夜间反色：页面黑底白字")
                            .clicked()
                        {
                            self.prefs.invert = !self.prefs.invert;
                            self.tex = None;
                            self.failed_render = None;
                            self.prefs.save();
                        }

                        theme::divider(ui);

                        if theme::icon_button(ui, Icon::Export)
                            .on_hover_text("导出当前页为 PNG（Ctrl+E）")
                            .clicked()
                        {
                            action = Some(Action::ExportPage);
                        }

                        if theme::icon_button(ui, Icon::Print)
                            .on_hover_text("打印（Ctrl+P，应用内置打印页面）")
                            .clicked()
                        {
                            action = Some(Action::Print);
                        }
                    });
                });
            });

        if let Some(action) = action {
            self.handle(action, ui.ctx());
        }
    }

    fn show_error_banner(&mut self, ui: &mut egui::Ui) {
        let mut dismiss = false;
        egui::Panel::top(egui::Id::new("error-banner")).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(Color32::from_rgb(220, 80, 80), "⚠");
                ui.colored_label(
                    Color32::from_rgb(220, 80, 80),
                    self.error.as_deref().unwrap_or_default(),
                );
                if ui.small_button("知道了").clicked() {
                    dismiss = true;
                }
            });
        });
        if dismiss {
            self.error = None;
        }
    }

    fn show_sidebar(&mut self, ui: &mut egui::Ui) {
        if !self.sidebar_open {
            return;
        }

        let mut action: Option<Action> = None;
        let mut close = false;

        // 先取出展示所需数据，避免在面板闭包里与 &mut self 抢借用
        let outline: Vec<(String, Option<usize>, usize)> = self
            .doc
            .as_ref()
            .map(|doc| {
                doc.outline
                    .iter()
                    .map(|entry| (entry.title.clone(), entry.page, entry.depth))
                    .collect()
            })
            .unwrap_or_default();
        let hits: Vec<(usize, String)> = self
            .hits
            .iter()
            .map(|hit| (hit.page, hit.text.clone()))
            .collect();
        let selected_hit = self.hit_index;
        let mut tab = self.sidebar_tab;

        // 文件页签的数据也先拷出来，闭包里只改这些局部变量
        let entries = self.files.entries.clone();
        let folder = self.files.folder.clone();
        let mut selection = self.files.selected.clone();
        let mut anchor = self.files.anchor;
        let mut open_file: Option<PathBuf> = None;
        let mut batch_paths: Option<Vec<PathBuf>> = None;
        let mut pick_folder = false;
        let mut refresh_list = false;

        egui::Panel::left(egui::Id::new("sidebar"))
            .default_size(280.0)
            .size_range(200.0..=520.0)
            .resizable(true)
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(10, 8)),
            )
            .show(ui, |ui| {
                let current = self.sidebar_tab;
                ui.horizontal(|ui| {
                    for (tab_id, label) in [
                        (SidebarTab::Outline, "目录"),
                        (SidebarTab::Search, "搜索结果"),
                        (SidebarTab::Files, "文件"),
                    ] {
                        let selected = current == tab_id;
                        let text = egui::RichText::new(label)
                            .size(13.0)
                            .color(if selected { theme::ACCENT } else { TEXT_WEAK });
                        let response = ui.add(
                            egui::Button::new(text)
                                .fill(if selected {
                                    theme::ACCENT_SOFT
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(egui::CornerRadius::same(6))
                                .min_size(vec2(0.0, 26.0)),
                        );
                        if response.clicked() {
                            tab = tab_id;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_button(ui, Icon::Close)
                            .on_hover_text("关闭侧栏（Esc）")
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(2.0);
                ui.separator();

                match tab {
                    SidebarTab::Outline => {
                        if outline.is_empty() {
                            ui.add_space(12.0);
                            ui.weak("这个文档没有书签目录");
                        } else {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for (title, page, depth) in &outline {
                                        ui.horizontal(|ui| {
                                            ui.add_space(*depth as f32 * 12.0);
                                            let label = truncate(title, 42);
                                            if ui.selectable_label(false, label).clicked() {
                                                action = Some(Action::GotoPage(page.unwrap_or(0)));
                                            }
                                        });
                                    }
                                });
                        }
                    }
                    SidebarTab::Search => {
                        if hits.is_empty() {
                            ui.add_space(12.0);
                            ui.weak("输入关键词后按回车开始搜索");
                        } else {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for (index, (page, text)) in hits.iter().enumerate() {
                                        let selected = selected_hit == Some(index);
                                        let label =
                                            format!("第 {} 页 · {}", page + 1, truncate(text, 30));
                                        if ui.selectable_label(selected, label).clicked() {
                                            action = Some(Action::GotoHit(index));
                                        }
                                    }
                                });
                        }
                    }
                    SidebarTab::Files => {
                        ui.horizontal(|ui| {
                            let name = folder
                                .as_ref()
                                .map(|path| file_label(path))
                                .unwrap_or_else(|| "未选择文件夹".to_owned());
                            ui.label(
                                egui::RichText::new(truncate(&name, 16))
                                    .size(12.0)
                                    .color(TEXT_WEAK),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("选择文件夹").clicked() {
                                    pick_folder = true;
                                }
                            });
                        });

                        let picked = selection.iter().filter(|flag| **flag).count();
                        ui.label(
                            egui::RichText::new(format!("{} 个 PDF · 已选 {picked} 个", entries.len()))
                                .size(11.0)
                                .color(theme::TEXT_DISABLED),
                        );
                        ui.add_space(4.0);

                        if entries.is_empty() {
                            ui.add_space(10.0);
                            ui.weak("选一个文件夹，这里会按文件名列出其中的 PDF；多选后右键即可批量打印");
                            return;
                        }

                        // Ctrl+A 全选（只在文件页签生效）
                        if ui.input(|input| input.modifiers.command && input.key_pressed(Key::A)) {
                            for slot in selection.iter_mut() {
                                *slot = true;
                            }
                        }

                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (index, path) in entries.iter().enumerate() {
                                    let selected = selection.get(index).copied().unwrap_or(false);
                                    let response =
                                        ui.selectable_label(selected, truncate(&file_label(path), 34));

                                    if response.clicked() {
                                        let (ctrl, shift) = ui.input(|input| {
                                            (input.modifiers.command, input.modifiers.shift)
                                        });
                                        if shift {
                                            // Shift：从锚点到当前行整段选中（Ctrl+Shift 则叠加）
                                            let origin = anchor.unwrap_or(index);
                                            let (start, end) = (origin.min(index), origin.max(index));
                                            if !ctrl {
                                                for slot in selection.iter_mut() {
                                                    *slot = false;
                                                }
                                            }
                                            for slot in
                                                selection.iter_mut().take(end + 1).skip(start)
                                            {
                                                *slot = true;
                                            }
                                        } else if ctrl {
                                            // Ctrl：切换单行
                                            if let Some(slot) = selection.get_mut(index) {
                                                *slot = !*slot;
                                            }
                                            anchor = Some(index);
                                        } else {
                                            for slot in selection.iter_mut() {
                                                *slot = false;
                                            }
                                            if let Some(slot) = selection.get_mut(index) {
                                                *slot = true;
                                            }
                                            anchor = Some(index);
                                        }
                                    }

                                    if response.double_clicked() {
                                        open_file = Some(path.clone());
                                    }

                                    // 右键没选中的行：先把选区换成这一行，菜单里的「所选」才对得上
                                    if response.secondary_clicked() && !selected {
                                        for slot in selection.iter_mut() {
                                            *slot = false;
                                        }
                                        if let Some(slot) = selection.get_mut(index) {
                                            *slot = true;
                                        }
                                        anchor = Some(index);
                                    }

                                    response.context_menu(|ui| {
                                        if ui.button("打开").clicked() {
                                            open_file = Some(path.clone());
                                            ui.close();
                                        }

                                        let picked = selection.iter().filter(|flag| **flag).count();
                                        let label = if picked > 1 {
                                            format!("批量打印所选（{picked} 个 · 按文件名排序）")
                                        } else {
                                            "打印（按文件名排序）".to_owned()
                                        };
                                        if ui
                                            .add_enabled(picked > 0, egui::Button::new(label))
                                            .clicked()
                                        {
                                            let mut paths = Vec::new();
                                            for (slot_index, slot_path) in entries.iter().enumerate()
                                            {
                                                if selection
                                                    .get(slot_index)
                                                    .copied()
                                                    .unwrap_or(false)
                                                {
                                                    paths.push(slot_path.clone());
                                                }
                                            }
                                            batch_paths = Some(paths);
                                            ui.close();
                                        }

                                        ui.separator();
                                        if ui.button("全选").clicked() {
                                            for slot in selection.iter_mut() {
                                                *slot = true;
                                            }
                                            ui.close();
                                        }
                                        if ui.button("刷新列表").clicked() {
                                            refresh_list = true;
                                            ui.close();
                                        }
                                        if ui.button("选择文件夹…").clicked() {
                                            pick_folder = true;
                                            ui.close();
                                        }
                                    });
                                }
                            });
                    }
                }
            });

        self.sidebar_tab = tab;
        self.files.selected = selection;
        self.files.anchor = anchor;

        if pick_folder {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                self.files.load(dir.clone());
                self.prefs.last_folder = Some(dir);
                self.prefs.save();
                self.status = format!("已载入 {} 个 PDF", self.files.entries.len());
            }
        }
        if refresh_list {
            if let Some(dir) = self.files.folder.clone() {
                self.files.load(dir);
            }
        }
        if let Some(path) = open_file {
            self.open_path(path);
        }
        if let Some(paths) = batch_paths {
            self.open_print_dialog(PrintTarget::Batch(paths));
        }

        if close {
            self.sidebar_open = false;
        }
        if let Some(action) = action {
            self.handle(action, ui.ctx());
        }
    }

    fn show_status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom(egui::Id::new("status"))
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(12, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&self.status).color(TEXT_WEAK).small());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(ms) = self.render_ms {
                            ui.label(
                                egui::RichText::new(format!("渲染 {ms:.0} ms"))
                                    .color(TEXT_WEAK)
                                    .small(),
                            );
                        }
                        if let Some(doc) = self.doc.as_ref() {
                            ui.label(
                                egui::RichText::new(format!("{} 页", doc.page_count))
                                    .color(TEXT_WEAK)
                                    .small(),
                            );
                            ui.separator();
                            ui.label(
                                egui::RichText::new(truncate_path(&doc.path, 48))
                                    .color(TEXT_WEAK)
                                    .small(),
                            );
                        }
                    });
                });
            });
    }

    fn show_canvas(&mut self, ui: &mut egui::Ui) {
        let rect = ui.available_rect_before_wrap();
        if rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }

        if self.doc.is_none() {
            self.show_welcome(ui, rect);
            return;
        }

        let (page_w, page_h) = self
            .doc
            .as_ref()
            .map(|doc| doc.page_size(self.page))
            .unwrap_or((595.0, 842.0));

        let view_w = (rect.width() - 48.0).max(80.0);
        let view_h = (rect.height() - 48.0).max(80.0);
        match self.zoom_mode {
            ZoomMode::FitWidth => self.zoom = (view_w / page_w).clamp(MIN_ZOOM, 4.0),
            ZoomMode::FitPage => {
                self.zoom = (view_w / page_w).min(view_h / page_h).clamp(MIN_ZOOM, 4.0)
            }
            ZoomMode::Manual => {}
        }

        let pixels_per_point = ui.ctx().pixels_per_point();
        let display = vec2(page_w * self.zoom, page_h * self.zoom);
        let want_px = [
            (page_w * self.zoom * pixels_per_point).round().max(1.0) as i32,
            (page_h * self.zoom * pixels_per_point).round().max(1.0) as i32,
        ];
        self.sync_texture(ui.ctx(), want_px);

        let max_x = ((display.x - rect.width()) * 0.5).max(0.0);
        let max_y = ((display.y - rect.height()) * 0.5).max(0.0);
        self.pan.x = self.pan.x.clamp(-max_x, max_x);
        self.pan.y = self.pan.y.clamp(-max_y, max_y);

        // 打开新文件 / 翻页 / 切换缩放后，从页面顶端开始读，而不是垂直居中
        if self.pending_pan_reset {
            self.pan.x = 0.0;
            // egui 里 y 向下为正：正值让页面顶端对齐视口顶端
            self.pan.y = max_y;
            self.pending_pan_reset = false;
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, self.canvas_background());

        let image_rect = Rect::from_center_size(rect.center() + self.pan, display);

        // 页面阴影 + 内容
        theme::paint_page_shadow(&painter, image_rect);
        match &self.tex {
            Some(tex) => {
                painter.image(
                    tex.handle.id(),
                    image_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            None => {
                painter.rect_filled(image_rect, 2.0, Color32::from_gray(250));
                painter.text(
                    image_rect.center(),
                    Align2::CENTER_CENTER,
                    "正在渲染…",
                    FontId::proportional(15.0),
                    Color32::from_gray(150),
                );
            }
        }

        self.paint_search_highlights(&painter, image_rect, page_w, page_h);

        // 交互：拖动平移 + 滚轮滚动/翻页 + Ctrl+滚轮缩放
        let response = ui.interact(rect, ui.id().with("pdf-canvas"), Sense::click_and_drag());

        if response.dragged() {
            self.pan += response.drag_delta();
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }

        if response.hovered() {
            let (scroll, zoom_delta, ctrl) = ui.input(|input| {
                (
                    input.smooth_scroll_delta.y,
                    input.zoom_delta(),
                    input.modifiers.ctrl || input.modifiers.command,
                )
            });

            let pinch = (zoom_delta - 1.0).abs() > 1e-3;
            if pinch || (ctrl && scroll.abs() > 0.0) {
                let factor = if pinch { zoom_delta } else { 1.0 + scroll * 0.0025 };
                let new_zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
                if (new_zoom - self.zoom).abs() > 1e-4 {
                    self.zoom = new_zoom;
                    self.zoom_mode = ZoomMode::Manual;
                    self.render_delay_until = Some(Instant::now() + RENDER_DEBOUNCE);
                    ui.ctx().request_repaint_after(RENDER_DEBOUNCE);
                }
            } else if scroll != 0.0 {
                let overflow = display.y > rect.height() + 0.5;
                if overflow {
                    let target = self.pan.y + scroll;
                    let clamped = target.clamp(-max_y, max_y);
                    self.pan.y = clamped;
                    self.scroll_accum += target - clamped;
                } else {
                    self.scroll_accum += scroll;
                }

                let now = Instant::now();
                if now.duration_since(self.last_turn) >= TURN_COOLDOWN {
                    if self.scroll_accum <= -SCROLL_TURN_THRESHOLD {
                        self.scroll_accum = 0.0;
                        self.last_turn = now;
                        self.next_page();
                    } else if self.scroll_accum >= SCROLL_TURN_THRESHOLD {
                        self.scroll_accum = 0.0;
                        self.last_turn = now;
                        self.prev_page();
                    }
                }
            }

            // 右击画布：复制当前页文字
            if response.secondary_clicked() {
                self.handle(Action::CopyPageText, ui.ctx());
            }
        }
    }

    fn show_welcome(&mut self, ui: &mut egui::Ui, rect: Rect) {
        ui.vertical_centered(|ui| {
            ui.add_space(rect.height() * 0.2);

            // 图标
            let (icon_rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            theme::draw_icon(ui.painter(), icon_rect, Icon::Document, Color32::from_rgb(0x8A, 0x8A, 0x8A));

            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("绣读")
                    .size(28.0)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("Rust + egui + pdfium 打造的轻量 PDF 阅读器")
                    .size(13.0)
                    .color(TEXT_WEAK),
            );

            ui.add_space(18.0);
            if theme::primary_button(ui, "打开 PDF 文件").clicked() {
                self.open_dialog();
            }

            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("也可以把 PDF 直接拖进窗口，或按 Ctrl+O")
                    .size(12.0)
                    .color(TEXT_WEAK),
            );

            if !self.prefs.recent.is_empty() {
                ui.add_space(26.0);
                ui.label(
                    egui::RichText::new("最近打开")
                        .size(12.0)
                        .color(TEXT_WEAK),
                );
                ui.add_space(2.0);
                let recent: Vec<PathBuf> = self.prefs.recent.clone();
                for path in recent {
                    let text = egui::RichText::new(file_label(&path)).size(13.0);
                    if ui
                        .add(egui::Button::new(text).fill(Color32::TRANSPARENT))
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        self.open_path(path);
                    }
                }
            }
        });
    }

    fn sync_texture(&mut self, ctx: &egui::Context, want_px: [i32; 2]) {
        let needs = match &self.tex {
            Some(tex) => {
                tex.page != self.page
                    || (tex.requested[0] - want_px[0]).abs() > 3
                    || (tex.requested[1] - want_px[1]).abs() > 3
            }
            None => true,
        };
        if !needs {
            return;
        }

        if let Some(until) = self.render_delay_until {
            let now = Instant::now();
            if now < until {
                ctx.request_repaint_after(until - now);
                return;
            }
        }

        if self.failed_render.as_ref() == Some(&(self.page, want_px)) {
            return;
        }

        let Some(doc) = self.doc.as_ref() else {
            return;
        };

        match doc.render(self.page, [want_px[0] as f32, want_px[1] as f32]) {
            Ok(rendered) => {
                let mut rgba = rendered.rgba;
                if self.prefs.invert {
                    invert_rgba(&mut rgba);
                }
                let color_image = egui::ColorImage::from_rgba_unmultiplied(
                    [rendered.width_px, rendered.height_px],
                    &rgba,
                );
                let handle = ctx.load_texture(
                    format!("page-{}", self.page),
                    color_image,
                    TextureOptions::LINEAR,
                );
                self.render_ms = Some(rendered.elapsed.as_secs_f32() * 1000.0);
                self.tex = Some(PageTexture {
                    page: self.page,
                    requested: want_px,
                    handle,
                });
                self.failed_render = None;
                self.render_delay_until = None;
            }
            Err(err) => {
                self.failed_render = Some((self.page, want_px));
                self.error = Some(format!("{err:#}"));
            }
        }
    }

    fn paint_search_highlights(
        &self,
        painter: &egui::Painter,
        image_rect: Rect,
        page_w: f32,
        page_h: f32,
    ) {
        if self.hits.is_empty() {
            return;
        }
        let scale_x = image_rect.width() / page_w;
        let scale_y = image_rect.height() / page_h;

        for (index, hit) in self.hits.iter().enumerate() {
            if hit.page != self.page {
                continue;
            }
            let strong = self.hit_index == Some(index);
            let color = if strong {
                Color32::from_rgba_unmultiplied(255, 176, 32, 120)
            } else {
                Color32::from_rgba_unmultiplied(255, 226, 64, 70)
            };
            for rect in &hit.rects {
                let min = pos2(
                    image_rect.left() + rect.left * scale_x,
                    image_rect.top() + (page_h - rect.top) * scale_y,
                );
                let max = pos2(
                    image_rect.left() + rect.right * scale_x,
                    image_rect.top() + (page_h - rect.bottom) * scale_y,
                );
                painter.rect_filled(Rect::from_min_max(min, max), 1.0, color);
            }
        }
    }

    fn canvas_background(&self) -> Color32 {
        if self.prefs.invert {
            Color32::from_rgb(32, 32, 32)
        } else {
            theme::CANVAS_BG
        }
    }
}

impl eframe::App for ReaderApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // 拖放打开
        let dropped: Option<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .find_map(|file| file.path.clone())
        });
        if let Some(path) = dropped {
            self.open_path(path);
        }

        if let Some(text) = self.pending_copy.take() {
            ctx.copy_text(text);
        }

        self.handle_shortcuts(&ctx);
        // 批量打印：每帧推进一个文件，状态栏同步显示进度
        self.tick_batch(&ctx);
        self.show_toolbar(ui);
        if self.error.is_some() {
            self.show_error_banner(ui);
        }
        self.show_sidebar(ui);
        self.show_status_bar(ui);

        egui::CentralPanel::default().show(ui, |ui| {
            self.show_canvas(ui);
        });

        // 自研打印页面（模态，压在中央面板之上）
        self.show_print_dialog(&ctx);

        if let Some(title) = self.pending_title.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }
}

// ---------- 工具函数 ----------

/// 批量打印时自定义页码的上限（真正执行时按每个文件自己的页数裁剪）
const BATCH_PAGE_CAP: usize = 9999;

/// 是不是 PDF（扩展名不区分大小写）
fn is_pdf(path: &Path) -> bool {
    path.extension()
        .map(|ext| ext.to_string_lossy().eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
}

/// 解析份数输入，非法或越界时回到 1
fn parse_copies(text: &str) -> u16 {
    text.trim().parse::<u16>().unwrap_or(1).clamp(1, 999)
}

/// 把界面上的页码范围换算成 1 基的 `(from, to)`，并夹在 `max_page` 内
fn resolve_range(
    mode: PrintRangeMode,
    from_text: &str,
    to_text: &str,
    current_page: usize,
    max_page: usize,
) -> (usize, usize) {
    let max_page = max_page.max(1);
    match mode {
        PrintRangeMode::All => (1, max_page),
        PrintRangeMode::CurrentPage => {
            let page = current_page.clamp(1, max_page);
            (page, page)
        }
        PrintRangeMode::Custom => {
            let mut from = from_text
                .trim()
                .parse::<usize>()
                .unwrap_or(1)
                .clamp(1, max_page);
            // 批量打印时 to 可以留空，表示每个文件都打到最后一页
            let mut to = match to_text.trim() {
                "" => max_page,
                text => text.parse::<usize>().unwrap_or(max_page).clamp(1, max_page),
            };
            if to < from {
                std::mem::swap(&mut from, &mut to);
            }
            (from, to)
        }
    }
}

/// 批量打印时按单个文件的实际页数裁剪页码范围
fn resolve_batch_range(batch: &BatchPrint, page_count: usize) -> (usize, usize) {
    let page_count = page_count.max(1);
    match batch.range {
        // 批量打印没有「当前页」概念，退化成整份文件
        PrintRangeMode::All | PrintRangeMode::CurrentPage => (1, page_count),
        PrintRangeMode::Custom => {
            let from = batch.from.clamp(1, page_count);
            let to = batch.to.clamp(1, page_count).max(from);
            (from, to)
        }
    }
}

/// 文件名的自然排序片段：数字段按数值比，"第2章" 会排在 "第10章" 前面
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortChunk {
    Number(u64),
    Text(String),
}

fn sort_chunks(text: &str) -> Vec<SortChunk> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut digits = false;

    for ch in text.chars() {
        let is_digit = ch.is_ascii_digit();
        if !current.is_empty() && is_digit != digits {
            chunks.push(if digits {
                SortChunk::Number(current.parse::<u64>().unwrap_or(u64::MAX))
            } else {
                SortChunk::Text(std::mem::take(&mut current))
            });
            current.clear();
        }
        digits = is_digit;
        current.push(ch);
    }
    if !current.is_empty() {
        chunks.push(if digits {
            SortChunk::Number(current.parse::<u64>().unwrap_or(u64::MAX))
        } else {
            SortChunk::Text(current)
        });
    }
    chunks
}

/// 自然排序比较（忽略大小写）
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let left = sort_chunks(&a.to_lowercase());
    let right = sort_chunks(&b.to_lowercase());
    left.cmp(&right)
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// 中英混排的目录/搜索条目，过长的标题按字符截断
fn truncate(text: &str, max_chars: usize) -> String {
    let mut result = String::new();
    for (index, ch) in text.chars().enumerate() {
        if index >= max_chars {
            result.push('…');
            break;
        }
        result.push(ch);
    }
    result
}

fn invert_rgba(rgba: &mut [u8]) {
    for pixel in rgba.chunks_exact_mut(4) {
        pixel[0] = 255 - pixel[0];
        pixel[1] = 255 - pixel[1];
        pixel[2] = 255 - pixel[2];
    }
}

/// 状态栏里的路径太长时从左侧省略，保证文件名可见
fn truncate_path(path: &Path, max_chars: usize) -> String {
    let text = path.display().to_string();
    let count = text.chars().count();
    if count <= max_chars {
        return text;
    }
    let skip = count - max_chars + 1;
    let tail: String = text.chars().skip(skip).collect();
    format!("…{tail}")
}

/// 给 egui 装一份中文字体，否则界面里的中文会变成方块
fn install_fonts(ctx: &egui::Context) {
    let candidates = [
        // Windows
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
        // macOS
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        // Linux
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];

    let mut fonts = egui::FontDefinitions::default();
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("cjk".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push("cjk".to_owned());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
}
