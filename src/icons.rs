//! 工具栏图标：`assets/icons/*.png`（Material Symbols Outlined 线性字形）→ egui 纹理。
//!
//! 素材是与 iconfont 公共库 `pdf_sign`（cid=43307）同一套的线性图标，
//! 统一 24px 网格、单色描边，跟 Windows 11 的 Segoe Fluent Icons 观感一致。
//! 每张 PNG 是「白色字形 + 透明底」，绘制时用 [`Painter::image`] 的 tint 染成
//! 目标颜色，因此同一张素材既能画成正文黑、也能画成强调蓝或禁用灰。
//!
//! 素材用 `include_bytes!` 打进可执行文件，运行时不依赖 assets 目录；
//! 某张素材缺失或解码失败时静默回落到 [`crate::theme::draw_icon`] 的矢量绘制，
//! 界面不会出现空白按钮。

use std::collections::HashMap;
use std::sync::OnceLock;

use eframe::egui::{self, Color32, Painter, Rect, TextureHandle};

use crate::theme::Icon;

struct Assets {
    textures: HashMap<Icon, TextureHandle>,
}

static ASSETS: OnceLock<Assets> = OnceLock::new();

/// 纹理边长：图标内容区约 20px，64px 纹理在 100%~200% 缩放下都够清晰
const TEXTURE_SIDE: u32 = 64;

/// 图标 → 内嵌素材
const EMBEDDED: &[(Icon, &[u8])] = &[
    (Icon::Folder, include_bytes!("../assets/icons/folder.png")),
    (
        Icon::Document,
        include_bytes!("../assets/icons/picture_as_pdf.png"),
    ),
    (
        Icon::Files,
        include_bytes!("../assets/icons/folder_open.png"),
    ),
    (
        Icon::ChevronLeft,
        include_bytes!("../assets/icons/keyboard_arrow_left.png"),
    ),
    (
        Icon::ChevronRight,
        include_bytes!("../assets/icons/keyboard_arrow_right.png"),
    ),
    (Icon::Minus, include_bytes!("../assets/icons/remove.png")),
    (Icon::Plus, include_bytes!("../assets/icons/add.png")),
    (
        Icon::FitWidth,
        include_bytes!("../assets/icons/fit_screen.png"),
    ),
    (
        Icon::FitPage,
        include_bytes!("../assets/icons/open_in_full.png"),
    ),
    (Icon::List, include_bytes!("../assets/icons/view_list.png")),
    (Icon::Search, include_bytes!("../assets/icons/search.png")),
    (
        Icon::Contrast,
        include_bytes!("../assets/icons/contrast.png"),
    ),
    (
        Icon::Export,
        include_bytes!("../assets/icons/file_download.png"),
    ),
    (Icon::Print, include_bytes!("../assets/icons/print.png")),
    (Icon::Close, include_bytes!("../assets/icons/close.png")),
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
    // 字形本身在 24 网格里留了一圈空隙，稍微放大才和按钮的视觉尺寸对齐
    let target = rect.expand(1.0);
    painter.image(
        texture.id(),
        target,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        color,
    );
    true
}

/// PNG（白色字形 + 透明底）→ 64×64 的 egui 图像
fn decode(bytes: &[u8]) -> Option<egui::ColorImage> {
    let source = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let scaled = image::imageops::resize(
        &source,
        TEXTURE_SIDE,
        TEXTURE_SIDE,
        image::imageops::FilterType::Lanczos3,
    );
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [TEXTURE_SIDE as usize, TEXTURE_SIDE as usize],
        scaled.as_raw(),
    ))
}
