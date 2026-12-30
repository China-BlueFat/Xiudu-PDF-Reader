//! HKCU 注册表小工具：右键菜单（`shell.rs`）和文件关联（`assoc.rs`）共用。
//!
//! 只用当前用户的最小权限：不碰 HKLM、不需要管理员。

#[cfg(windows)]
mod platform {
    use anyhow::{Result, anyhow};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW,
        RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };

    /// KEY_SET_VALUE：只写值，够用且不碰键的 ACL（`.pdf\OpenWithProgids` 这类键
    /// 属于系统托管，多要权限会被拒（错误码 5））
    const KEY_SET_VALUE: u32 = 0x0002;
    /// 写值 + 建子键（新建 ProgID 这类键时需要）
    const KEY_WRITE: u32 = KEY_SET_VALUE | 0x0004;
    /// KEY_QUERY_VALUE
    const KEY_QUERY_VALUE: u32 = 0x0001;
    /// KEY_READ
    const KEY_READ: u32 = 0x20019;
    /// REG_SZ：普通字符串
    const REG_SZ: u32 = 1;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 创建/打开子键并写入一个字符串值（`name` 传空串即默认值）
    ///
    /// 先按「写值 + 建子键」申请权限；系统托管的键（`.pdf\OpenWithProgids` 之类）
    /// 只给了写值权限，多要建子键的权限会被拒（错误码 5），所以失败后退到只写值。
    pub fn set_value(subkey: &str, name: &str, data: &str) -> Result<()> {
        const MASKS: [u32; 2] = [KEY_WRITE | KEY_QUERY_VALUE, KEY_SET_VALUE];
        let mut last: u32 = 0;
        for mask in MASKS {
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
                    mask,
                    std::ptr::null(),
                    &mut key,
                    &mut disposition,
                );
                if status != 0 {
                    last = status;
                    continue;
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
                    last = status;
                    continue;
                }
                return Ok(());
            }
        }
        Err(anyhow!(
            "写入注册表值失败（错误码 {last}）：{subkey} [{}]",
            if name.is_empty() { "默认值" } else { name }
        ))
    }

    /// 判断某个值是否存在（用于确认菜单/关联是否已注册）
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

    /// 删除整个子键树（键不存在也算成功）
    pub fn delete_tree(subkey: &str) -> Result<()> {
        unsafe {
            let subkey_w = wide(subkey);
            let status = RegDeleteTreeW(HKEY_CURRENT_USER, subkey_w.as_ptr());
            if status != 0 && status != 2 {
                return Err(anyhow!("删除注册表项失败（错误码 {status}）：{subkey}"));
            }
        }
        Ok(())
    }

    /// 只删一个值，留下同一键下别的程序的条目（例如 `OpenWithProgids`）
    pub fn delete_value(subkey: &str, name: &str) -> Result<()> {
        unsafe {
            let subkey_w = wide(subkey);
            let mut key: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_WRITE | KEY_QUERY_VALUE,
                &mut key,
            ) != 0
            {
                return Ok(());
            }
            let name_w = wide(name);
            let status = RegDeleteValueW(key, name_w.as_ptr());
            RegCloseKey(key);
            if status != 0 && status != 2 {
                return Err(anyhow!("删除注册表值失败（错误码 {status}）：{name}"));
            }
        }
        Ok(())
    }

    /// 告诉资源管理器「关联变了，重读图标」——否则 .pdf 图标要等下次登录才换
    pub fn notify_shell() {
        use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use anyhow::{Result, anyhow};

    pub fn set_value(_subkey: &str, _name: &str, _data: &str) -> Result<()> {
        Err(anyhow!("注册表只在 Windows 上可用"))
    }

    pub fn has_value(_subkey: &str, _name: &str) -> bool {
        false
    }

    pub fn delete_tree(_subkey: &str) -> Result<()> {
        Err(anyhow!("注册表只在 Windows 上可用"))
    }

    pub fn delete_value(_subkey: &str, _name: &str) -> Result<()> {
        Err(anyhow!("注册表只在 Windows 上可用"))
    }

    pub fn notify_shell() {}
}

pub use platform::{delete_tree, delete_value, has_value, notify_shell, set_value};
