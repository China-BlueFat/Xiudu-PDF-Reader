//! 打印：Windows 下走系统打印对话框 + GDI 逐页输出。
//!
//! 流程：`PrintDlgW` 让用户选打印机（拿到打印机 HDC）→ `StartDocW` 开任务 →
//! 每页复用现有 pdfium 文档栅格化到打印分辨率 → `StretchDIBits` 贴进可打印区域 → `EndDoc`。
//!
//! 这里刻意不开后台线程：`pdfium-render` 的库绑定是进程级单例，
//! 第二次 `bind_to_library` 会直接报 `PdfiumLibraryBindingsAlreadyInitialized`，
//! 而 pdfium 的文档句柄也不适合跨线程用。所以打印同步执行，
//! 系统打印对话框本身是模态窗，渲染期间主界面短暂不刷新是可接受的。

use anyhow::Result;

use crate::engine::PdfDoc;

/// 打印结果
pub enum PrintOutcome {
    /// 用户在打印对话框里点了取消
    Cancelled,
    /// 已提交到打印机
    Printed { pages: usize, printer: String },
}

/// 取当前前台窗口的句柄，用作打印对话框的 owner。
#[cfg(windows)]
pub fn foreground_window() -> isize {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize }
}

#[cfg(not(windows))]
pub fn foreground_window() -> isize {
    0
}

/// 打印整份文档（页码范围由系统打印对话框决定）。
#[cfg(windows)]
pub fn print_document(hwnd: isize, doc: &PdfDoc) -> Result<PrintOutcome> {
    platform::run(hwnd, doc)
}

#[cfg(not(windows))]
pub fn print_document(_hwnd: isize, _doc: &PdfDoc) -> Result<PrintOutcome> {
    Err(anyhow::anyhow!(
        "打印目前只在 Windows 上实现（系统打印对话框 + GDI 打印管线）。"
    ))
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;

    use anyhow::{Result, anyhow};
    use windows_sys::Win32::Foundation::{GetLastError, GlobalFree, HGLOBAL, HWND};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HALFTONE,
        HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, SetBrushOrgEx, SetStretchBltMode,
        StretchDIBits, VERTRES,
    };
    use windows_sys::Win32::Storage::Xps::{
        AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage,
    };
    use windows_sys::Win32::System::Memory::GlobalLock;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC, PRINTDLGW, PrintDlgW,
    };

    use super::PrintOutcome;
    use crate::engine::PdfDoc;

    pub fn run(hwnd: isize, doc: &PdfDoc) -> Result<PrintOutcome> {
        let page_count = doc.page_count;
        if page_count == 0 {
            return Err(anyhow!("这个 PDF 里没有可打印的页面"));
        }

        let Some(choice) = choose_printer(hwnd, page_count)? else {
            return Ok(PrintOutcome::Cancelled);
        };
        let Choice {
            hdc,
            from,
            to,
            devmode,
            devnames,
        } = choice;

        let printer = if devmode.is_null() {
            String::new()
        } else {
            device_name(devmode)
        };

        let result = print_pages(hdc, doc, from, to);
        unsafe {
            if result.is_err() {
                AbortDoc(hdc);
            }
            DeleteDC(hdc);
            if !devmode.is_null() {
                GlobalFree(devmode);
            }
            if !devnames.is_null() {
                GlobalFree(devnames);
            }
        }

        result.map(|pages| PrintOutcome::Printed { pages, printer })
    }

    struct Choice {
        hdc: HDC,
        from: usize,
        to: usize,
        devmode: HGLOBAL,
        devnames: HGLOBAL,
    }

    /// 弹出系统打印对话框。返回 `Ok(None)` 表示用户取消。
    fn choose_printer(hwnd: isize, page_count: usize) -> Result<Option<Choice>> {
        let max_page = page_count.min(u16::MAX as usize) as u16;
        let mut dialog = PRINTDLGW {
            lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
            hwndOwner: hwnd as HWND,
            hDevMode: std::ptr::null_mut(),
            hDevNames: std::ptr::null_mut(),
            hDC: std::ptr::null_mut(),
            // PD_RETURNDC：返回打印机 DC；PD_NOSELECTION：本程序没有「选中区域」概念
            Flags: PD_RETURNDC | PD_NOSELECTION,
            nFromPage: 1,
            nToPage: max_page,
            nMinPage: 1,
            nMaxPage: max_page,
            nCopies: 1,
            hInstance: std::ptr::null_mut(),
            lCustData: 0,
            lpfnPrintHook: None,
            lpfnSetupHook: None,
            lpPrintTemplateName: std::ptr::null(),
            lpSetupTemplateName: std::ptr::null(),
            hPrintTemplate: std::ptr::null_mut(),
            hSetupTemplate: std::ptr::null_mut(),
        };

        if unsafe { PrintDlgW(&mut dialog) } == 0 {
            let code = unsafe { CommDlgExtendedError() };
            unsafe {
                if !dialog.hDevMode.is_null() {
                    GlobalFree(dialog.hDevMode);
                }
                if !dialog.hDevNames.is_null() {
                    GlobalFree(dialog.hDevNames);
                }
            }
            // 扩展错误码为 0 表示用户直接点了取消，不算故障
            return if code == 0 {
                Ok(None)
            } else {
                Err(anyhow!("打印对话框出错（CommDlgExtendedError = {code:#x}）"))
            };
        }

        if dialog.hDC.is_null() {
            return Err(anyhow!("没有拿到打印机的设备上下文（HDC）"));
        }

        let (from, to) = if dialog.Flags & PD_PAGENUMS != 0 {
            let from = dialog.nFromPage.max(1).min(max_page) as usize;
            let to = dialog.nToPage.max(1).min(max_page).max(from as u16) as usize;
            (from, to)
        } else {
            (1, page_count)
        };

        Ok(Some(Choice {
            hdc: dialog.hDC,
            from,
            to,
            devmode: dialog.hDevMode,
            devnames: dialog.hDevNames,
        }))
    }

    fn print_pages(hdc: HDC, doc: &PdfDoc, from: usize, to: usize) -> Result<usize> {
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

        let name: Vec<u16> = "绣读打印任务\0".encode_utf16().collect();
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

        let mut printed = 0usize;
        for index in (from - 1)..to {
            print_one_page(hdc, doc, index, dpi, area)?;
            printed += 1;
        }

        if unsafe { EndDoc(hdc) } <= 0 {
            return Err(anyhow!("提交打印任务失败（{}）", last_error()));
        }
        Ok(printed)
    }

    fn print_one_page(
        hdc: HDC,
        doc: &PdfDoc,
        index: usize,
        dpi: [f32; 2],
        area: [i32; 2],
    ) -> Result<()> {
        let (page_w, page_h) = doc.page_size(index);

        // 按打印机分辨率换算这一页在纸上的像素尺寸，再等比缩进可打印区域
        let want_w = page_w / 72.0 * dpi[0];
        let want_h = page_h / 72.0 * dpi[1];
        let fit = (area[0] as f32 / want_w).min(area[1] as f32 / want_h);
        let dest_w = (want_w * fit).round().max(1.0) as i32;
        let dest_h = (want_h * fit).round().max(1.0) as i32;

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

    /// 从 DEVMODE 里取打印机名（`dmDeviceName` 是结构体开头的 32 个 UTF-16 字符）
    fn device_name(devmode: HGLOBAL) -> String {
        let pointer = unsafe { GlobalLock(devmode) } as *const u16;
        if pointer.is_null() {
            return String::new();
        }
        let mut name = String::new();
        for index in 0..32 {
            let code = unsafe { *pointer.add(index) };
            if code == 0 {
                break;
            }
            if let Some(ch) = char::from_u32(code as u32) {
                name.push(ch);
            }
        }
        name.trim().to_owned()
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
