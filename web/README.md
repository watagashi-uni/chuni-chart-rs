# C2S 网页预览

[打开预览器](https://chuni-chart-rs.pages.dev/)即可查看自制示例。可粘贴公开的 HTTPS 地址、GitHub 文件页链接，也可以拖入本地 C2S。浏览器直接读取谱面，在 Web Worker 里运行 Rust 渲染器。本地文件不会上传，远程文件需要允许跨域读取。单份文件上限 20 MiB。

- 每列从下往上看，再往右接续。拖动画面、滚轮或左右方向键可以翻谱。输入小节号后按 Enter，目标列会短暂亮边。
- 用「判定范围」查看判定区间。「早 ATTACK」只画仍存在提前 ATTACK 的区间。按 `+`、`-` 缩放，按 `0` 适应高度，按 `F` 切换全屏。
- 「复制链接」保留当前小节、模式和拍分设置。本地文件不能分享。「保存整谱」下载整张 PNG，使用与命令行相同的标准分列和像素上限。

## 链接

[直接打开仓库中的自制示例](https://chuni-chart-rs.pages.dev/?url=https://raw.githubusercontent.com/watagashi-uni/chuni-chart-rs/main/tests/fixtures/demo.c2s&m=2&mode=judge)

| 参数 | 含义 |
| --- | --- |
| `url` | HTTPS 直链或 GitHub 文件页，地址自身含参数时请用 `URLSearchParams` 编码 |
| `title` | 展示的歌名，未填写时显示文件名 |
| `m` | 从 0 起算的小节号 |
| `mode` | `normal`、`judge` 或 `early` |
| `divisions` | 填 `0` 隐藏拍分 |

同时支持查询字符串和 URL 片段。手动输入的地址和复制出的预览链接放在片段中。请只分享公开地址。

```js
const preview = new URL("https://chuni-chart-rs.pages.dev/");
preview.hash = new URLSearchParams({ url: chartUrl, m: 66, mode: "early" });
```

## 从源码构建

在仓库根目录使用稳定版 Rust 和与 `web/Cargo.toml` 一致的 wasm-bindgen CLI。

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --locked --version 0.2.127
./web/build.sh
python3 -m http.server 8182 --bind 127.0.0.1 --directory web/dist
```

打开 [本机预览](http://127.0.0.1:8182/)。只将 `web/dist/` 部署到静态站点，保留许可证、字体许可和源码入口。Cloudflare Pages 使用项目 `chuni-chart-rs` 和生产分支 `web-preview`。从该分支构建后可在已授权的环境中用 Wrangler 直接发布。

```sh
wrangler pages deploy web/dist --project-name chuni-chart-rs --branch web-preview --commit-hash "$(git rev-parse HEAD)"
```

## 测试

```sh
cargo test --release --locked
cargo test --manifest-path web/Cargo.toml --release --locked
cargo clippy --manifest-path web/Cargo.toml --target wasm32-unknown-unknown --locked -- -D warnings
node --test web/source.test.mjs
```

页面与 Rust 渲染器均使用 AGPL-3.0-only。浏览器中只按需绘制可见列及相邻列，使用与命令行相同的 C2S 解析、变速、SLIDE、判定和字体代码。页面随附 [NOTICE](../NOTICE) 和 [字体许可](../assets/FONT-LICENSE)。
