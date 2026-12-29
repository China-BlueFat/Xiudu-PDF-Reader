//! Windows 11 一级右键菜单的 COM 服务端：实现 `IExplorerCommand`。
//!
//! 由 MSIX 稀疏包装注册到资源管理器的 `windows.fileExplorerContextMenus` 扩展点，
//! 所以「打印」直接出现在 Win11 现代右键菜单第一层，不需要点「显示更多选项」。
//!
//! 这里手写 COM 虚表，不依赖任何 windows crate，编译快、行为可控。
//!
//! 点击时把选中的 PDF 收集起来，启动主程序的独立打印窗口：
//!   rust-pdf-reader.exe --print <file1> <file2> ...
//! 主程序此时不会加载阅读器界面，也不会渲染 PDF。

#![allow(non_snake_case)]

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};

type HRESULT = i32;
type BOOL = i32;

const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
const E_POINTER: HRESULT = 0x8000_4003u32 as i32;
const E_FAIL: HRESULT = 0x8000_4005u32 as i32;
const E_NOTIMPL: HRESULT = 0x8000_4001u32 as i32;
const CLASS_E_CLASSNOTAVAILABLE: HRESULT = 0x8004_0111u32 as i32;
const CLASS_E_NOAGGREGATION: HRESULT = 0x8004_0110u32 as i32;

// ECS / ECF
const ECS_ENABLED: u32 = 0x0000_0000;
const ECS_HIDDEN: u32 = 0x0000_0002;
const ECF_DEFAULT: u32 = 0x0000_0000;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl GUID {
    const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self {
            data1,
            data2,
            data3,
            data4,
        }
    }
}

const IID_IUNKNOWN: GUID = GUID::new(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ICLASSFACTORY: GUID = GUID::new(1, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IEXPLORERCOMMAND: GUID = GUID::new(
    0xA08CE4D0,
    0xFA25,
    0x44AB,
    [0xB5, 0x7C, 0xC7, 0xB1, 0xC3, 0x23, 0xE0, 0xB9],
);

/// 右键菜单项的 CLSID，必须与 AppxManifest.xml 里的
/// `<com:Class Id>`、`<desktop4:Verb Clsid>` 完全一致。
pub const CLSID_XIUDU_PRINT: GUID = GUID::new(
    0x7F3C1D92,
    0x5A44,
    0x4C8E,
    [0x9B, 0x21, 0x2F, 0x6D, 0x8A, 0x1C, 0x7E, 0x55],
);

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemAlloc(size: usize) -> *mut c_void;
    fn CoTaskMemFree(ptr: *mut c_void);
    fn GetModuleHandleExW(flags: u32, addr: *const u16, module: *mut *mut c_void) -> BOOL;
    fn GetModuleFileNameW(module: *mut c_void, buf: *mut u16, len: u32) -> u32;
}

// ---------- 每个接口的虚表 ----------

#[repr(C)]
struct IUnknownVtbl {
    QueryInterface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    Release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IExplorerCommandVtbl {
    base: IUnknownVtbl,
    GetTitle: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    GetIcon: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    GetToolTip: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    GetCanonicalName: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    GetState: unsafe extern "system" fn(*mut c_void, *mut c_void, BOOL, *mut u32) -> HRESULT,
    Invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
    GetFlags: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    EnumSubCommands: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IClassFactoryVtbl {
    base: IUnknownVtbl,
    CreateInstance:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    LockServer: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

// ---------- 只读用到的那几个 shell 接口的虚表前缀 ----------

#[repr(C)]
struct IShellItemArrayVtbl {
    QueryInterface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    Release: unsafe extern "system" fn(*mut c_void) -> u32,
    BindToHandler: unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> HRESULT,
    GetPropertyStore: unsafe extern "system" fn(*mut c_void, u32, *const GUID, *mut *mut c_void) -> HRESULT,
    GetPropertyDescriptionList: unsafe extern "system" fn(*mut c_void, *const c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    GetAttributes: unsafe extern "system" fn(*mut c_void, u32, u32, *mut u32) -> HRESULT,
    GetCount: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    GetItemAt: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IShellItemVtbl {
    QueryInterface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    Release: unsafe extern "system" fn(*mut c_void) -> u32,
    BindToHandler: unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> HRESULT,
    GetParent: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    GetDisplayName: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> HRESULT,
}

const SIGDN_FILESYSPATH: u32 = 0x8005_8000;


// ---------- 诊断日志（定位 surrogate 里的崩溃） ----------

fn log(msg: &str) {
    use std::io::Write;
    // 只有显式设置 XIUDU_SHELLEXT_LOG 时才写日志，正常使用不留痕迹
    if std::env::var_os("XIUDU_SHELLEXT_LOG").is_none() {
        return;
    }
    let path = std::env::temp_dir().join("xiudu-shellext.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{msg}");
    }
}

/// 把可能 panic 的方法体包起来：panic 时写日志并返回 E_FAIL，避免整个 surrogate 崩溃
fn guard<F: FnOnce() -> HRESULT>(name: &str, body: F) -> HRESULT {
    log(&format!("enter {name}"));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    match result {
        Ok(code) => {
            log(&format!("exit  {name} -> 0x{code:08X}"));
            code
        }
        Err(_) => {
            log(&format!("PANIC in {name}"));
            E_FAIL
        }
    }
}
// ---------- IObjectWithSite：Win11 的菜单宿主会 QueryInterface 它 ----------

#[repr(C)]
struct IObjectWithSiteVtbl {
    base: IUnknownVtbl,
    SetSite: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    GetSite: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
}

/// 单独的小对象，持有 verb 的强引用
#[repr(C)]
struct SiteHolder {
    vtbl: *const IObjectWithSiteVtbl,
    owner: *mut c_void,
}

const IID_IOBJECTWITHSITE: GUID = GUID::new(
    0xFC4801A3,
    0x2BA9,
    0x11CF,
    [0xA2, 0x29, 0x00, 0xAA, 0x00, 0x3D, 0x73, 0x52],
);

static SITE_VTBL: IObjectWithSiteVtbl = IObjectWithSiteVtbl {
    base: IUnknownVtbl {
        QueryInterface: site_query_interface,
        AddRef: site_add_ref,
        Release: site_release,
    },
    SetSite: site_set_site,
    GetSite: site_get_site,
};

unsafe fn holder_from(this: *mut c_void) -> &'static SiteHolder {
    &*(this as *const SiteHolder)
}

unsafe extern "system" fn site_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let iid = &*iid;
    if *iid == IID_IUNKNOWN || *iid == IID_IOBJECTWITHSITE {
        site_add_ref(this);
        *out = this;
        S_OK
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn site_add_ref(this: *mut c_void) -> u32 {
    let holder = holder_from(this);
    verb_add_ref(holder.owner)
}

unsafe extern "system" fn site_release(this: *mut c_void) -> u32 {
    let holder = holder_from(this);
    let owner = holder.owner;
    drop(Box::from_raw(this as *mut SiteHolder));
    verb_release(owner)
}

unsafe extern "system" fn site_set_site(this: *mut c_void, site: *mut c_void) -> HRESULT {
    let holder = holder_from(this);
    let verb = verb_from(holder.owner);
    let _ = verb;
    log(&format!("SetSite {:?}", site));
    S_OK
}

unsafe extern "system" fn site_get_site(
    _this: *mut c_void,
    _iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if !out.is_null() {
        *out = std::ptr::null_mut();
    }
    E_FAIL
}

fn new_site_holder(owner: *mut c_void) -> *mut c_void {
    let holder = Box::new(SiteHolder {
        vtbl: &SITE_VTBL,
        owner,
    });
    Box::into_raw(holder) as *mut c_void
}

// ---------- 我们的 IExplorerCommand 实现 ----------

#[repr(C)]
struct Verb {
    vtbl: *const IExplorerCommandVtbl,
    refs: AtomicI32,
}

static VERB_VTBL: IExplorerCommandVtbl = IExplorerCommandVtbl {
    base: IUnknownVtbl {
        QueryInterface: verb_query_interface,
        AddRef: verb_add_ref,
        Release: verb_release,
    },
    GetTitle: verb_title,
    GetIcon: verb_icon,
    GetToolTip: verb_tooltip,
    GetCanonicalName: verb_canonical_name,
    GetState: verb_state,
    Invoke: verb_invoke,
    GetFlags: verb_flags,
    EnumSubCommands: verb_enum_sub,
};

unsafe fn verb_from(this: *mut c_void) -> &'static Verb {
    &*(this as *const Verb)
}

unsafe extern "system" fn verb_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let iid = &*iid;
    log(&format!("  QI verb {:08X}-{:04X}-{:04X}", iid.data1, iid.data2, iid.data3));
    if *iid == IID_IUNKNOWN || *iid == IID_IEXPLORERCOMMAND {
        verb_add_ref(this);
        *out = this;
        S_OK
    } else if *iid == IID_IOBJECTWITHSITE {
        *out = new_site_holder(this);
        S_OK
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn verb_add_ref(this: *mut c_void) -> u32 {
    let verb = verb_from(this);
    (verb.refs.fetch_add(1, Ordering::SeqCst) + 1) as u32
}

unsafe extern "system" fn verb_release(this: *mut c_void) -> u32 {
    let verb = verb_from(this);
    let left = verb.refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut Verb));
    }
    left as u32
}

/// 把我们自己分配的宽字符串转成 COM 任务堆上的 PWSTR（调用方用 CoTaskMemFree 释放）
unsafe fn co_task_wstr(text: &str, out: *mut *mut u16) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    let buf = CoTaskMemAlloc(bytes) as *mut u16;
    if buf.is_null() {
        return E_FAIL;
    }
    std::ptr::copy_nonoverlapping(wide.as_ptr(), buf, wide.len());
    *out = buf;
    S_OK
}

unsafe extern "system" fn verb_title(_this: *mut c_void, out: *mut c_void) -> HRESULT {
    guard("GetTitle", || co_task_wstr("打印", out as *mut *mut u16))
}

unsafe extern "system" fn verb_icon(_this: *mut c_void, out: *mut c_void) -> HRESULT {
    guard("GetIcon", || {
        let icon = format!("\"{}\",0", launcher().display());
        co_task_wstr(&icon, out as *mut *mut u16)
    })
}

unsafe extern "system" fn verb_tooltip(_this: *mut c_void, out: *mut c_void) -> HRESULT {
    co_task_wstr("按文件名顺序打印选中的 PDF", out as *mut *mut u16)
}

unsafe extern "system" fn verb_canonical_name(_this: *mut c_void, out: *mut c_void) -> HRESULT {
    guard("GetCanonicalName", || {
        if out.is_null() {
            return E_POINTER;
        }
        *(out as *mut GUID) = CLSID_XIUDU_PRINT;
        S_OK
    })
}

/// GetState 的第四个参数是状态输出位，HRESULT 只表示调用本身成功与否
unsafe extern "system" fn verb_state(
    _this: *mut c_void,
    items: *mut c_void,
    _ok_to_be_slow: BOOL,
    out_state: *mut u32,
) -> HRESULT {
    guard("GetState", || {
        if out_state.is_null() {
            return E_POINTER;
        }
        let state = if !items.is_null() && !collect_pdfs(items).is_empty() {
            ECS_ENABLED
        } else {
            ECS_HIDDEN
        };
        log(&format!("  state = 0x{state:X}"));
        *out_state = state;
        S_OK
    })
}

unsafe extern "system" fn verb_invoke(
    _this: *mut c_void,
    items: *mut c_void,
    _bind_ctx: *mut c_void,
) -> HRESULT {
    guard("Invoke", || {
        if items.is_null() {
            return E_FAIL;
        }
        let paths = collect_pdfs(items);
        if paths.is_empty() {
            return S_OK;
        }
        launch_print(&paths);
        S_OK
    })
}

unsafe extern "system" fn verb_flags(_this: *mut c_void, out: *mut c_void) -> HRESULT {
    log("enter GetFlags");
    if out.is_null() {
        return E_POINTER;
    }
    *(out as *mut u32) = ECF_DEFAULT;
    S_OK
}

unsafe extern "system" fn verb_enum_sub(
    _this: *mut c_void,
    out: *mut *mut c_void,
) -> HRESULT {
    if !out.is_null() {
        *out = std::ptr::null_mut();
    }
    E_NOTIMPL
}

fn new_verb() -> *mut c_void {
    let verb = Box::new(Verb {
        vtbl: &VERB_VTBL,
        refs: AtomicI32::new(1),
    });
    Box::into_raw(verb) as *mut c_void
}

// ---------- 从 IShellItemArray 收集 pdf 路径 ----------

unsafe fn collect_pdfs(items: *mut c_void) -> Vec<PathBuf> {
    let vtbl = *(items as *mut *const IShellItemArrayVtbl);
    let mut count = 0u32;
    if ((*vtbl).GetCount)(items, &mut count) < 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for index in 0..count {
        let mut item: *mut c_void = std::ptr::null_mut();
        if ((*vtbl).GetItemAt)(items, index, &mut item) < 0 || item.is_null() {
            continue;
        }
        let item_vtbl = *(item as *mut *const IShellItemVtbl);
        let mut name: *mut u16 = std::ptr::null_mut();
        if ((*item_vtbl).GetDisplayName)(item, SIGDN_FILESYSPATH, &mut name) >= 0
            && !name.is_null()
        {
            let len = (0..).take_while(|i| *name.add(*i) != 0).count();
            let wide = std::slice::from_raw_parts(name, len);
            let text = OsString::from_wide(wide);
            CoTaskMemFree(name as *mut c_void);
            let path = PathBuf::from(text);
            let is_pdf = path
                .extension()
                .map(|ext| ext.eq_ignore_ascii_case("pdf"))
                .unwrap_or(false);
            if is_pdf {
                out.push(path);
            }
        }
        ((*item_vtbl).Release)(item);
    }
    out
}

fn launch_print(paths: &[PathBuf]) {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let mut cmd = std::process::Command::new(launcher());
    cmd.arg("--print");
    for path in paths {
        cmd.arg(path);
    }
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    let _ = cmd.spawn();
}

/// 主程序 exe 与本 DLL 同目录
fn launcher() -> PathBuf {
    dll_dir().join("rust-pdf-reader.exe")
}

fn dll_dir() -> PathBuf {
    const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;
    const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
    unsafe {
        let mut module: *mut c_void = std::ptr::null_mut();
        let addr = dll_dir as *const c_void as *const u16;
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            addr,
            &mut module,
        );
        let mut buf = vec![0u16; 1024];
        let len = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32);
        let text = OsString::from_wide(&buf[..len as usize]);
        Path::new(&text)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default()
    }
}

// ---------- IClassFactory ----------

#[repr(C)]
struct Factory {
    vtbl: *const IClassFactoryVtbl,
    refs: AtomicI32,
}

static FACTORY_VTBL: IClassFactoryVtbl = IClassFactoryVtbl {
    base: IUnknownVtbl {
        QueryInterface: factory_query_interface,
        AddRef: factory_add_ref,
        Release: factory_release,
    },
    CreateInstance: factory_create_instance,
    LockServer: factory_lock_server,
};

unsafe fn factory_from(this: *mut c_void) -> &'static Factory {
    &*(this as *const Factory)
}

unsafe extern "system" fn factory_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let iid = &*iid;
    if *iid == IID_IUNKNOWN || *iid == IID_ICLASSFACTORY {
        factory_add_ref(this);
        *out = this;
        S_OK
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn factory_add_ref(this: *mut c_void) -> u32 {
    let factory = factory_from(this);
    (factory.refs.fetch_add(1, Ordering::SeqCst) + 1) as u32
}

unsafe extern "system" fn factory_release(this: *mut c_void) -> u32 {
    let factory = factory_from(this);
    let left = factory.refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut Factory));
    }
    left as u32
}

unsafe extern "system" fn factory_create_instance(
    _this: *mut c_void,
    outer: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    if !outer.is_null() {
        return CLASS_E_NOAGGREGATION;
    }
    let verb = new_verb();
    let vtbl = *(verb as *mut *const IExplorerCommandVtbl);
    let result = ((*vtbl).base.QueryInterface)(verb, iid, out);
    ((*vtbl).base.Release)(verb);
    result
}

unsafe extern "system" fn factory_lock_server(_this: *mut c_void, _lock: BOOL) -> HRESULT {
    S_OK
}

// ---------- 导出 ----------

#[no_mangle]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    unsafe {
        if out.is_null() || rclsid.is_null() || riid.is_null() {
            return E_POINTER;
        }
        *out = std::ptr::null_mut();
        if *rclsid != CLSID_XIUDU_PRINT {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory = Box::new(Factory {
            vtbl: &FACTORY_VTBL,
            refs: AtomicI32::new(1),
        });
        let ptr = Box::into_raw(factory) as *mut c_void;
        let result = (FACTORY_VTBL.base.QueryInterface)(ptr, riid, out);
        (FACTORY_VTBL.base.Release)(ptr);
        result
    }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
