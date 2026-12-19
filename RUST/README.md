# Keyloom 键流

Windows 原生按键显示工具，使用 Rust、egui、OpenGL 与 Win32。主窗口、桌面覆盖和 OBS 输出均由 GPU 原生绘制，无 Python、Qt、HTML 或浏览器运行时依赖。旧版 Python/HTML 源码保留在仓库根目录。

## 直接运行

发行包解压后双击 **`Keyloom.exe`**；从源码构建时运行 `dist/Keyloom.exe` 或 `run.bat`。支持 Windows 10 / 11 x64，需要支持 OpenGL 3.3 的显卡驱动。普通使用无需安装 Rust。更新后请从托盘退出旧进程，再启动新版。

可在「偏好设置 → 导入布局」导入旧版 `config.json`，迁移轨道、颜色、位置、拖影方向、自动隐藏、补位、会话计数与按键动效。沿用原有相邻目录结构时，首次启动也会尝试查找 `Keyboard-Overlay-main/config.json`。发行包不包含用户配置、累计统计或备份。配置保存在 EXE 旁边的 `data/`，开发模式保存在 `RUST/data/`；`KEYLOOM_DATA_DIR` 可指定另一个数据目录。

## 六个页面

| 页面 | 交互 |
| --- | --- |
| 布局工作台 | 选择图层、拖动定位、中心和镜像吸附（按住 Ctrl 临时取消）、坐标微调、复制 / 删除、50 步撤销重做、参考布局与实时预览切换 |
| 轨道与按键 | 同键多轨、键盘 / 鼠标录入、自定义标签、逐键颜色、排序、逐键出现 / 消失动画 |
| 外观与动效 | 四组配色、缩放、键帽与圆角、拖影、次数 / KPS、隐藏延迟、连续补位动画及对齐方向 |
| 直播输出 | 独立原生 OBS 窗口、画布与帧率、WebSocket 验证、选择场景、一键配置捕获源与滤镜 |
| 按键统计 | 累计次数、实时 KPS、逐键峰值与平均、JSON 导出、确认后清空 |
| 偏好设置 | 托盘常驻、启动隐藏、显示器 / DPI / 刷新率、帧率滑块和无限制开关、暂停监听、导入导出、数据路径和当前 GPU |

修改实时应用，停止编辑后自动保存；写入临时文件并刷新磁盘，再替换正式文件，保留上一份有效 `.bak`。`Ctrl+Z` 撤销、`Ctrl+Shift+Z` 重做；输入框内保留文字编辑快捷键。

## 原生桌面与托盘

桌面覆盖为透明、置顶、无边框、鼠标穿透的独立 GPU 窗口。使用带 Alpha 的 OpenGL 缓冲与 Windows DWM 合成。画布等比居中；不同显示器比例使用留白，不拉伸。支持选择显示器、负坐标副屏与每显示器 DPI。

1.0.4 增强原生置顶维护：其他置顶窗口出现、前台切换、最小化恢复和无边框全屏切换后自动恢复层级；阻止覆盖窗口被降为普通窗口。事件触发之外，每 250 毫秒独立检查一次，不依赖绘制帧率或主窗口是否显示，保持鼠标穿透且不抢焦点。关闭桌面覆盖时同步停止维护。Windows 的安全桌面、锁屏、系统受保护层级及独占全屏有系统限制，普通窗口不能保证覆盖；游戏建议使用无边框全屏。

默认持续 **60 FPS**，主窗口隐藏或没有按键输入时也按设定帧率绘制。「偏好设置 → 渲染帧率」可用滑块设置 **1 FPS 至所选显示器当前刷新率**，例如 240 Hz 显示器上限为 240 FPS。切换显示器或改变系统刷新率后自动更新上限，读取失败时回退为 60 Hz。

开启「无限制」会停用帧率滑块，以 GPU 可完成的速度绘制，取消程序限帧及垂直同步等待；关闭后恢复滑块设定。设置即时生效并自动保存，桌面和 OBS 共用。页面同时显示覆盖层实际 GPU 绘制帧率；它与显示器可见刷新率不同，无限制可能提高 GPU 功耗。

左键托盘图标打开主窗口，右键菜单分别开关桌面覆盖、OBS 输出或退出。关闭主窗口默认隐藏到托盘。通知区域不可用时会显示错误，保留可见主窗口与正常退出通道。

| 快捷键 | 功能 |
| --- | --- |
| `Ctrl+Alt+K` | 开关桌面覆盖 |
| `Ctrl+Alt+O` | 开关 OBS 输出 |
| `Ctrl+Alt+M` | 打开主窗口 |

若系统拒绝注册热键，设置页显示错误代码；仍可使用窗口和托盘。独占全屏游戏请切换无边框窗口；若需显示以管理员身份运行的程序输入，应以相同权限启动 Keyloom。

## OBS 接入

1. 在 OBS 28+ 的「工具 → WebSocket 服务器设置」启用服务器，默认端口 `4455`。
2. 在 Keyloom「直播输出」填写地址、端口和密码，验证连接并选择场景。密码只在内存中保留。
3. 点击「一键添加 / 更新 Keyloom 源」。程序会开启独立原生输出，创建 Windows Graphics Capture 窗口源、绿色色度键，并按画布尺寸放置。

手动方式：开启 OBS 输出，在 OBS 添加「窗口捕获」，选择 **`Keyloom OBS Output`**，捕获方式选择 Windows 10（1903 及以上）、仅客户区、关闭光标，再添加绿色色度键：相似度 `80`、平滑度 `20`、溢色减少 `30`。

此版本采用 **原生 GPU 窗口捕获 + 色度键**，无 OBS 浏览器源。OBS 输出窗口必须保持未最小化，可被设置窗口遮挡。绿色背景去底会使半透明边缘与桌面直接 Alpha 合成稍有差异；纯绿色按键配色不适合此接入方式。当前没有 Spout / NDI / OBS 插件共享纹理接口。直播编码、录制和 RTMP 发送由 OBS 执行；托盘的 OBS 开关控制的是按键画面输出。

## 构建

需要稳定版 Rust（支持 edition 2024）、Visual Studio C++ x64 构建工具与 Windows SDK。在本目录运行：

```powershell
# 测试并构建优化的发布版
.\build.ps1

# 已下载全部依赖时，可完全离线构建
.\build.ps1 -Offline
```

在另一台机器上无 Rust 时，脚本会用 `tools/setup_rust.py` 安装项目本地的稳定版工具链（需要 Python 3 与 Visual Studio C++ x64 构建工具）。下载先直连，失败再用 `http://127.0.0.1:7890`。

若本机 Cargo/SChannel TLS 异常，可选用 `tools/cargo_bridge.py` 转发到官方 crates.io，仍验证 HTTPS 证书与 Cargo 包校验和。桥接器仅监听 `127.0.0.1:17890`，构建脚本按需启动并在结束时关闭自己启动的进程。正常网络机器可移除 `.tools/cargo/config.toml` 中的 source 替换配置。

```powershell
$env:RUSTUP_HOME = "$PWD/.tools/rustup"
$env:CARGO_HOME = "$PWD/.tools/cargo"
.\.tools/cargo/bin/cargo.exe test --locked --offline
.\.tools/cargo/bin/cargo.exe clippy --locked --offline --all-targets -- -D warnings
.\.tools/cargo/bin/cargo.exe fmt --check
```

## 实现与验证

- `model.rs`：每个物理按键一份共享状态，轨道绑定独立引用；同键多轨同时绘制、长按去重、跨轨只计数一次。
- `render.rs` / `trails.rs`：唯一画布坐标系与连续渐变拖尾，编辑预览、桌面与 OBS 共用；长按保持一条完整拖尾，松开后整体移出，独立短按保留间隔。
- `layout.rs`：按鼠标从按下位置累计的位移拖动；Ctrl 临时绕过吸附，松开恢复。
- `native.rs`：实际 HWND 的 DWM Alpha 合成、主题 / 合成状态恢复、WinEvent 置顶维护与独立等待线程兜底；资源随窗口销毁释放，不抢焦点。
- `pacing.rs` / `input.rs`：共同的高精度帧时钟、按显示器刷新率限帧、绘制前抑制重复重绘、实际 GPU 帧率统计；无限制输出请求下一帧，后台线程不忙轮询。
- `input.rs`：Win32 低级键盘 / 鼠标钩子和消息线程，回调只转发已配置的按键；有界事件队列，按需唤醒 UI，无全键盘轮询。
- `tray.rs`：Win32 通知图标、原生弹出菜单、Explorer 重启后恢复图标。
- `obs.rs`：后台处理 OBS WebSocket v5，超时与错误反馈，不阻塞设置窗口。
- `storage.rs`：旧配置迁移、自动保存、备份恢复。

已提供核心回归测试和 `tools/smoke_windows.py` 原生窗口检查。`--smoke-test --page=layout|tracks|style|stream|stats|settings` 会打开包含长按和短按的演示模式、保存 GPU 截图至 `artifacts/` 后自动退出，演示输入不计入统计。

在交互桌面运行 `python tools/check_composition.py dist/Keyloom.exe`，会使用隔离的临时配置和蓝色测试底板，验证最终桌面透明、实际鼠标穿透、覆盖层关闭再开启、合成状态通知及隐藏主窗口后的长按输入。测试会移动鼠标、按下并释放 W，完成后恢复鼠标位置，只截图测试底板区域。测试生成的本地报告和裁图位于 `artifacts/composition-report.json`、`artifacts/composition-held.png`。

`python tools/check_topmost.py dist/Keyloom.exe` 用独立进程的置顶测试窗口反复抢占层级，检查真实桌面像素、窗口顺序、焦点、鼠标穿透、无边框全屏、显式降级及覆盖层重建。覆盖默认 60 FPS、1 FPS 与无限制，主窗口均隐藏，OBS 同时开启。使用临时配置，只截取测试底板，结束后恢复鼠标。报告位于 `artifacts/topmost-report.json`。

`python tools/check_framerate.py dist/Keyloom.exe` 使用隔离配置分别测量默认帧率、隐藏主窗口、同时开启 OBS、显示器帧率上限和无限制。统计实际 GPU 绘制回调，报告位于 `artifacts/framerate-report.json`。此项不注入输入、不修改用户配置。

图标源文件在 `assets/keyloom.svg`，同时提供 256px PNG 和 16–256px 多尺寸 ICO；`tools/draw_icon.py` 仅用 Python 标准库即可重绘。程序已嵌入图标与 PerMonitorV2 manifest。

实际性能取决于显卡、驱动、输出分辨率、轨道数与帧率。无需逐键启动动画循环；输出开启时持续按设定刷新，全部停止后后台降低频率，并销毁对应 GPU 窗口。本次尚未完成与旧版同负载的性能基准对比。

MIT License。原项目版权声明见 `LICENSE`，依赖说明见 `THIRD-PARTY-NOTICES.md`。
