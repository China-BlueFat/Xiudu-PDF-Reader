# 绣读 · Rust PDF 阅读器

一个用 **Rust** 写的桌面 PDF 阅读器：`eframe / egui` 负责界面，`pdfium`（Chromium 的 PDF 引擎）负责渲染与文本解析。不用 Electron，不用 WebView，单个原生可执行文件。界面是 Windows 11 风格的浅色主题，工具栏只用图标（Material Symbols 同套字形，见[图标](#图标)）。

![主界面](docs/ui-main.png)

## 功能

| 功能 | 说明 |
| --- | --- |
| 打开文档 | 工具栏文件夹图标 / `Ctrl+O` 文件对话框 / 拖放 PDF 到窗口 / 命令行参数 / 欢迎页最近列表 |
| 翻页 | ◀ ▶ 图标按钮、页码框直接输入、键盘、滚轮累积滚动自动翻页 |
| 缩放 | 适宽 / 整页 / 1:1 / ± 图标按钮 / `Ctrl+滚轮`、触控板捏合，20%–800% |
| 阅读位置 | 滚轮平移、鼠标拖动平移；打开或翻页后自动从页面顶端开始 |
| 书签目录 | 侧栏「目录」页显示 PDF 大纲（支持层级缩进），点击跳页 |
| 全文搜索 | 跨页检索（单次上限 300 条），结果列表点击跳转，当前页命中处黄色高亮 |
| 夜间反色 | 一键把页面内容反相成黑底白字，画布背景同步变暗（界面始终保持浅色） |
| 导出 | 工具栏下载图标或 `Ctrl+E`，把当前页导出为 PNG（按页面尺寸 2 倍像素渲染，约 144 DPI） |
| 打印 | 工具栏打印机图标或 `Ctrl+P`：应用自己的打印页面（不调系统打印对话框）选打印机、份数、页码范围与缩放，再逐页光栅化后走 GDI 打印管线输出 |
| 批量打印 | **在 Windows 资源管理器里**多选 PDF → 右键「批量打印（绣读）」→ 弹出独立的打印窗口，按文件名自然排序逐个输出；不打开阅读器主窗口，也不预览 PDF 内容 |
| 复制文字 | `Ctrl+C` 或右键画布，复制当前页全部文本 |
| 记忆 | 记住上次打开的文件、页码与反色设置 |
| 命令行自检 | `--render` 无界面渲染单页为 PNG；`--info` 打印页数、页面尺寸、书签与搜索命中 |

界面采用 Windows 11 浅色配色（画布 `#ECECEC`、面板纯白、强调色 `#0067C0`），按钮一律是 30×30 图标按钮（只有文字型控件保留文字，如页码框与「1:1」），带圆角悬停/按下/选中三态。

欢迎页：

![欢迎页](docs/ui-welcome.png)

夜间反色（只反相页面与画布，界面本身保持浅色）：

![夜间反色](docs/ui-invert.png)

书签目录与全文搜索：

![目录](docs/ui-outline.png)

![搜索](docs/ui-search.png)

## 打印

### 单份打印（阅读器内）

`Ctrl+P` 或工具栏打印机图标，应用自己的打印页面会盖在主窗口上，可换打印机、改份数、只印其中几页、选缩放方式：

![打印产物](docs/print-output.png)

### 批量打印（资源管理器右键）

1. 首次使用先注册右键菜单（写 `HKCU`，不需要管理员权限）：

   ```powershell
   .\target\release\rust-pdf-reader.exe --install-shell
   ```

   卸载用 `--uninstall-shell`。注册后若资源管理器还没刷新菜单，重启一次 `explorer.exe` 或注销重登。

2. 在资源管理器里选中若干个 PDF（`Ctrl` 点选、框选、`Ctrl+A` 都行），右键 →「批量打印（绣读）」。

3. 弹出一个 **560px 宽的独立小窗口**（标题「打印 — 绣读」）：只列文件名（按自然序编号）、打印设置和「取消 / 打印」按钮，不会打开阅读器，也不会渲染任何 PDF 页面。点「打印」后逐个文件输出，全部完成后自动关窗；有失败文件则列出错误并留一个「关闭」按钮。

![批量打印窗口](docs/batch-print.png)

排序按文件名的自然序：`第2章` 排在 `第10章` 前面，`附录A` 这类文本名排最后（数字段按数值比较，不是纯字典序）。

**多选是怎么被合并成一个窗口的**：Windows 对「Player」型多选动词通常为每个文件各起一个进程（部分系统会一次传全部路径，两种都兜）。每个进程先把收到的路径写进队列文件

```
%LOCALAPPDATA%\rust-pdf-reader\print-queue\<pid>-<纳秒>.txt
```

再去抢命名互斥量 `Local\XiuduBatchPrint`：抢到的那个进程是「汇总者」并一直持有互斥量到用户点「打印」为止，后到的进程写完队列就退出。汇总窗口在配置阶段每 180ms 扫一次队列，把后到的文件并进列表、重新排序并调整窗口高度，所以不管 Explorer 起几个进程，最后只有一个窗口、一份排好序的列表。超过 60 秒没被收走的队列文件按崩溃残留丢弃；取消时把队列 drain 清空。

## 图标

工具栏与侧栏图标来自用户指定的 iconfont 收藏 [pdf_sign（cid=43307）](https://www.iconfont.cn/collections/detail?spm=a313x.collections_index.i1.d9df05512.3e0a3a81osR6RT&cid=43307) 这一套 Material Symbols 风格字形。因为 iconfont 的公共库 detail 接口直接返回 404（`找不到这个公共库`），改为从同字形的官方开源源取图：

```
https://fonts.gstatic.com/s/i/short-term/release/materialsymbolsoutlined/<name>/default/24px.svg
```

（Material Symbols Outlined，Apache 2.0；名字与该收藏里的图标一一对应。）取到的 SVG 用一次性的 `resvg` 小工具把 `<path>` 填成白色，栅格化成 96px 透明底 PNG，放进 `assets/icons/`，`include_bytes!` 内嵌进可执行文件。

现有 15 个字形：`folder`（打开）、`folder_open`（文件页签）、`keyboard_arrow_left/right`（翻页）、`remove`/`add`（缩放 ±）、`fit_screen`（适宽）、`open_in_full`（整页）、`view_list`（目录）、`search`、`contrast`（夜间反色）、`file_download`（导出）、`print`、`close`（关闭侧栏）、`picture_as_pdf`（欢迎页文档图标）。这套源里没有 `1:1` 对应的 `1_1`（404），「实际大小」按钮继续走矢量绘制。

## 构建与运行

### 1. 准备 pdfium 动态库

渲染能力来自 pdfium，程序运行时会去这些位置找库文件（按顺序）：

1. 环境变量 `PDFIUM_PATH`（库文件本身或其所在目录）
2. 可执行文件同目录
3. 可执行文件同目录下的 `pdfium/bin/`、`pdfium/`
4. 向上 2～3 级目录下的 `pdfium/bin/`、`pdfium/`（开发时 `target/debug` 往上正好是项目根）
5. 当前工作目录下的 `pdfium/bin/`、`pdfium/`、根目录
6. 系统库（`bind_to_system_library`）

Windows 开发时只需把库放到项目根的 `pdfium/bin/`：

```powershell
# 下载预编译库并解压（bblanchon/pdfium-binaries 的 Windows x64 包）
Invoke-WebRequest -Uri https://github.com/bblanchon/pdfium-binaries/releases/latest/download/pdfium-win-x64.tgz -OutFile pdfium.tgz
tar -xzf pdfium.tgz -C pdfium
# 得到 pdfium/bin/pdfium.dll（约 8 MB）
```

仓库里已按此结构放好 `pdfium/bin/pdfium.dll`，clone 下来直接可跑。

### 2. 编译运行

```powershell
cargo run                      # 启动空白界面
cargo run -- "D:\某文档.pdf"    # 启动并打开指定文件
cargo build --release          # 发布版，target/release/rust-pdf-reader.exe
```

如果 cargo 拉不动 crates.io 索引（国内常见），临时指定代理即可：

```powershell
cargo --config 'http.proxy="http://127.0.0.1:7890"' build --release
```

### 3. 注册资源管理器右键菜单

```powershell
rust-pdf-reader.exe --install-shell     # 安装「批量打印（绣读）」
rust-pdf-reader.exe --uninstall-shell   # 卸载
rust-pdf-reader.exe --print a.pdf b.pdf # 直接唤出批量打印窗口（调试用，不注册菜单也能用）
```

注册表位置（静态动词，不依赖 COM 外壳扩展）：

```
HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\XiuduBatchPrint
    (默认)          = 批量打印（绣读）
    MultiSelectModel= Player
    Icon            = "<exe 路径>",0
    command\(默认)   = "<exe 路径>" --print "%1"
```

`Icon` 用 exe 内嵌图标（`%1` 之外的路径都指回自己的 exe）。

### 4. 命令行模式

```powershell
rust-pdf-reader.exe --render <input.pdf> <out.png> [页码]   # 渲染某页为 PNG，页码从 1 开始
rust-pdf-reader.exe --info  <input.pdf> [关键词]            # 打印页数/尺寸/书签/搜索命中
```

这两个子命令不创建窗口，可用来在服务器上做批量预览，或验证 PDF 解析链路是否正常。

## 快捷键

| 按键 | 作用 |
| --- | --- |
| `Ctrl+O` | 打开文件 |
| `Ctrl+F` | 聚焦全文搜索框（回车执行） |
| `Ctrl+E` | 导出当前页 PNG |
| `Ctrl+P` | 打印（应用内打印页面） |
| `Ctrl+C` | 复制当前页文字 |
| `Ctrl+滚轮` / 捏合 | 缩放 |
| `→` `PageDown` `空格` | 下一页 |
| `←` `PageUp` | 上一页 |
| `Home` / `End` | 首页 / 末页 |
| `+` `-` | 放大 / 缩小 |
| `0` / `1` | 适宽 / 实际大小 |
| `Esc` | 关闭侧栏 |
| `Ctrl+Q` | 退出 |

## 项目结构

```
src/
  main.rs      界面与交互：工具栏、画布、侧栏（目录/搜索/文件）、状态栏、单份打印页面、快捷键
  theme.rs     Windows 11 浅色主题：配色、排版、图标按钮、圆角输入框、矢量图标兜底
  icons.rs     内嵌 PNG 图标素材 + 纹理缓存（白字形按需着色）
  engine.rs    pdfium 封装：库加载、文档打开、页面栅格化、文本与书签、搜索命中矩形
  print.rs     打印：Win32/GDI 逐页输出（其他平台返回不支持）
  printform.rs 打印表单：打印机/份数/范围/缩放/汇总文案与按钮，阅读器模态与批量窗口共用
  printwin.rs  独立打印窗口（--print）：队列汇总、互斥量、逐文件输出、自动关窗
  shell.rs     资源管理器右键动词的注册/卸载/查询（HKCU 静态动词）
  prefs.rs     偏好持久化（%APPDATA%\rust-pdf-reader\prefs.txt，key<TAB>value）
assets/
  icons/       内嵌的 15 个 Material Symbols 字形（96px 白色 PNG）
tests/
  sample.pdf   3 页、带 3 级书签的测试文档（tools/make_sample_pdf.py 生成）
tools/
  make_sample_pdf.py  手工拼装最小 PDF，用于验证书签/翻页/搜索
docs/          界面与打印截图
pdfium/        运行时动态库
```

## 实现要点

- **渲染**：`PdfRenderConfig::set_target_width` 按当前缩放与实际 DPI 计算目标像素（长边上限 3200px），`page.render_with_config` 得到 RGBA 位图，直接交给 egui 纹理。单页纹理按 `(页码, 请求像素)` 缓存，翻页或缩放变化才重新渲染。
- **缩放防抖**：连续缩放时把渲染推迟 90ms，只渲染最终停在的那一档，避免中间帧白白栅格化。
- **翻页手感**：滚轮先平移，滚出边界后才累积到 60 单位阈值并翻页，配 220ms 冷却，防止一次滚动连翻多页。
- **搜索高亮**：pdfium 返回每处命中在页面上的矩形列表（PDF pt 坐标，原点左下），按当前 `image_rect` 与缩放换算成屏幕矩形绘制；跨行命中会有多个矩形。
- **夜间反色**：对渲染出的 RGBA 做 255−通道 反相（保留 alpha），比叠一层滤镜更干净，也不影响搜索高亮层；只作用于页面与画布，界面本身是固定的浅色。
- **图标与主题**：`src/icons.rs` 把 `assets/icons/*.png` 用 `include_bytes!` 内嵌，`image` 解码后 Lanczos3 缩到 64px 存成 egui 纹理；绘制时 `painter.image(..., color)` 直接给白色字形染色，所以黑、强调蓝、禁用灰共用同一张素材，不必为每个状态各存一份。`theme.rs` 的 `draw_icon` 取不到纹理时回落 `Painter` 矢量路径（目前只剩「1:1」）。图标按钮统一 30×30、6px 圆角，悬停/按下/选中三态分别用浅灰底、深一点的灰底、`#E6F1FB` 底 + `#0067C0` 图标。全局样式通过 `ctx.set_theme(ThemePreference::Light)` + `ctx.set_style_of(Theme::Light, ...)` 强制浅色（egui 0.35 起 `Context` 没有 `set_style`）。
- **中文字体**：启动时加载系统 `msyh.ttc`（微软雅黑）作为 egui 默认字体，避免中文显示为方框。
- **打印**（`src/print.rs`，`windows-sys`）：不调 `PrintDlgW`，打印机由界面下拉框给出名字——`EnumPrintersW`（本机+网络，`PRINTER_INFO_4W`）列打印机、`GetDefaultPrinterW` 取默认值；`CreateDCW(null, 名字, …)` 直接拿该打印机的 `HDC`，`GetDeviceCaps` 取 `LOGPIXELSX/Y` 与可打印区 `HORZRES/VERTRES`，每页按纸张 DPI 算目标像素、等比缩放（「适合页面」，或「实际大小 1:1」）后居中，`pdfium` 渲染出的未预乘 RGBA 先合成到白底、转 BGRA 的 `BITMAPINFOHEADER`（`biHeight` 取负表示自上而下），再用 `StretchDIBits`（`HALFTONE`）贴进纸张，`StartPage/EndPage` 逐页提交，`EndDoc` 交给打印队列；份数不依赖驱动的排序功能，自己循环输出保证张数。`DOCINFO` 只写文件主名，避免「打印到 PDF」的默认文件名带应用后缀。
- **共用打印表单**（`src/printform.rs`）：`PrintForm` 管打印机枚举、份数、范围（全部 / 当前页 / 自定义）与缩放，`FormScope` 描述这次是单份还是批量（决定「当前页」是否可选、汇总文案怎么写），`ui()` 返回 `FormAction::{None,Cancel,Print}`。阅读器的 `egui::Modal` 与独立窗口都调它，避免维护两套打印页。
- **批量打印窗口**（`src/printwin.rs`）：`launch()` 处理 `--print`，只创建一个 560 宽的 viewport，不构造 `ReaderApp`、不加载 PDF 页面；窗口里只有文件名列表 + 表单。点「打印」后 `tick()` 每帧推进一个文件（pdfium 是进程级单例，文档句柄不能跨线程，所以串行），完成后汇总「已发送 N 张」，无失败则 1.4s 后自动退出。
- **右键菜单**（`src/shell.rs`）：`RegCreateKeyExW` / `RegSetValueExW` 写 `HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\XiuduBatchPrint`，默认值即菜单文字，`MultiSelectModel=Player` 声明支持多选，`command` 为 `"<exe>" --print "%1"`。静态动词足以覆盖「多选 PDF 右键打印」，不需要写 `IShellExtInit` / `IContextMenu` 那套 COM 外壳扩展，也不用管理员权限。

## 跨平台

代码本身不依赖 Windows，但需要按平台替换 pdfium 库名并补齐 eframe 的窗口后端依赖：

- macOS：`libpdfium.dylib`，`brew install pdfium` 或用 `PDFIUM_PATH` 指定
- Linux：`libpdfium.so`（如 `sudo apt install libpdfium-dev` 或用发布页压缩包），同时把 eframe 的特性改为带 `x11`/`wayland`
- 字体安装函数里 Windows 读取 `msyh.ttc`，其他平台可改成读取系统中文字体路径
- 打印与右键菜单目前只在 Windows 上实现（`print.rs` / `shell.rs` 里 `#[cfg(not(windows))]` 分支直接返回「不支持」提示）；macOS/Linux 要接上各自的打印子系统（Cocoa `NSPrintOperation`、CUPS + `libcups`）和菜单注册方式

## 已知限制

- 只支持单页连续浏览，没有跨页连续滚动视图；书签只读，不能编辑或添加。
- 不支持加密/受保护 PDF 的密码输入流程，不支持 PDF 表单填写与批注。
- 超大图纸类 PDF 会受 3200px 单页渲染上限约束，放大后不够清晰时可调大 `engine.rs` 中的 `MAX_RENDER_EDGE`。
- 搜索上限 300 条命中，超长文档需要更精确的关键词。
- 打印是「整页光栅化」，输出的是位图不是矢量 PDF 内容（所以打印出来的 PDF 里文字不可选中）；页码范围只按起始-结束这一区间处理，`1-3,5` 这类多段范围会被当成 `1-5`。单份打印在 UI 线程同步执行，几百页的大文档会有短时无响应。
- 右键菜单只挂在 `.pdf` 类型上（`SystemFileAssociations\.pdf`），其他扩展名不会出现；菜单项不会出现在桌面空白处或多文件夹混选时。
- 批量打印的「当前页」范围没有意义，按「全部 / 自定义」处理；批量任务串行输出，文件很多时窗口要停留一会儿。
- 装到新位置后要重新跑一次 `--install-shell`，注册表里的 exe 路径不会自动跟着变。

## 许可

pdfium 二进制由 [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) 提供，遵循 BSD 3-Clause 及其附带的第三方许可（见 `pdfium/licenses/`）。

图标字形来自 [Material Symbols](https://fonts.google.com/icons)（Apache License 2.0）。
