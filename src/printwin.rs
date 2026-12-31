//! 资源管理器右键「打印」唤起的**独立打印窗口**。
//!
//! 为什么单独一个窗口：右键打印时用户根本没打算看 PDF 内容，所以这里既不起阅读器
//! 主窗口、也不加载页面画布，只显示「要打印哪些文件 + 打印设置」。
//!
//! 多选打印的进程模型：
//! - `MultiSelectModel=Player` 时 Explorer 会把所有选中文件塞进**一个**进程；
//! - 个别场景（按文件逐个调用、拖到 exe 上）会变成**每个文件一个进程**。
//!
//! 为了两种情况都只出现一个窗口、且按文件名排序打印：
//! 1. 每个进程先把自己那批文件写进队列文件（`%LOCALAPPDATA%\rust-pdf-reader\print-queue`）；
//! 2. 再用命名互斥量选出一个「汇总者」，它在**配置阶段一直持有**这个互斥量，
//!    所以后来的进程只会把文件塞进队列就退出，不会再开第二个窗口；
//! 3. 汇总窗口在用户还没点「打印」之前，每 [SCAN_INTERVAL] 扫一次队列，
//!    把后到的文件并进列表并重新排序；
//! 4. 一点「打印」就释放互斥量，并按列表顺序（= 文件名自然序）逐个输出。

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use eframe::egui::{self, Align2, Color32, FontId, Margin, Sense, Stroke, pos2, vec2};

use crate::engine::{Engine, PdfDoc};
use crate::prefs::Prefs;
use crate::print;
use crate::printform::{self, FormAction, FormScope, PrintForm};
use crate::theme::{self, TEXT, TEXT_WEAK};

/// 窗口标题（标题栏上显示软件名，页面里头仍写「打印」）
const WINDOW_TITLE: &str = "咻Do";
/// 开窗默认宽度：预览 236 + 间距 14 + 表单 366 + 两侧边距
const WINDOW_WIDTH: f32 = 650.0;
/// 标题栏高度（标题 + 文件名）：首帧估算值，之后用实测值
const HEADER_H: f32 = 62.0;
/// 底部按钮条高度：首帧估算值，之后用实测值
const BOTTOM_H: f32 = 53.0;
/// 配置区上下内边距合计
const CENTRAL_PAD: f32 = 16.0;
/// 开窗高度补偿：列表外框（12）＋列表与表单间距（10）＋实测偏差，
/// 保证默认窗口刚好能露满 5 行文件列表
const LIST_SLACK: f32 = 30.0;
/// 预览与表单之间的间距
const COLUMN_GAP: f32 = 14.0;
/// 窗口的最小内尺寸：再小表单就排不下（内容要铺满窗口、不允许溢出或外层滚动条），
/// 高度取 500 刚好装下「5 行文件列表 + 完整表单 + 底部按钮」
const MIN_WINDOW: [f32; 2] = [560.0, 500.0];
/// 开窗口前先等这么久没新文件，抓「同一批几乎同时触发」的其他进程
const COLLECT_QUIET: Duration = Duration::from_millis(120);
/// 这段等待的总超时，兜住极端情况
const COLLECT_MAX: Duration = Duration::from_millis(500);
/// 配置阶段扫队列的间隔（后到的文件会并进列表）
const SCAN_INTERVAL: Duration = Duration::from_millis(180);
/// 队列文件超过这个年龄还没人收，视为上次崩溃的残留，直接丢掉
const QUEUE_STALE: Duration = Duration::from_secs(60);
/// 打印成功后停留多久自动关窗（有失败则保持打开，让用户看到原因）
const AUTO_CLOSE: Duration = Duration::from_millis(1400);

/// `--print` 入口：整理文件 → 选汇总者 → 收队列 → 开窗口打印。
///
/// 阅读器里的「打印」（`Ctrl+P` / 工具栏）也走这里：它用同一个可执行文件再起一个
/// `--print` 进程，所以两个入口看到的是**同一个打印窗口**，只有一份实现。
pub fn launch(args: &[String]) {
    // 打印页的窗口尺寸、位置和上次的选项都从这里恢复
    let prefs = Prefs::load();

    let mut files: Vec<PathBuf> = Vec::new();
    // 阅读器传进来的「当前页」：页面范围选「当前页」时打的就是它
    let mut current_page = 1usize;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--page" => {
                if let Some(page) = iter.next().and_then(|value| value.parse::<usize>().ok()) {
                    current_page = page.max(1);
                }
            }
            other => {
                let path = PathBuf::from(other);
                if path.is_file() && crate::is_pdf(&path) {
                    files.push(path);
                }
            }
        }
    }

    if files.is_empty() {
        eprintln!("用法：rust-pdf-reader --print <a.pdf> [b.pdf ...] [--page N]");
        std::process::exit(1);
    }

    // 先把本次拿到的文件落盘：汇总者（可能是别的进程）会把它们一起收上来
    if let Err(err) = enqueue(&files) {
        eprintln!("写入打印队列失败：{err:#}");
    }

    // 汇总者一直持有互斥量到用户点「打印」/关窗口，保证同一时刻只有一个打印窗口
    let Some(collector) = Collector::acquire() else {
        // 已经有打印窗口在等着，文件已进队列，本次静默退出
        std::process::exit(0);
    };

    let mut paths = collect_all(COLLECT_QUIET, COLLECT_MAX);
    if paths.is_empty() {
        // 队列读写失败时，至少把本次命令行里的文件打出来
        paths.append(&mut files);
    }
    normalize(&mut paths);

    if paths.is_empty() {
        eprintln!("没有可打印的 PDF");
        std::process::exit(1);
    }

    let height = window_height(initial_rows_h(), paths.len());
    // 窗口大小和位置沿用上次的（没有记录才按内容算）
    let mut viewport = egui::ViewportBuilder::default()
        .with_min_inner_size(MIN_WINDOW)
        .with_resizable(true)
        .with_title(WINDOW_TITLE);
    match prefs.print_size {
        Some((width, saved_h)) => {
            viewport = viewport
                .with_inner_size([width.max(MIN_WINDOW[0]), saved_h.max(MIN_WINDOW[1])]);
        }
        None => viewport = viewport.with_inner_size([WINDOW_WIDTH, height]),
    }
    if let Some((x, y)) = prefs.print_pos {
        viewport = viewport.with_position([x, y]);
    } else {
        // 第一次打开打印窗：摆在屏幕正中
        let inner = prefs.print_size.unwrap_or((WINDOW_WIDTH, height));
        if let Some((x, y)) = crate::centered_position(inner) {
            viewport = viewport.with_position([x, y]);
        }
    }

    let options = eframe::NativeOptions {
        viewport: crate::appicon::apply(viewport),
        ..Default::default()
    };

    let result = eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            Ok(Box::new(PrintWindow::new(cc, paths, current_page, collector, prefs))
                as Box<dyn eframe::App>)
        }),
    );
    if let Err(err) = result {
        eprintln!("打开打印窗口失败：{err:#}");
        std::process::exit(1);
    }
}

/// 开窗时的表单高度估计：彩色打印机多一条「色彩」选项
fn initial_rows_h() -> f32 {
    let printer = print::default_printer().unwrap_or_default();
    printform::BASE_ROWS_H
        + if print::supports_color(&printer) {
            printform::EXTRA_ROW_H
        } else {
            0.0
        }
}

/// 文件列表统一处理：去重 + 按文件名自然序（第2章 在 第10章 之前）
fn normalize(paths: &mut Vec<PathBuf>) {
    paths.sort_by(|a, b| crate::natural_cmp(&crate::file_label(a), &crate::file_label(b)));
    paths.dedup();
}

/// 文件列表占的高度（多文件才展开）：固定露 5 行，再多的文件在列表内部滚动，
/// 所以文件数量不会把窗口越撑越大
fn list_height(count: usize) -> f32 {
    if count > 1 {
        // 外框上下内边距 12px + 固定 5 行
        12.0 + LIST_VISIBLE_ROWS as f32 * LIST_ROW_H
    } else {
        0.0
    }
}

/// 配置区的实际高度：预览与表单左右并排，取两者更高的一边
fn content_height(rows_h: f32, count: usize) -> f32 {
    (rows_h + list_height(count)).max(printform::PREVIEW_H)
}

/// 窗口高度跟着文件数与表单行数走，单文件时不留下大块空白
fn window_height(rows_h: f32, count: usize) -> f32 {
    HEADER_H + CENTRAL_PAD + content_height(rows_h, count) + BOTTOM_H + LIST_SLACK
}

/// 文件列表的一行高度
const LIST_ROW_H: f32 = 22.0;
/// 文件列表固定露出的行数：再多也不撑窗口，只在列表内部滚动
const LIST_VISIBLE_ROWS: usize = 5;

/// 拖拽重排时暂存在 egui 数据里的「拖的是第几行」
fn drag_key() -> egui::Id {
    egui::Id::new("print-file-list-drag")
}

/// 文件列表的滚动偏移（像素），拖动/滚轮改它
fn scroll_key() -> egui::Id {
    egui::Id::new("print-file-list-scroll")
}

/// 每行当前的视觉位置（像素），让重排有滑动的过程
fn anim_key() -> egui::Id {
    egui::Id::new("print-file-list-anim")
}

/// 按下时的指针位置：靠它区分「单击」和「真的在拖」
fn press_key() -> egui::Id {
    egui::Id::new("print-file-list-press")
}

/// 这次按下是否已经真的拖起来了（挪过 egui 的拖拽阈值）
fn armed_key() -> egui::Id {
    egui::Id::new("print-file-list-armed")
}

/// 文件列表这一帧的结果
struct FileListResult {
    /// 删了文件或换了顺序
    changed: bool,
    /// 单击了某一行：左边预览要切到它
    focus: Option<usize>,
    /// 拖动换过位置：从哪挪到了哪，预览要跟着同一个文件走
    moved: Option<(usize, usize)>,
}

/// 待打印的文件列表：多文件才画。顺序就是打印顺序（从上往下）。
///
/// 行上鼠标移上去会在右侧露出一个 ×，点了把该文件从这次任务里剔掉；
/// 单击某一行把这行文件交给左边预览；按住一行上下拖（挪出 [DRAG_GATE] 像素）
/// 才是调顺序——拖起来的那行跟着鼠标走，其它行实时让出位置，松手按当前落点定序。
/// 默认顺序仍按文件名自然序排好。
///
/// 列表固定露 [LIST_VISIBLE_ROWS] 行，文件再多也不撑大窗口，只在框内滚动；
/// 窗口被拖矮时按 `rows` 少露几行，保证内容始终填满窗口、不顶出外层滚动条。
fn show_file_list(ui: &mut egui::Ui, paths: &mut Vec<PathBuf>, rows: usize) -> FileListResult {
    if paths.len() <= 1 {
        // 单文件不画列表，顺手清掉滚动位置，下次多文件从顶部开始
        ui.data_mut(|data| data.remove::<f32>(scroll_key()));
        ui.data_mut(|data| data.remove::<Vec<f32>>(anim_key()));
        return FileListResult {
            changed: false,
            focus: None,
            moved: None,
        };
    }

    let mut changed = false;
    let mut focus: Option<usize> = None;
    let mut moved: Option<(usize, usize)> = None;
    let mut remove: Option<usize> = None;
    let mut move_op: Option<(usize, usize)> = None;

    egui::Frame::NONE
        .fill(theme::FIELD_BG)
        .stroke(Stroke::new(1.0, theme::DIVIDER))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            let count = paths.len();
            let width = ui.available_width();
            let rows = rows.clamp(1, LIST_VISIBLE_ROWS);
            let list_h = rows as f32 * LIST_ROW_H;
            let (area, _) = ui.allocate_exact_size(vec2(width, list_h), Sense::hover());
            let content_h = count as f32 * LIST_ROW_H;
            let max_scroll = (content_h - list_h).max(0.0);

            let (pressed, released, pointer, wheel) = ui.input(|input| {
                (
                    input.pointer.any_pressed(),
                    input.pointer.any_released(),
                    input.pointer.interact_pos(),
                    input.smooth_scroll_delta.y,
                )
            });

            let mut scroll = ui
                .data(|data| data.get_temp::<f32>(scroll_key()))
                .unwrap_or(0.0);
            let any_down = ui.input(|input| input.pointer.any_down());
            // egui 自己判断「按住并挪过阈值」才算拖拽，省得我们跟着鼠标算像素
            let decided = ui.input(|input| input.pointer.is_decidedly_dragging());
            let candidate = ui
                .data(|data| data.get_temp::<usize>(drag_key()))
                .filter(|_| any_down || released);
            let mut armed = ui.data(|data| data.get_temp::<bool>(armed_key()).unwrap_or(false));
            if candidate.is_some() && decided {
                armed = true;
                ui.data_mut(|data| data.insert_temp(armed_key(), true));
            }
            if candidate.is_none() {
                ui.data_mut(|data| {
                    data.remove::<usize>(drag_key());
                    data.remove::<egui::Pos2>(press_key());
                    data.remove::<bool>(armed_key());
                });
                armed = false;
            }
            // 松手那一帧「是否拖过」只能靠之前的记录，所以用 armed 而不是本次的 decided
            let dragging = candidate.filter(|_| armed);
            let over_list = pointer.map(|pos| area.contains(pos)).unwrap_or(false);

            // 滚轮滚的是这个列表本身（列表外面才滚整页）
            if over_list && dragging.is_none() && wheel.abs() > 0.0 {
                scroll -= wheel;
                ui.ctx().request_repaint();
            }
            // 拖到列表上下边缘时自动滚动，能一路拖到看不见的位置
            if dragging.is_some() {
                if let Some(pos) = pointer {
                    if area.contains(pos) {
                        if pos.y < area.top() + 8.0 {
                            scroll -= 7.0;
                            ui.ctx().request_repaint();
                        } else if pos.y > area.bottom() - 8.0 {
                            scroll += 7.0;
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }
            scroll = scroll.clamp(0.0, max_scroll);
            ui.data_mut(|data| data.insert_temp(scroll_key(), scroll));

            // 拖动中先把「松手会变成的顺序」算出来，其它行按它实时让位
            let content_y = pointer.map(|pos| pos.y - area.top() + scroll).unwrap_or(0.0);
            let slot = ((content_y / LIST_ROW_H).round() as i64).clamp(0, (count - 1) as i64) as usize;
            let mut order: Vec<usize> = (0..count).collect();
            if let Some(from) = dragging {
                order.remove(from);
                order.insert(slot.min(count - 1), from);
            }

            // 每行当前的视觉位置（像素），向目标位置缓动出滑动动画
            let mut anim = ui
                .data(|data| data.get_temp::<Vec<f32>>(anim_key()))
                .unwrap_or_default();
            if anim.len() != count {
                anim = (0..count).map(|index| index as f32 * LIST_ROW_H).collect();
            }
            let mut settling = false;
            for index in 0..count {
                if Some(index) == dragging {
                    // 拖起来的那行直接跟手，松手后才滑回自己的位置
                    anim[index] =
                        (content_y - LIST_ROW_H * 0.5).clamp(0.0, (content_h - LIST_ROW_H).max(0.0));
                    continue;
                }
                let target = order
                    .iter()
                    .position(|&item| item == index)
                    .unwrap_or(index) as f32
                    * LIST_ROW_H;
                let delta = target - anim[index];
                if delta.abs() > 0.35 {
                    anim[index] += delta * 0.35;
                    settling = true;
                } else {
                    anim[index] = target;
                }
            }
            ui.data_mut(|data| data.insert_temp(anim_key(), anim.clone()));
            if settling || dragging.is_some() {
                ui.ctx().request_repaint();
            }

            let painter = ui.painter().with_clip_rect(area);
            // 内容超出时右边留一条细轨道给滚动滑块
            let bar_w = if max_scroll > 0.0 { 5.0 } else { 0.0 };
            let row_w = (width - bar_w).max(40.0);

            let mut row_rects: Vec<egui::Rect> = Vec::with_capacity(count);
            for index in 0..count {
                let top = area.top() + anim[index] - scroll;
                row_rects.push(egui::Rect::from_min_size(
                    pos2(area.left(), top),
                    vec2(row_w, LIST_ROW_H),
                ));
            }

            let animating = dragging.is_some();
            for index in 0..count {
                let rect = row_rects[index];
                // 滚出可视区的行不参与交互，但还是留个 rect 供落点判断
                if !rect.intersects(area) {
                    continue;
                }
                let close_rect = egui::Rect::from_center_size(
                    pos2(rect.right() - 13.0, rect.center().y),
                    vec2(18.0, 18.0),
                );
                let drag_rect = egui::Rect::from_min_max(
                    rect.min,
                    pos2(close_rect.left() - 4.0, rect.max.y),
                );
                let row = ui.interact(
                    drag_rect,
                    ui.id().with(("file-row", index)),
                    Sense::click_and_drag(),
                );
                let close = ui.interact(
                    close_rect,
                    ui.id().with(("file-remove", index)),
                    Sense::click(),
                );

                // 是不是「在这一行按下的」：按下那一刻起持续为真，直到松手。
                // 两个判据任一成立即可——egui 的按下状态，或者按下的位置正好落在拖拽区里
                let pressed_here = pointer
                    .map(|pos| drag_rect.contains(pos) && !close_rect.contains(pos))
                    .unwrap_or(false);
                if candidate.is_none() && (row.is_pointer_button_down_on() || (pressed && pressed_here))
                {
                    // 只记下「在哪一行按下的」和按下位置；挪出 DRAG_GATE 才真的开始拖
                    ui.data_mut(|data| {
                        data.insert_temp(drag_key(), index);
                        if let Some(pos) = pointer {
                            data.insert_temp(press_key(), pos);
                        }
                    });
                }

                let is_source = dragging == Some(index);
                if is_source {
                    // 提起来的那行：白底 + 一圈淡边，像浮在列表上面
                    painter.rect_filled(rect.shrink(1.5), egui::CornerRadius::same(4), Color32::WHITE);
                    painter.rect_stroke(
                        rect.shrink(1.5),
                        egui::CornerRadius::same(4),
                        Stroke::new(1.0, theme::DIVIDER),
                        egui::StrokeKind::Inside,
                    );
                } else if row.hovered() || close.hovered() {
                    painter.rect_filled(rect, egui::CornerRadius::same(4), Color32::WHITE);
                }

                // 序号：拖拽中把被拖的那行换成三点，像列表在「提起来」
                let number = if is_source {
                    "⋮".to_owned()
                } else {
                    format!("{}.", index + 1)
                };
                let mut text_left = rect.left() + 4.0;
                painter.text(
                    pos2(text_left, rect.center().y),
                    Align2::LEFT_CENTER,
                    number,
                    FontId::proportional(12.0),
                    theme::TEXT_DISABLED,
                );
                text_left += 20.0;

                // 文件名：留出右侧 × 的位置，太长就截断
                let name_right = rect.right() - 22.0;
                let available = (name_right - text_left).max(10.0);
                let mut name = crate::file_label(&paths[index]);
                let galley = painter.layout(
                    name.clone(),
                    FontId::proportional(12.5),
                    TEXT,
                    available,
                );
                if galley.size().x >= available - 0.5 {
                    // 放不下就贪心地砍尾巴，保证末尾有省略号
                    while !name.is_empty() {
                        name.pop();
                        let candidate = format!("{name}…");
                        let g = painter.layout_no_wrap(
                            candidate.clone(),
                            FontId::proportional(12.5),
                            TEXT,
                        );
                        if g.size().x <= available {
                            break;
                        }
                    }
                    name.push('…');
                }
                painter.text(
                    pos2(text_left, rect.center().y),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(12.5),
                    TEXT,
                );

                // 右侧的 ×：鼠标在这一行上才露出来（正在拖的那行不显示）
                if !is_source && (row.hovered() || close.hovered()) {
                    if close.hovered() {
                        painter.circle_filled(close_rect.center(), 8.0, Color32::WHITE);
                    }
                    let ink = if close.hovered() { TEXT } else { TEXT_WEAK };
                    let c = close_rect.center();
                    let r = 3.4;
                    let stroke = Stroke::new(1.4, ink);
                    painter.line_segment(
                        [pos2(c.x - r, c.y - r), pos2(c.x + r, c.y + r)],
                        stroke,
                    );
                    painter.line_segment(
                        [pos2(c.x - r, c.y + r), pos2(c.x + r, c.y - r)],
                        stroke,
                    );
                }
                if close.clicked() {
                    remove = Some(index);
                }
            }

            // 右侧滚动滑块：只在内容超出时出现
            if max_scroll > 0.0 {
                let track_x = area.right() - 2.5;
                let thumb_h = (list_h * list_h / content_h).clamp(18.0, list_h);
                let t = if max_scroll > 0.0 { scroll / max_scroll } else { 0.0 };
                let thumb_top = area.top() + t * (list_h - thumb_h);
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        pos2(track_x - 2.0, thumb_top),
                        vec2(4.0, thumb_h),
                    ),
                    2.0,
                    theme::TEXT_DISABLED,
                );
            }

            // 松手：真的拖过就按落点定序；没挪动就是单击，把预览切到这行。
            // 这里重新读一次暂存状态：按下和松开可能落在同一帧里，帧初那份是旧的。
            if released {
                let latest = ui.data(|data| data.get_temp::<usize>(drag_key()));
                let latest_armed = ui
                    .data(|data| data.get_temp::<bool>(armed_key()))
                    .unwrap_or(false);
                if let Some(from) = latest {
                    if latest_armed {
                        let landing = order.iter().position(|&item| item == from).unwrap_or(from);
                        if landing != from {
                            move_op = Some((from, landing));
                        }
                    } else if from < count {
                        focus = Some(from);
                    }
                }
                // 清掉暂存状态，下一帧读到的就是 None
                ui.data_mut(|data| {
                    data.remove::<usize>(drag_key());
                    data.remove::<bool>(armed_key());
                });
            }
            if animating {
                ui.ctx().request_repaint();
            }

            if let Some(index) = remove {
                if paths.len() > 1 {
                    paths.remove(index);
                    changed = true;
                    ui.data_mut(|data| data.remove::<Vec<f32>>(anim_key()));
                }
            }
            // 拖拽的结果放到循环外执行，收敛掉修改列表的可变借用
            if let Some((from, slot)) = move_op {
                if from < paths.len() {
                    let file = paths.remove(from);
                    let landing = slot.min(paths.len());
                    paths.insert(landing, file);
                    changed = true;
                    moved = Some((from, landing));
                    ui.data_mut(|data| data.remove::<Vec<f32>>(anim_key()));
                }
            }
        });
    ui.add_space(10.0);
    FileListResult {
        changed,
        focus,
        moved,
    }
}

/// 打印进度（每帧推进一个文件，和阅读器里的批量打印同一个套路）
struct Run {
    engine: Option<Engine>,
    engine_error: Option<String>,
    index: usize,
    sheets: usize,
    failures: Vec<String>,
}

/// 打印结束后的结果
struct Report {
    sheets: usize,
    total: usize,
    failures: Vec<String>,
    since: Instant,
}

struct PrintWindow {
    paths: Vec<PathBuf>,
    form: PrintForm,
    /// 阅读器带过来的「当前页」（1 基），页面范围选「当前页」时打这一页
    current_page: usize,
    /// 上一帧量出来的表单自然高度，窗口高度靠它保持贴合
    rows_h: f32,
    /// 实测的标题栏高度
    header_h: f32,
    /// 实测的底部按钮条高度
    bottom_h: f32,
    /// 还允不允许自动改窗口尺寸（用户手动拖过之后就交给他）
    auto_size: bool,
    /// 上一次请求过的窗口内高
    requested_h: f32,
    /// 请求尺寸后等视口生效的帧数，避免把自己的改动误判成用户拖动
    settle: u8,
    run: Option<Run>,
    report: Option<Report>,
    /// 预览用的页面缩略图（左栏）
    preview: printform::Preview,
    /// 预览当前打开的那份文档，换文件/开打时释放
    preview_doc: Option<PdfDoc>,
    /// 预览看的是第几个文件（0 基，批量打印时可以左右切）
    preview_file: usize,
    /// 预览看的是这个文件的第几页（0 基，跟着「页面范围」的起始页走）
    preview_page: usize,
    /// 用户是否自己动过文件列表（删过文件或拖过顺序）。
    /// 动过之后新来的文件只往后追加，不再按文件名重排，免得打乱他排好的顺序
    list_manual: bool,
    /// pdfium 引擎：预览要它，打印也复用它，只加载一次
    engine: Option<Engine>,
    engine_tried: bool,
    engine_error: Option<String>,
    /// 配置阶段持有：保证只有一个打印窗口，并让后来的进程只能排队
    collector: Option<Collector>,
    /// 下次扫队列的时间点
    next_scan: Instant,
    /// 偏好：窗口尺寸/位置和上次的打印选项都记在这里
    prefs: Prefs,
    /// 上次把窗口几何写盘的时刻（节流用，别每帧都写文件）
    last_persist: Instant,
}

impl PrintWindow {
    fn new(
        cc: &eframe::CreationContext<'_>,
        paths: Vec<PathBuf>,
        current_page: usize,
        collector: Collector,
        prefs: Prefs,
    ) -> Self {
        crate::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        crate::icons::init(&cc.egui_ctx);

        let batch_count = paths.len();
        let batch = batch_count > 1;
        // 上次用过的打印机 / 方向 / 缩放 / 色彩 / 双面 / 份数
        let mut form = PrintForm::new(batch, 1);
        form.apply_prefs(&prefs);
        // 有记录尺寸就不再按内容自动改高度，尊重用户上次拉的大小
        let saved_height = prefs.print_size.map(|(_, height)| height);
        // 首屏预览和以前一样，落在「这次要打的第一页」上
        let first_page = form.first_page(current_page).saturating_sub(1);
        Self {
            form,
            paths,
            current_page,
            rows_h: initial_rows_h(),
            header_h: HEADER_H,
            bottom_h: BOTTOM_H,
            auto_size: saved_height.is_none(),
            requested_h: saved_height.unwrap_or(window_height(initial_rows_h(), batch_count)),
            settle: 4,
            run: None,
            report: None,
            preview: printform::Preview::default(),
            preview_doc: None,
            preview_file: 0,
            preview_page: first_page,
            list_manual: false,
            engine: None,
            engine_tried: false,
            engine_error: None,
            collector: Some(collector),
            next_scan: Instant::now() + SCAN_INTERVAL,
            prefs,
            last_persist: Instant::now(),
        }
    }

    /// 窗口被拖大拖小、挪了位置就记下来（1.2 秒一次，别每帧写盘）
    fn persist_window(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if now.duration_since(self.last_persist) < Duration::from_millis(1200) {
            return;
        }
        let Some(inner) = ctx.input(|input| input.viewport().inner_rect) else {
            return;
        };
        let outer = ctx.input(|input| input.viewport().outer_rect);
        let size = (inner.width(), inner.height());
        if size.0 < 1.0 || size.1 < 1.0 {
            return;
        }
        let pos = outer.map_or(inner.min, |rect| rect.min);
        let pos = (pos.x, pos.y);
        let changed = self
            .prefs
            .print_size
            .map_or(true, |old| (old.0 - size.0).abs() > 0.5 || (old.1 - size.1).abs() > 0.5)
            || self
                .prefs
                .print_pos
                .map_or(true, |old| (old.0 - pos.0).abs() > 0.5 || (old.1 - pos.1).abs() > 0.5);
        // 打印机、方向、缩放、颜色、双面这些选项也要记住：
        // 用户可能只是调好设置就关掉窗口，下次再打开应当还是他挑的那套
        let mut options = self.prefs.clone();
        self.form.store_prefs(&mut options);
        let options_changed = options.print_printer != self.prefs.print_printer
            || options.print_orientation != self.prefs.print_orientation
            || options.print_scale != self.prefs.print_scale
            || options.print_percent != self.prefs.print_percent
            || options.print_color != self.prefs.print_color
            || options.print_duplex != self.prefs.print_duplex
            || options.print_copies != self.prefs.print_copies;
        if options_changed {
            self.prefs.print_printer = options.print_printer;
            self.prefs.print_orientation = options.print_orientation;
            self.prefs.print_scale = options.print_scale;
            self.prefs.print_percent = options.print_percent;
            self.prefs.print_color = options.print_color;
            self.prefs.print_duplex = options.print_duplex;
            self.prefs.print_copies = options.print_copies;
        }
        if changed || options_changed {
            if changed {
                self.prefs.remember_print_window(size, pos);
            }
            self.prefs.save();
            self.last_persist = now;
        }
    }

    /// 用户自己拉过窗口吗：拉过就不再自动改高度，布局跟着他的手走
    fn track_resize(&mut self, ctx: &egui::Context) {
        if self.settle > 0 {
            self.settle -= 1;
            return;
        }
        let Some(inner) = ctx.input(|input| input.viewport().inner_rect) else {
            return;
        };
        if (inner.height() - self.requested_h).abs() > 3.0 {
            self.auto_size = false;
        }
    }

    /// 内容变了就把窗口调到「刚好够看」；用户手动调过尺寸后不再插手
    fn auto_fit(&mut self, ctx: &egui::Context, content: f32) {
        if !self.auto_size {
            return;
        }
        let needed = self.header_h + CENTRAL_PAD + content + self.bottom_h + LIST_SLACK;
        if (needed - self.requested_h).abs() > 1.0 {
            self.requested_h = needed;
            self.settle = 4;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(WINDOW_WIDTH, needed)));
        }
    }

    /// 懒加载 pdfium：预览一打开就要用，失败也不影响后面报错
    fn ensure_engine(&mut self) {
        if self.engine.is_some() || self.engine_tried {
            return;
        }
        self.engine_tried = true;
        match Engine::load() {
            Ok(engine) => self.engine = Some(engine),
            Err(err) => self.engine_error = Some(format!("{err:#}")),
        }
    }

    /// 预览当前要看的那一页：始终跟着「页面范围」的起始页（预览只显示一页，
    /// 想看别的页就改页码范围）；换文件用左右的箭头或滚轮
    fn ensure_preview(&mut self, ctx: &egui::Context) {
        if self.paths.is_empty() {
            return;
        }
        self.preview_file = self.preview_file.min(self.paths.len() - 1);
        self.preview_page = self.form.first_page(self.current_page).saturating_sub(1);
        let path = self.paths[self.preview_file].clone();

        if self.preview_doc.as_ref().map(|doc| doc.path.as_path()) != Some(path.as_path()) {
            self.preview_doc = None;
            self.ensure_engine();
            if let Some(engine) = self.engine.as_ref() {
                self.preview_doc = engine.open(&path).ok();
            }
            self.preview.reset();
        }
        if let Some(doc) = self.preview_doc.as_ref() {
            let page = self.preview_page.min(doc.page_count.saturating_sub(1));
            self.preview_page = page;
            self.preview.ensure(ctx, doc, page);
        }
    }

    /// 预览换文件：循环切换（上一份 / 下一份）
    fn step_preview(&mut self, step: printform::PreviewStep) {
        use printform::PreviewStep;
        let count = self.paths.len();
        if count <= 1 {
            return;
        }
        let delta = match step {
            PreviewStep::NextFile => 1,
            PreviewStep::PrevFile => count - 1,
        };
        self.preview_file = (self.preview_file + delta) % count;
        self.preview_doc = None;
        self.preview.reset();
    }

    /// 副标题只用来标出「要打哪个文件」；多文件时列表已经说明了，就不再写提示
    fn subtitle(&self) -> Option<String> {
        if self.paths.len() > 1 {
            return None;
        }
        self.paths.first().map(|path| crate::file_label(path))
    }

    fn scope(&self) -> FormScope {
        FormScope {
            batch: self.paths.len() > 1,
        }
    }

    /// 配置阶段扫队列：把后到的文件并进来（第二个进程走的就是这条路）
    fn scan_queue(&mut self, ctx: &egui::Context) {
        if self.run.is_some() || self.report.is_some() {
            return;
        }
        let now = Instant::now();
        if now < self.next_scan {
            ctx.request_repaint_after(self.next_scan - now);
            return;
        }
        self.next_scan = now + SCAN_INTERVAL;

        let incoming = drain_queue();
        if incoming.is_empty() {
            ctx.request_repaint_after(SCAN_INTERVAL);
            return;
        }

        let before = self.paths.len();
        for path in incoming {
            if !self.paths.contains(&path) {
                self.paths.push(path);
            }
        }
        if self.paths.len() != before {
            // 用户自己删过文件 / 拖过顺序的话，新来的只往后追加，不重排
            if !self.list_manual {
                normalize(&mut self.paths);
            }
            // 只重置页码范围，其余选项保持用户此刻的选择
            self.form.refresh_range(self.paths.len() > 1, 1);
            self.preview_doc = None;
            self.preview.reset();
            // 新文件会让文件列表变高，交给 auto_fit 去调窗口尺寸
        }
        ctx.request_repaint();
    }

    fn start(&mut self, ctx: &egui::Context) {
        if self.form.printer.trim().is_empty() {
            self.form.error =
                Some("没有可用打印机，请先在 Windows 设置里安装或连接打印机。".to_owned());
            return;
        }
        self.form.error = None;
        // 开打前把这套选项记下来，下次开打印页直接沿用
        self.form.store_prefs(&mut self.prefs);
        self.prefs.save();
        // 开打了就不再收新文件，同时放开互斥量，别挡住下一次打印
        self.collector = None;
        let _ = ctx;
        // 释放预览打开的文档句柄，别和打印抢文件
        self.preview_doc = None;

        // pdfium 是进程级单例：预览已经加载过就直接复用
        self.ensure_engine();
        let engine = self.engine.take();
        let engine_error = if engine.is_none() {
            self.engine_error
                .clone()
                .or_else(|| Some("pdfium 动态库未加载，无法打开 PDF".to_owned()))
        } else {
            None
        };

        self.run = Some(Run {
            engine,
            engine_error,
            index: 0,
            sheets: 0,
            failures: Vec::new(),
        });
    }

    /// 每帧调用：处理一个文件后请求重绘，界面不会假死
    fn tick(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.run.take() else {
            return;
        };

        if run.index >= self.paths.len() {
            self.report = Some(Report {
                sheets: run.sheets,
                total: self.paths.len(),
                failures: run.failures,
                since: Instant::now(),
            });
            return;
        }

        let path = self.paths[run.index].clone();
        let outcome = match (&run.engine, &run.engine_error) {
            (Some(engine), _) => engine.open(&path).and_then(|doc| {
                let (from, to) = self.form.resolve(doc.page_count, self.current_page);
                let job = print::PrintJob {
                    printer: self.form.printer.clone(),
                    copies: self.form.copies(),
                    from,
                    to,
                    scale: self.form.scale,
                    percent: self.form.percent(),
                    orientation: self.form.orientation,
                    color: self.form.color_mode(),
                    duplex: self.form.duplex_mode(),
                };
                print::print(&doc, &job)
            }),
            (None, Some(message)) => Err(anyhow!("{message}")),
            (None, None) => Err(anyhow!("pdfium 动态库未加载，无法打开 PDF")),
        };

        match outcome {
            Ok(sheets) => run.sheets += sheets,
            Err(err) => run
                .failures
                .push(format!("{}：{err:#}", crate::file_label(&path))),
        }
        run.index += 1;

        self.run = Some(run);
        ctx.request_repaint();
    }

    fn show_header(&mut self, ui: &mut egui::Ui) {
        let subtitle = self.subtitle();
        let header = egui::Panel::top(egui::Id::new("print-header"))
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ui, |ui| {
                ui.label(egui::RichText::new("打印").size(18.0).strong().color(TEXT));
                if let Some(text) = subtitle {
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(text).size(12.0).color(TEXT_WEAK));
                }
            });
        self.header_h = header.response.rect.height();
    }

    /// 底部按钮条：配置阶段是「取消 / 打印」，打印完是「关闭」，打印中不放按钮
    fn show_bottom(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> FormAction {
        // 打印进行中：底部整条都不画，进度页面占满窗口
        if self.run.is_some() && self.report.is_none() {
            return FormAction::None;
        }

        let mut action = FormAction::None;
        let report = self.report.is_some();

        let bar = egui::Panel::bottom(egui::Id::new("print-buttons"))
            // 面板自己那条贯穿全宽的边界线不画：分隔只留按钮上方那一条
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(theme::SURFACE).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 8,
                bottom: 10,
            }))
            .show(ui, |ui| {
                ui.separator();
                ui.add_space(6.0);
                // 从右往左排：最右边是主按钮，和 Windows 对话框一致
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if report {
                        if theme::secondary_button(ui, "关闭").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    } else {
                        if theme::primary_button(ui, "打印").clicked() {
                            action = FormAction::Print;
                        }
                        ui.add_space(10.0);
                        if theme::secondary_button(ui, "取消").clicked() {
                            action = FormAction::Cancel;
                        }
                    }
                });
            });
        self.bottom_h = bar.response.rect.height();
        action
    }
}

impl eframe::App for PrintWindow {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // 后到的文件并进列表（配置阶段）
        self.scan_queue(&ctx);
        // 每帧推进一个文件
        self.tick(&ctx);

        self.show_header(ui);
        let action = self.show_bottom(&ctx, ui);
        self.track_resize(&ctx);
        self.persist_window(&ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ui, |ui| {
                if let Some(report) = &self.report {
                    let ok = report.failures.is_empty();
                    ui.add_space(6.0);
                    if ok {
                        ui.label(
                            egui::RichText::new(format!(
                                "已发送 {} 张纸到「{}」",
                                report.sheets, self.form.printer
                            ))
                            .size(14.0)
                            .color(TEXT),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(format!(
                                "成功 {}/{} 个文件，其余打印失败",
                                report.total.saturating_sub(report.failures.len()),
                                report.total
                            ))
                            .size(14.0)
                            .color(TEXT),
                        );
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .max_height(240.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for failure in &report.failures {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(0xC4, 0x2B, 0x1C),
                                        failure,
                                    );
                                }
                            });
                    }

                    // 成功时留一小会儿让人看清结果，再自动关窗
                    if ok {
                        let elapsed = report.since.elapsed();
                        if elapsed >= AUTO_CLOSE {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        } else {
                            ctx.request_repaint_after(AUTO_CLOSE - elapsed);
                        }
                    }
                    return;
                }

                if let Some(run) = &self.run {
                    let total = self.paths.len();
                    let position = (run.index + 1).min(total);
                    let name = self
                        .paths
                        .get(run.index)
                        .map(|path| crate::file_label(path))
                        .unwrap_or_default();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(format!("正在打印 {position}/{total}：{name}"))
                                .size(13.0)
                                .color(TEXT),
                        );
                    });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "已发送 {} 张 → {}",
                            run.sheets, self.form.printer
                        ))
                        .size(12.0)
                        .color(TEXT_WEAK),
                    );
                    ui.add_space(10.0);
                    ui.add(
                        egui::ProgressBar::new(position as f32 / total.max(1) as f32)
                            .desired_width(f32::INFINITY)
                            .show_percentage(),
                    );
                    ctx.request_repaint();
                    return;
                }

                // 配置阶段：左预览、右侧列表 + 表单
                self.ensure_preview(&ctx);
                // PageUp / PageDown 在预览的文件之间切换
                let (prev_key, next_key) = ctx.input(|input| {
                    (
                        input.key_pressed(egui::Key::PageUp),
                        input.key_pressed(egui::Key::PageDown),
                    )
                });
                if prev_key || next_key {
                    let direction = if next_key {
                        printform::PreviewStep::NextFile
                    } else {
                        printform::PreviewStep::PrevFile
                    };
                    self.step_preview(direction);
                    self.ensure_preview(&ctx);
                }
                // 表单自然高度用上一帧的实测值：色彩行出现、范围展开时会跟着变
                if self.form.natural_height() > 0.0 {
                    self.rows_h = self.form.natural_height();
                }
                let count = self.paths.len();
                let content = content_height(self.rows_h, count);
                // 内容变了就把窗口调到刚好够（用户手动拖过尺寸后不再插手）
                self.auto_fit(&ctx, content);

                // 窗口多大就用多大：预览吃掉剩余宽度和全部高度，表单列固定宽。
                // 内容永远铺满窗口、不顶出外层滚动条——太矮时把文件列表少露几行，
                // 列表内部自己滚动，其余都在可用高度里排布。
                let avail = ui.available_size();
                let height = avail.y.max(1.0);

                let scope = self.scope();
                let nav = printform::PreviewNav {
                    file_index: self.preview_file,
                    file_count: self.paths.len(),
                };
                let mut step = None;
                let mut list_changed = false;
                let mut focus_file: Option<usize> = None;
                let mut moved_file: Option<(usize, usize)> = None;
                let preview = &mut self.preview;
                let paths = &mut self.paths;
                let form = &mut self.form;
                let row_w = ui.available_width();
                let form_w = printform::FORM_W.min((row_w - COLUMN_GAP - 140.0).max(180.0));
                let preview_w = (row_w - COLUMN_GAP - form_w).max(120.0);
                // 右栏先留出列表外框（上下内边距 12）与列表和表单之间那 10px，
                // 表单按上一帧实测的自然高度，剩下的高度能放几行就露几行
                let list_rows = if paths.len() > 1 {
                    let spare = height - self.rows_h - 12.0 - 10.0;
                    (spare / LIST_ROW_H).floor().clamp(1.0, LIST_VISIBLE_ROWS as f32) as usize
                } else {
                    LIST_VISIBLE_ROWS
                };
                ui.set_min_height(height);
                ui.horizontal_top(|ui| {
                    // 两栏之间只用下面那个 add_space 控制间距，别叠加默认 item 间距
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if let Some(direction) = preview.show(ui, vec2(preview_w, height), form, nav) {
                        step = Some(direction);
                    }
                    ui.add_space(COLUMN_GAP);
                    ui.allocate_ui_with_layout(
                        vec2(form_w, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(form_w);
                            let list = show_file_list(ui, paths, list_rows);
                            if list.changed {
                                list_changed = true;
                            }
                            if list.focus.is_some() {
                                focus_file = list.focus;
                            }
                            if list.moved.is_some() {
                                moved_file = list.moved;
                            }
                            form.ui(ui, &scope);
                        },
                    );
                });

                // 预览里点了箭头：换文件，下一帧重新渲染
                if let Some(direction) = step {
                    self.step_preview(direction);
                    ctx.request_repaint();
                }
                // 列表里点了文件名：左边预览切到那个文件
                if let Some(index) = focus_file {
                    if index < self.paths.len() && index != self.preview_file {
                        self.preview_file = index;
                        self.preview_doc = None;
                        self.preview.reset();
                        self.ensure_preview(&ctx);
                        ctx.request_repaint();
                    }
                }
                // 拖过顺序：预览跟着原来那个文件走到新位置，不跟着索引乱跳
                if let Some((from, to)) = moved_file {
                    if self.preview_file == from {
                        self.preview_file = to;
                    } else if from < self.preview_file && self.preview_file <= to {
                        self.preview_file -= 1;
                    } else if to <= self.preview_file && self.preview_file < from {
                        self.preview_file += 1;
                    }
                }
                // 列表里删了文件或拖过顺序：记为「用户自己排过」，并把预览挪到有效文件上
                if list_changed {
                    self.list_manual = true;
                    self.preview_file = self.preview_file.min(self.paths.len().saturating_sub(1));
                    self.preview_doc = None;
                    self.preview.reset();
                    self.form.refresh_range(self.paths.len() > 1, self.current_page);
                    self.ensure_preview(&ctx);
                    ctx.request_repaint();
                }
            });

        match action {
            FormAction::Print => self.start(&ctx),
            FormAction::Cancel => {
                // 取消时把还没打的文件从队列里丢掉，免得下次突然冒出来
                let _ = drain_queue();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            FormAction::None => {}
        }
    }
}

// ---------- 打印队列 ----------

/// 队列目录：`%LOCALAPPDATA%\rust-pdf-reader\print-queue`
fn queue_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rust-pdf-reader").join("print-queue")
}

/// 把本次进程拿到的文件写成一个队列文件
fn enqueue(files: &[PathBuf]) -> Result<()> {
    let dir = queue_dir();
    std::fs::create_dir_all(&dir)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = format!("{}-{stamp}.txt", std::process::id());
    let body = files
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(dir.join(name), body)?;
    Ok(())
}

/// 开窗前收一轮队列：一直收到「连续 `quiet` 没有新文件」为止（总超时 `max_wait`）
fn collect_all(quiet: Duration, max_wait: Duration) -> Vec<PathBuf> {
    let start = Instant::now();
    let mut last_change = Instant::now();
    let mut paths = Vec::new();

    loop {
        let batch = drain_queue();
        if batch.is_empty() {
            if last_change.elapsed() >= quiet {
                break;
            }
        } else {
            paths.extend(batch);
            last_change = Instant::now();
        }
        if start.elapsed() >= max_wait {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    paths
}

/// 收走队列里所有文件（读一个删一个）
fn drain_queue() -> Vec<PathBuf> {
    let dir = queue_dir();
    let mut paths = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return paths;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.extension().map(|ext| ext == "txt").unwrap_or(false) {
            continue;
        }
        // 上次崩溃留下的老队列文件不参与本次打印，免得突然打出不相干的东西
        let stale = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.elapsed().ok())
            .map(|age| age > QUEUE_STALE)
            .unwrap_or(false);

        if !stale {
            if let Ok(text) = std::fs::read_to_string(&path) {
                for line in text.lines() {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let candidate = PathBuf::from(line);
                    if candidate.is_file() {
                        paths.push(candidate);
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&path);
    }
    paths
}

/// 「汇总者」身份：靠命名互斥量保证同一时刻只有一个打印窗口。
///
/// 互斥量随进程结束自动释放，不会像锁文件那样在崩溃后留下死锁。
struct Collector {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl Collector {
    #[cfg(windows)]
    fn acquire() -> Option<Self> {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        let name: Vec<u16> = "Local\\XiudoBatchPrint\0".encode_utf16().collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            // 拿不到互斥量时直接用本进程的文件，别把打印功能搞没了
            return Some(Self { handle });
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
            return None;
        }
        Some(Self { handle })
    }

    #[cfg(not(windows))]
    fn acquire() -> Option<Self> {
        Some(Self {})
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}
