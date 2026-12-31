//! 把 assets/app.ico 和版本信息编译进 exe 资源。
//!
//! 不依赖 winres 之类的额外 crate：直接找 Windows SDK 里的 rc.exe，
//! 生成 .res 后交给链接器，这样资源管理器、任务栏、文件属性里都能看到图标。

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if !cfg!(target_os = "windows") {
        return;
    }

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico = manifest.join("assets").join("app.ico");
    if !ico.exists() {
        println!("cargo:warning=找不到 assets/app.ico，exe 将不带图标资源");
        return;
    }
    // rc.exe 不认 \\?\ 前缀，这里只用普通绝对路径，反斜杠按 RC 字符串字面量转义
    let ico_str = ico.to_string_lossy().replace('\\', "\\\\");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_path = out_dir.join("app.rc");
    let res_path = out_dir.join("app.res");

    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".into());
    let (v1, v2, v3, v4) = split_version(&version);

    let script = format!(
        r#"1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {v1},{v2},{v3},{v4}
PRODUCTVERSION {v1},{v2},{v3},{v4}
FILEOS 0x00040004L
FILETYPE 0x00000001L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404b0"
    BEGIN
      VALUE "CompanyName", "咻Do"
      VALUE "FileDescription", "咻Do — 轻量 PDF 阅读器"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "rust-pdf-reader"
      VALUE "OriginalFilename", "rust-pdf-reader.exe"
      VALUE "ProductName", "咻Do"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 1200
  END
END
"#,
        ico = ico_str,
        v1 = v1,
        v2 = v2,
        v3 = v3,
        v4 = v4,
        version = version,
    );

    // rc.exe 对无 BOM 的 UTF-8 中文支持很差（会把带中文的行数错位），
    // 这里直接写 UTF-16LE + BOM，rc 能正确识别。
    let mut bytes = vec![0xFF, 0xFE];
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    if std::fs::write(&rc_path, bytes).is_err() {
        return;
    }

    let Some(rc_exe) = find_rc() else {
        println!("cargo:warning=未找到 rc.exe，exe 将不带图标资源");
        return;
    };

    let output = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .output();

    match output {
        Ok(out) if out.status.success() && res_path.exists() => {
            println!("cargo:rustc-link-arg={}", res_path.display());
        }
        Ok(out) => println!(
            "cargo:warning=rc.exe 失败：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(err) => println!("cargo:warning=调用 rc.exe 失败：{err}"),
    }
}

fn split_version(v: &str) -> (u32, u32, u32, u32) {
    let mut it = v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    let mut next = || it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (next(), next(), next(), next())
}

/// 在 Windows Kits 里找最新的 x64 rc.exe。
fn find_rc() -> Option<PathBuf> {
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(kits).ok()?.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let candidate = dir.join("x64").join("rc.exe");
        if candidate.exists() {
            let key = entry
                .file_name()
                .to_string_lossy()
                .split('.')
                .map(|p| p.parse::<u32>().unwrap_or(0))
                .collect();
            versions.push((key, candidate));
        }
    }
    versions.sort_by(|a, b| a.0.cmp(&b.0));
    versions.pop().map(|(_, p)| p)
}
