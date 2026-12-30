// 把 ProIcons（MIT，https://github.com/ProCode-Software/proicons）的图标数据
// 转成本项目要用的白色单色 SVG。
//
// 用法（需要一个解开的 proicons npm 包）：
//   node tools/gen-proicons.mjs <proicons 包 dist/esm/icons 目录>
//
// 每个条目的 children 结构是 [ ["path"|"circle"|"rect"|"line", {属性}, []], ... ]，
// 这里按顺序摊平成 SVG 元素；currentColor 一律换成 #FFFFFF，因为程序运行时
// 用 painter.image(..., color) 给纹理染色（乘法），白色才能被染成任意颜色。

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";

const srcDir = process.argv[2];
if (!srcDir) {
    console.error("用法: node tools/gen-proicons.mjs <proicons dist/esm/icons 目录>");
    process.exit(1);
}

/// 输出文件名（沿用项目里已有的名字） -> ProIcons 组件名
const MAP = {
    add: "AddIcon",
    close: "CancelIcon",
    contrast: "MoonIcon",
    file_download: "ArrowDownloadIcon",
    fit_screen: "ScreenSizeIcon",
    folder_open: "FolderOpenIcon",
    folder: "FolderIcon",
    keyboard_arrow_left: "ChevronLeftIcon",
    keyboard_arrow_right: "ChevronRightIcon",
    open_in_full: "FullScreenMaximizeIcon",
    picture_as_pdf: "PDFIcon",
    print: "PrinterIcon",
    remove: "SubtractIcon",
    search: "SearchIcon",
    view_list: "BulletListIcon",
};

/// 把属性表拆成 key/value（值是字符串或数字）
function parseAttrs(text) {
    const attrs = {};
    const re = /"([\w-]+)"\s*:\s*"([^"]*)"|(\w+)\s*:\s*"([^"]*)"|(\w+)\s*:\s*(-?[\d.]+)/g;
    let m;
    while ((m = re.exec(text)) !== null) {
        if (m[1] !== undefined) attrs[m[1]] = m[2];
        else if (m[3] !== undefined) attrs[m[3]] = m[4];
        else if (m[5] !== undefined) attrs[m[5]] = m[6];
    }
    return attrs;
}

/// 从 createIcon 的第二个参数里取出所有图形元素
function elements(source) {
    const out = [];
    const re = /\[\s*"(\w+)"\s*,\s*\{([^}]*)\}\s*,\s*\[\s*\]\s*\]/g;
    let m;
    while ((m = re.exec(source)) !== null) {
        const tag = m[1];
        const attrs = parseAttrs(m[2]);
        const painted = { ...attrs };
        if (painted.stroke === "currentColor") painted.stroke = "#FFFFFF";
        if (painted.fill === "currentColor") painted.fill = "#FFFFFF";
        if (painted.stroke === undefined && painted.fill === undefined) {
            // 描边图标默认就是描边，补上
            painted.stroke = "#FFFFFF";
            painted["stroke-width"] ??= "1.5";
        }
        const parts = Object.entries(painted).map(([k, v]) => `${k}="${v}"`);
        out.push(`  <${tag} ${parts.join(" ")} />`);
    }
    return out;
}

mkdirSync("assets/icons-svg", { recursive: true });

const missing = [];
for (const [name, component] of Object.entries(MAP)) {
    const file = join(srcDir, `${component}.js`);
    let source;
    try {
        source = readFileSync(file, "utf8");
    } catch {
        missing.push(`${component}（${file}）`);
        continue;
    }
    const body = elements(source);
    if (body.length === 0) {
        missing.push(`${component}（没解析出图形元素）`);
        continue;
    }
    const svg = [
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"',
        '     stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5"',
        `     width="96" height="96">`,
        `  <title>${component} (ProIcons, MIT)</title>`,
        ...body,
        "</svg>",
        "",
    ].join("\n");
    writeFileSync(join("assets/icons-svg", `${name}.svg`), svg, "utf8");
    console.log(`${name}.svg <- ${component} (${body.length} 个元素)`);
}

if (missing.length > 0) {
    console.error("缺少/无法解析：" + missing.join("；"));
    process.exit(1);
}
