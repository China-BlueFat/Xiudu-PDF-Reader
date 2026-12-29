//! 打印：**自研打印页面**（界面在 `main.rs` 里用 egui 画）+ Win32/GDI 逐页输出。
//!
//! 这里不再调用系统 `PrintDlgW` 打印对话框，打印机由界面里的下拉框给出名字，
//! `CreateDCW` 直接拿到该打印机的 HDC：
//!
//! 1. `EnumPrintersW` 枚举本机/网络打印机，`GetDefaultPrinterW` 取默认打印机，供界面下拉框使用；
//! 2. `CreateDCW(null, 打印机名, null, null)` 取 HDC → `StartDocW` 开任务；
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
}

impl PrintJob {
    /// 这份任务实际会输出的张数（页数 × 份数）
    #[allow(dead_code)]
    pub fn sheets(&self) -> usize {
        let pages = self.to.saturating_sub(self.from) + 1;
        pages * self.copies.max(1) as usize
    }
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
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDCW, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps,
        HALFTONE, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, SetBrushOrgEx,
        SetStretchBltMode, StretchDIBits, VERTRES,
    };
    use windows_sys::Win32::Graphics::Printing::{
        EnumPrintersW, GetDefaultPrinterW, PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL,
        PRINTER_INFO_4W,
    };
    use windows_sys::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};

    use super::{PrintJob, Scale};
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

        let device: Vec<u16> = printer.encode_utf16().chain(std::iter::once(0)).collect();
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

        let result = print_pages(hdc, doc, from, to, copies, job.scale);
        unsafe {
            if result.is_err() {
                AbortDoc(hdc);
            }
            DeleteDC(hdc);
        }
        result
    }

    fn print_pages(
        hdc: HDC,
        doc: &PdfDoc,
        from: usize,
        to: usize,
        copies: u16,
        scale: Scale,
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
                print_one_page(hdc, doc, index, dpi, area, scale)?;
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
        scale: Scale,
    ) -> Result<()> {
        let (page_w, page_h) = doc.page_size(index);

        // 按打印机分辨率换算这一页在纸上的像素尺寸；FitPage 再等比缩进可打印区域
        let want_w = page_w / 72.0 * dpi[0];
        let want_h = page_h / 72.0 * dpi[1];
        let factor = match scale {
            Scale::FitPage => (area[0] as f32 / want_w).min(area[1] as f32 / want_h),
            Scale::Actual => 1.0,
        };
        let dest_w = (want_w * factor).round().max(1.0) as i32;
        let dest_h = (want_h * factor).round().max(1.0) as i32;

        let rendered = doc.render(index, [dest_w as f32, dest_h as f32])?;
        let src_w = rendered.width_px as i32;
        let src_h = rendered.height_px as i32;
        let mut pixels = rendered.rgba;
        composite_on_white_bgra(&mut pixels);

        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: src_w,
            // 负高度表示自上而下的行序，和 pdfium 给的数据一致
            biHeight: -src_h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        // 居中输出；Actual 模式下超出可打印区域的边会被 GDI 自动裁掉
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
                src_w,
                src_h,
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
