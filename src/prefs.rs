//! 轻量偏好存储：窗口位置、缩放、上次打开的文件、打印页选项。
//!
//! 为了不引入额外依赖，这里用「key \t value」的纯文本格式，每行一条。

use std::fs;
use std::path::{Path, PathBuf};

use crate::print::{ColorMode, Duplex, Orientation, Scale};

const MAX_RECENT: usize = 8;

/// 阅读区的缩放方式：跟着窗口走，还是固定比例
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZoomMode {
    Manual,
    FitWidth,
    FitPage,
}

impl ZoomMode {
    fn to_text(self) -> &'static str {
        match self {
            ZoomMode::Manual => "manual",
            ZoomMode::FitWidth => "fitwidth",
            ZoomMode::FitPage => "fitpage",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "manual" => Some(ZoomMode::Manual),
            "fitwidth" => Some(ZoomMode::FitWidth),
            "fitpage" => Some(ZoomMode::FitPage),
            _ => None,
        }
    }
}

/// 窗口尺寸/位置（逻辑点）；`x`、`y` 用 0 基屏幕坐标
type Spot = (f32, f32);

#[derive(Debug, Clone)]
pub struct Prefs {
    pub invert: bool,
    pub last_file: Option<PathBuf>,
    pub last_page: usize,
    pub recent: Vec<PathBuf>,
    /// 侧栏「文件」页签最近浏览的文件夹
    pub last_folder: Option<PathBuf>,

    /// 主窗口的内尺寸、左上角位置、是否最大化
    pub window_size: Option<Spot>,
    pub window_pos: Option<Spot>,
    pub window_maximized: bool,

    /// 阅读缩放：默认「适宽度」，手动缩放时记住具体比例
    pub zoom_mode: ZoomMode,
    pub zoom: f32,

    /// 打印窗口：尺寸、位置，以及上次用的那一套打印选项
    pub print_size: Option<Spot>,
    pub print_pos: Option<Spot>,
    pub print_printer: Option<String>,
    pub print_orientation: Orientation,
    pub print_scale: Scale,
    pub print_percent: u16,
    pub print_color: ColorMode,
    pub print_duplex: Duplex,
    pub print_copies: u16,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            invert: false,
            last_file: None,
            last_page: 0,
            recent: Vec::new(),
            last_folder: None,
            window_size: None,
            window_pos: None,
            window_maximized: false,
            zoom_mode: ZoomMode::FitWidth,
            zoom: 1.0,
            print_size: None,
            print_pos: None,
            print_printer: None,
            print_orientation: Orientation::Auto,
            print_scale: Scale::FitPage,
            print_percent: 100,
            print_color: ColorMode::Color,
            print_duplex: Duplex::Simplex,
            print_copies: 1,
        }
    }
}

impl Prefs {
    pub fn load() -> Self {
        let mut prefs = Prefs::default();
        let Some(path) = Self::store_path() else {
            return prefs;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return prefs;
        };

        for line in text.lines() {
            let Some((key, value)) = line.split_once('\t') else {
                continue;
            };
            match key {
                "invert" => prefs.invert = value == "1",
                "last_file" if !value.is_empty() => {
                    prefs.last_file = Some(PathBuf::from(value));
                }
                "last_page" => prefs.last_page = value.parse().unwrap_or(0),
                "last_folder" if !value.is_empty() => {
                    prefs.last_folder = Some(PathBuf::from(value));
                }
                "recent" if !value.is_empty() => {
                    let path = PathBuf::from(value);
                    if !prefs.recent.contains(&path) {
                        prefs.recent.push(path);
                    }
                }
                "window_size" => prefs.window_size = parse_spot(value),
                "window_pos" => prefs.window_pos = parse_spot(value),
                "window_max" => prefs.window_maximized = value == "1",
                "zoom_mode" => {
                    if let Some(mode) = ZoomMode::parse(value) {
                        prefs.zoom_mode = mode;
                    }
                }
                "zoom" => {
                    if let Ok(zoom) = value.parse::<f32>() {
                        prefs.zoom = zoom.clamp(0.2, 8.0);
                    }
                }
                "print_size" => prefs.print_size = parse_spot(value),
                "print_pos" => prefs.print_pos = parse_spot(value),
                "print_printer" if !value.is_empty() => {
                    prefs.print_printer = Some(value.to_owned());
                }
                "print_orientation" => {
                    prefs.print_orientation = match value {
                        "portrait" => Orientation::Portrait,
                        "landscape" => Orientation::Landscape,
                        _ => Orientation::Auto,
                    }
                }
                "print_scale" => {
                    prefs.print_scale = match value {
                        "actual" => Scale::Actual,
                        "custom" => Scale::Custom,
                        _ => Scale::FitPage,
                    }
                }
                "print_percent" => {
                    prefs.print_percent = value
                        .parse()
                        .unwrap_or(100)
                        .clamp(Scale::PERCENT_MIN, Scale::PERCENT_MAX)
                }
                "print_color" => {
                    prefs.print_color = if value == "mono" {
                        ColorMode::Mono
                    } else {
                        ColorMode::Color
                    }
                }
                "print_duplex" => {
                    prefs.print_duplex = Duplex::parse(value).unwrap_or(Duplex::Simplex)
                }
                "print_copies" => prefs.print_copies = value.parse().unwrap_or(1).clamp(1, 999),
                _ => {}
            }
        }

        prefs.recent.truncate(MAX_RECENT);
        prefs
    }

    pub fn save(&self) {
        let Some(path) = Self::store_path() else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }

        let mut out = String::new();
        out.push_str(&format!("invert\t{}\n", if self.invert { 1 } else { 0 }));
        out.push_str(&format!("last_page\t{}\n", self.last_page));
        if let Some(file) = &self.last_file {
            out.push_str(&format!("last_file\t{}\n", file.display()));
        }
        if let Some(folder) = &self.last_folder {
            out.push_str(&format!("last_folder\t{}\n", folder.display()));
        }

        if let Some(size) = self.window_size {
            out.push_str(&format!("window_size\t{}\n", spot_text(size)));
        }
        if let Some(pos) = self.window_pos {
            out.push_str(&format!("window_pos\t{}\n", spot_text(pos)));
        }
        out.push_str(&format!(
            "window_max\t{}\n",
            if self.window_maximized { 1 } else { 0 }
        ));
        out.push_str(&format!("zoom_mode\t{}\n", self.zoom_mode.to_text()));
        out.push_str(&format!("zoom\t{:.3}\n", self.zoom));

        if let Some(size) = self.print_size {
            out.push_str(&format!("print_size\t{}\n", spot_text(size)));
        }
        if let Some(pos) = self.print_pos {
            out.push_str(&format!("print_pos\t{}\n", spot_text(pos)));
        }
        if let Some(printer) = &self.print_printer {
            out.push_str(&format!("print_printer\t{printer}\n"));
        }
        out.push_str(&format!(
            "print_orientation\t{}\n",
            match self.print_orientation {
                Orientation::Auto => "auto",
                Orientation::Portrait => "portrait",
                Orientation::Landscape => "landscape",
            }
        ));
        out.push_str(&format!(
            "print_scale\t{}\n",
            match self.print_scale {
                Scale::FitPage => "fitpage",
                Scale::Actual => "actual",
                Scale::Custom => "custom",
            }
        ));
        out.push_str(&format!("print_percent\t{}\n", self.print_percent));
        out.push_str(&format!(
            "print_color\t{}\n",
            match self.print_color {
                ColorMode::Color => "color",
                ColorMode::Mono => "mono",
            }
        ));
        out.push_str(&format!("print_duplex\t{}\n", self.print_duplex.to_text()));
        out.push_str(&format!("print_copies\t{}\n", self.print_copies));

        for item in self.recent.iter().take(MAX_RECENT) {
            out.push_str(&format!("recent\t{}\n", item.display()));
        }

        let _ = fs::write(path, out);
    }

    /// 记录一次成功打开（更新最近列表 + 上次文件）
    pub fn remember_open(&mut self, path: &Path) {
        self.last_file = Some(path.to_path_buf());
        self.recent.retain(|item| item != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(MAX_RECENT);
        self.save();
    }

    /// 记下主窗口此刻的尺寸 / 位置 / 是否最大化
    pub fn remember_window(&mut self, size: Spot, pos: Spot, maximized: bool) {
        self.window_size = Some(size);
        self.window_pos = Some(pos);
        self.window_maximized = maximized;
    }

    /// 记下阅读缩放方式
    pub fn remember_zoom(&mut self, mode: ZoomMode, zoom: f32) {
        self.zoom_mode = mode;
        self.zoom = zoom;
    }

    /// 记下打印窗口的尺寸 / 位置
    pub fn remember_print_window(&mut self, size: Spot, pos: Spot) {
        self.print_size = Some(size);
        self.print_pos = Some(pos);
    }

    fn store_path() -> Option<PathBuf> {
        config_dir().map(|dir| dir.join("prefs.txt"))
    }
}

fn spot_text(spot: Spot) -> String {
    format!("{:.1}x{:.1}", spot.0, spot.1)
}

fn parse_spot(value: &str) -> Option<Spot> {
    let (x, y) = value.split_once('x')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

fn config_dir() -> Option<PathBuf> {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return Some(PathBuf::from(appdata).join("rust-pdf-reader"));
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(xdg).join("rust-pdf-reader"));
    }
    std::env::var("HOME")
        .ok()
        .map(|home| PathBuf::from(home).join(".config").join("rust-pdf-reader"))
}
