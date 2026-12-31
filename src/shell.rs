//! 在 Windows 资源管理器里挂上「打印」右键菜单。
//!
//! 用的是**静态动词**（`HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\…`）：
//! 不需要写 COM 扩展、不用管理员权限、改完立即生效（必要时重启 explorer 刷菜单缓存）。
//!
//! 多选行为由 `MultiSelectModel=Player` 决定：Explorer 会把选中的多个 PDF 一次性
//! 塞进同一个进程；个别场景下仍会按文件逐个调用，这时由 `printwin` 的队列把
//! 多个进程的文件汇总起来，只开一个打印窗口、按文件名排序输出。
//!
//! 想换 exe 位置或不想用了，跑 `rust-pdf-reader --install-shell` / `--uninstall-shell` 即可
//! （顺带把文件关联一起装上/卸掉，见 `assoc.rs`）。

use crate::reg;

/// 动词的注册表位置（HKCU 下，对当前用户生效）
const VERB_KEY: &str = "Software\\Classes\\SystemFileAssociations\\.pdf\\shell\\XiudoBatchPrint";
/// 右键菜单里显示的名字
pub const MENU_LABEL: &str = "打印";

/// 注册（覆盖写）右键菜单，返回写进去的命令行
pub fn install() -> anyhow::Result<String> {
    let exe = std::env::current_exe()?;
    let exe_text = exe.display().to_string();
    let command = format!("\"{exe_text}\" --print \"%1\"");
    let icon = format!("\"{exe_text}\",0");

    reg::set_value(VERB_KEY, "", MENU_LABEL)?;
    // Player：多选时 Explorer 把所有文件交给同一个进程
    reg::set_value(VERB_KEY, "MultiSelectModel", "Player")?;
    reg::set_value(VERB_KEY, "Icon", &icon)?;
    reg::set_value(&format!("{VERB_KEY}\\command"), "", &command)?;
    reg::notify_shell();

    Ok(command)
}

/// 移除右键菜单
pub fn uninstall() -> anyhow::Result<()> {
    reg::delete_tree(VERB_KEY)?;
    reg::notify_shell();
    Ok(())
}

/// 当前是否已注册
pub fn is_installed() -> bool {
    reg::has_value(VERB_KEY, "MultiSelectModel")
}
