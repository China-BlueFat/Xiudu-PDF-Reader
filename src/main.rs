//! 咻Do · 一个用 Rust 写的桌面 PDF 阅读器（咻的一下就好了）
//!
//! 分工：
//! - `engine`：pdfium 绑定，负责栅格化、文本检索、书签
//! - `prefs`：偏好持久化（上次文件、页码、主题、最近打开）
//! - 本文件：egui 界面与交互（工具栏、目录/搜索侧栏、画布绘制、快捷键）

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod appicon;
mod assoc;
mod engine;
mod icons;
mod prefs;
mod print;
mod printform;
mod printwin;
mod reg;
mod shell;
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
use prefs::ZoomMode;
use theme::{Icon, TEXT, TEXT_WEAK};

const APP_TITLE: &str = "咻Do · PDF 阅读器";
const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 8.0;
/// 滚轮累积超过该阈值才翻页，避免触控板轻微滑动就跳页
const SCROLL_TURN_THRESHOLD: f32 = 60.0;
/// 两次自动翻页的最小间隔
const TURN_COOLDOWN: Duration = Duration::from_millis(220);
/// 缩放后延迟栅格化，避免连续滚轮时每帧都重渲
const RENDER_DEBOUNCE: Duration = Duration::from_millis(90);

/// 调试版保留控制台；发布版双击启动不弹黑窗，只有诊断命令才临时接上控制台
#[cfg(all(windows, not(debug_assertions)))]
fn attach_console() {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_APPEND_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        SetStdHandle,
    };
    unsafe {
        // 已经被重定向（管道 / 文件）时 std 自己能写，别去抢控制台，否则调用方收不到输出
        let existing = GetStdHandle(STD_OUTPUT_HANDLE);
        if !existing.is_null() && existing != INVALID_HANDLE_VALUE {
            return;
        }
        // 只接父进程已有的控制台（cmd / 终端里手动跑命令时能看到回显）；
        // 父进程没有控制台（双击、安装器调用）就什么都不做，绝不新开黑窗
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        let handle = CreateFileW(
            name.as_ptr(),
            FILE_APPEND_DATA,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            SetStdHandle(STD_OUTPUT_HANDLE, handle);
            SetStdHandle(STD_ERROR_HANDLE, handle);
        }
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn attach_console() {}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();

    // 发布版没有控制台：只有这些诊断/安装命令需要看到回显
    if matches!(
        args.get(1).map(String::as_str),
        Some("--render" | "--preview" | "--info" | "--print" | "--install-shell" | "--uninstall-shell")
    ) {
        attach_console();
    }

    // 无界面模式：rust-pdf-reader --render <pdf> <out.png> [页码]
    if args.len() > 1 && args[1] == "--render" {
        if let Err(err) = render_to_png(&args) {
            eprintln!("渲染失败：{err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }

    // 诊断模式：把打印页那块预览按同样的几何关系离线画出来，肉眼核对方向和缩放
    if args.len() > 1 && args[1] == "--preview" {
        if let Err(err) = preview_to_png(&args) {
            eprintln!("预览渲染失败：{err:#}");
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

    // 资源管理器右键「打印」：只开独立打印窗口，绝不打开阅读器主界面
    if args.get(1).map(String::as_str) == Some("--print") {
        printwin::launch(&args[2..]);
        return Ok(());
    }

    // 注册 / 注销资源管理器右键菜单 + PDF 文件关联
    match args.get(1).map(String::as_str) {
        Some("--install-shell") => {
            match shell::install() {
                Ok(command) => {
                    println!("已注册右键菜单「{}」", shell::MENU_LABEL);
                    println!("命令行：{command}");
                    println!(
                        "菜单状态：{}",
                        if shell::is_installed() { "已生效" } else { "未写入" }
                    );
                    println!("在资源管理器里选中多个 PDF → 右键 → 「打印」");
                }
                Err(err) => {
                    eprintln!("注册菜单失败：{err:#}");
                    std::process::exit(1);
                }
            }
            match assoc::install() {
                Ok(report) => {
                    println!();
                    println!("已把「{}」登记为 .pdf 的打开方式", assoc::APP_NAME);
                    println!("打开命令：{}", report.command);
                    println!("文件图标：{}", report.icon.display());
                    println!(
                        "应用条目：{}",
                        if report.app_ready { "已写入" } else { "有写入失败，看上面的错误" }
                    );
                    println!(
                        "打开方式候选：{}",
                        if report.open_with { "已写入" } else { "未写入" }
                    );
                    if !report.progid_command {
                        println!(
                            "（本机安全策略拦了 Classes\\{}\\shell\\open\\command，已改用应用条目，不影响使用）",
                            assoc::PROG_ID
                        );
                    }
                    println!(
                        "关联状态：{}",
                        if assoc::is_installed() { "已生效" } else { "未写入" }
                    );
                    println!(
                        "要变成默认程序：右键任意 PDF → 打开方式 → 选「{}」（一次即可，图标会一起变成新图标）",
                        assoc::APP_NAME
                    );
                }
                Err(err) => {
                    eprintln!("注册文件关联失败：{err:#}");
                    std::process::exit(1);
                }
            }
            return Ok(());
        }
        Some("--uninstall-shell") => {
            match shell::uninstall() {
                Ok(()) => println!("已移除右键菜单「{}」", shell::MENU_LABEL),
                Err(err) => {
                    eprintln!("移除菜单失败：{err:#}");
                    std::process::exit(1);
                }
            }
            match assoc::uninstall() {
                Ok(()) => println!("已撤销 .pdf 的文件关联（图标随之还原）"),
                Err(err) => {
                    eprintln!("撤销文件关联失败：{err:#}");
                    std::process::exit(1);
                }
            }
            return Ok(());
        }
        _ => {}
    }

    // 主窗口沿用上次的尺寸 / 位置 / 最大化状态
    let startup = prefs::Prefs::load();
    let size = startup.window_size.unwrap_or((1240.0, 840.0));
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([size.0.max(860.0), size.1.max(560.0)])
        .with_min_inner_size([860.0, 560.0])
        .with_title(APP_TITLE);
    if let Some((x, y)) = startup.window_pos {
        viewport = viewport.with_position([x, y]);
    } else if let Some((x, y)) = centered_position((size.0.max(860.0), size.1.max(560.0))) {
        // 第一次打开：窗口摆在屏幕正中
        viewport = viewport.with_position([x, y]);
    }
    if startup.window_maximized {
        viewport = viewport.with_maximized(true);
    }

    let options = eframe::NativeOptions {
        viewport: appicon::apply(viewport),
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

/// 诊断模式：把打印页左侧预览按同一套几何关系离线画成 PNG。
///
/// 用法：`--preview <input.pdf> <out.png> [portrait|landscape|auto] [fitpage|actual|NN] [页码]`
///
/// 预览是在 GUI 里画的，不方便自动核对；这条命令用 `PrintForm::sheet_fit` 的同一份计算
/// 合成图像，用来确认「方向 / 缩放」有没有把内容摆到该去的位置。
fn preview_to_png(args: &[String]) -> Result<()> {
    use print::{Orientation, Scale};

    let input = args.get(2).context(
        "用法：--preview <input.pdf> <out.png> [portrait|landscape|auto] [fitpage|actual|百分比] [页码]",
    )?;
    let output = args.get(3).context(
        "用法：--preview <input.pdf> <out.png> [portrait|landscape|auto] [fitpage|actual|百分比] [页码]",
    )?;

    let orientation = match args.get(4).map(String::as_str) {
        Some("portrait") => Orientation::Portrait,
        Some("landscape") => Orientation::Landscape,
        Some("auto") | None => Orientation::Auto,
        Some(other) => {
            return Err(anyhow!(
                "方向只能是 portrait / landscape / auto，收到「{other}」"
            ));
        }
    };

    let mut form = printform::PrintForm::new(false, 1);
    form.orientation = orientation;
    form.scale = match args.get(5).map(String::as_str) {
        Some("actual") => Scale::Actual,
        Some("fitpage") | None => Scale::FitPage,
        Some(text) => {
            form.percent = text.to_owned();
            Scale::Custom
        }
    };

    let page: usize = args.get(6).and_then(|value| value.parse().ok()).unwrap_or(1);

    let engine = Engine::load()?;
    let doc = engine.open(Path::new(input))?;
    let index = page.saturating_sub(1).min(doc.page_count.saturating_sub(1));
    let (pw, ph) = doc.page_size(index);
    let (pw, ph) = (pw.max(1.0), ph.max(1.0));
    let fit = form.sheet_fit(vec2(pw, ph));

    /// 预览内部按每 pt 2 像素合成，和高 DPI 下的实际观感接近
    const PP: f32 = 2.0;

    let paper_px = [
        (fit.paper.x * PP).round().max(1.0) as u32,
        (fit.paper.y * PP).round().max(1.0) as u32,
    ];
    let mut canvas =
        image::RgbaImage::from_pixel(paper_px[0], paper_px[1], image::Rgba([255, 255, 255, 255]));

    let rendered = doc.render(index, [pw * PP, ph * PP])?;
    let page_img = image::RgbaImage::from_raw(
        rendered.width_px as u32,
        rendered.height_px as u32,
        rendered.rgba,
    )
    .ok_or_else(|| anyhow!("渲染结果的像素数据长度不匹配"))?;

    // 内容永远正向：不旋转，按缩放比等比贴进纸里
    let target = [
        (fit.content.x * PP).round().max(1.0) as u32,
        (fit.content.y * PP).round().max(1.0) as u32,
    ];
    let scaled = image::imageops::resize(
        &page_img,
        target[0],
        target[1],
        image::imageops::FilterType::Lanczos3,
    );

    // 内容居中摆进纸里，出界部分直接裁掉（和预览的 clip 一个意思）
    let ox = (paper_px[0] as i64 - target[0] as i64) / 2;
    let oy = (paper_px[1] as i64 - target[1] as i64) / 2;
    for y in 0..target[1] {
        let dst_y = oy + y as i64;
        if dst_y < 0 || dst_y >= paper_px[1] as i64 {
            continue;
        }
        for x in 0..target[0] {
            let dst_x = ox + x as i64;
            if dst_x < 0 || dst_x >= paper_px[0] as i64 {
                continue;
            }
            let src = scaled.get_pixel(x, y);
            let alpha = src[3] as u32;
            if alpha == 0 {
                continue;
            }
            let bg = canvas.get_pixel(dst_x as u32, dst_y as u32);
            let blend = |fg: u8, bk: u8| -> u8 {
                ((fg as u32 * alpha + bk as u32 * (255 - alpha)) / 255) as u8
            };
            canvas.put_pixel(
                dst_x as u32,
                dst_y as u32,
                image::Rgba([blend(src[0], bg[0]), blend(src[1], bg[1]), blend(src[2], bg[2]), 255]),
            );
        }
    }

    canvas
        .save(output)
        .with_context(|| format!("写入图片失败：{output}"))?;

    println!(
        "纸张 {:.0}×{:.0} pt · 内容 {:.0}×{:.0} pt · 占纸 宽{:.0}% 高{:.0}%",
        fit.paper.x,
        fit.paper.y,
        fit.content.x,
        fit.content.y,
        fit.content.x / fit.paper.x * 100.0,
        fit.content.y / fit.paper.y * 100.0
    );
    println!("预览图 → {output}");
    Ok(())
}

/// 命令行自检：打印页数、页面尺寸、书签与关键词命中，便于确认解析链路正常
fn print_info(args: &[String]) -> Result<()> {    let input = args.get(2).context("用法：--info <input.pdf> [关键词]")?;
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
enum SidebarTab {
    Outline,
    Search,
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
    /// 上次把窗口 / 缩放写进偏好的时刻（节流用）
    last_persist: Instant,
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
            zoom: prefs.zoom,
            zoom_mode: prefs.zoom_mode,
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
            last_persist: Instant::now(),
        };

        // 命令行传入的 PDF 才直接打开；从菜单/图标启动时只显示欢迎页，
        // 不自动翻出上次看的文件（要接着看就从欢迎页的「最近打开」里点）
        let cli_file = std::env::args()
            .nth(1)
            .filter(|arg| !arg.starts_with("--"))
            .map(PathBuf::from)
            .filter(|path| path.is_file());

        if let Some(path) = cli_file {
            app.open_path(path);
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

    /// 打开打印窗口：和资源管理器右键「打印」用的是**同一个窗口**（同一个可执行文件
    /// 再起一个 `--print` 进程），因此这里不需要任何打印表单代码。
    fn open_print_window(&mut self) {
        let Some(doc) = self.doc.as_ref() else {
            self.status = "先打开一个 PDF 再打印".to_owned();
            return;
        };
        let path = doc.path.clone();
        let page = self.page + 1;

        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                self.status = "打开打印窗口失败".to_owned();
                self.error = Some(format!("找不到程序自身路径：{err:#}"));
                return;
            }
        };

        let spawned = std::process::Command::new(exe)
            .arg("--print")
            .arg(&path)
            .arg("--page")
            .arg(page.to_string())
            .spawn();

        match spawned {
            Ok(_) => {
                self.status = format!("已打开打印窗口：{}", file_label(&path));
            }
            Err(err) => {
                self.status = "打开打印窗口失败".to_owned();
                self.error = Some(format!("启动打印窗口失败：{err:#}"));
            }
        }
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
            Action::Print => self.open_print_window(),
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
                            .on_hover_text("打印（Ctrl+P）")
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
                }
            });

        self.sidebar_tab = tab;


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

        // 画布不接管指针形状：悬停在页面上时用系统默认箭头（只有按钮才变手型）
        if response.dragged() {
            self.pan += response.drag_delta();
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

            // 图标：直接用真实的应用 logo（assets/app-icon.png），和任务栏、标题栏保持一致
            let logo = appicon::texture(ui.ctx());
            let logo_side = 56.0;
            let (logo_rect, _) = ui.allocate_exact_size(vec2(logo_side, logo_side), Sense::hover());
            match logo {
                Some(texture) => {
                    ui.painter().image(
                        texture.id(),
                        logo_rect,
                        egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                None => theme::draw_icon(
                    ui.painter(),
                    logo_rect.shrink(8.0),
                    Icon::Document,
                    Color32::from_rgb(0x8A, 0x8A, 0x8A),
                ),
            }

            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("咻Do")
                    .size(28.0)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("咻的一下就好了 · Rust + egui + pdfium 打造的轻量 PDF 阅读器")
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

    /// 把窗口尺寸/位置和当前缩放写进偏好（1.2 秒最多一次，别每帧落盘）。
    ///
    /// 最大化时只记「最大化」这个状态，不改窗口化的尺寸，否则下次取消最大化会撑满屏。
    fn persist_state(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if now.duration_since(self.last_persist) < Duration::from_millis(1200) {
            return;
        }

        let (inner, outer, maximized) = ctx.input(|input| {
            let viewport = input.viewport();
            (
                viewport.inner_rect,
                viewport.outer_rect,
                viewport.maximized.unwrap_or(false),
            )
        });

        let mut dirty = false;

        if let Some(inner) = inner {
            if inner.width() > 1.0 && inner.height() > 1.0 {
                let size = (inner.width(), inner.height());
                let corner = outer.map_or(inner.min, |rect| rect.min);
                let pos = (corner.x, corner.y);

                if maximized {
                    if !self.prefs.window_maximized {
                        self.prefs.window_maximized = true;
                        dirty = true;
                    }
                } else {
                    let moved = self.prefs.window_size.map_or(true, |old| {
                        (old.0 - size.0).abs() > 0.5 || (old.1 - size.1).abs() > 0.5
                    }) || self
                        .prefs
                        .window_pos
                        .map_or(true, |old| (old.0 - pos.0).abs() > 0.5 || (old.1 - pos.1).abs() > 0.5)
                        || self.prefs.window_maximized;
                    if moved {
                        self.prefs.remember_window(size, pos, false);
                        dirty = true;
                    }
                }
            }
        }

        if self.prefs.zoom_mode != self.zoom_mode || (self.prefs.zoom - self.zoom).abs() > 1e-3 {
            self.prefs.remember_zoom(self.zoom_mode, self.zoom);
            dirty = true;
        }

        if dirty {
            self.prefs.save();
            self.last_persist = now;
        }
    }
}

/// 没记过窗口位置时算一个屏幕正中的位置（逻辑点）。
/// 用主屏尺寸和窗口内尺寸反推外框：多显示器下也只按主屏居中，行为可预期。
pub(crate) fn centered_position(inner: (f32, f32)) -> Option<(f32, f32)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        unsafe {
            let cx = GetSystemMetrics(SM_CXSCREEN) as f32;
            let cy = GetSystemMetrics(SM_CYSCREEN) as f32;
            if cx < 1.0 || cy < 1.0 {
                return None;
            }
            let dpi = GetDpiForSystem() as f32;
            let scale = if dpi > 1.0 { dpi / 96.0 } else { 1.0 };
            // 标题栏 + 边框粗算，够让窗口看起来在正中
            let outer = (inner.0 + 16.0, inner.1 + 39.0);
            let x = ((cx / scale) - outer.0) * 0.5;
            let y = ((cy / scale) - outer.1) * 0.5;
            Some((x.max(0.0), y.max(0.0)))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = inner;
        None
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

        // 第一次启动（没有位置记录）时窗口已在创建时就摆在屏幕正中，这里不用再动

        self.handle_shortcuts(&ctx);
        self.persist_state(&ctx);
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

        if let Some(title) = self.pending_title.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }
}

// ---------- 工具函数 ----------

/// 是不是 PDF（扩展名不区分大小写）
pub(crate) fn is_pdf(path: &Path) -> bool {
    path.extension()
        .map(|ext| ext.to_string_lossy().eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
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
pub(crate) fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let left = sort_chunks(&a.to_lowercase());
    let right = sort_chunks(&b.to_lowercase());
    left.cmp(&right)
}

pub(crate) fn file_label(path: &Path) -> String {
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
pub(crate) fn install_fonts(ctx: &egui::Context) {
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
