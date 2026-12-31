//! 打印：**自研打印页面**（界面在 `printform.rs` 里用 egui 画）+ Win32/GDI 逐页输出。
//!
//! 这里不调用系统 `PrintDlgW` 打印对话框，打印机由界面里的下拉框给出名字：
//!
//! 1. `EnumPrintersW` 枚举本机/网络打印机，`GetDefaultPrinterW` 取默认打印机，供界面下拉框使用；
//! 2. `OpenPrinterW` + `DocumentPropertiesW` 拿一份打印机默认 DEVMODE，把**纸张方向**
//!    改成用户选的那一档，再连同 `CreateDCW` 一起传进去——这样方向是驱动层的事，
//!    输出的纸张本身就是横向的，而不是把内容硬转 90° 塞在纵向纸上；
//! 3. 每份、每页把 pdfium 栅格化到打印分辨率 → `StretchDIBits` 贴进可打印区域 → `EndDoc`。
//!
//! 打印是同步执行的：`pdfium-render` 的库绑定是进程级单例，跨线程会直接报
//! `PdfiumLibraryBindingsAlreadyInitialized`，文档句柄也不适合跨线程，所以批量打印
//! 由界面「每帧推进一个文件」来消化，而不是开线程。

use anyhow::Result;

use crate::engine::PdfDoc;

/// 页面缩放方式
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scale {
    /// 等比缩放到可打印区域（默认，A4 打 A4 不会裁边）
    FitPage,
    /// 按物理尺寸 1:1 输出，超出可打印区域的部分居中裁掉
    Actual,
    /// 按用户给的百分比缩放（100% = 实际大小）
    Custom,
}

impl Scale {
    /// 自定义缩放的取值范围（%）
    pub const PERCENT_MIN: u16 = 10;
    pub const PERCENT_MAX: u16 = 400;
}

/// 打印方向
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Orientation {
    /// 跟随页面比例：页面宽就横向，页面高就纵向
    Auto,
    Portrait,
    Landscape,
}

impl Orientation {
    /// 方向在表单上显示的名字
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Orientation::Auto => "自动",
            Orientation::Portrait => "纵向",
            Orientation::Landscape => "横向",
        }
    }
}

/// 色彩模式：只有**支持彩色输出**的打印机才会让用户选这一项
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorMode {
    Color,
    Mono,
}

/// 双面打印方式（驱动不支持时这一行只有「单面」可选）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Duplex {
    Simplex,
    /// 长边翻转：像翻书那样左右翻页，竖版文档的常规选择
    LongEdge,
    /// 短边翻转：上下翻页，横向内容用这个方向才顺
    ShortEdge,
}

impl Duplex {
    pub fn to_text(self) -> &'static str {
        match self {
            Duplex::Simplex => "simplex",
            Duplex::LongEdge => "long",
            Duplex::ShortEdge => "short",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "simplex" => Some(Duplex::Simplex),
            "long" => Some(Duplex::LongEdge),
            "short" => Some(Duplex::ShortEdge),
            _ => None,
        }
    }
}

/// 一份打印任务：一份文档、一个页码范围、若干份数
#[derive(Clone, Debug)]
pub struct PrintJob {
    pub printer: String,
    pub copies: u16,
    /// 起始页，1 开始（含）
    pub from: usize,
    /// 结束页，1 开始（含）
    pub to: usize,
    pub scale: Scale,
    /// `Scale::Custom` 时的百分比
    pub percent: u16,
    pub orientation: Orientation,
    /// 彩色还是黑白（黑白打印机忽略这一项）
    pub color: ColorMode,
    /// 单面 / 双面（驱动不支持双面时忽略）
    pub duplex: Duplex,
}

/// 枚举可用打印机（本机 + 已连接的网络打印机），按名称排序
#[cfg(windows)]
pub fn printers() -> Vec<String> {
    platform::printers()
}

#[cfg(not(windows))]
pub fn printers() -> Vec<String> {
    Vec::new()
}

/// 默认打印机名
#[cfg(windows)]
pub fn default_printer() -> Option<String> {
    platform::default_printer()
}

#[cfg(not(windows))]
pub fn default_printer() -> Option<String> {
    None
}

/// 这台打印机支不支持彩色输出（`DC_COLORDEVICE`）
#[cfg(windows)]
pub fn supports_color(printer: &str) -> bool {
    platform::supports_color(printer)
}

#[cfg(not(windows))]
pub fn supports_color(_printer: &str) -> bool {
    false
}

/// 这台打印机支不支持双面输出（`DC_DUPLEX` 返回 2 才算支持）
#[cfg(windows)]
pub fn supports_duplex(printer: &str) -> bool {
    platform::supports_duplex(printer)
}

#[cfg(not(windows))]
pub fn supports_duplex(_printer: &str) -> bool {
    false
}

/// 把 `doc` 按 `job` 输出到打印机，返回实际输出的张数
#[cfg(windows)]
pub fn print(doc: &PdfDoc, job: &PrintJob) -> Result<usize> {
    platform::print(doc, job)
}

#[cfg(not(windows))]
pub fn print(_doc: &PdfDoc, _job: &PrintJob) -> Result<usize> {
    Err(anyhow::anyhow!("打印目前只在 Windows 上实现（Win32 打印 + GDI 光栅输出）。"))
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;

    use anyhow::{Result, anyhow};
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDCW, DEVMODEW, DMCOLOR_COLOR, DMCOLOR_MONOCHROME,
        DM_COLOR, DM_DUPLEX, DMDUP_HORIZONTAL, DMDUP_SIMPLEX, DMDUP_VERTICAL, DM_ORIENTATION,
        DM_OUT_BUFFER, DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, DIB_RGB_COLORS, DeleteDC,
        GetDeviceCaps, HALFTONE, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, SetBrushOrgEx,
        SetStretchBltMode, StretchDIBits, VERTRES,
    };
    use windows_sys::Win32::Graphics::Printing::{
        ClosePrinter, DocumentPropertiesW, EnumPrintersW, GetDefaultPrinterW, OpenPrinterW,
        PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_HANDLE, PRINTER_INFO_4W,
    };
    use windows_sys::Win32::Storage::Xps::{
        AbortDoc, DC_COLORDEVICE, DC_DUPLEX, DOCINFOW, DeviceCapabilitiesW, EndDoc, EndPage,
        StartDocW, StartPage,
    };

    use super::{ColorMode, Duplex, Orientation, PrintJob, Scale};
    use crate::engine::PdfDoc;

    /// 本机 + 网络打印机，名称去重排序
    pub fn printers() -> Vec<String> {
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        let mut needed = 0u32;
        let mut returned = 0u32;

        // 第一次调用只为拿缓冲区大小
        unsafe {
            EnumPrintersW(
                flags,
                std::ptr::null(),
                4,
                std::ptr::null_mut(),
                0,
                &mut needed,
                &mut returned,
            );
        }
        if needed == 0 {
            return Vec::new();
        }

        let mut buffer = vec![0u8; needed as usize];
        let ok = unsafe {
            EnumPrintersW(
                flags,
                std::ptr::null(),
                4,
                buffer.as_mut_ptr(),
                needed,
                &mut needed,
                &mut returned,
            )
        };
        if ok == 0 {
            return Vec::new();
        }

        let mut names = Vec::new();
        let entries = buffer.as_ptr() as *const PRINTER_INFO_4W;
        for index in 0..returned as usize {
            let info = unsafe { &*entries.add(index) };
            if info.pPrinterName.is_null() {
                continue;
            }
            let name = unsafe { wide_to_string(info.pPrinterName) };
            if !name.is_empty() {
                names.push(name);
            }
        }
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        names
    }

    pub fn default_printer() -> Option<String> {
        let mut size = 0u32;
        // 第一次调用按设计会失败，只为拿到缓冲区长度
        unsafe {
            GetDefaultPrinterW(std::ptr::null_mut(), &mut size);
        }
        if size == 0 {
            return None;
        }
        let mut buffer = vec![0u16; size as usize];
        if unsafe { GetDefaultPrinterW(buffer.as_mut_ptr(), &mut size) } == 0 {
            return None;
        }
        let len = buffer
            .iter()
            .position(|&code| code == 0)
            .unwrap_or(buffer.len());
        let name = String::from_utf16_lossy(&buffer[..len]);
        (!name.is_empty()).then_some(name)
    }

    /// 打印机是否支持彩色（`DC_COLORDEVICE` 返回 1 就是彩色机）
    pub fn supports_color(printer: &str) -> bool {
        let device: Vec<u16> = printer.encode_utf16().chain(std::iter::once(0)).collect();
        let flags = unsafe {
            DeviceCapabilitiesW(
                device.as_ptr(),
                std::ptr::null(),
                DC_COLORDEVICE,
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        flags > 0
    }

    /// 打印机支不支持双面（`DC_DUPLEX`：1 = 只支持单面，2 = 支持双面）
    pub fn supports_duplex(printer: &str) -> bool {
        let device: Vec<u16> = printer.encode_utf16().chain(std::iter::once(0)).collect();
        let flags = unsafe {
            DeviceCapabilitiesW(
                device.as_ptr(),
                std::ptr::null(),
                DC_DUPLEX,
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        flags >= 2
    }

    pub fn print(doc: &PdfDoc, job: &PrintJob) -> Result<usize> {
        if doc.page_count == 0 {
            return Err(anyhow!("这个 PDF 里没有可打印的页面"));
        }
        let printer = job.printer.trim();
        if printer.is_empty() {
            return Err(anyhow!("没有选择打印机"));
        }

        let from = job.from.clamp(1, doc.page_count);
        let to = job.to.clamp(from, doc.page_count);
        let copies = job.copies.max(1);

        // 纸张方向由「第一张要打的页」决定；后面万一有比例不一致的页，
        // print_one_page 会自己把像素转 90°，保证内容还是正着印出来
        let (first_w, first_h) = doc.page_size(from - 1);
        let landscape = resolve_landscape(job.orientation, first_w, first_h);
        // 黑白/彩色只在彩色打印机上才往驱动里塞
        let color = supports_color(printer).then_some(job.color == ColorMode::Color);
        // 双面同理：只支持单面的机器别往 DEVMODE 里写
        let duplex = supports_duplex(printer).then_some(job.duplex);

        let (hdc, devmode) = create_dc(printer, landscape, color, duplex)?;
        let result = print_pages(hdc, doc, from, to, copies, job);
        unsafe {
            if result.is_err() {
                AbortDoc(hdc);
            }
            DeleteDC(hdc);
        }
        drop(devmode);
        result
    }

    /// `Orientation` + 页面宽高 → 纸张要不要横向
    fn resolve_landscape(orientation: Orientation, page_w: f32, page_h: f32) -> Option<bool> {
        match orientation {
            Orientation::Auto => {
                // 页面宽就是横向纸，页面高就是纵向纸；正方形不折腾驱动
                if (page_w - page_h).abs() < 1.0 {
                    None
                } else {
                    Some(page_w > page_h)
                }
            }
            Orientation::Portrait => Some(false),
            Orientation::Landscape => Some(true),
        }
    }

    /// 建 HDC，并把方向 / 色彩塞进 DEVMODE 一起交给驱动。
    ///
    /// DEVMODE 拿不到（老驱动、权限异常）时退回纯 `CreateDCW`：这时纸张方向是打印机
    /// 默认值，`print_one_page` 会把比例不符的页在内存里转 90°。
    fn create_dc(
        printer: &str,
        landscape: Option<bool>,
        color: Option<bool>,
        duplex: Option<Duplex>,
    ) -> Result<(HDC, DevMode)> {
        let device: Vec<u16> = printer.encode_utf16().chain(std::iter::once(0)).collect();

        if landscape.is_some() || color.is_some() || duplex.is_some() {
            if let Some(mut devmode) = DevMode::query(printer) {
                if let Some(landscape) = landscape {
                    devmode.set_landscape(landscape);
                }
                if let Some(color) = color {
                    devmode.set_color(color);
                }
                if let Some(duplex) = duplex {
                    devmode.set_duplex(duplex);
                }
                let hdc = unsafe {
                    CreateDCW(
                        std::ptr::null(),
                        device.as_ptr(),
                        std::ptr::null(),
                        devmode.as_ptr(),
                    )
                };
                if !hdc.is_null() {
                    return Ok((hdc, devmode));
                }
            }
        }

        let hdc = unsafe {
            CreateDCW(
                std::ptr::null(),
                device.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if hdc.is_null() {
            return Err(anyhow!(
                "打开打印机「{printer}」失败（{}）",
                last_error()
            ));
        }
        Ok((hdc, DevMode::empty()))
    }

    fn print_pages(
        hdc: HDC,
        doc: &PdfDoc,
        from: usize,
        to: usize,
        copies: u16,
        job: &PrintJob,
    ) -> Result<usize> {
        let dpi = [
            unsafe { GetDeviceCaps(hdc, LOGPIXELSX as i32) }.max(72) as f32,
            unsafe { GetDeviceCaps(hdc, LOGPIXELSY as i32) }.max(72) as f32,
        ];
        let area = [
            unsafe { GetDeviceCaps(hdc, HORZRES as i32) }.max(1),
            unsafe { GetDeviceCaps(hdc, VERTRES as i32) }.max(1),
        ];

        unsafe {
            // 缩小位图时用半调抖动，避免细字发糊
            SetStretchBltMode(hdc, HALFTONE);
            SetBrushOrgEx(hdc, 0, 0, std::ptr::null_mut());
        }

        let title = doc
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "PDF".to_owned());
        // 只写文件名本身：微软「打印到 PDF」会把这个名字当成另存为的默认文件名
        let name: Vec<u16> = format!("{title}\0").encode_utf16().collect();
        let doc_info = DOCINFOW {
            cbSize: std::mem::size_of::<DOCINFOW>() as i32,
            lpszDocName: name.as_ptr(),
            lpszOutput: std::ptr::null(),
            lpszDatatype: std::ptr::null(),
            fwType: 0,
        };
        if unsafe { StartDocW(hdc, &doc_info) } <= 0 {
            return Err(anyhow!("启动打印任务失败（{}）", last_error()));
        }

        let mut sheets = 0usize;
        // 份数在驱动层不一定被正确处理，这里干脆自己循环，保证无论什么打印机张数都对
        for _ in 0..copies {
            for index in (from - 1)..to {
                print_one_page(hdc, doc, index, dpi, area, job)?;
                sheets += 1;
            }
        }

        if unsafe { EndDoc(hdc) } <= 0 {
            return Err(anyhow!("提交打印任务失败（{}）", last_error()));
        }
        Ok(sheets)
    }

    fn print_one_page(
        hdc: HDC,
        doc: &PdfDoc,
        index: usize,
        dpi: [f32; 2],
        area: [i32; 2],
        job: &PrintJob,
    ) -> Result<()> {
        let (page_w, page_h) = doc.page_size(index);

        // 按打印机分辨率换算这一页在纸上的像素尺寸
        let want_w = page_w / 72.0 * dpi[0];
        let want_h = page_h / 72.0 * dpi[1];

        // 方向只决定纸张朝哪（竖纸 / 横纸），文件内容永远保持正向，不跟着纸旋转。
        // 纸和页比例不一致时，内容按可打印区等比缩放后居中，剩下的部分就是留白。
        let (content_w, content_h) = (want_w, want_h);

        let factor = match job.scale {
            Scale::FitPage => (area[0] as f32 / content_w).min(area[1] as f32 / content_h),
            Scale::Actual => 1.0,
            Scale::Custom => {
                job.percent.clamp(Scale::PERCENT_MIN, Scale::PERCENT_MAX) as f32 / 100.0
            }
        };
        let dest_w = (content_w * factor).round().max(1.0) as i32;
        let dest_h = (content_h * factor).round().max(1.0) as i32;

        let rendered = doc.render(index, [dest_w as f32, dest_h as f32])?;
        let src_w = rendered.width_px;
        let src_h = rendered.height_px;
        let mut pixels = rendered.rgba;
        composite_on_white_bgra(&mut pixels);

        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: src_w as i32,
            // 负高度表示自上而下的行序，和 pdfium 给的数据一致
            biHeight: -(src_h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        // 居中输出；Actual / 放大后的自定义比例超出可打印区域时，GDI 会自动裁边
        let x = (area[0] - dest_w) / 2;
        let y = (area[1] - dest_h) / 2;

        if unsafe { StartPage(hdc) } <= 0 {
            return Err(anyhow!("开始第 {} 页失败（{}）", index + 1, last_error()));
        }
        let copied = unsafe {
            StretchDIBits(
                hdc,
                x,
                y,
                dest_w,
                dest_h,
                0,
                0,
                src_w as i32,
                src_h as i32,
                pixels.as_ptr() as *const c_void,
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            )
        };
        if copied == 0 {
            return Err(anyhow!(
                "向打印机输出第 {} 页失败（{}）",
                index + 1,
                last_error()
            ));
        }
        if unsafe { EndPage(hdc) } <= 0 {
            return Err(anyhow!("结束第 {} 页失败（{}）", index + 1, last_error()));
        }
        Ok(())
    }

    /// 打印机默认 DEVMODE 的自有缓冲区（`DocumentPropertiesW` 填进来）
    struct DevMode {
        buffer: Vec<u8>,
    }

    impl DevMode {
        fn empty() -> Self {
            Self { buffer: Vec::new() }
        }

        /// 取一份打印机默认 DEVMODE（纵向 A4 之类），失败返回 `None` 走无 DEVMODE 的退路
        fn query(printer: &str) -> Option<Self> {
            let device: Vec<u16> = printer.encode_utf16().chain(std::iter::once(0)).collect();
            let mut hprinter = PRINTER_HANDLE::default();
            if unsafe { OpenPrinterW(device.as_ptr(), &mut hprinter, std::ptr::null()) } == 0 {
                return None;
            }

            // fMode = 0 只问需要多大
            let size = unsafe {
                DocumentPropertiesW(
                    std::ptr::null_mut(),
                    hprinter,
                    device.as_ptr(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                )
            };
            if size <= 0 {
                unsafe { ClosePrinter(hprinter) };
                return None;
            }

            let mut buffer = vec![0u8; size as usize];
            let filled = unsafe {
                DocumentPropertiesW(
                    std::ptr::null_mut(),
                    hprinter,
                    device.as_ptr(),
                    buffer.as_mut_ptr() as *mut DEVMODEW,
                    std::ptr::null(),
                    DM_OUT_BUFFER,
                )
            };
            unsafe { ClosePrinter(hprinter) };

            // IDOK = 1
            (filled == 1).then_some(Self { buffer })
        }

        fn as_ptr(&self) -> *const DEVMODEW {
            if self.buffer.is_empty() {
                std::ptr::null()
            } else {
                self.buffer.as_ptr() as *const DEVMODEW
            }
        }

        /// 改纸张方向（驱动会据此旋转整张纸，而不是旋转内容）
        fn set_landscape(&mut self, landscape: bool) {
            if self.buffer.len() < std::mem::size_of::<DEVMODEW>() {
                return;
            }
            let devmode = self.buffer.as_mut_ptr() as *mut DEVMODEW;
            unsafe {
                (*devmode).dmFields |= DM_ORIENTATION;
                (*devmode).Anonymous1.Anonymous1.dmOrientation = if landscape {
                    DMORIENT_LANDSCAPE as i16
                } else {
                    DMORIENT_PORTRAIT as i16
                };
            }
        }

        /// 改色彩模式：彩色打印机才会走到这里
        fn set_color(&mut self, color: bool) {
            if self.buffer.len() < std::mem::size_of::<DEVMODEW>() {
                return;
            }
            let devmode = self.buffer.as_mut_ptr() as *mut DEVMODEW;
            unsafe {
                (*devmode).dmFields |= DM_COLOR;
                (*devmode).dmColor = if color {
                    DMCOLOR_COLOR
                } else {
                    DMCOLOR_MONOCHROME
                };
            }
        }

        /// 改双面方式：不支持的机器不会走到这里
        fn set_duplex(&mut self, duplex: Duplex) {
            if self.buffer.len() < std::mem::size_of::<DEVMODEW>() {
                return;
            }
            let devmode = self.buffer.as_mut_ptr() as *mut DEVMODEW;
            unsafe {
                (*devmode).dmFields |= DM_DUPLEX;
                (*devmode).dmDuplex = match duplex {
                    Duplex::Simplex => DMDUP_SIMPLEX,
                    Duplex::LongEdge => DMDUP_VERTICAL,
                    Duplex::ShortEdge => DMDUP_HORIZONTAL,
                };
            }
        }
    }

    /// 读一个以 0 结尾的 UTF-16 字符串
    unsafe fn wide_to_string(pointer: *const u16) -> String {
        let mut len = 0usize;
        while unsafe { *pointer.add(len) } != 0 {
            len += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(pointer, len) })
    }

    /// pdfium 给的是未预乘 RGBA；打印机要 32 位 BGRA，且页外透明区域应印成白纸。
    fn composite_on_white_bgra(pixels: &mut [u8]) {
        for pixel in pixels.chunks_exact_mut(4) {
            let alpha = pixel[3] as u32;
            let blend =
                |channel: u8| -> u8 { ((channel as u32 * alpha + 255 * (255 - alpha)) / 255) as u8 };
            let red = blend(pixel[0]);
            let green = blend(pixel[1]);
            let blue = blend(pixel[2]);
            pixel[0] = blue;
            pixel[1] = green;
            pixel[2] = red;
            pixel[3] = 255;
        }
    }

    fn last_error() -> String {
        let code = unsafe { GetLastError() };
        format!("Win32 错误码 {code}")
    }
}
