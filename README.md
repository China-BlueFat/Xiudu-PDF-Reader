# 咻Do · Rust PDF 阅读器

> 咻的一下就好了。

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
| 打印 | 工具栏打印机图标或 `Ctrl+P`：打开**和资源管理器右键「打印」完全同一个**打印窗口（独立进程、不调系统打印对话框），左侧是即将输出的页面预览，右侧选打印机、份数、页码范围、**方向（自动 / 纵向 / 横向）**、**缩放（适合页面 / 实际大小 / 自定义百分比）**与**彩色 / 黑白（仅彩色打印机才出现）**，再逐页光栅化后走 GDI 打印管线输出 |
| 批量打印 | **在 Windows 资源管理器里**多选 PDF → 右键「打印」→ 弹出独立的打印窗口，按文件名自然排序逐个输出；不打开阅读器主窗口，左侧预览可用左右箭头在文件之间切换，点文件名也能让预览切过去，文件列表可点 × 剔除、可拖动改打印顺序 |
| 复制文字 | `Ctrl+C` 或右键画布，复制当前页全部文本 |
| 记忆 | 记住上次打开的文件、页码与反色设置 |
| 命令行自检 | `--render` 无界面渲染单页为 PNG；`--info` 打印页数、页面尺寸、书签与搜索命中 |

界面采用 Windows 11 浅色**黑白灰**配色（画布 `#ECECEC`、面板纯白、强调色就是纯黑 `#1A1A1A`、选中浅底 `#E9E9E9`），按钮一律是 30×30 图标按钮（只有文字型控件保留文字，如页码框与「1:1」），带圆角悬停/按下/选中三态。

欢迎页：

![欢迎页](docs/ui-welcome.png)

夜间反色（只反相页面与画布，界面本身保持浅色）：

![夜间反色](docs/ui-invert.png)

书签目录与全文搜索：

![目录](docs/ui-outline.png)

![搜索](docs/ui-search.png)

## 打印

### 单份打印（阅读器里 `Ctrl+P`）

`Ctrl+P` 或工具栏打印机图标，阅读器会用**自己这个 exe 再起一个 `--print` 进程**，把当前文件和当前页码传过去——所以阅读器里弹出的就是资源管理器右键那个打印窗口，同一个窗口、同一份代码，不再有「应用内模态」和「右键小窗」两套打印页：

![打印窗口](docs/print-dialog.png)

打印表单全部自绘（不用系统 `PrintDlg`），而且**不放任何说明文字**：打印机是自绘下拉框（白底弹层、选中行浅灰底带对勾、默认打印机标「默认」），份数是圆角输入框，「页面范围 / 方向 / 缩放 / 色彩」是三段式分段控件（选中项**纯白底 + 细边框 + 黑字**），「取消 / 打印」是**窗口底部单独一条按钮栏**里的两个按钮（右对齐，和 Windows 对话框一个位置），文字由 `theme::paint_button` 直接按矩形中心画，所以不管外面是什么布局都不会跑偏（`egui::Button` 在 `right_to_left` 布局里会把文字顶到角上）。

窗口可以拖动缩放：左边预览吃掉剩余宽度和全部高度，右边表单列固定 366 宽，文件列表最多露 5 行（高度不够时自动少露几行，再多的文件在列表内部滚动，不会把窗口越撑越大）。**内容永远铺满窗口、不溢出**：没有整窗滚动条，按钮条钉在窗口底部；窗口最小内尺寸 560×500，再小就拉不动了，避免表单被切掉。

左侧预览（`printform::Preview`）按 WPS 打印 PDF 的逻辑画**这次真正会印出来的那张纸**：取「这次要打的第一页」（范围选「全部」=第 1 页，选「当前页」=阅读器当前页，选「自定义」=起始页码），页码一变就按 560px 宽重新栅格化；纸面比例跟着**方向**走（选「横向」纸就横过来），内容大小跟着**缩放**走（适合页面正好铺满、实际大小 1:1、自定义按百分比放大），**文件内容永远保持正向**（不跟着纸转），纸和页比例不符时就等比缩放居中、四周自然留白——所以改任何一项设置，预览都会立刻变。

输出效果：

![打印产物](docs/print-output.png)

**方向**走驱动层 `DEVMODE`：`OpenPrinterW` + `DocumentPropertiesW` 取默认 `DEVMODEW`，置 `dmFields |= DM_ORIENTATION` 后把 `dmOrientation` 改成横向，再连同 `CreateDCW` 一起交给驱动，所以纸上是真的横向排版（不是把竖版页面硬塞进横纸）。方向只决定**纸**的朝向，页面内容永远按正向贴上去。取不到 `DEVMODE` 时退化成纯 `CreateDCW`，内容照样正向。「自动」按第一张要打的页判定：宽大于高就横向，正方形保持纵向。

**缩放**三档：适合页面（`min(可打印区 / 页面)`）、实际大小（1.0）、自定义百分比（10%–400%），按比例缩放后居中贴图，超出可打印区的部分由 GDI 等比裁边。纸和页朝向不一致时（比如横向页面选纵向纸），内容保持正向、按宽度缩放居中，纸的上下留白——和预览里看到的一致。

**色彩**只在彩色打印机上出现：`DeviceCapabilitiesW(DC_COLORDEVICE)` 返回 1 才显示「彩色 / 黑白」这一行，选完把 `dmFields |= DM_COLOR` + `dmColor = DMCOLOR_COLOR / DMCOLOR_MONOCHROME` 塞进 `DEVMODEW`；黑白机（比如 HP M126A）不会摆一条用不上的选项。

### 批量打印（资源管理器右键）

1. 首次使用先注册右键菜单（写 `HKCU`，不需要管理员权限）：

   ```powershell
   .\target\release\rust-pdf-reader.exe --install-shell
   ```

   卸载用 `--uninstall-shell`。注册后若资源管理器还没刷新菜单，重启一次 `explorer.exe` 或注销重登。

   这条命令顺手把 **`.pdf` 的打开方式和文件图标**一起注册好（见下面「文件关联与图标」）。

2. 在资源管理器里选中若干个 PDF（`Ctrl` 点选、框选、`Ctrl+A` 都行），右键 →「打印」。

3. 弹出一个 **650px 宽的独立小窗口**（标题栏是软件名「咻Do」，可自由拖动缩放）：左边是第一个文件的页面预览（和单份打印是同一块预览、同一套设置联动），右边是文件名列表 + 打印设置，底部是「取消 / 打印」，不会打开阅读器主窗口（预览只栅格化一页缩略图，不进入阅读界面）。预览自带导航：**左右两侧的圆箭头切换文件**，左下角标「第几个 / 共几个文件」；也可以用鼠标滚轮、`PageUp`/`PageDown` 切换要预览的文件。点「打印」后按列表顺序从上往下逐个文件输出，全部完成后自动关窗；有失败文件则列出错误并留一个「关闭」按钮。

![批量打印窗口](docs/batch-print.png)

列表可以改：鼠标移到某一行，右侧出现 **×**，点它就把这个文件从本次打印任务里剔除（不动磁盘上的文件）；单击某一行就把左边预览换成这个文件；按住一行的文件名上下拖动（挪过 egui 的拖拽阈值才算拖）才会改顺序——拖起来的那行跟着鼠标走，其它行会实时让开位置（带缓动动画），松手就落在当前位置，预览也跟着同一个文件走到新位置。列表**固定只露 5 行**，文件再多也不会把窗口撑大，在框内滚轮滚动查看（右侧有细滚动条）；拖到列表上下边缘时会自动滚动。只要删过或拖过，后来再追加进队列的文件只会排在末尾，不会把你手排的顺序重新按名字打乱。

初始顺序（以及没手动改过时的顺序）按文件名的自然序：`第2章` 排在 `第10章` 前面，`附录A` 这类文本名排最后（数字段按数值比较，不是纯字典序），打印时从上往下依次输出。

### 文件关联与图标

`--install-shell` 除了右键菜单，还会把咻Do 登记成 `.pdf` 的打开方式，并把 `.pdf` 的文件图标换成专属图标（`assets/pdf-file.ico`，9 个尺寸 16–256，运行时落到 `%LOCALAPPDATA%\rust-pdf-reader\pdf-file.ico`）。**程序自己的图标不变**，还是那个「咻Do」字标。

写的位置（都在 `HKCU`，不需要管理员）：

| 注册表 | 作用 |
| --- | --- |
| `Software\Classes\Applications\rust-pdf-reader.exe` | 应用条目：`FriendlyAppName`「咻Do」、`SupportedTypes=.pdf`、`DefaultIcon`、`shell\open\command` |
| `Software\Classes\Xiudo.Pdf\DefaultIcon` | ProgID 的图标，`.pdf` 设成默认后显示的就是它 |
| `Software\Classes\.pdf\OpenWithProgids` | 「打开方式」候选 |
| `Software\Xiudo.Pdf\Capabilities` + `Software\RegisteredApplications` | 「设置 → 默认应用」里能按文件类型选咻Do |

两点实机踩到的限制：

- **本机会拦 `Classes\<ProgID>\shell\open\command`**（错误码 5，安全软件/策略保护，`reg add` 也写不进去），但 `Classes\Applications\<exe>\shell\open\command` 放行 —— 所以真正负责启动的是应用条目，ProgID 只负责类型名和图标。`src/reg.rs` 写值先按「写值 + 建子键」申请权限，被拒再退到只写值，这样系统托管的 `.pdf\OpenWithProgids` 也能写进去。
- **「默认程序」没法由程序硬写**：Windows 的 `UserChoice` 带哈希校验，绕过会被系统重置。所以第一次要在资源管理器里右键任意 PDF →「打开方式」→ 选「咻Do」（或到「设置 → 默认应用」按文件类型选），之后双击就默认用它，图标也一起变成新图标。

被策略拦下的那条命令不影响使用，安装输出里会说明；要彻底干净可以跑 `--uninstall-shell`。

**多选是怎么被合并成一个窗口的**：Windows 对「Player」型多选动词通常为每个文件各起一个进程（部分系统会一次传全部路径，两种都兜）。每个进程先把收到的路径写进队列文件

```
%LOCALAPPDATA%\rust-pdf-reader\print-queue\<pid>-<纳秒>.txt
```

再去抢命名互斥量 `Local\XiudoBatchPrint`：抢到的那个进程是「汇总者」并一直持有互斥量到用户点「打印」为止，后到的进程写完队列就退出。汇总窗口在配置阶段每 180ms 扫一次队列，把后到的文件并进列表并重新排序（窗口高度不受文件数影响，列表固定 5 行、多出来的在框内滚动），所以不管 Explorer 起几个进程，最后只有一个窗口、一份排好序的列表。超过 60 秒没被收走的队列文件按崩溃残留丢弃；取消时把队列 drain 清空。

## 图标

三套图标分开管：**程序图标**、**.pdf 文件图标**、**界面里按钮用的图标集**。

### 界面图标集（ProIcons）

工具栏与侧栏的 15 个图标来自 [ProIcons](https://www.tubiao.cn/icons/set-proicons)（ProCode 维护、MIT 许可的 544 个图标，24px 网格、1.5px 描边、单色 `currentColor`）。源包是 npm 上的 `proicons`，裸 SVG 并不随包发布，只有 `dist/esm/icons/*.js` 里的一份图标一个 ESM 模块，路径数据写在 `createIcon({...}, [["path", {...}], ...])` 里。所以取图标是两步，脚本都在 `tools/`：

```powershell
# 1. 解包 npm 包，把每个图标的图形元素拼成白色描边 SVG → assets/icons-svg/
npm pack proicons --registry=https://registry.npmmirror.com
tar -xzf proicons-*.tgz -C %TEMP%\proicons
node tools/gen-proicons.mjs %TEMP%\proicons\package\dist\esm\icons

# 2. SVG → 128px 透明底 PNG → assets/icons/（需要 @resvg/resvg-js）
npm i @resvg/resvg-js --registry=https://registry.npmmirror.com
node tools/svg2png.mjs .
```

配色固定为 `#FFFFFF`：`theme::draw_icon` 用 `painter.image(..., color)` 做乘法染色，只有纯白 PNG 能被染成任意主题色。PNG 边长 128，`icons::texture` 再缩到 64px 纹理（图标实际画在 20px 左右，高分屏也够）。`assets/icons-svg/` 里的 SVG 是可复现的源，PNG 是产物，两个都入库。

15 个字形与 ProIcons 原名的对应：`folder`←FolderIcon、`folder_open`←FolderOpenIcon、`keyboard_arrow_left/right`←ChevronLeft/RightIcon、`remove`/`add`←Subtract/AddIcon、`fit_screen`←ExpandIcon、`open_in_full`←FullScreenMaximizeIcon、`view_list`←BulletListIcon、`search`←SearchIcon、`contrast`←MoonIcon、`file_download`←ArrowDownloadIcon、`print`←PrinterIcon、`close`←CancelIcon、`picture_as_pdf`←PDFIcon。文件名保持不变，`icons.rs` 的 `include_bytes!` 不用动。ProIcons 里没有「1:1」对应的字号图标，「实际大小」按钮继续走矢量绘制。

### 应用图标与 .pdf 文件图标

- **程序图标**：`assets/logo-source.png`（512×512 红色 PDF 文件夹，两张叠放的文档，透明背景），由 `tools/make_icon.ps1` 生成九个尺寸的 `assets/app.ico` 和 256px 的 `assets/app-icon.png`；`build.rs` 每次重编 `$OUT_DIR/app.rc` 把它嵌进 exe，`appicon::texture` 又把 `app-icon.png` 缓存成 egui 纹理给窗口/任务栏和欢迎页用。换图只需覆盖 `logo-source.png` 再重跑一次：

```powershell
pwsh tools/make_icon.ps1 assets/logo-source.png assets/app.ico assets/app-icon.png
cargo build --release
```

- **.pdf 文件图标**：`assets/pdf-file.ico`（9 个尺寸 16–256），和程序图标刻意区分开。装文件关联时复制到 `%LOCALAPPDATA%\rust-pdf-reader\pdf-file.ico` 并写成 ProgID 的 `DefaultIcon`；安装包装机时直接落在 `{app}\pdf-file.ico`。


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
rust-pdf-reader.exe --install-shell     # 安装右键「打印」
rust-pdf-reader.exe --uninstall-shell   # 卸载
rust-pdf-reader.exe --print a.pdf b.pdf # 直接唤出打印窗口（调试用，不注册菜单也能用）
rust-pdf-reader.exe --print a.pdf --page 3 # 单份打印并带上「当前页」（阅读器 Ctrl+P 走的就是这条）
```

注册表位置（静态动词，不依赖 COM 外壳扩展）：

```
HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\XiudoBatchPrint
    (默认)          = 打印
    MultiSelectModel= Player
    Icon            = "<exe 路径>",0
    command\(默认)   = "<exe 路径>" --print "%1"
```

`Icon` 用 exe 内嵌图标（`%1` 之外的路径都指回自己的 exe）。

> **Win11 一级菜单**：Windows 11 的新右键菜单只呈现「打包应用（MSIX）声明的动词」，注册表静态动词必然被收进「显示更多选项」。仓库里的 `shell-ext/` 就是一个走这条路的实验：零依赖手写 COM 的 `IExplorerCommand` + 稀疏包清单（`shell-ext/dist/AppxManifest.xml`，`desktop5:ItemType` + `com:SurrogateServer`）。实测 Explorer 能激活并调用它（`GetState`/`GetTitle` 都是 `S_OK`），但**未签名的稀疏包不会被渲染成菜单项**，所以目前仍以注册表动词为准，菜单会落在「显示更多选项」里。要真进一级菜单，需要把 `shell-ext/` 打成**自签名 MSIX 并把证书信任到 `TrustedPeople`**（`makeappx pack` + `signtool sign` + `Add-AppxPackage`），这会往系统里装证书，没有默认执行。

### 4. 命令行模式

```powershell
rust-pdf-reader.exe --render <input.pdf> <out.png> [页码]   # 渲染某页为 PNG，页码从 1 开始
rust-pdf-reader.exe --info  <input.pdf> [关键词]            # 打印页数/尺寸/书签/搜索命中
```

这两个子命令不创建窗口，可用来在服务器上做批量预览，或验证 PDF 解析链路是否正常。

发布版是 **GUI 子系统**（`#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]`），双击 exe 不再闪 cmd 黑窗。上面这些诊断命令的回显按两条规则处理：`stdout` 已经被重定向（管道 / 文件）就直接照写；否则尝试 `AttachConsole(ATTACH_PARENT_PROCESS)` 接上**父进程已有的**控制台（在 cmd / 终端里手动跑能看到输出），接不上就不出声 —— 绝不用 `AllocConsole` 新开黑窗，所以从安装器或双击调用时不会闪窗。

### 5. 打包安装程序

安装包脚本在 `installer/xiudo.iss`（Inno Setup 6，简体中文界面，语言文件 `installer/ChineseSimplified.isl`）：

```powershell
cargo build --release
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\xiudo.iss
# 产物：dist\咻Do-1.0.0-x64-安装包.exe
```

装到 `C:\Program Files\咻Do\`，内容是 `咻Do.exe`（发布 exe 改名而来）、`pdfium.dll`、`pdf-file.ico`、`README.md`。需要管理员权限（UAC 弹一次）。安装流程里会：

1. 以**当前用户**身份跑一次 `咻Do.exe --install-shell`，写用户级文件关联和资源管理器右键「打印」动词（路径指到 `C:\Program Files\咻Do\咻Do.exe`）；
2. 写机器级默认程序声明：`HKLM\Software\Xiudo.Pdf\Capabilities`、`HKLM\Software\RegisteredApplications`、`HKLM\Software\Classes\.pdf\OpenWithProgids`、`HKLM\Software\Classes\Applications\咻Do.exe`，让咻Do 出现在「设置 → 默认应用」列表里；每一条都单独 `try/except` 包住，某条被策略挡住只记日志、不中断安装（详见安装日志 `/LOG=`）；
3. 打开系统「默认应用」设置页。

> 最后那一步「把咻Do 设为默认 PDF 打开程序」只能用户自己点：`UserChoice` 带扩展名哈希签名，任何程序（包括安装器）都写不进去。卸载时 `--uninstall-shell` 清用户级关联，`[Code]` 再清机器级关联和可能残留的 `UserChoice`。

卸载不留下垃圾：`installer/xiudo.iss` 的 `[UninstallDelete]` 会把程序留下的三个位置一起删干净——`%APPDATA%\rust-pdf-reader`（偏好 `prefs.txt`）、`%LOCALAPPDATA%\rust-pdf-reader`（打印队列）、`{app}`（安装目录，包括运行时生成的零碎文件），再加上 Inno 自己登记的快捷方式和注册项。

## 版本号与自动发布

版本号是 `major.minor.patch` 三段（例如 `1.2.1`），**只有 patch 自动升**：

| 场景 | 结果 |
| --- | --- |
| 提交里动到 `src/`、`assets/`、`installer/`、`tools/`、`build.rs`、`Cargo.toml` | patch +1（1.2.0 → 1.2.1） |
| 只动 `README.md`、`docs/`、`.gitignore`、`.github/` | 版本号保持不变 |
| 想升 minor（第二个数字） | 自己改 `Cargo.toml` 的 `version`，比如 1.2.1 → 1.3.0，钩子不会碰它 |
| 想升 major（第一个数字） | 同上，自己改，比如 1.3.0 → 2.0.0 |

也就是说 `major` 和 `minor` 由人工决定，钩子只在每次改代码的提交上把最后一位 +1。

钩子在 `.githooks/pre-commit`，具体逻辑在 `tools/bump-version.ps1`，一次提交会把三个地方同步改掉：`Cargo.toml`（package.version）、`Cargo.lock`（本项目条目）、`installer/xiudo.iss`（`AppVersion`）。新克隆仓库要启用一次：

```powershell
git config core.hooksPath .githooks
```

偶尔想让某次提交不动版本（例如纯文档也想跳过判断、或临时补救）：`git commit --no-verify`。

发布是 CI 干的活，在 `.github/workflows/release.yml`：推到 `main` 后从 `Cargo.toml` 读版本号，**该 tag 还不存在**就编译 release、用 Inno Setup 打安装包、以 `v<version>` 发 GitHub Release（附安装包和便携 exe）；tag 已存在说明这次提交没动源码，直接跳过，不会重复发版。工作流里也可以手动 `workflow_dispatch`。

```powershell
pwsh tools/bump-version.ps1          # 手动按暂存区判断要不要升
pwsh tools/bump-version.ps1 -Force   # 强制升一级
```

## 快捷键

| 按键 | 作用 |
| --- | --- |
| `Ctrl+O` | 打开文件 |
| `Ctrl+F` | 聚焦全文搜索框（回车执行） |
| `Ctrl+E` | 导出当前页 PNG |
| `Ctrl+P` | 打印（打开打印窗口） |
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
  main.rs      界面与交互：工具栏、画布、侧栏（目录/搜索）、状态栏、快捷键（打印是再起一个 --print 进程）
  theme.rs     Windows 11 浅色主题：配色、排版、图标按钮、圆角输入框、矢量图标兜底
  icons.rs     内嵌 PNG 图标素材 + 纹理缓存（白字形按需着色）
  appicon.rs   应用图标（256px PNG）→ 窗口图标 + 欢迎页 logo 纹理，主窗口与打印窗口共用
  engine.rs    pdfium 封装：库加载、文档打开、页面栅格化、文本与书签、搜索命中矩形
  print.rs     打印：Win32/GDI 逐页输出 + DEVMODE 方向/色彩、缩放策略（其他平台返回不支持）
  printform.rs 打印表单：左侧页面预览（Preview，跟方向/缩放联动）+ 自绘打印机下拉、份数、范围、方向、缩放、色彩与按钮（无说明文字）
  printwin.rs  独立打印窗口（--print，阅读器 Ctrl+P 与资源管理器右键共用）：队列汇总、互斥量、逐文件输出、自动关窗
  shell.rs     资源管理器右键动词的注册/卸载/查询（HKCU 静态动词）
  prefs.rs     偏好持久化（%APPDATA%\rust-pdf-reader\prefs.txt，key<TAB>value）
build.rs       把 assets/app.ico 与中文版本信息编进 exe（调用 Windows SDK 的 rc.exe）
shell-ext/     实验：Win11 一级菜单用的 IExplorerCommand COM 外壳扩展 + 稀疏包清单
  src/lib.rs     零依赖手写 COM：IExplorerCommand / IObjectWithSite / IClassFactory
  dist/          AppxManifest.xml、dll、exe 副本与包资源（Add-AppxPackage -Register 用）
assets/
  icons/       内嵌的 15 个 ProIcons 字形（128px 白色 PNG，运行时缩到 64px 纹理）
  icons-svg/  上面那 15 个图标的 SVG 源（白色描边，可复现 PNG）
  app.ico      应用图标（16/20/24/32/40/48/64/128/256 多尺寸）
  app-icon.png 256px 版，运行时窗口图标 + 欢迎页 logo
  logo-source.png 512×512 图标源图（红色 PDF 图，make_icon.ps1 的输入）
  pdf-file.ico .pdf 文件图标（9 个尺寸，和程序图标区分）
installer/
  xiudo.iss             Inno Setup 安装包脚本（装到 Program Files，写关联与默认程序声明）
  ChineseSimplified.isl 简体中文界面语言文件（社区翻译）
.githooks/
  pre-commit            提交前自动升 patch 版本（配合 git config core.hooksPath .githooks）
.github/workflows/
  release.yml           推到 main 时编译 + 打安装包 + 发 Release（tag 已存在则跳过）
tests/
  sample.pdf   3 页、带 3 级书签的测试文档（tools/make_sample_pdf.py 生成）
tools/
  make_sample_pdf.py  手工拼装最小 PDF，用于验证书签/翻页/搜索
  make_icon.ps1       源图 → 多尺寸 app.ico + 256px PNG（纯 System.Drawing，无外部依赖）
  gen-proicons.mjs    ProIcons 的 ESM 模块 → 白色 SVG（assets/icons-svg/）
  svg2png.mjs         SVG → 128px 白色 PNG（assets/icons/，依赖 @resvg/resvg-js）
  bump-version.ps1    提交前自动升 patch 版本（同步 Cargo.toml / Cargo.lock / 安装包脚本）
  make_logo.ps1       旧的「咻Do」字标绘制脚本（已被红色 PDF 图标取代，留档）
docs/          界面与打印截图
dist/          安装包产物（gitignore，不入库）
pdfium/        运行时动态库
```

## 实现要点

- **渲染**：`PdfRenderConfig::set_target_width` 按当前缩放与实际 DPI 计算目标像素（长边上限 3200px），`page.render_with_config` 得到 RGBA 位图，直接交给 egui 纹理。单页纹理按 `(页码, 请求像素)` 缓存，翻页或缩放变化才重新渲染。
- **缩放防抖**：连续缩放时把渲染推迟 90ms，只渲染最终停在的那一档，避免中间帧白白栅格化。
- **翻页手感**：滚轮先平移，滚出边界后才累积到 60 单位阈值并翻页，配 220ms 冷却，防止一次滚动连翻多页。
- **搜索高亮**：pdfium 返回每处命中在页面上的矩形列表（PDF pt 坐标，原点左下），按当前 `image_rect` 与缩放换算成屏幕矩形绘制；跨行命中会有多个矩形。
- **夜间反色**：对渲染出的 RGBA 做 255−通道 反相（保留 alpha），比叠一层滤镜更干净，也不影响搜索高亮层；只作用于页面与画布，界面本身是固定的浅色。
- **图标与主题**：`src/icons.rs` 把 `assets/icons/*.png` 用 `include_bytes!` 内嵌，`image` 解码后 Lanczos3 缩到 64px 存成 egui 纹理；绘制时 `painter.image(..., color)` 直接给白色字形染色，所以黑、强调黑、禁用灰共用同一张素材，不必为每个状态各存一份。`theme.rs` 的 `draw_icon` 取不到纹理时回落 `Painter` 矢量路径（目前只剩「1:1」）。图标按钮统一 30×30、6px 圆角，悬停/按下/选中三态分别用浅灰底、深一点的灰底、`#E9E9E9` 底 + `#1A1A1A` 图标。整套界面只用黑白灰，主按钮是纯黑底白字（悬停 `#3A3A3A`、按下纯黑）。带文字的按钮（欢迎页「打开 PDF 文件」、打印窗口「取消 / 打印 / 关闭」）走 `paint_button` 自绘：底板 + `Align2::CENTER_CENTER` 居中文字，绕开 `egui::Button` 按外层布局对齐内容的老毛病（`tests` 里有两条断言守着文字居中）。全局样式通过 `ctx.set_theme(ThemePreference::Light)` + `ctx.set_style_of(Theme::Light, ...)` 强制浅色（egui 0.35 起 `Context` 没有 `set_style`）。
- **中文字体**：启动时加载系统 `msyh.ttc`（微软雅黑）作为 egui 默认字体，避免中文显示为方框。
- **指针形状**：画布不接管指针形状——鼠标停在页面上时用系统默认箭头（不变成抓取手型），只有按钮才变手型；拖动平移照旧可用。
- **打印**（`src/print.rs`，`windows-sys`）：不调 `PrintDlgW`，打印机由界面下拉框给出名字——`EnumPrintersW`（本机+网络，`PRINTER_INFO_4W`）列打印机、`GetDefaultPrinterW` 取默认值；`CreateDCW(null, 名字, …)` 直接拿该打印机的 `HDC`，`GetDeviceCaps` 取 `LOGPIXELSX/Y` 与可打印区 `HORZRES/VERTRES`，每页按纸张 DPI 算目标像素、等比缩放（「适合页面」，或「实际大小 1:1」）后居中，`pdfium` 渲染出的未预乘 RGBA 先合成到白底、转 BGRA 的 `BITMAPINFOHEADER`（`biHeight` 取负表示自上而下），再用 `StretchDIBits`（`HALFTONE`）贴进纸张，`StartPage/EndPage` 逐页提交，`EndDoc` 交给打印队列；份数不依赖驱动的排序功能，自己循环输出保证张数。`DOCINFO` 只写文件主名，避免「打印到 PDF」的默认文件名带应用后缀。
- **共用打印表单**（`src/printform.rs`）：`PrintForm` 管打印机枚举、份数、范围（全部 / 当前页 / 自定义）、方向与缩放，`FormScope` 只描述这次是单份还是批量（批量模式下没有「当前页」）；表单里不放任何说明文字，选中项一律纯白底 + 细边框 + 黑字，`取消 / 打印` 由窗口底部按钮栏画（`theme::primary_button` / `secondary_button` 自绘底板 + 居中文字），不再塞在表单列末尾。`ui()` 返回 `FormAction::{None,Cancel,Print}`，只有独立打印窗口调它（阅读器的 `Ctrl+P` 也是把文件和页码交给这个窗口），所以全应用只有一套打印页。
- **批量打印窗口**（`src/printwin.rs`）：`launch()` 处理 `--print`（可带 `--page N`），只创建一个 650px 宽、可缩放的 viewport（`with_resizable(true)` + 底部按钮栏），不构造 `ReaderApp`、不加载 PDF 页面；窗口里只有文件名列表 + 表单：预览列吃掉剩余宽度和全部高度，表单列固定 366；内容按可用高度排布、不设外层滚动区（列表高度不够时少露几行，列表自己滚），最小内尺寸兜住表单不被切。开窗高度 = 实测标题栏 + max(预览基准高, 表单自然高 + 列表高) + 实测按钮栏；列表最高 5 行，所以文件多少都不会把窗口越撑越大。之后只在内容变化时微调，用户拉过窗口就彻底交给他（`track_resize` / `auto_fit`）。阅读器的 `Ctrl+P` 就是 `Command::new(current_exe).args(["--print", 文件, "--page", 当前页])`，所以两个入口共用这一个窗口。点「打印」后 `tick()` 每帧推进一个文件（pdfium 是进程级单例，文档句柄不能跨线程，所以串行），完成后汇总「已发送 N 张」，无失败则 1.4s 后自动退出。
- **注册表写入**（`src/reg.rs`）：`RegCreateKeyExW` / `RegSetValueExW` / `RegDeleteValueW` 只写 `HKCU`；权限按「写值 + 建子键」申请，失败退到「只写值」（系统托管的 `.pdf\*` 键只给了这一项）；改完调 `SHChangeNotify(SHCNE_ASSOCCHANGED)` 让资源管理器立刻重读图标。文件关联与图标在 `src/assoc.rs`。- **右键菜单**（`src/shell.rs`）：写 `HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\XiudoBatchPrint`，默认值即菜单文字（「打印」），`MultiSelectModel=Player` 声明支持多选，`command` 为 `"<exe>" --print "%1"`。静态动词足以覆盖「多选 PDF 右键打印」，不需要写 `IShellExtInit` / `IContextMenu` 那套 COM 外壳扩展，也不用管理员权限。
- **打印方向、缩放与色彩**（`src/print.rs`）：`Scale{FitPage,Actual,Custom}` + `Orientation{Auto,Portrait,Landscape}` + `ColorMode{Color,Mono}`。想要的纸张方向 = 自动跟页面 / 纵向 / 横向，靠 `DEVMODE` 下发到驱动（`DocumentPropertiesW` 取默认 → 改 `dmOrientation`、`dmColor` → `CreateDCW` 第 4 参传入）；`DM_COLOR` 只在 `DeviceCapabilitiesW(DC_COLORDEVICE)` 返回 1 的彩色机上才下发。方向只决定纸张朝向，**页面位图永远正向输出、不做任何旋转**：纸和页比例不符时按可打印区 `HORZRES/VERTRES` 与页面尺寸算等比缩放、居中贴图，多出来的地方留白，超出部分由 GDI 裁边——这条换算在打印和预览里是同一套，所以预览画的就是印出来的样子。
- **文件列表拖拽与滚动**（`src/printwin.rs` 的 `show_file_list`）：列表不用 `ScrollArea` 而是自己算几何——框内固定 5 行高（`LIST_VISIBLE_ROWS`），内容坐标 = 行索引 × `LIST_ROW_H`，滚轮/边缘自动滚动只改一个 `scroll` 偏移。每行当前视觉位置存在 `anim` 里，每帧向目标位置插值（0.35 缓动）并 `request_repaint`，所以拖动时被拖那行直接跟手、其它行带着动画让位；松手按拖动过程中算出的 `order` 落位。`×` 与行拖拽区互不重叠，按下判定同时看 widget 状态与落点坐标，避免列表每帧重建把拖拽状态抖掉。
- **预览联动**（`src/printform.rs`）：`PrintForm::sheet_fit(page)` 把「方向 + 缩放」换算成 `SheetFit{paper, content}`（pt 单位、可打印区按纸面缩 4%），`Preview::show` 用它在浅灰底板上画投影纸片，内容用 `painter.image` 正向贴图、`with_clip_rect(纸面)` 裁边。`PreviewNav{file_index,file_count}` 传入后，`Preview` 会在纸片左右两侧画悬浮圆箭头，并在左下角标出「文件序号 / 文件总数」（只有一个文件时不出现）；`Preview::show` 返回 `Option<PreviewStep>`（`PrevFile` / `NextFile`），箭头点击、滚轮（120ms 节流）都走这条路，窗口收到后调 `printwin::step_preview` 重新取图。
- **应用图标**：`tools/make_icon.ps1` 用 `System.Drawing` 把源图缩成 9 个尺寸写进 `assets/app.ico`（≤64 用 32 位 DIB 条目、≥128 用 PNG 压缩条目），`build.rs` 找 Windows SDK 里最新的 `x64\rc.exe` 编译 `$OUT_DIR/app.rc`（`1 ICON` + 中文 VERSIONINFO，必须写成 **UTF-16LE + BOM**，否则 rc 会按字节数错位报 `RC2133`），再用 `cargo:rustc-link-arg` 链接进 exe；运行时窗口图标由 `src/appicon.rs` 从 `assets/app-icon.png` 解出 `IconData` 挂到 `ViewportBuilder::with_icon`。
- **Win11 一级菜单探索**（`shell-ext/`）：零依赖手写 COM 虚表的 `IExplorerCommand`（`GetTitle` 返回「打印」、`GetIcon` 指向 exe、只对 `.pdf` 返回 `ECS_ENABLED`），`Invoke` 拿 `IShellItemArray` 里的文件系统路径后以 `DETACHED_PROCESS` 起 `rust-pdf-reader.exe --print …`；`dist/AppxManifest.xml` 是稀疏包（`AllowExternalContent` + `runFullTrust` + `com:SurrogateServer` + `desktop5:Verb`）。签名坑位：`uap10:TrustLevel` 必须是属性、`win32App` 不能同时带 `EntryPoint`、现代菜单只认 `desktop5:ItemType`。结论见上面「Win11 一级菜单」提示。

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
- 打印是「整页光栅化」，输出的是位图不是矢量 PDF 内容（所以打印出来的 PDF 里文字不可选中）；页码范围只按起始-结束这一区间处理，`1-3,5` 这类多段范围会被当成 `1-5`。打印在**独立的 `--print` 进程**里串行跑，阅读器界面不会因为打印而卡住；打印期间那个进程不响应界面操作，属正常。
- 右键菜单只挂在 `.pdf` 类型上（`SystemFileAssociations\.pdf`），其他扩展名不会出现；菜单项不会出现在桌面空白处或多文件夹混选时。Win11 上它位于「显示更多选项」里（一级菜单只认已签名 MSIX 包），菜单文字是「打印」。
- 装到新位置后要重新跑一次 `--install-shell`，注册表里的 exe 路径不会自动跟着变。
- 自定义缩放百分比超出可打印区时是**居中裁边**，不是自动缩到装得下；横向由驱动 `DEVMODE` 决定，个别老驱动忽略 `dmOrientation` 时靠位图旋转兜底，页面会变成 90° 旋转的横版。
- 批量打印的「当前页」范围没有意义，按「全部 / 自定义」处理；批量任务串行输出，文件很多时窗口要停留一会儿。
- 装到新位置后要重新跑一次 `--install-shell`，注册表里的 exe 路径不会自动跟着变。

## 许可

pdfium 二进制由 [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) 提供，遵循 BSD 3-Clause 及其附带的第三方许可（见 `pdfium/licenses/`）。

图标字形来自 [Material Symbols](https://fonts.google.com/icons)（Apache License 2.0）。
