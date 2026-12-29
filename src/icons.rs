//! Windows 11 图标集：把 `assets/icons/*.ico` 解码成 egui 纹理，替换手绘矢量图标。
//!
//! 素材取自 Windows 11 Icons（`folders/`、`files/`、`emblems/`、`applications/`、
//! `devices/printers/`）。egui 不认 `.ico`，这里自己拆 ICO 容器：
//! 优先取面积最大条目里的 PNG 数据，其次按 32bpp BMP 解析，
//! 解码后缩到 64px 再上传纹理（比直接把 256px 缩到 20px 清晰得多）。
//!
//! 素材用 `include_bytes!` 打进可执行文件，运行时不依赖 assets 目录；
//! 某张素材缺失或解码失败时静默回落到 [`crate::theme::draw_icon`] 的矢量绘制，
//! 界面不会出现空白按钮。

use std::collections::HashMap;
use std::sync::OnceLock;

use eframe::egui::{self, Color32, Painter, Rect, TextureHandle};

use crate::theme::{Icon, TEXT_DISABLED};

struct Assets {
    textures: HashMap<Icon, TextureHandle>,
}

static ASSETS: OnceLock<Assets> = OnceLock::new();

/// 纹理边长：图标按钮内容区约 20px，64px 纹理在 100%~200% 缩放下都够清晰
const TEXTURE_SIDE: u32 = 64;

/// 图标 → 内嵌素材
const EMBEDDED: &[(Icon, &[u8])] = &[
    (Icon::Folder, include_bytes!("../assets/icons/folder.ico")),
    (
        Icon::Document,
        include_bytes!("../assets/icons/document.ico"),
    ),
    (Icon::List, include_bytes!("../assets/icons/list.ico")),
    (Icon::Search, include_bytes!("../assets/icons/search.ico")),
    (
        Icon::Contrast,
        include_bytes!("../assets/icons/contrast.ico"),
    ),
    (Icon::Export, include_bytes!("../assets/icons/download.ico")),
    (Icon::Print, include_bytes!("../assets/icons/printer.ico")),
    (Icon::Files, include_bytes!("../assets/icons/explorer.ico")),
];

/// 启动时解码全部素材并上传纹理（必须在创建窗口后拿到 `egui::Context` 时调用）
pub fn init(ctx: &egui::Context) {
    let mut textures = HashMap::new();
    for (icon, bytes) in EMBEDDED {
        match decode(bytes) {
            Some(image) => {
                let handle =
                    ctx.load_texture(format!("icon-{icon:?}"), image, egui::TextureOptions::LINEAR);
                textures.insert(*icon, handle);
            }
            None => eprintln!("图标素材解码失败：{icon:?}，将回落到矢量绘制"),
        }
    }
    let _ = ASSETS.set(Assets { textures });
}

/// 在 `rect` 内画一张图标素材；返回 `false` 表示这张素材不可用，调用方应改画矢量图
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) -> bool {
    let Some(assets) = ASSETS.get() else {
        return false;
    };
    let Some(texture) = assets.textures.get(&icon) else {
        return false;
    };
    // 彩色图标比线性矢量略大一点才够醒目
    let target = rect.expand(2.0);
    // 只有禁用态淡出，其余保持素材原色
    let tint = if color == TEXT_DISABLED {
        Color32::from_white_alpha(80)
    } else {
        Color32::WHITE
    };
    painter.image(
        texture.id(),
        target,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        tint,
    );
    true
}

/// ICO → 64×64 的 egui 图像
fn decode(bytes: &[u8]) -> Option<egui::ColorImage> {
    let (width, height, rgba) = decode_rgba(bytes)?;
    let buffer = image::RgbaImage::from_raw(width, height, rgba)?;
    let scaled = image::imageops::resize(
        &buffer,
        TEXTURE_SIDE,
        TEXTURE_SIDE,
        image::imageops::FilterType::Lanczos3,
    );
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [TEXTURE_SIDE as usize, TEXTURE_SIDE as usize],
        scaled.as_raw(),
    ))
}

fn decode_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.len() < 6 {
        return None;
    }
    // ICONDIR：reserved=0, type=1(图标), count
    if u16::from_le_bytes([bytes[0], bytes[1]]) != 0
        || u16::from_le_bytes([bytes[2], bytes[3]]) != 1
    {
        return None;
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;

    // 挑面积最大的条目：这个图标集里 256×256 一般是 PNG，其余尺寸是 32bpp BMP
    let mut best: Option<(u32, usize, usize)> = None;
    for index in 0..count {
        let head = 6 + index * 16;
        let Some(entry) = bytes.get(head..head + 16) else {
            continue;
        };
        let width = if entry[0] == 0 { 256 } else { entry[0] as u32 };
        let height = if entry[1] == 0 { 256 } else { entry[1] as u32 };
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        if offset + size > bytes.len() {
            continue;
        }
        if best.is_none_or(|(area, _, _)| width * height >= area) {
            best = Some((width * height, offset, size));
        }
    }

    let (_, offset, size) = best?;
    let payload = &bytes[offset..offset + size];

    if payload.starts_with(&[0x89, b'P', b'N', b'G']) {
        let image = image::load_from_memory_with_format(payload, image::ImageFormat::Png)
            .ok()?
            .to_rgba8();
        let (width, height) = image.dimensions();
        return Some((width, height, image.into_raw()));
    }

    decode_bmp(payload)
}

/// ICO 里的 BMP 条目：BITMAPINFOHEADER + 自下而上的 BGRA 像素
fn decode_bmp(payload: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if payload.len() < 40 {
        return None;
    }
    let header = u32::from_le_bytes(payload[0..4].try_into().ok()?) as usize;
    let width = i32::from_le_bytes(payload[4..8].try_into().ok()?);
    // 结构里的高度是「图像高 + AND 掩码高」，除以 2 才是真实高度
    let height = i32::from_le_bytes(payload[8..12].try_into().ok()?) / 2;
    let bit_count = u16::from_le_bytes(payload[14..16].try_into().ok()?);
    if width <= 0 || height <= 0 || bit_count != 32 {
        return None;
    }

    let (width, height) = (width as usize, height as usize);
    let stride = width * 4;
    if payload.len() < header + stride * height {
        return None;
    }

    let mut rgba = vec![0u8; width * height * 4];
    for y in 0..height {
        let row = header + (height - 1 - y) * stride;
        for x in 0..width {
            let src = row + x * 4;
            let dst = (y * width + x) * 4;
            rgba[dst] = payload[src + 2];
            rgba[dst + 1] = payload[src + 1];
            rgba[dst + 2] = payload[src];
            rgba[dst + 3] = payload[src + 3];
        }
    }
    Some((width as u32, height as u32, rgba))
}
