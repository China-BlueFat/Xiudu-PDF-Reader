# 绣读 · Rust PDF 阅读器

一个用 **Rust** 写的桌面 PDF 阅读器：`eframe / egui` 负责界面，`pdfium`（Chromium 的 PDF 引擎）负责渲染与文本解析。不用 Electron，不用 WebView，单个原生可执行文件。界面是 Windows 11 风格的浅色主题，工具栏用 Windows 11 的图标素材（缺失字形回落矢量绘制）。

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
| 批量打印 | 侧栏「文件」页选文件夹，按文件名自然排序列出其中的 PDF；单击/`Ctrl` 点/`Shift` 点/`Ctrl+A` 多选，右键「批量打印所选」，按文件名顺序逐个输出 |
| 复制文字 | `Ctrl+C` 或右键画布，复制当前页全部文本 |
| 记忆 | 记住上次打开的文件、页码与反色设置 |
| 命令行自检 | `--render` 无界面渲染单页为 PNG；`--info` 打印页数、页面尺寸、书签与搜索命中 |

界面采用 Windows 11 浅色配色（画布 `#ECECEC`、面板纯白、强调色 `#0067C0`），工具栏图标取自 Windows 11 的 `.ico` 图标素材（`assets/icons/` 内嵌进可执行文件，见 `src/icons.rs`），素材里没有对应字形的按钮（±、‹、›、适宽、整页、1:1、关闭）回落到 `painter` 矢量绘制，因此不会出现方块；按钮带圆角悬停/按下/选中态。

欢迎页：

![欢迎页](docs/ui-welcome.png)

夜间反色（只反相页面与画布，界面本身保持浅色）：

![夜间反色](docs/ui-invert.png)

书签目录与全文搜索：

![目录](docs/ui-outline.png)

![搜索](docs/ui-search.png)

打印走应用自己的打印页面，可换打印机、改份数、只印其中几页、选缩放方式：

![打印产物](docs/print-output.png)

批量打印：「文件」页签选中多个 PDF 后右键，按文件名自然排序的顺序逐个输出（`第2章` 排在 `第10章` 前，`附录A` 最后）。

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
cargo build --release          # 发布版，target/release/rust-pdf-reader.exe（约 9 MB）
```

如果 cargo 拉不动 crates.io 索引（国内常见），临时指定代理即可：

```powershell
cargo --config 'http.proxy="http://127.0.0.1:7890"' build --release
```

### 3. 命令行模式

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
  main.rs     界面与交互：工具栏、画布、侧栏（目录/搜索/文件）、状态栏、打印页面、批量打印、快捷键
  theme.rs    Windows 11 浅色主题：配色、排版、图标按钮、圆角输入框、矢量图标兜底
  icons.rs    Windows 11 图标素材：自研 ICO 解码（PNG/BMP 条目）+ 纹理缓存 + 按需着色
  engine.rs   pdfium 封装：库加载、文档打开、页面栅格化、文本与书签、搜索命中矩形
  print.rs    打印：应用内打印参数 + Win32/GDI 逐页输出（其他平台返回不支持）
  prefs.rs    偏好持久化（%APPDATA%\rust-pdf-reader\prefs.txt，key<TAB>value）
assets/
  icons/      内嵌的 Windows 11 .ico 图标（folder/document/notepad/magnifier/contrast/download/printer/explorer）
tests/
  sample.pdf  3 页、带 3 级书签的测试文档（tools/make_sample_pdf.py 生成）
tools/
  make_sample_pdf.py  手工拼装最小 PDF，用于验证书签/翻页/搜索
docs/         界面与渲染截图
pdfium/       运行时动态库
```

## 实现要点

- **渲染**：`PdfRenderConfig::set_target_width` 按当前缩放与实际 DPI 计算目标像素（长边上限 3200px），`page.render_with_config` 得到 RGBA 位图，直接交给 egui 纹理。单页纹理按 `(页码, 请求像素)` 缓存，翻页或缩放变化才重新渲染。
- **缩放防抖**：连续缩放时把渲染推迟 90ms，只渲染最终停在的那一档，避免中间帧白白栅格化。
- **翻页手感**：滚轮先平移，滚出边界后才累积到 60 单位阈值并翻页，配 220ms 冷却，防止一次滚动连翻多页。
- **搜索高亮**：pdfium 返回每处命中在页面上的矩形列表（PDF pt 坐标，原点左下），按当前 `image_rect` 与缩放换算成屏幕矩形绘制；跨行命中会有多个矩形。
- **夜间反色**：对渲染出的 RGBA 做 255−通道 反相（保留 alpha），比叠一层滤镜更干净，也不影响搜索高亮层；只作用于页面与画布，界面本身是固定的浅色。
- **图标与主题**：`src/icons.rs` 把 `assets/icons/*.ico` 用 `include_bytes!` 内嵌，自研解析 ICONDIR 后取面积最大的条目（PNG 条目走 `image` 解码，BMP 条目按 `BITMAPINFOHEADER` 自下而上取 BGRA），Lanczos3 缩到 64px 存成 egui 纹理，绘制时按需乘色；`theme.rs` 的 `draw_icon` 先试图材，取不到再回落 `Painter` 矢量路径（±、‹、›、适宽、整页、1:1、关闭 X）。图标按钮统一 30×30、6px 圆角，悬停/按下/选中三态分别用浅灰底、深一点的灰底、`#E6F1FB` 底 + `#0067C0` 图标。全局样式通过 `ctx.set_theme(ThemePreference::Light)` + `ctx.set_style_of(Theme::Light, ...)` 强制浅色（egui 0.35 起 `Context` 没有 `set_style`）。
- **中文字体**：启动时加载系统 `msyh.ttc`（微软雅黑）作为 egui 默认字体，避免中文显示为方框。
- **打印**（`src/print.rs`，`windows-sys`）：不再调 `PrintDlgW`，打印机由界面下拉框给出名字——`EnumPrintersW`（本机+网络，`PRINTER_INFO_4W`）列打印机、`GetDefaultPrinterW` 取默认值；`CreateDCW(null, 名字, …)` 直接拿该打印机的 `HDC`，`GetDeviceCaps` 取 `LOGPIXELSX/Y` 与可打印区 `HORZRES/VERTRES`，每页按纸张 DPI 算目标像素、等比缩放（「适合页面」，或「实际大小 1:1」）后居中，`pdfium` 渲染出的未预乘 RGBA 先合成到白底、转 BGRA 的 `BITMAPINFOHEADER`（`biHeight` 取负表示自上而下），再用 `StretchDIBits`（`HALFTONE`）贴进纸张，`StartPage/EndPage` 逐页提交，`EndDoc` 交给打印队列；份数不依赖驱动的排序功能，自己循环输出保证张数。`DOCINFO` 只写文件主名，避免「打印到 PDF」的默认文件名带应用后缀。
- **批量打印**（`main.rs`）：侧栏「文件」页用 `read_dir` + 自然排序（数字段按数值比较，`第2章` 在 `第10章` 前）列出 PDF；多选后右键「批量打印所选」，按排序结果逐个文件走同一条打印管线。因为 pdfium 绑定是进程级单例、文档句柄不能跨线程，批量任务是「每帧推进一个文件」，状态栏实时显示 `批量打印 i/N：文件名`，结束后汇总张数与失败列表。

## 跨平台

代码本身不依赖 Windows，但需要按平台替换 pdfium 库名并补齐 eframe 的窗口后端依赖：

- macOS：`libpdfium.dylib`，`brew install pdfium` 或用 `PDFIUM_PATH` 指定
- Linux：`libpdfium.so`（如 `sudo apt install libpdfium-dev` 或用发布页压缩包），同时把 eframe 的特性改为带 `x11`/`wayland`
- 字体安装函数里 Windows 读取 `msyh.ttc`，其他平台可改成读取系统中文字体路径
- 打印目前只在 Windows 上实现（`src/print.rs` 里 `#[cfg(not(windows))]` 分支直接返回「不支持」提示）；macOS/Linux 要接上各自的打印子系统（Cocoa `NSPrintOperation`、CUPS + `libcups`）

## 已知限制

- 只支持单页连续浏览，没有跨页连续滚动视图；书签只读，不能编辑或添加。
- 不支持加密/受保护 PDF 的密码输入流程，不支持 PDF 表单填写与批注。
- 超大图纸类 PDF 会受 3200px 单页渲染上限约束，放大后不够清晰时可调大 `engine.rs` 中的 `MAX_RENDER_EDGE`。
- 搜索上限 300 条命中，超长文档需要更精确的关键词。
- 打印是「整页光栅化」，输出的是位图不是矢量 PDF 内容（所以打印出来的 PDF 里文字不可选中）；页码范围只按起始-结束这一区间处理，`1-3,5` 这类多段范围会被当成 `1-5`。打印在 UI 线程同步执行，批量打印时逐帧推进，几百页的大文档会有短时无响应。
- 批量打印目前是「应用内文件列表 + 右键菜单」，还没有接 Windows 资源管理器外壳扩展（那需要写 COM `IShellExtInit`/`IContextMenu`，是另一套东西）；批量时「当前页」范围不适用，按「全部 / 自定义」处理。

## 许可

pdfium 二进制由 [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) 提供，遵循 BSD 3-Clause 及其附带的第三方许可（见 `pdfium/licenses/`）。
