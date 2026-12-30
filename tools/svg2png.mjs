// 把 assets/icons-svg/*.svg 光栅化成 assets/icons/*.png（程序运行时内嵌的就是这些 PNG）。
//
// 运行时用法（需要先 npm i @resvg/resvg-js）：
//   node tools/svg2png.mjs <项目根目录>
//
// 为什么要 PNG 而不是直接读 SVG：`src/icons.rs` 用 `include_bytes!` 内嵌 PNG、解成
// egui 纹理后用 `painter.image(..., color)` 染色，一条链路不需要引入 SVG 渲染依赖。

import { Resvg } from "@resvg/resvg-js";
import { readFileSync, writeFileSync, readdirSync, mkdirSync } from "node:fs";
import { join } from "node:path";

const root = process.argv[2] ?? ".";
const svgDir = join(root, "assets", "icons-svg");
const outDir = join(root, "assets", "icons");
/// 输出边长：egui 里再把纹理缩到 64px，留一倍余量给高分屏
const SIZE = 128;

mkdirSync(outDir, { recursive: true });

for (const file of readdirSync(svgDir).filter((f) => f.endsWith(".svg"))) {
    const svg = readFileSync(join(svgDir, file), "utf8");
    const png = new Resvg(svg, {
        fitTo: { mode: "width", value: SIZE },
        background: "rgba(0,0,0,0)",
    })
        .render()
        .asPng();
    const out = join(outDir, file.replace(/\.svg$/, ".png"));
    writeFileSync(out, png);
    console.log(`${file} -> ${out} (${png.length} bytes)`);
}
