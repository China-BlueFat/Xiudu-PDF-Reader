//! 在 Windows 资源管理器里挂上「批量打印」右键菜单。
//!
//! 用的是**静态动词**（`HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\…`）：
//! 不需要写 COM 扩展、不用管理员权限、改完立即生效（必要时重启 explorer 刷菜单缓存）。
//!
//! 多选行为由 `MultiSelectModel=Player` 决定：Explorer 会把选中的多个 PDF 一次性
//! 塞进同一个进程；个别场景下仍会按文件逐个调用，这时由 `printwin` 的队列把
//! 多个进程的文件汇总起来，只开一个打印窗口、按文件名排序输出。
//!
//! 想换 exe 位置或不想用了，跑 `rust-pdf-reader --install-shell` / `--uninstall-shell` 即可。

/// 动词的注册表位置（HKCU 下，对当前用户生效）
const VERB_KEY: &str = "Software\\Classes\\SystemFileAssociations\\.pdf\\shell\\XiuduBatchPrint";
/// 右键菜单里显示的名字
pub const MENU_LABEL: &str = "批量打印（绣读）";

/// 注册（覆盖写）右键菜单，返回写进去的命令行
pub fn install() -> anyhow::Result<String> {
    let exe = std::env::current_exe()?;
    let exe_text = exe.display().to_string();
    let command = format!("\"{exe_text}\" --print \"%1\"");
    let icon = format!("\"{exe_text}\",0");

    platform::set_value(VERB_KEY, "", MENU_LABEL)?;
    // Player：多选时 Explorer 把所有文件交给同一个进程
    platform::set_value(VERB_KEY, "MultiSelectModel", "Player")?;
    platform::set_value(VERB_KEY, "Icon", &icon)?;
    platform::set_value(&format!("{VERB_KEY}\\command"), "", &command)?;

    Ok(command)
}

/// 移除右键菜单
pub fn uninstall() -> anyhow::Result<()> {
    platform::delete_tree(VERB_KEY)
}

/// 当前是否已注册
pub fn is_installed() -> bool {
    platform::has_value(VERB_KEY, "MultiSelectModel")
}

#[cfg(windows)]
mod platform {
    use anyhow::{Result, anyhow};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW,
    };

    /// KEY_ALL_ACCESS：读写全权限
    const KEY_ALL_ACCESS: u32 = 0xF003F;
    /// KEY_READ
    const KEY_READ: u32 = 0x20019;
    /// REG_SZ：普通字符串
    const REG_SZ: u32 = 1;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 创建/打开子键并写入一个字符串值（`name` 传空串即默认值）
    pub fn set_value(subkey: &str, name: &str, data: &str) -> Result<()> {
        unsafe {
            let subkey_w = wide(subkey);
            let mut key: HKEY = std::ptr::null_mut();
            let mut disposition: u32 = 0;
            let status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_ALL_ACCESS,
                std::ptr::null(),
                &mut key,
                &mut disposition,
            );
            if status != 0 {
                return Err(anyhow!("创建注册表项失败（错误码 {status}）：{subkey}"));
            }

            let name_w = wide(name);
            let data_w = wide(data);
            let status = RegSetValueExW(
                key,
                name_w.as_ptr(),
                0,
                REG_SZ,
                data_w.as_ptr() as *const u8,
                (data_w.len() * std::mem::size_of::<u16>()) as u32,
            );
            RegCloseKey(key);
            if status != 0 {
                return Err(anyhow!("写入注册表值失败（错误码 {status}）：{name}"));
            }
        }
        Ok(())
    }

    /// 判断某个值是否存在（用于确认菜单是否已注册）
    pub fn has_value(subkey: &str, name: &str) -> bool {
        unsafe {
            let subkey_w = wide(subkey);
            let mut key: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_READ,
                &mut key,
            ) != 0
            {
                return false;
            }
            let name_w = wide(name);
            let mut kind: u32 = 0;
            let mut size: u32 = 0;
            let status = RegQueryValueExW(
                key,
                name_w.as_ptr(),
                std::ptr::null(),
                &mut kind,
                std::ptr::null_mut(),
                &mut size,
            );
            RegCloseKey(key);
            status == 0
        }
    }

    /// 删除整个动词子树
    pub fn delete_tree(subkey: &str) -> Result<()> {
        unsafe {
            let subkey_w = wide(subkey);
            let status = RegDeleteTreeW(HKEY_CURRENT_USER, subkey_w.as_ptr());
            if status != 0 {
                return Err(anyhow!("删除注册表项失败（错误码 {status}）：{subkey}"));
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    use anyhow::{Result, anyhow};

    pub fn set_value(_subkey: &str, _name: &str, _data: &str) -> Result<()> {
        Err(anyhow!("资源管理器右键菜单只在 Windows 上注册"))
    }

    pub fn has_value(_subkey: &str, _name: &str) -> bool {
        false
    }

    pub fn delete_tree(_subkey: &str) -> Result<()> {
        Err(anyhow!("资源管理器右键菜单只在 Windows 上注册"))
    }
}
