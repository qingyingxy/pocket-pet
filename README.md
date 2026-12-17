# 口袋宠物 · Pocket Pet

一个帮你记住“等会儿要做”的 Windows 桌面小猫。

编程、开会或处理多个任务时，先把要回复的问题、截图和临时事项收下，忙完再回来处理。目标是快速记录、少打断，不把临时备忘变成复杂的任务管理流程。

**当前状态：Alpha 原型。** 主要开发版本使用 Rust + Slint，不使用 WebView。维护者反馈最新版本标题栏显示正常，仍需覆盖不同显示环境；本阶段先发布源码，不提供稳定版安装包。详见 [已知问题](docs/KNOWN_ISSUES.md)。

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

## 界面演示

![简约待办清单](docs/media/overview.png)

[查看完整示例图示](docs/DEMO.md)，或下载源码后打开 docs/demo.html 浏览演示。图片仅使用内置示例数据。

## 能做什么

- **随手记录**　点小猫或按 `Ctrl+Alt+N`，写完按 Enter 即可收下。文字、截图和文件都能放进口袋。
- **浏览待办**　直接勾掉已处理的事项。点击左上角的列表名，切换待办、提醒和已完成。
- **找回记录**　按 `Ctrl+F` 跨列表搜索正文和附件名。支持多个关键词。
- **就地处理**　点正文展开详情。把鼠标移到记录上，右侧的“···”可以编辑、复制、设置提醒或删除。
- **轻量速览**：悬停小猫，侧边浮出待办卡片；滚轮翻阅，点击正文进入完整面板。
- **安静的数量提示**：右上角仅显示数字，零待办隐藏，超过 99 显示 `99+`。
- **紧凑的桌面占用**：小猫默认 96×96 逻辑像素，透明边缘和隐藏提示条释放鼠标点击。
- **快捷收下**：Ctrl+V 粘贴（含 PixPin 位图兼容处理）；拖到小猫上收下；Ctrl+Alt+V 直接收下剪贴板。
- **完成与撤销**：完成时播放像素消散，提供 6 秒撤销；显示记录加入时间。
- **轻提醒**　可以先设提醒再收下，或给已有记录指定日期和时间。到点只提示，不自动打开面板。

资源占用是设计目标，已提供使用模拟数据的 [性能测量脚本与样本](docs/PERFORMANCE.md)，不承诺固定内存占用。

## 从源码运行

需要 Windows、Rust **1.92 或更新版本**和对应的 Windows 链接器。使用 MSVC 工具链时请安装 Visual Studio Build Tools 的“使用 C++ 的桌面开发”和 Windows SDK。Windows GNU 工具链搭配 MinGW-w64 也可构建。

从仓库根目录执行，首次构建需要下载依赖：

```powershell
cargo build --release --locked --manifest-path slint-preview/Cargo.toml
.\slint-preview\target\release\pocket-pet-slint.exe
```

启动后显示小猫和系统托盘图标，不占任务栏；也可双击已构建的 exe。再次启动会唤回已有实例，不重复注册快捷键。托盘图标可能收在时钟旁的 ^ 中。

| 操作 | 结果 |
| --- | --- |
| 悬停小猫 | 延迟显示侧边速览，移出后收起 |
| 点击小猫或数字 | 打开/收起完整记录面板 |
| 拖动小猫 | 松手后记住位置，重启时尽量恢复到原来的工作区 |
| Ctrl+Alt+N | 从任何窗口打开口袋并聚焦草稿 |
| Ctrl+F | 搜索正文和附件名，默认选中首条结果 |
| 搜索时按 ↑ / ↓ 和 Enter | 选择结果，Enter 展开，再按一次进入编辑 |
| Ctrl+1 / 2 / 3 | 切换待办、提醒、已完成 |
| Ctrl+N | 回到待办并聚焦新增输入框 |
| Ctrl+Enter | 编辑已有记录时保存并结束编辑 |
| Enter / Shift+Enter | 收下 / 换行 |
| Ctrl+V | 在输入区粘贴文字或截图 |
| Ctrl+Alt+V | 全局收下剪贴板，不改变输入草稿 |
| 拖入文字、图片或本地文件 | 保存一条记录和附件副本 |
| Esc | 逐层退出弹窗、编辑、详情、搜索，最后收起面板 |
| 关闭或切换其他窗口 | 保存草稿与编辑内容后收起 |
| 点击左上角的列表名 | 查看各列表数量，切换列表 |
| 右上角“···” → 键盘快捷键 | 查看快捷键 |

托盘左键找回小猫，右键可显示/隐藏、记一条、切换置顶、设置开机启动或退出。置顶默认开启并记忆选择，统一作用于三个窗口；开机启动默认关闭。隐藏期间暂停桌面提示，恢复后可查看到期事项。退出也可使用完整面板右上角菜单。更多操作见 [Slint 版说明](slint-preview/README.md)。

## 数据在哪里

正式数据保存在 `%LOCALAPPDATA%\PocketPetSlintPreview`，包括 `state.json`、备份、`preferences.json`、`images/` 和 `files/`。`preferences.json` 会记住置顶、小猫位置、已完成视图偏好、速览方向、浏览顺序和当前记录。备份时复制整个目录。撤销或移除记录引用不会立即删除附件文件。

保存先写临时文件并同步，再替换正式文件；上一次有效状态保留为备份。启动时若主数据缺失或损坏，会尝试恢复有效备份并提示可能缺少最后一次修改；损坏原文件另存为 `state.corrupt.*.json`。主数据和备份都不可用时停止启动，保留文件供恢复。显示偏好损坏时可恢复备份或默认设置，记录不受影响。

`--snapshot` 使用独立的 `slint-preview/preview-output/` 示例数据目录。构建产物、测试输出、诊断日志和本地数据不应上传 GitHub；分享截图和日志前请自行检查其中的私人信息。

## 开发与验证

若正在使用默认发布目录中的程序，可运行 `./scripts/verify.ps1 -Offline -SideBySide -PanelScales`，将验收程序单独构建到 `slint-preview/target/compact/release/`。普通启动仍遵守单实例规则，切换版本时请先从托盘退出原程序。

```powershell
cargo test --locked --manifest-path slint-preview/Cargo.toml
cargo build --release --locked --manifest-path slint-preview/Cargo.toml
.\slint-preview\target\release\pocket-pet-slint.exe --snapshot
```

预览模式会短暂打开窗口，生成截图和 `*-check.txt`，然后退出。请检查结果文件中的 PASS/FAIL；进程退出成功不代表所有检查通过。快照和窗口可见标志也不能替代真实桌面上的显示、焦点与多屏验证。

在仓库根目录运行 `./scripts/verify.ps1 -Offline -PanelScales`，可一次完成格式检查、测试、发布构建、五组预览检查和额外四档缩放的面板检查。首次下载依赖时去掉 `-Offline`。各组使用独立目录，报告缺失或检查失败都会中止验收。

运行 `./scripts/benchmark.ps1 -Offline` 可测量 0、100、1000 条模拟记录的性能，`-Images` 加入模拟图片。详见 [验收清单](docs/VALIDATION.md) 和 [性能测量](docs/PERFORMANCE.md)。

## 仓库导航

| 路径 | 用途 |
| --- | --- |
| [slint-preview/](slint-preview/README.md) | 当前开发版本，独立 Cargo 项目 |
| [src/](src/) | 早期 Rust/Win32 原型，保留作对照 |
| [docs/NATIVE.md](docs/NATIVE.md) | 原生原型运行说明 |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | 窗口、模块和数据流程 |
| [docs/ROADMAP.md](docs/ROADMAP.md) | 已实现功能与后续优先级 |
| [docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md) | 已知问题与验证边界 |
| [CONTRIBUTING.md](CONTRIBUTING.md) | 开发和问题反馈约定 |
| [docs/LICENSING.md](docs/LICENSING.md) | MIT 许可、Slint 署名与素材来源 |

根目录直接运行 `cargo` 会构建原生原型，而不是 Slint 版。两版数据目录独立，不自动迁移。

## 许可状态

本项目自有代码、文档和 SVG 素材采用 [MIT License](LICENSE)。Slint 依照其免版税桌面应用许可使用，第三方依赖保留各自许可；详见 [许可与素材说明](docs/LICENSING.md)。

## 安装与快捷方式

构建发布版后，在仓库根目录运行 powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1 。脚本安装到 %LOCALAPPDATA%\Programs\PocketPet，创建小猫图标的桌面和开始菜单快捷方式并启动。更新时重新构建并运行即可；旧实例正常保存退出后才替换。已开启的开机启动路径同步更新，不自动开启。

## 删除与恢复

鼠标移到记录上，点击右侧的“···”可删除记录。点开详情也能找到同一菜单。已完成的记录可恢复到待办。连续删除合并为一批，从最后一次删除起提供 10 秒“撤销删除”。退出或重启不保留撤销机会。本版不设回收站。

删除立即保存。撤销期结束后，仅清理本批涉及且当前数据、草稿和备份均不再引用的应用内附件副本，不删除拖入文件原件。备份引用的附件保留，暂不安排后续自动清理；删除不等于彻底擦除磁盘数据。
