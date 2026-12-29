//! 应用图标：把 assets/app-icon.png 解码成 egui 需要的形式。
//!
//! 图标本身由 tools/make_icon.ps1 从原始 PNG 生成多尺寸 .ico（嵌进 exe 资源，
//! 见 build.rs）以及一张 256px PNG（运行时给窗口/任务栏用）。

const ICON_PNG: &[u8] = include_bytes!("../assets/app-icon.png");

/// 解码后的窗口图标；PNG 有问题时返回 None，不影响程序启动。
pub fn icon() -> Option<eframe::egui::IconData> {
    let img = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(eframe::egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

/// 直接挂到 ViewportBuilder 上，省得每处都写 if let。
pub fn apply(builder: eframe::egui::ViewportBuilder) -> eframe::egui::ViewportBuilder {
    match icon() {
        Some(data) => builder.with_icon(std::sync::Arc::new(data)),
        None => builder,
    }
}

/// 把同一份 logo 做成纹理，供欢迎页等界面内绘制使用（只做一次，之后复用）。
pub fn texture(ctx: &eframe::egui::Context) -> Option<eframe::egui::TextureHandle> {
    let id = eframe::egui::Id::new("app-icon-texture");
    if let Some(handle) = ctx.data(|data| data.get_temp::<eframe::egui::TextureHandle>(id)) {
        return Some(handle);
    }

    let data = icon()?;
    let image = eframe::egui::ColorImage::from_rgba_unmultiplied(
        [data.width as usize, data.height as usize],
        &data.rgba,
    );
    let handle = ctx.load_texture("app-icon", image, eframe::egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    Some(handle)
}
