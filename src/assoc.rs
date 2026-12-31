//! 把咻Do 登记成 PDF 的打开方式，并让 `.pdf` 文件用专属图标。
//!
//! 分两块写：
//! 1. **应用条目**（`Software\Classes\Applications\rust-pdf-reader.exe`）——Explorer
//!    的「打开方式 / 默认应用」认这条：里面放打开命令、`SupportedTypes=.pdf`、
//!    `FriendlyAppName` 和 `DefaultIcon`。本机策略（安全软件）会拦
//!    `Classes\<ProgID>\shell\open\command`，但 `Applications\…\shell\open\command`
//!    放行，所以真正能让双击打开的是这一条。
//! 2. **ProgID** `Xiudo.Pdf`——类型名 + `DefaultIcon`（`.pdf` 换成新图标就靠它）。
//!    它的 `shell\open\command` 能写就写，被拦下不算失败，反正应用条目已经兜住。
//!
//! 「默认应用」本身没法由程序硬写（Windows 的 UserChoice 带哈希校验），只能把候选
//! 备好，由用户在「设置 → 默认应用」或右键「打开方式」里点一次。

use anyhow::{Context, Result};
use std::path::PathBuf;

use crate::reg;

/// 内嵌的 .pdf 文件图标（9 个尺寸，16–256）
const PDF_ICO: &[u8] = include_bytes!("../assets/pdf-file.ico");

/// ProgID：注册表里的类型标识
pub const PROG_ID: &str = "Xiudo.Pdf";
/// 程序在系统里显示的名字
pub const APP_NAME: &str = "咻Do";
/// 类型在属性里显示的名字
const TYPE_NAME: &str = "PDF 文档";

/// 安装结果：哪些写成了、哪些被本机策略拦了
pub struct Report {
    /// 图标落地路径
    pub icon: PathBuf,
    /// 应用条目的打开命令
    pub command: String,
    /// `Applications\…` 应用条目是否完整可启动
    pub app_ready: bool,
    /// ProgID 的 `shell\open\command` 是否写成（被拦不影响双击打开）
    pub progid_command: bool,
    /// 「打开方式」候选是否至少写进去一处
    pub open_with: bool,
}

/// 内嵌图标写到本地，返回路径（每次安装都覆写，保证内容是最新的）
pub fn icon_path() -> Result<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .context("找不到 LOCALAPPDATA")?
        .join("rust-pdf-reader");
    std::fs::create_dir_all(&dir).with_context(|| format!("创建目录失败：{}", dir.display()))?;
    let path = dir.join("pdf-file.ico");
    std::fs::write(&path, PDF_ICO).with_context(|| format!("写入图标失败：{}", path.display()))?;
    Ok(path)
}

/// exe 文件名，用来拼 `Applications\<exe>` 这条注册表路径
fn exe_name() -> Result<String> {
    let exe = std::env::current_exe()?;
    Ok(exe
        .file_name()
        .with_context(|| format!("取文件名失败：{}", exe.display()))?
        .to_string_lossy()
        .into_owned())
}

/// 注册应用条目 + ProgID + 打开方式候选 + 默认应用候选
pub fn install() -> Result<Report> {
    let exe = std::env::current_exe()?;
    let exe_text = exe.display().to_string();
    let command = format!("\"{exe_text}\" \"%1\"");
    let icon = icon_path()?;
    let icon_value = format!("\"{}\",0", icon.display());
    let name = exe_name()?;

    // ---- 1. 应用条目：双击打开靠这条 ----
    let app = format!("Software\\Classes\\Applications\\{name}");
    let app_icon = format!("{app}\\DefaultIcon");
    let app_command = format!("{app}\\shell\\open\\command");
    let app_types = format!("{app}\\SupportedTypes");
    let mut app_ready = true;
    let writes: [(&str, &str, &str); 4] = [
        (app.as_str(), "FriendlyAppName", APP_NAME),
        (app_icon.as_str(), "", icon_value.as_str()),
        (app_command.as_str(), "", command.as_str()),
        (app_types.as_str(), ".pdf", ""),
    ];
    for (key, value, data) in writes {
        if let Err(err) = reg::set_value(key, value, data) {
            app_ready = false;
            eprintln!("应用条目写入失败：{err:#}");
        }
    }

    // ---- 2. ProgID：类型名 + 文件图标 ----
    let prog = format!("Software\\Classes\\{PROG_ID}");
    reg::set_value(&prog, "", TYPE_NAME)?;
    reg::set_value(&format!("{prog}\\DefaultIcon"), "", &icon_value)?;
    // 这条在本机会被安全策略拦成错误码 5，拦了就降级，不影响双击
    let progid_command = reg::set_value(&format!("{prog}\\shell\\open\\command"), "", &command).is_ok();

    // ---- 3. 「打开方式」候选：Classes 下这条通常可写，FileExts 被拦就算了 ----
    let mut open_with = false;
    for key in [
        "Software\\Classes\\.pdf\\OpenWithProgids",
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\.pdf\\OpenWithProgids",
    ] {
        if reg::set_value(key, PROG_ID, "").is_ok() {
            open_with = true;
        }
    }

    // ---- 4. 默认应用候选（设置 → 默认应用 里能按类型选咻Do）----
    let caps = format!("Software\\{PROG_ID}\\Capabilities");
    reg::set_value(&caps, "", APP_NAME)?;
    reg::set_value(&caps, "ApplicationName", APP_NAME)?;
    reg::set_value(&caps, "ApplicationDescription", "咻Do PDF 阅读器")?;
    reg::set_value(&format!("{caps}\\FileAssociations"), ".pdf", PROG_ID)?;
    reg::set_value("Software\\RegisteredApplications", APP_NAME, &caps)?;

    reg::notify_shell();

    Ok(Report {
        icon,
        command,
        app_ready,
        progid_command,
        open_with,
    })
}

/// 撤销：删应用条目、ProgID、候选和 RegisteredApplications 那一条
pub fn uninstall() -> Result<()> {
    if let Ok(name) = exe_name() {
        reg::delete_tree(&format!("Software\\Classes\\Applications\\{name}"))?;
    }
    reg::delete_value("Software\\Classes\\.pdf\\OpenWithProgids", PROG_ID)?;
    reg::delete_value(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\.pdf\\OpenWithProgids",
        PROG_ID,
    )?;
    reg::delete_value("Software\\Classes\\.pdf\\OpenWithList", "咻Do")?;
    reg::delete_value(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\.pdf\\OpenWithList",
        "咻Do",
    )?;
    reg::delete_value("Software\\RegisteredApplications", APP_NAME)?;
    reg::delete_tree(&format!("Software\\{PROG_ID}"))?;
    reg::delete_tree(&format!("Software\\Classes\\{PROG_ID}"))?;
    reg::notify_shell();
    Ok(())
}

/// 当前是否已注册（应用条目在就算）
pub fn is_installed() -> bool {
    match exe_name() {
        Ok(name) => reg::has_value(
            &format!("Software\\Classes\\Applications\\{name}\\shell\\open\\command"),
            "",
        ),
        Err(_) => false,
    }
}
