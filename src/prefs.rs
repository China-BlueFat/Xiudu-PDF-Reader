//! 轻量偏好存储：记住上次打开的文件、页码和最近打开列表。
//!
//! 为了不引入额外依赖，这里用「key \t value」的纯文本格式，每行一条。

use std::fs;
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 8;

#[derive(Debug, Clone)]
pub struct Prefs {
    pub invert: bool,
    pub last_file: Option<PathBuf>,
    pub last_page: usize,
    pub recent: Vec<PathBuf>,
    /// 侧栏「文件」页签最近浏览的文件夹
    pub last_folder: Option<PathBuf>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            invert: false,
            last_file: None,
            last_page: 0,
            recent: Vec::new(),
            last_folder: None,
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

    fn store_path() -> Option<PathBuf> {
        config_dir().map(|dir| dir.join("prefs.txt"))
    }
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
