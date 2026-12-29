//! PDF 引擎层：封装 pdfium，负责动态库加载、文档打开、页面栅格化、文本检索与书签大纲。
//!
//! 说明：pdfium 是一个 C 库，Rust 侧通过 `pdfium-render` 动态绑定。
//! 库文件查找顺序见 [`library_candidates`]，因此既可以把 `pdfium.dll` 放在 exe 旁边，
//! 也可以放在项目的 `pdfium/bin/` 下（开发时），或通过环境变量 `PDFIUM_PATH` 指定。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use pdfium_render::prelude::*;

/// 单页渲染的最长边像素上限，避免超大页面把内存/显存吃爆
const MAX_RENDER_EDGE: f32 = 3200.0;
/// 单次搜索最多返回的命中条数，避免超长文档搜索时长时间卡住
const MAX_SEARCH_HITS: usize = 300;

/// 与 UI 解耦的矩形（PDF 用户坐标，单位 pt，原点在页面左下角）
#[derive(Clone, Copy, Debug, Default)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    fn from_pdf(rect: PdfRect) -> Self {
        Self {
            left: rect.left().value,
            top: rect.top().value,
            right: rect.right().value,
            bottom: rect.bottom().value,
        }
    }
}

/// 一页栅格化结果
pub struct RenderedPage {
    pub width_px: usize,
    pub height_px: usize,
    /// RGBA8，未预乘 alpha
    pub rgba: Vec<u8>,
    pub elapsed: Duration,
}

/// 书签大纲条目（已展平为一维列表，depth 表示缩进层级）
#[derive(Clone, Debug)]
pub struct OutlineEntry {
    pub title: String,
    pub page: Option<usize>,
    pub depth: usize,
}

/// 搜索命中：一页中的一处匹配（可能跨行，因此 rects 是多个矩形）
#[derive(Clone, Debug)]
pub struct SearchHit {
    pub page: usize,
    pub text: String,
    pub rects: Vec<RectF>,
}

/// pdfium 库句柄。打开文档需要它，所以进程内只创建一次。
pub struct Engine {
    pdfium: &'static Pdfium,
}

impl Engine {
    /// 加载 pdfium 动态库。失败时返回的 error 会带上所有尝试过的路径，便于排查。
    pub fn load() -> Result<Self> {
        let bindings = bind_bindings()?;
        let pdfium: &'static Pdfium = Box::leak(Box::new(Pdfium::new(bindings)));
        Ok(Self { pdfium })
    }

    /// 打开一个 PDF 文件
    pub fn open(&self, path: &Path) -> Result<PdfDoc> {
        let doc = self
            .pdfium
            .load_pdf_from_file(path, None)
            .with_context(|| format!("无法打开 PDF：{}", path.display()))?;
        PdfDoc::new(doc, path)
    }
}

/// 已打开的 PDF 文档
pub struct PdfDoc {
    doc: PdfDocument<'static>,
    pub path: PathBuf,
    pub page_count: usize,
    /// 每页的尺寸（pt），打开时一次性缓存，避免每帧重复加载页面
    sizes: Vec<(f32, f32)>,
    pub outline: Vec<OutlineEntry>,
}

impl PdfDoc {
    fn new(doc: PdfDocument<'static>, path: &Path) -> Result<Self> {
        let page_count = doc.pages().len() as usize;
        if page_count == 0 {
            return Err(anyhow!("这个 PDF 里没有任何页面"));
        }

        let mut sizes = Vec::with_capacity(page_count);
        for index in 0..page_count {
            let size = match doc.pages().get(index as PdfPageIndex) {
                Ok(page) => (page.width().value.max(1.0), page.height().value.max(1.0)),
                Err(_) => (595.0, 842.0), // 读取失败时退回 A4 尺寸，保证仍能显示
            };
            sizes.push(size);
        }

        let mut outline = Vec::new();
        walk_bookmarks(doc.bookmarks().root(), 0, &mut outline);

        Ok(Self {
            doc,
            path: path.to_path_buf(),
            page_count,
            sizes,
            outline,
        })
    }

    /// 页面尺寸（pt）
    pub fn page_size(&self, index: usize) -> (f32, f32) {
        self.sizes
            .get(index)
            .copied()
            .unwrap_or((595.0, 842.0))
    }

    /// 把第 `index` 页栅格化到目标像素尺寸附近（保持宽高比）
    pub fn render(&self, index: usize, target: [f32; 2]) -> Result<RenderedPage> {
        let start = Instant::now();

        let page = self
            .doc
            .pages()
            .get(index as PdfPageIndex)
            .with_context(|| format!("读取第 {} 页失败", index + 1))?;

        let page_w = page.width().value.max(1.0);
        let page_h = page.height().value.max(1.0);

        // 目标像素：先按最长边收口，再等比换算成渲染宽度
        let mut want_w = target[0].max(32.0);
        let mut want_h = target[1].max(32.0);
        let shrink = (MAX_RENDER_EDGE / want_w.max(want_h)).min(1.0);
        want_w = (want_w * shrink).round().max(1.0);
        want_h = (want_h * shrink).round().max(1.0);

        let scale = (want_w / page_w).min(want_h / page_h);
        let render_w = (page_w * scale).round().clamp(1.0, MAX_RENDER_EDGE) as i32;

        let config = PdfRenderConfig::new()
            .set_target_width(render_w)
            .render_form_data(true);

        let bitmap = page
            .render_with_config(&config)
            .with_context(|| format!("渲染第 {} 页失败", index + 1))?;

        Ok(RenderedPage {
            width_px: bitmap.width() as usize,
            height_px: bitmap.height() as usize,
            rgba: bitmap.as_rgba_bytes(),
            elapsed: start.elapsed(),
        })
    }

    /// 全文搜索。命中按页顺序返回，单次最多 [`MAX_SEARCH_HITS`] 条。
    pub fn search(&self, query: &str) -> Result<Vec<SearchHit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }

        let options = PdfSearchOptions::new();
        let mut hits = Vec::new();

        for index in 0..self.page_count {
            // 单页失败（损坏页、加密页）不应中断整篇搜索
            let Ok(page) = self.doc.pages().get(index as PdfPageIndex) else {
                continue;
            };
            let Ok(text) = page.text() else {
                continue;
            };
            let Ok(search) = text.search(query, &options) else {
                continue;
            };

            for segments in search.iter(PdfSearchDirection::SearchForward) {
                let mut content = String::new();
                let mut rects = Vec::new();
                for segment in segments.iter() {
                    content.push_str(&segment.text());
                    rects.push(RectF::from_pdf(segment.bounds()));
                }
                if content.trim().is_empty() || rects.is_empty() {
                    continue;
                }
                hits.push(SearchHit {
                    page: index,
                    text: content.trim().to_string(),
                    rects,
                });
                if hits.len() >= MAX_SEARCH_HITS {
                    return Ok(hits);
                }
            }
        }

        Ok(hits)
    }

    /// 提取某页的全部文本（用于「复制当前页文字」）
    pub fn page_text(&self, index: usize) -> Result<String> {
        let page = self
            .doc
            .pages()
            .get(index as PdfPageIndex)
            .with_context(|| format!("读取第 {} 页失败", index + 1))?;
        Ok(page.text()?.all())
    }
}

/// 递归遍历书签树，展平成带层级的一维列表
fn walk_bookmarks(first: Option<PdfBookmark<'_>>, depth: usize, out: &mut Vec<OutlineEntry>) {
    if depth > 12 {
        return; // 防御异常深 / 循环的书签树
    }

    let mut cursor = first;
    while let Some(node) = cursor {
        let title = node.title().unwrap_or_default();
        let page = node
            .destination()
            .and_then(|dest| dest.page_index().ok())
            .map(|index| index as usize);

        if !title.trim().is_empty() {
            out.push(OutlineEntry { title, page, depth });
        }

        let child = node.first_child();
        walk_bookmarks(child, depth + 1, out);

        cursor = node.next_sibling();
    }
}

/// 尝试加载 pdfium 动态库，依次尝试各候选路径，最后回退到系统库
fn bind_bindings() -> Result<Box<dyn PdfiumLibraryBindings>> {
    let mut tried: Vec<String> = Vec::new();

    for candidate in library_candidates() {
        if !candidate.exists() {
            tried.push(format!("{}（不存在）", candidate.display()));
            continue;
        }
        match Pdfium::bind_to_library(&candidate) {
            Ok(bindings) => return Ok(bindings),
            Err(err) => tried.push(format!("{}（{}）", candidate.display(), err)),
        }
    }

    match Pdfium::bind_to_system_library() {
        Ok(bindings) => Ok(bindings),
        Err(err) => {
            tried.push(format!("系统库（{err}）"));
            Err(anyhow!(
                "找不到可用的 pdfium 动态库。已尝试：\n  {}\n\n\
                 解决办法：把 pdfium 的库文件放到本程序所在目录，或设置环境变量 PDFIUM_PATH 指向它。\n\
                 Windows 下载：https://github.com/bblanchon/pdfium-binaries/releases",
                tried.join("\n  ")
            ))
        }
    }
}

/// pdfium 动态库的搜索路径（按优先级）
fn library_candidates() -> Vec<PathBuf> {    let file_name = platform_library_name();
    let mut dirs: Vec<PathBuf> = Vec::new();

    // 1. 环境变量：可以是库文件本身，也可以是包含库文件的目录
    if let Ok(value) = std::env::var("PDFIUM_PATH") {
        let path = PathBuf::from(value);
        if path.is_dir() {
            dirs.push(path.join(file_name));
        } else {
            dirs.push(path);
        }
    }

    // 2. 可执行文件所在目录及其子目录
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            dirs.push(exe_dir.join(file_name));
            dirs.push(exe_dir.join("pdfium").join("bin").join(file_name));
            dirs.push(exe_dir.join("pdfium").join(file_name));
            // 开发时 exe 在 target/debug 下，库放在项目根目录
            for up in [2, 3] {
                let mut root = exe_dir.to_path_buf();
                for _ in 0..up {
                    if let Some(parent) = root.parent() {
                        root = parent.to_path_buf();
                    }
                }
                dirs.push(root.join("pdfium").join("bin").join(file_name));
                dirs.push(root.join("pdfium").join(file_name));
            }
        }
    }

    // 3. 当前工作目录
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("pdfium").join("bin").join(file_name));
        dirs.push(cwd.join("pdfium").join(file_name));
        dirs.push(cwd.join(file_name));
    }

    dirs
}

fn platform_library_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "pdfium.dll"
    } else if cfg!(target_os = "macos") {
        "libpdfium.dylib"
    } else {
        "libpdfium.so"
    }
}
