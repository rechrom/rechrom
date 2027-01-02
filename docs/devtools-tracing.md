# Rechrom DevTools 与 Chromium Performance 对齐方案

**范围**　Rechrom 自己渲染一个精简的 DevTools 页面，优先支持 Elements、Console、Network 和 Performance。本文记录已落地的 Rust 接口、四个面板能读到的数据，以及 Chromium 采集点的对齐目标。

**基线**　[Rechrom 32d971e](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/AGENTS.md) · [Chromium 154.0.8026.0](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/VERSION) · [DEPS 指定的 devtools-frontend 843cc02](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/DEPS) · [Tracing.pdl](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/public/devtools_protocol/domains/Tracing.pdl#L106-L172)

## 1. 先做什么

1. F12 打开停靠工具页，内置客户端与外部自动化都通过 Rust CDP 通道访问同一个目标。
2. 用第 5 节的映射逐项核对采集边界、事件字段和关联标识，使同一份真实录制可以导入上游 Performance 面板。
3. 保留 `Performance.snapshot`、`Performance.smoothness` 和 `Performance.summary` 给诊断工具使用。常规录制使用标准 Tracing 消息。

### 当前实现

[四个面板的实现清单](devtools-panels.md)逐项列出内核采集位置、CDP 命令与事件、同页实测及界面验收条件。

- 内核保留具体采集点。`devtools/backend` 的 `CDPBackend` 维护协议、会话和各域 agent，`devtools/client` 提供前端文档，`browser_window` 按连接注入引擎操作。第 2.4 节列出依赖方向与裁剪开关。
- Rust 提供 `Application::mount`、`Application::set_page` 和 `Application::get_cdp`。窗口和 headless 宿主可持有 `CdpEndpoint`。浏览器库默认关闭调试，桌面默认编入两个可选模块，只有显式指定 `--devtools-port` 才监听。
- F12 把独立工具页挂到右侧 `<web-contents id="sidebar" page="…">`。工具页的 PageId、被检查标签的 CDP targetId 和诊断截图的 target_id 各有独立用途。
- 旧 HTTP 控制接口、远程网页和 macOS WebKit 工具窗口均已移除。外部连接使用目标发现与 WebSocket。JS 和 Python 自动化工具已切换。
- 当前支持活动标签和一个扁平子会话、JSON ReportEvents、类别过滤、缓冲区用量和数据丢失通知。录制器是进程级单例。第 5 节列出 40 个 Chromium 事件的来源和字段，第 6 节区分实测覆盖与待补项。

| 面板 | 数据来源 | 首版边界 |
|---|---|---|
| Elements | DOM.getDocument、requestChildNodes、querySelector、getBoxModel、CSS.getMatchedStylesForNode、getComputedStyleForNode、setStyleTexts | 主文档的节点、属性、行内样式和普通作者规则。每次增加 300 个元素，支持查找和页面拾取 |
| Console | Runtime.evaluate、awaitPromise、getProperties、consoleAPICalled、exceptionThrown、Log.entryAdded | 求值对象预览和展开、异常与来源、日志回放和清空 |
| Network | Network.enable、请求及分块事件、getRequestPostData、getResponseBody | 最近 250 条请求，含可见头部、协议、分段耗时、编码与解码字节数、受限正文 |
| Performance | PerformanceTimeline.enable、Performance.getMetrics、Tracing.start / end、bufferUsage、dataCollected、tracingComplete | LCP、布局偏移、本地 INP 估计、网络和帧轨道、线程火焰图、缩放、事件详情和四种选区统计。多个线程的耗时可重叠 |

下文带有固定版本行号的 Rechrom 链接指向重构前的基线。

### 重构前的三部分

| 组件 | 代码与实况 |
|---|---|
| 本地服务 | [桌面 CLI](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_desktop/src/cli.rs#L4-L9) 默认端口 9223，0 自动分配。普通窗口和 headless 共用 [devtools_host](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/devtools_host.rs#L12-L27)，端口占用时可回退到随机端口。按日志里的 `devtools-url` 访问。嵌入方的 Options 默认关闭端口。 |
| 页面和协议 | [GET / 与 POST /api](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/devtools/src/lib.rs#L1199-L1273) 提供真实的 [performance.html](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/devtools/src/performance.html) 和请求响应式命令。页面的导出按钮取 `Performance.snapshot`，而 [Performance.export](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/devtools/src/lib.rs#L1939-L1955) 另走 `chrome_trace`。当前 `Tracing.start` 直接反序列化蛇形字段，嵌套的 `traceConfig` 会被忽略。 |
| F12 独立窗口 | [快捷键](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/app.rs#L488-L494) 和菜单已接入。[macOS](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/platform/platform_macos/src/devtools_window.m#L24-L53) 复用 NSWindow 和 WKWebView，载入本地 URL。[其他桌面平台](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/platform/platform_desktop/src/devtools_window.rs) 的 show 返回 Unsupported。headless 只用服务。 |

### 页面决策

当前页面资源在 `devtools/client/src/`，由 Rust 将 HTML、CSS、JS 打包为一份独立文档。面板布局参考 Chromium。上游前端入口由 [BUILD.gn](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/BUILD.gn#L68-L98) 从模板生成，连同编译后的 JS 模块、CSS、图标、语言包和 workers 提供。面板工具栏和详情使用真实 DOM 和 CSS，见 [TimelinePanel](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/timeline/TimelinePanel.ts#L499-L577)。火焰图保留上游 [Canvas 2D](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/ui/legacy/components/perf_ui/FlameChart.ts#L370-L379)。不重画一套原生控件。

**内置 DevTools 由 Rechrom 自己渲染。** macOS 的 WKWebView 已从此路径移除。新方案使用同一个浏览器实例下的独立工具页，停靠时在同一个窗口中合成。先验证 Rechrom 的 ES module、Shadow DOM、Worker、Canvas、字体和宿主绑定能运行锁定的真实入口。发现缺口就在相应引擎补齐，外部浏览器只能用于对照或远程连接。

## 2. 可选模块与依赖

**所有调试客户端共用 `get_cdp()`。** CDP 定义命令、响应和事件，`get_cdp()` 是取得本地通道的 Rust 方法。每个客户端拥有自己的通道，同一浏览器实例共用一个后端。引擎仍就地写入采集点，只有后端的 TracingHandler 负责处理客户端的录制请求。

```text
Rechrom 工具页 ⇄ 私有宿主绑定 ──────┐
进程内自动化、headless、测试工具 ───┼─ get_cdp() ⇄ CDP 后端
远程客户端 ⇄ 宿主 WebSocket 服务 ───┘                ├─ Tracing → browser_tracing
                                                     ├─ Target → WebContents
                                                     └─ Page、Runtime、Log 等
```

**模块边界**

- `Options` 只保留浏览器配置。窗口和 headless 宿主都可在就绪回调中取得端点。绑定目标和消息回调在每次 `get_cdp` 时提供。
- `apps/rechrom_desktop/src/remote.rs` 只在显式开启时提供 `/json`、`/json/list`、`/json/version` 和 WebSocket。每个连接拥有一条独立的本地通道。
- `tools/browser_drivers.mjs` 与 `tools/rechrom_cdp.py` 从发现接口读取 WebSocket URL。Python 脚本需要 `websockets>=14`。旧的按请求调用协议和专用录制参数已经下线。

### 2.1 Rust 宿主与工具页

**公共入口放在 Rust 的 `browser_app::Application`。** 现有 [Application](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/app.rs#L51-L82) 在 UI 序列管理一个窗口。[桌面入口](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_desktop/src/main.rs#L51-L75) 使用 `browser_app::run`，嵌入方也可以自己持有 Application 并驱动事件循环。Web 版本的 [Browser](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_web/src/lib.rs#L17-L27) 是 Wasm 应用私有结构，它也[创建 Rust Application 实例](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_web/src/lib.rs#L151-L170)。

以下是当前的 Rust 宿主用法。宿主在窗口挂接后选择实例，首次打开时才加载前端资源、绑定目标。构造只取出本窗口的控制句柄，不长期借用 Application，后续 UI 事件仍可调用 `handle_event(&mut self, ...)`。

```rust
// app 是宿主持有的 browser_app::Application
let mut tools = DevTools::new(&app)?;
tools.open()?; // 首版固定停靠右侧

// 关闭面板，浏览器继续运行
tools.close();
```

DevTools 模块可单独裁剪。Rust 负责挂载、协议路由、采集和生命周期。本地 HTML、CSS、JS 在 Rechrom 自己的独立 WebContents 中执行。Web 宿主的 SDK 绑定见第 2.5 节。

**对应上游。** [DevToolsWindow::Create](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/devtools/devtools_window.cc#L1407-L1427) 为前端创建独立 WebContents 并载入前端 URL。[GetInTabWebContents](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/devtools/devtools_window.cc#L601-L641) 按被检查的 WebContents 查找停靠内容，[SetInspectedPageBounds](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/devtools/devtools_window.cc#L1750-L1763) 更新布局。[DevToolsUIBindings::AttachTo](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/devtools/devtools_ui_bindings.cc#L3079-L3086) 单独连接调试目标。Rechrom 的 [WebContents](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/web_contents.rs#L1-L57) 本身就可以独立于 [Tabs](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/tabs.rs#L1-L17) 存在。

**内置和远程都走 CDP。** 内置前端通过宿主绑定收发，远程客户端可以走 WebSocket。页面停靠、调整尺寸和焦点由宿主管理。对应关系见 [Connections.ts 的传输选择](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/Connections.ts#L224-L244)。

```text
BrowserWindow → BrowserView 根页面 → Viz → 窗口或同一块 canvas
  ├─ content 插槽  ← 当前标签的 WebContents  ← 被检查页 Surface
  └─ sidebar 插槽  ← 挂载工具页的 PageId     ← DevTools Surface
```

### 2.2 Rust 本地消息接口 get_cdp

**每次 `app.get_cdp(...)` 创建一条独立的本地通道。** 句柄只公开 `send`，通过传入的回调收取消息，释放句柄时由 Rust 的 `Drop` 解绑。整个过程无需 HTTP、WebSocket、监听端口或工具页面。

以下是本轮 Rust 签名，省略方法体和错误类型定义。

```rust
pub enum CdpTarget {
    ActiveTab,
    Browser,
    Id(u64),
}

pub enum CdpEvent {
    Attached(CdpTarget),
    Message(String),
    Closed,
}

impl Application {
    pub fn get_cdp(
        &self,
        target: CdpTarget,
        on_event: impl FnMut(CdpEvent) + Send + 'static,
    ) -> Result<CdpChannel, CdpError>
}

impl CdpChannel {
    pub fn send(&self, message: String) -> Result<(), CdpError>
}
```

**在本地发送命令**

宿主创建通道后即可排队发送命令，将句柄保存在面板状态中。收到 id 为 1 的成功响应后执行待测操作，发送 Tracing.end 后保留句柄直到收到 Tracing.tracingComplete。

```rust
let cdp = app.get_cdp(CdpTarget::ActiveTab, move |event| {
    // 将事件投递给宿主自己的事件循环
    notify(event);
})?;

// 后端绑定成功后才会执行排队的命令
cdp.send(r#"{"id":1,"method":"Tracing.start","params":{"transferMode":"ReportEvents"}}"#.to_owned())?;
```

- **绑定**　窗口挂接后，宿主从当前窗口的目标信息解析一次 ActiveTab。目标无效或线程启动失败时返回错误。回调依次收到 Attached、消息和 Closed。首版切换活动页时结束原有绑定。
- **发送**　`send` 移交一条完整 JSON 文本的所有权。成功仅表示入队，队满或已关闭时返回错误。CDP 命令执行错误通过标准协议响应返回。
- **回传**　每条通道串行投递 `Message`，保留原始 CDP 消息。客户端通过 `id` 关联响应，通过 `method` 处理主动事件，保留可选的 `sessionId`。例如 `Tracing.end` 的响应之后仍有数据和完成事件。回调只负责转交消息，不在渲染或 UI 线程等待网络。宿主如需按请求返回结果，可参考[现有测试客户端](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/tools/browser_drivers.mjs#L280-L316)的响应分发逻辑。
- **释放**　通道句柄不实现 Clone。显式 `drop(cdp)` 或离开作用域时安排解绑，不等待后端。解绑有独立的取消路径，消息队列满时依然有效。目标销毁、窗口退出或慢客户端溢出时由后端结束通道，向仍在监听的宿主投递一次 `Closed`。只回收该通道的订阅、子会话和录制。客户端可以使用相同的命令 ID，内部通道标识与协议的 `sessionId` 分开管理。

**Rust 接入位置**

`browser_app::run_with_cdp` 和 `run_headless_with_cdp` 在窗口就绪时向宿主交付端点。端点只保留窗口命令发送端和当前目标的元数据。每个连接单独保存录制归属、订阅游标和会话，目标的 Inspector 保存有限条日志供附加时回放。

**Agent 与现有引擎的分工**

- `CDPBackend` 解析消息、校验参数、维护会话。内置页和外部客户端共用同一套命令。各域不单独启动线程。目标按域保留有限事件，订阅者共享事件数据、独立读取。Runtime 和 Log 各回放最近 100 条，其余域只接收订阅后的事件，读取过慢可能丢失旧事件。
- `browser_window` 通过页面队列把 `DocumentCommand` 交给后端的 `DocumentAgent`。DOM 节点和脚本对象留在文档线程，完整导航使旧句柄失效。`DOM.getDocument` 自动开启 DOM 通知，默认深度 1，每次最多 4096 个节点、48 层。按需展开的 `DOM.setChildNodes` 只发给请求方。
- CSS 复用样式引擎的匹配规则收集、内联声明和 CSSOM 计算值查询。DOM 和 CSS 查询都不向被检查页面注入脚本。Console 才会把用户表达式交给 `Runtime.evaluate`。
- Network 在页面 URLLoader 和脚本 Fetch、XHR 传输层观察请求。两条入口共用一个采集实现。按 requestId 关联请求、响应、分块和终止事件，复用 timeline 的请求 ID。两者均未启用时跳过请求记录。订阅期内受限保存正文，具体上限见[面板清单](devtools-panels.md#network)。
- `browser_app/cdp` 按需启用浏览器、脚本和样式模块的 `inspector` 特性。关闭后不编入对象检查器、CDP 代理和样式规则引用。Tracing 沿用已有录制器。

**内置工具页**

```rust
let page = app.mount(PageOptions::new(html))?;
app.set_page("sidebar", Some(page.id()))?; // 等价于 page.show_in("sidebar")?
app.set_page("sidebar", None)?;            // 暂时隐藏，保留文档
drop(page);                               // 释放挂载
```

`mount` 分配独立的 PageId，浏览器 HTML 的 `<web-contents>` 通过 `page` 属性引用它。当前辅助插槽名为 sidebar。根页面布局提供停靠区尺寸与输入坐标。未绑定时侧栏不占空间。挂载页的编号不会成为新的 CDP 目标。

可选的 `DevTools` 按打开时的活动标签 ID 取得通道，复用相同的挂载实现。Rust 只给可信工具文档安装私有消息监听器。JS 通过 `RechromHost` 就绪和接收消息，发送时将完整 CDP 文本交给 `cdp.send`。普通页面无法通过构造同名标签取得这个能力。

**宿主提供远程服务**

| 宿主操作 | 接入本地通道 |
|---|---|
| 接受已授权的 WebSocket 客户端 | 宿主将附加请求投递到本窗口的 UI 序列。每个客户端取一条独立通道，保留到断开。 |
| 收到一条客户端文本消息 | 将消息交给 `cdp.send(message)`。 |
| 收到 `CdpEvent::Message(message)` | 将响应或事件原样发回该客户端。Attached 和 Closed 仅用于控制宿主生命周期。 |
| 任一端关闭 | 对端断开时释放通道。后端关闭时宿主关闭对应连接。 |

WebSocket 和内置工具页的消息都由同一个协议后端处理。网络线程不持有 Page 或应用事件循环。

### 2.3 工具页与浏览器生命周期

- 挂载页由 BrowserWindow 持有，独立于标签集合。它在停靠区域可见、有焦点并正常渲染，不加入标签列表、最近关闭列表、会话恢复、网页的前进后退历史或地址栏。
- 当前工具页绑定打开时的活动标签。同标签导航保留通道。切换活动标签会关闭原通道并收起面板，再次按 F12 检查新标签。后续可扩展后台目标和跨标签恢复。
- `tools.close()` 先撤销消息绑定，再释放 Rust 通道、工具页和 Surface，恢复内容区与焦点。重复关闭安全，加载失败或打开中途关闭也应回滚。浏览器销毁时统一清理。关闭工具不销毁被检查浏览器。
- 当前 tracing 仍是进程级。面板排除 devtools 类别，挂载页的文档和合成任务使用 UNTRACED_TARGET。完整排除工具页自身的工作还需要给任务、资源请求、合成和 raster 工作传播来源，跨页面共享的 Viz 工作也要单独标识。

**重构前接入点与后续扩展**

| 位置 | 能复用的部分与需要补齐的部分 |
|---|---|
| [BrowserWindow::make_page](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/browser_window.rs#L884-L924) | 复用 Page 启动和渲染生命周期。现有 controls 路径会关闭脚本，普通路径按标签查 storage。工具需要独立的 WebContents、存储、脚本上下文和可信资源来源，不能直接沿用任一默认值。 |
| [EMBEDDED_VIEWS](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/views/mod.rs#L19-L21) · [根页面](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/views/page.rs#L179-L182) · [child_views](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/browser_window.rs#L925-L936) | 在 content 旁增加辅助插槽，弹出层位于其上。由根页面布局决定右侧或底部停靠尺寸。两页提交各自的 Surface，通过现有 [嵌入路径](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/browser_window.rs#L222-L246) 由 Viz 合成。保持主内容导航命令只指向 content。 |
| [几何测量](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/chrome/web_contents.rs#L65-L90) · [resize](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/browser_window.rs#L1779-L1806) · [命中测试](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/browser_window.rs#L2481-L2505) | 当前主要按 content 单槽实现。需分别测量两槽、更新 viewport、匹配 Surface 和局部坐标，处理键盘、IME、鼠标捕获、滚轮与拖动分隔条。关闭时恢复原尺寸。 |
| [前端宿主绑定](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/chrome/web_contents.rs#L38-L61) | 复用私有绑定的作用域原则。工具资源包声明入口与相对资源，支持 JS 模块、CSS、图片、字体及 Worker。只有本次可信工具文档可使用该通道，通过前端宿主绑定收发协议消息。换到不可信文档即撤销。普通网页不能获取 Browser 对象、tracing 控制器或其他目标的权限。 |

首期在所有平台复用 Rust 的窗口命令队列。无需为了打开面板启动本地 HTTP 服务。工具脚本在 Rechrom 内执行，前端宿主绑定与 CDP 后端各自独立。完整上游页面还需要第 4 节的其他协议能力。若构建关闭了 JS 且没有可供工具使用的脚本引擎，明确返回不支持，本地 CDP 仍可用于无界面的录制。

**目标身份**

当前 CDP 目标由 Tab.id 标识。诊断和截图的 target_id 则沿用 1 表示内容页、2 表示工具栏和 3 表示整窗。目标选择只在获取通道时发生，原目标失效时通道关闭。

### 2.4 Rust 模块与依赖方向

```text
devtools/
├── client/      devtools_client  · HTML、CSS、JS
└── backend/     devtools_backend · CDPBackend、会话与各域 agent

引擎与页面 URLLoader ──────────→ browser_tracing
browser_app [cdp] ──────────→ browser_window [cdp] → devtools_backend + 引擎适配
browser_app [devtools-ui] ──→ devtools_client + get_cdp + 页面挂载
rechrom_app [devtools-remote] → get_cdp + 宿主网络适配器
```

- **前端**由 `devtools_client::document()` 构造可挂载的完整文档，不依赖其他 Rust 包。两个子包之间没有 Cargo 依赖。宿主负责把工具页面的消息桥接到同一个本地通道。
- **采集点**跟随引擎的生命周期。任务、脚本执行、样式、布局、绘制、合成和资源加载在实际发生处写入 `browser_tracing`。它只保存事件值。页面 URLLoader 通过可选的 `ResourceObserver` 同步通知 Network，关闭 CDP 后仍能单独采集资源时间线。
- **协议和 agent** 由 `devtools/backend` 维护。通过 `browser_inspection` 共享操作类型。每个目标持有一个 `Inspector`。每次连接用 `CDPBackend::attach` 建立独立会话，管理订阅、命令分发和录制归属。可独立嵌入，示例见 `devtools/backend/README.md`。
- **引擎接入** 由 `browser_window` 提供活动标签页和命令队列。`browser_devtools::InspectedWindow` 为每次连接选定一个标签页，通过 [Target](../devtools/backend/src/target.rs) 交给 `CDPBackend`。后端负责能力选择、命令分发、截图响应和原生录屏。标签页把操作送进现有的窗口或文档队列，窗口出队时再次校验目标。文档线程上的 [DocumentAgent](../devtools/backend/src/agents/document.rs) 在执行命令时借用 [页面适配器](../crates/browser/browser_devtools/src/document.rs) 提供的 DOM、样式、脚本和性能接口。节点编号、脚本对象、待完成的 Promise 和性能订阅由后端管理。引擎句柄始终留在所属线程。
- **录制接入** 由 [浏览器侧适配器](../crates/browser/browser_devtools/src/tracing.rs) 实现 `devtools_backend::TraceBackend`。它把录制、缓冲区用量和事件读取接到 `browser_tracing`。Tracing agent 负责协议参数、分批回传和断开清理。嵌入库单开 `browser_app/cdp` 就能录制，桌面的 `rechrom_app/cdp` 额外启用 `browser_app/cdp-diagnostics`，保留 Rechrom 专用报告。

以 `Runtime.evaluate` 为例，后端校验 `expression`，把 `runtime::Command::Evaluate` 放入 `DocumentCommand::Runtime` 并发送到页面队列。[Runtime agent](../devtools/backend/src/agents/runtime/evaluation.rs) 通过 [脚本适配器](../crates/browser/browser_devtools/src/runtime.rs) 调用当前脚本引擎，按会话绑定对象并生成 CDP 回复。等待 Promise 时，页面任务结束后再检查结果，其他命令仍可执行。

接入其他宿主时可以只注入该宿主支持的操作。下面的连接固定到一个目标，调用方持有该目标的 `Inspector`，可在初始化时传入自己的录制器。

```rust
use devtools_backend::{
    CDPBackend, CdpChannel, CdpError, CdpEvent, CdpTarget,
    InspectHandler, Inspector, TargetInfo, TraceBackend,
};
use std::sync::Arc;

fn connect(
    inspector: &Arc<Inspector>,
    page: Arc<TargetInfo>,
    inspect: InspectHandler,
    tracing: Option<Arc<dyn TraceBackend>>,
    emit: impl FnMut(CdpEvent) + Send + 'static,
) -> Result<CdpChannel, CdpError> {
    let backend = CDPBackend {
        inspect: Some(inspect),
        tracing,
        ..CDPBackend::default()
    };
    backend.attach(
        CdpTarget::Id(page.id),
        Arc::downgrade(inspector),
        move || Some(page.clone()),
        emit,
    )
}
```

启用录制时，文档回调同时处理 `TraceFrameTree`。当目标会导航或关闭时，宿主的目标回调应返回最新信息，关闭时返回 `None`。

| 构建 | 应包含 | 关闭时的行为 |
|---|---|---|
| `rechrom_app --no-default-features` | 浏览器和现有通用 tracing | 无 devtools_backend 和 devtools_client 包、监听端口、菜单、快捷键、前端资源或 WebKit 开窗依赖。显式请求端口时解释构建缺少功能。 |
| 上述构建加 `--features cdp` | 本地 CDP 后端、agent、录制与导出，可用于 headless | 无工具资源和调试网络服务。可在进程内收发消息。 |
| 上述最小构建加 `--features devtools-ui` | 自动开启 cdp 和单份前端资源 | F12 打开 Rechrom 工具页，headless 不开窗。无需远程适配器。 |
| 上述最小构建加 `--features devtools-remote` | 自动开启 cdp，由宿主提供目标发现和 WebSocket | 无内置页面。关闭端口时不监听。可与 devtools-ui 一起启用。 |

工具资源只由 `devtools-ui` 打包。远程适配器由桌面宿主提供，监听需要显式传入端口。库默认关闭全部调试功能，桌面默认编入 UI 和远程适配器。协议专用的页面命令、脚本注入、文件选择、权限模拟和拖放由 `cdp` 特性控制。关闭后仍保留原生文件选择、权限决策、输入和渲染。

### 2.5 Web 宿主绑定与 createBrowser

本节是 Wasm 嵌入的后续方案，尚未在 Web SDK 中实现。Web SDK 的 `browser.getCDP(options)` 通过 UI Worker 请求 Rust 的 `Application::get_cdp`。Rust 侧持有通道表，JS 只拿到实例内的不透明编号。

| Rust | Web SDK |
|---|---|
| `CdpEvent::Attached(target_id)` | 完成 getCDP 的 Promise，返回含有 target、send 和 close 的对象。附加失败则拒绝 Promise。 |
| `CdpChannel::send` | `send(message)` 经 Worker 转发完整 JSON 文本。 |
| `CdpEvent::Message` 和 `Closed` | 分别触发 onMessage 和 onClose。JS 层不实现 CDP 域处理器。 |
| 释放 `CdpChannel` | Web 宿主显式调用 `close()`，Worker 移除并释放句柄。浏览器销毁时统一清理，不能依赖 JS 垃圾回收时机。 |

**现有 Web SDK 的依据**

- [createBrowser](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/platform/platform_web/canvas.js#L60-L91) 每次创建一份 WebAssembly.Memory、Worker 集合和 AbortController。[当前返回值](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/platform/platform_web/canvas.js#L419-L420) 只有 navigate 和 dispose。新增属性可以在创建后随时交给工具。现有 `transport` 及 `textInput` 是宿主提供给浏览器的服务，tracing 的数据源和录制状态则在浏览器内。
- [Rust Web 入口](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_web/src/lib.rs#L1-L32) 每份共享内存对应一个 Browser。当前 [ACTIVE 与 Service](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/base/tracing/src/lib.rs#L142-L151) 在同一份内存的各 Worker 之间共享，两个独立 createBrowser 调用各有自己的状态。复用每个实例的采集器，禁止在外层 JS 模块缓存一个全局录制器。
- [scroll_probe](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_web/src/scroll_probe.rs#L17-L52) 已能从 UI Worker 控制 Rust 录制。[测试脚本](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_web/scroll_probe.js) 用 Worker 全局方法和整个快照字符串，类别固定。这能验证调用方向，公开接口还需要异步请求、受限内存和会话所有权。

**接入与关闭**

1. 在线录制由 CDP Tracing 处理器按会话持有 Recording，向前端推送第 4 节的协议事件。单独导入离线数据可使用 [TimelinePanel.loadFromEvents 或 loadFromTraceFile](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/timeline/TimelinePanel.ts#L821-L835)。这两个上游内部入口消费完整数组，组装开销留在外部模块。文件导出可边读边写。Elements、Console 和实时 Network 需要各自的检查接口。
2. 同一实例并发 start 返回 Busy，两个隔离的 Wasm 实例可同时录制。关闭面板时中止尚未完成的 start，取消自己仍持有的录制或释放未读完的数据。取消与启动确认交错时，Worker 必须回收迟到的会话。关闭一个面板不能结束其他消费者的录制。旧的 scroll_probe 调整为使用相同的 CDP 通道接口。
3. [浏览器 dispose / fail](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/platform/platform_web/canvas.js#L139-L155) 立即终止 Worker。通过现有 lifetime.signal 先让所有待处理的请求和读取以 AbortError 结束，再清理回调和 Worker，忽略迟到回复。需要保留数据时，在 dispose 浏览器前停止并读完。面板卸载不调用浏览器的 dispose。
4. [ready](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/platform/platform_web/worker.js#L139-L147) 在 [Application 挂接窗口](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_web/src/lib.rs#L151-L166) 后才发出，初始 URL 此时可能已经加载。要完整录制指定导航，先用 `about:blank` 创建，等待 `Tracing.start` 的成功响应，再向已附加的页面目标发 `Page.navigate`，在实际交互或明确完成信号后发 `Tracing.end`。导航返回不代表加载完成。该流程不覆盖 createBrowser 自身的冷启动。

**Web 内部实现边界**

- 由 [canvas.js 的消息分发](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/platform/platform_web/canvas.js#L281-L335) 持有每实例的请求表。通过现有 UI Worker 传递请求 ID、操作和不透明会话标识，分开处理通道编号、CDP 命令 ID 和网络请求 ID。只接受本实例 UI Worker 的回复。业务错误单独拒绝对应 Promise，不能进入会销毁浏览器的 workerFailed 路径。
- [worker.js](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/platform/platform_web/worker.js#L104-L177) 仅在 UI Worker 协商 Wasm 导出能力。Rust 的 Browser 保存 CdpChannel，录制归 TracingHandler 所有。排空和编码避开渲染及 UI 消息循环，按有界批次转交协议消息，不向外暴露共享内存指针。拒绝旧会话请求，避免将上一轮停止消息应用到新录制。
- **构建建议**　[普通 Web 包](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/apps/rechrom_web/build.sh#L139-L145) 继续保持轻量。Web 的调试构建开启 `cdp`，外部 DevTools 独立分发。`--scroll-probe` 复用 CDP 后端。内置工具还需 Page 挂载能力，均不依赖桌面 HTTP 服务。编入 CDP 和页面挂载能力后，同一份 Wasm 可先运行，再按需加载前端包、打开和关闭面板。
- **验收**　两个 canvas 同时录制不同 URL，分别验证没有串数据。测试共享 Worker 下切标签和导航、连续开关面板、重复 start、正在启动或读取时销毁、旧会话迟到、满缓冲和主动取消。检查从未打开工具时没有下载工具资源、创建跟踪专用 Worker 或传输事件。

## 3. browser_tracing 提供的接口

Style、DOM 节点和 GC 通过 [trace_event](../crates/base/trace_event/src/lib.rs) 写入埋点。浏览器在 `StyleEngine::new` 的最后一个参数注入 [TracingProvider](../crates/base/tracing/src/recording.rs)，由 [browser_tracing](../crates/base/tracing/src/lib.rs) 负责录制和导出。传入 `None` 时，该引擎的同步调用关闭采集。嵌套调用结束后恢复上层选择。引擎无需依赖 CDP 或工具页面。协议由 [CDP 会话](../devtools/backend/src/channel.rs) 处理。启动时取得进程级录制权，通过已有的文档命令通道让 [Page](../crates/browser/browser/src/page/inspector.rs) 读取 frame 树，再返回成功。连接断开或初始化失败会释放录制权。宿主可以不装网络服务。

### 写入与导出

- [timeline](../crates/base/tracing/src/timeline.rs) 提供带作用域的 frame 身份、同步区间、瞬时事件、指定时间的标记和异步区间。引擎在原有执行点调用它。录制器检查目标、类别和容量后才构造结构化参数。
- 数值诊断保留原有的八个槽位。文本与结构化参数共用一个可选位置。使用已有的 serde_json 表达嵌套对象、数组、字符串、整数和布尔值。没有第二套事件队列。
- [Layout](../crates/layout/layout_base/src/layout_engine.rs) 在有待布局根时才进入区间。起点遍历该根统计 dirtyObjects 和 totalObjects，结束用布局结果填充 layoutRoots。干净复用路径不记录 Layout。额外的遍历和几何读取只在该类别录制时进行。
- 同步事件以 X 导出，包括零时长区间。结构化瞬时事件用 I，导航和首次绘制标记用 R，线程名称用 M。历史诊断的瞬时事件保留 i。EventTiming 在交互和呈现或回退时间确定后记录，占一个事件槽，导出为共享 id 的 b/e。区间与瞬时事件按单调时间归并，批次之间保持顺序。
- 同步区间结束时才写入结构化参数。停止时仍未结束的区间会标记 incomplete，可能缺失参数。recordUntilFull 按原始事件槽估算预算，限 1,024 到 500,000 个槽、64 个线程缓冲和最近三次录制。变长参数、归档和导出副本会额外占用内存。
- 内置 Performance 使用 16 MiB 名义预算，选择 devtools.timeline、两个 disabled-by-default 时间线类别、blink.console、blink.user_timing、loading、navigation、rail 和 v8.execute。按 M 识别线程，按 X 还原嵌套区间，按 I、i、R 标记瞬时事件，按 id 配对 b/e。

### 采集点去重

| 旧事件或采集位置 | 统一事件 | 计时边界 |
|---|---|---|
| `FrameCommit`、`DocumentCommitted` | `FrameCommittedInBrowser` | 实际提交时记录一次，保留 frame、父帧、主帧标记和诊断使用的 documentGeneration。同文档历史更新只发 Page 通知 |
| `DocumentLoadFinished` | `MarkLoad` | Window 分发 load 后按 frame 关联。`tools/site_compare.py` 选择最后一次主文档提交和对应的 load |
| `ParserScriptExecute`、`ScriptEvaluate`、`ModuleEvaluate`、`CompiledModuleEvaluate` | `EvaluateScript` | 在脚本运行时记录 URL 和 frame，保留独立编译和反序列化等更细的阶段 |
| `Callback`、`Callback.Invoke`、`MicrotaskCheckpoint` | `FunctionCall`、`RunMicrotasks` | 进入回调和执行检查点各计一次。微任务使用 v8.execute 类别 |
| `CompositorExecutor.Task`、`RasterExecutor.Task`、`Layerize.PaintArtifact` | `RunTask`、`Layerize` | 执行器来源放入 src_func，分层使用现有工作区间 |
| 呈现回调和布局偏移计分 | `largestContentfulPaint::Candidate`、`LayoutShift` | 候选沿用呈现时钟和导航 ID，偏移用带受影响节点的即时事件 |

`LayoutEngine.Layout` 包含缓存命中和干净返回，`Layout` 仅在有待布局根时出现。`Page.ResolveStyles` 还包含属性生效和表单状态处理。两者作为内核诊断保留，面板按时间线类别采集。

### 身份和元数据

| 标识 | 来源与约束 |
|---|---|
| Target / Session | 录制所有权绑定 CDP 连接和会话。显式包含时间线类别时按内容页上下文过滤，排除工具栏。工具页任务通过 UNTRACED_TARGET 排除。内容页共用上下文，多标签下其他页面的活动仍可能进入记录。通用诊断保留进程级范围。 |
| pid / tid | 进程使用实际 pid。线程使用录制器分配的稳定标识。启动时标记文档线程 CrRendererMain，重载时标记新文档与合成线程。启动前已存在的合成、栅格线程的名称覆盖仍不完整。 |
| 网页 frame / navigation | 使用 [LocalFrame 的 token 与 FrameTree](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/local_frame.rs#L12-L29) 建立稳定字符串 frame ID，主文档与 iframe 一致，跨文档提交更新 navigationId。初始化时在目标的文档序列读取 [FramesInTreeOrder](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/local_frame.rs#L690)，发出最小元数据。提交、移除按同一序列更新，避免回读整棵树。 |
| 合成帧 | [Context.frame_id](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/page_runtime.rs#L3608-L3623) 是 BeginFrame 序号。内部由 source_id 和 sequence_number 组成配对键。事件中的 frameSeqId、source frame number 对应的 frameId、layerTreeId、frame token 依各自来源保留，不能互换。 |
| 资源和 DOM | 资源请求 ID 为字符串，贯穿发送、响应、分块、完成或失败。时间线 nodeId 对应 DOM agent 的 backendNodeId，协议前端的 nodeId 另行分配。复用 owner 的稳定 ID，避免使用数组索引或把大整数转为 f64。 |

## 4. 前端实际使用的 CDP 链路

### Chromium 内置 DevTools 的真实路径

| 步骤 | 锁定版本源码 |
|---|---|
| F12 选中目标 | [DevToolsWindow](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/devtools/devtools_window.cc#L869-L914) 通过 GetOrCreateForTab 获得被检查标签的 agent，创建前端并调用 bindings 的 AttachTo。 |
| 前端发命令 | [DevToolsCDPConnection](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/protocol_client/DevToolsCDPConnection.ts#L64-L92) 编码 id、method、params 和可选 sessionId。[MainConnection](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/Connections.ts#L22-L54) 调用 InspectorFrontendHost.sendMessageToBackend。[宿主兼容层](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/devtools_compatibility.js#L1609-L1611) 将消息封装为 dispatchProtocolMessage。 |
| 分发与返回 | [DevToolsUIBindings](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/devtools/devtools_ui_bindings.cc#L2354-L2360) 转发给 [DevToolsAgentHostImpl](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/devtools_agent_host_impl.cc#L353-L359)，由 DevToolsSession 处理。响应和事件通过 [DevToolsAPI.dispatchMessage / dispatchMessageChunk](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/devtools/devtools_ui_bindings.cc#L940-L967) 送回前端。 |
| Performance 录制 | [标签目标](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/web_contents_devtools_agent_host.cc#L413-L425) 注册 Target、IO 和 Tracing 处理器。上游 [TracingHandler](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/protocol/tracing_handler.cc#L856-L861) 启动 PerfettoTracingSession。Rechrom 在这层对接 browser_tracing。 |
| 远程传输 | 有 ws 或 wss 参数时前端选择 WebSocketTransport。[DevToolsHttpHandler](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/devtools_http_handler.cc#L365-L380) 在远程连接与 agent 之间双向转发。内置路径不要求开放端口。 |
| 宿主操作 | [SetIsDocked 和 SetInspectedPageBounds](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/devtools/devtools_ui_bindings.cc#L1022-L1029) 交给窗口 delegate。Rechrom 也应分开处理工具页的窗口操作和发送给目标的 CDP 命令。 |

每个客户端独立附加和接收事件。测试时让两个客户端用相同 id 并发请求，验证响应隔离和关闭连接后的资源释放。

### Performance 的录制流程

[TimelineController](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/timeline/TimelineController.ts#L127-L147) 在根目标上启动录制。[类别选项](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/timeline/TimelineController.ts#L427-L448) 来自 [DefaultCategories 与 OptionalCategories](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/types/TraceEvents.ts#L3280-L3314)。[TracingManager](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/services/tracing/TracingManager.ts#L69-L106) 请求 ReportEvents、recordUntilFull、500 ms 缓冲通知和 1,200,000 KB 预算。截图、JS 采样、失效跟踪和高级绘制按选项扩展。

1. 先交付可导入的 `{ "traceEvents": [...] }` 文件。由本地 CDP 客户端汇集同一录制的事件并写入文件。以 [MetaHandler](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/handlers/MetaHandler.ts#L202-L266) 能识别主 frame 和 [RendererHandler](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/handlers/RendererHandler.ts#L249-L263) 能保留主线程为验收条件。
2. 内置路径使用私有宿主绑定。可选远程服务提供目标发现和 WebSocket 连接。两者都采用 CDP 消息格式，支持 id、sessionId 和事件推送。实现并记录前端启动实际使用的 Target 自动附加、Page、Runtime、Network 等依赖。仅提供 Tracing 域无法保证完整原版前端启动。远程服务继续限制 loopback、Host、可信 Origin、连接数和消息大小，拒绝无权访问目标的网页。
3. `Tracing.start` 由协议层持有独占句柄。通过 browser_app 的命令通道把初始化排到目标文档序列，在该序列安装采集并写入 frame 元数据，完成后才返回空 result，见 [OnRecordingEnabled](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/protocol/tracing_handler.cc#L959-L975)。收集期间按请求发送 `Tracing.bufferUsage`，无需轮询全量 snapshot。
4. `Tracing.end` 确认停止请求，后台完成 flush。分批发送 `Tracing.dataCollected { value: [...] }`，最后且仅一次 `Tracing.tracingComplete { dataLossOccurred }`。使用有界批次，保持顺序，慢客户端不能阻塞引擎线程。ReturnAsStream、IO.read 和 proto 单列后续能力，不能冒充 ReportEvents。
5. QuickJS 和原生采样器不具备 V8 的所有事件语义。JS 栈由 QuickJS 提供，当前仍缺少 V8 专有的优化、反优化和截图等事件。协议不支持的请求给出可诊断的错误，不合成 V8 栈、物理显示时间或不存在的轨道。

## 5. 采集点映射

### JS 函数与采样

- [回调入口](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L1328-L1363)　`FunctionCall.args.data` 直接读取绑定目标的字节码元数据。脚本 ID 由编译源惰性分配，行、列从 1 开始，列使用 UTF-16 单位。普通函数的[参数列表起点](https://github.com/v8/v8/blob/96550751177dbdb761b1708431616374148bc0eb/src/parsing/parser.cc#L2944-L2948)在解析时记录，随源码位置表保存在代码缓存中。读取时不调用页面 getter。
- [采样格式](https://github.com/v8/v8/blob/96550751177dbdb761b1708431616374148bc0eb/src/profiler/profile-generator.cc#L684-L819)　Performance 在 `Tracing.start` 中显式请求 `disabled-by-default-v8.cpu_profiler`。`quickjs_job_stack_profile.rs` 复用现有中断检查点，最多读取 48 层。按 [V8 tracing 采样时钟](https://github.com/v8/v8/blob/96550751177dbdb761b1708431616374148bc0eb/src/profiler/tracing-cpu-profiler.cc#L87-L99) 设置 100 µs 最短间隔，普通和 `.hires` 类别共用。每 256 次 VM 检查提供一次采样机会，原有中断计数和回调频率不变。检查点之间不补样。每个样本占用录制容量中的一个槽。
- [分块解析](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/handlers/SamplesHandler.ts#L178-L231)　`crates/base/tracing/src/js_profile.rs` 按线程输出 P 相位的 `Profile` 和 `ProfileChunk`。节点保存从 0 开始的函数行列，样本保存从 1 开始的叶节点执行行列。`timeDeltas` 从 `Profile.ts` 起跨块累加，最后一块携带 `endTime`。
- [函数区间](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/helpers/SamplesIntegrator.ts#L119-L250)　客户端在调用事件内合并采样。耗时来自相邻的真实样本及事件边界，无法分辨两次采样之间完成的调用。该链路只依赖 Tracing 域。

### 基础清单

这里选取 **40 个事件名** 作为第一组对齐清单，涵盖常见的载入、交互和渲染路径。每行左侧链接指向固定 Chromium 版本的实际采集调用，右侧链接指向 Rechrom 应复用或补齐的生命周期边界。右侧链接来自重构前的基线，最后一列列出对应的采集条件及上游字段要求。事件已接入并不保证参数和触发条件完整一致。表中字段均相对 `args`。类别缩写只用于表格，导出保留完整类别名。

| 缩写 | Chromium 类别 |
|---|---|
| T | `devtools.timeline` |
| D | `disabled-by-default-devtools.timeline` |
| F | `disabled-by-default-devtools.timeline.frame` |

同步区间用常见导出形式 X 表示。对比使用 **类别组、名称、相位、线程角色和参数路径**，还要核对执行条件与事件边界。例外情况见第 6 节。合成器现有的 [EventSink::Emit](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor_trees/src/runtime/services.rs#L24-L30) 为空，应在现有调用处传递类型化值，避免解析格式化日志。cc 的帧事件按上游各自的 UI layer tree 条件过滤。

### 目标、导航和网络

| 事件 | 类别与相位 | Chromium | Rechrom 落点 | 实现与核对要点 |
|---|---|---|---|---|
| `TracingStartedInBrowser` | `D I` | [tracing_handler.cc L1133](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/protocol/tracing_handler.cc#L1133) | [local_frame.rs L690](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/local_frame.rs#L690) | 在文档序列枚举一次，data.frames[] 写 frame、parent、url、name、processId 和主帧标识。记录 persistentIds、frameTreeNodeId。字段见上游 FillFrameData 第 206 行。 |
| `FrameCommittedInBrowser` | `D I` | [tracing_handler.cc L1167](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/protocol/tracing_handler.cc#L1167) | [local_frame_client.rs L927](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/local_frame_client.rs#L927) · [local_frame.rs L1054](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/local_frame.rs#L1054) | 在 LocalFrameClient 提交 URL 时记录，仍需核对与 ReadyToCommitNavigation 的时序差异。写目标 frame 与新 URL，去掉片段。页签地址栏更新过晚。 |
| `FrameDeletedInBrowser` | `D I` | [tracing_handler.cc L1183](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/protocol/tracing_handler.cc#L1183) | [local_frame.rs L656](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/local_frame.rs#L656) | 在 frame 真正从树中删除前发 data.frame。只替换 Document 时不删除 frame。 |
| `navigationStart` | `blink.user_timing R` | [document_load_timing.cc L106](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/loader/document_load_timing.cc#L106) | [render_blocking_resource_manager.rs L115](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/dom/dom_node/src/render_blocking_resource_manager.rs#L115) · [document_loader.rs L321](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/loader/loader/src/document_loader/document_loader.rs#L321) | 复用导航起始时刻。frame 在 args 顶层，data 带 navigationId、documentLoaderURL 和主帧标识，不能在提交时重新读钟。 |
| `ResourceSendRequest` | `T I` | [inspector_trace_events.cc L161](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L161) · [inspector_trace_events.cc L178](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L178) · [resource_load_observer_for_frame.cc L156](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/loader/resource_load_observer_for_frame.cc#L156) | [network.rs](../crates/browser/browser/src/browser_context/network.rs#L138) | 导航和子资源共用请求入口。事件包含 requestId、frame、url、requestMethod、resourceType。拿到重定向响应头时间时，在同一 ID 上发下一跳。 |
| `ResourceReceiveResponse` | `T I` | [inspector_trace_events.cc L189](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L189) · [resource_load_observer_for_frame.cc L273](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/loader/resource_load_observer_for_frame.cc#L273) | [network.rs](../crates/browser/browser/src/browser_context/network.rs#L144) | 记录 statusCode、mimeType 和 protocol。事件时间为消费端收到响应的时刻。传输层提供响应头时间时，timing.requestTime 是相对 trace 起点的秒数，sendStart 和 receiveHeadersEnd 是相对该值的毫秒数。缺少发送时刻时 sendStart 为 -1。 |
| `ResourceReceivedData` | `T I` | [inspector_trace_events.cc L199](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L199) · [resource_load_observer_for_frame.cc L304](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/loader/resource_load_observer_for_frame.cc#L304) | [network.rs](../crates/browser/browser/src/browser_context/network.rs#L174) | 分块只记录实际交付的 decodedBodyLength。 |
| `ResourceFinish` | `T I` | [inspector_trace_events.cc L209](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L209) · [inspector_trace_events.cc L220](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L220) | [network.rs](../crates/browser/browser/src/browser_context/network.rs#L188) | 记录成功或失败，以及解码长度和已知的编码长度。事件时间为消费端处理完成通知的时刻。传输层提供结束时间时，另记为相对 trace 起点的 finishTime（秒），两者之差用于绘制处理阶段。 |
| `ParseHTML` | `T X` | [html_document_parser.cc L712](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/html/parser/html_document_parser.cc#L712) · [inspector_trace_events.cc L245](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L245) | [html_parser.rs L3062](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/loader/html_parser/src/html_parser.rs#L3062) | 逐次 PumpTokenizer，包括真正进入后没有产出 token 的轮次。beginData 含 frame、url、startLine，endData 含 endLine，行号从 0 起。不能包整个 DocumentLoader.Pump。 |
| `MarkDOMContent` | `T I` | [document.cc L8041](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/document.cc#L8041) | [script_scheduler.rs L1970](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/script_runner/src/script_scheduler.rs#L1970) | DOMContentLoaded 分发完且 frame 仍附着。data 带 frame、page、isMainFrame 和 isOutermostMainFrame。 |
| `MarkLoad` | `T I` | [local_dom_window.cc L2354](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/frame/local_dom_window.cc#L2354) | [local_dom_window.rs L707](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/script_runner/src/local_dom_window.rs#L707) | 在 load 分发完成且仍附着时记录相同 frame 信息。覆盖子 frame。 |

### 任务与事件

| 事件 | 类别与相位 | Chromium | Rechrom 落点 | 实现与核对要点 |
|---|---|---|---|---|
| `RunTask` | `D X` | [thread_controller_with_message_pump_impl.cc L456](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/base/task/sequence_manager/thread_controller_with_message_pump_impl.cc#L456) | [page_runtime.rs L3596](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser_app/src/page_runtime.rs#L3596) | 在选中实际命令后包住执行至任务结束，含该任务的微任务检查点。[文档序列](../crates/browser/browser_renderer/src/document.rs) 在 `EventLoopExecutor::RunTask` 内直接执行命令，计时范围由[文档执行器](../crates/browser/browser_window/src/controller/document.rs) 维护。 |
| `EventDispatch` | `T X` | [event_dispatcher.cc L258](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/events/event_dispatcher.cc#L258) | [event_dispatcher.rs L361](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/interaction/interaction_event_dispatch/src/core/dom/events/event_dispatcher.rs#L361) | 在 RawTarget 确定后包住事件传播和后处理，data.type 为 DOM 事件名，按类别加调用栈。输入排队单列。 |
| `TimerInstall` | `T I` | [dom_timer.cc L353](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/scheduler/dom_timer.cc#L353) · [inspector_trace_events.cc L996](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L996) | [timers.rs L47](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/webapi/webapi_window/src/timers.rs#L47) | 按安装时的实际 timerId、timeout（ms）、singleShot、frame 记录。 |
| `TimerRemove` | `T I` | [dom_timer.cc L282](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/scheduler/dom_timer.cc#L282) | [timers.rs L98](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/webapi/webapi_window/src/timers.rs#L98) | 按清除请求记录 timerId 和 frame，包括不再活跃的 ID，保留上游先后顺序。 |
| `TimerFire` | `T X` | [dom_timer.cc L407](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/scheduler/dom_timer.cc#L407) | [window_task_turn.rs L568](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/webapi/webapi/src/window_task_turn.rs#L568) | 包单次触发，跟踪 timerId、frame 和回调执行边界，避免包住等待时间。 |
| `RequestAnimationFrame` | `T I` | [frame_request_callback_collection.cc L31](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/frame_request_callback_collection.cc#L31) | [scripted_animation.rs L72](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/webapi/webapi_window/src/scripted_animation.rs#L72) | 注册时写 data.id 与 frame。后续取消或执行沿用该 ID。 |
| `CancelAnimationFrame` | `T I` | [frame_request_callback_collection.cc L54](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/frame_request_callback_collection.cc#L54) · [frame_request_callback_collection.cc L64](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/frame_request_callback_collection.cc#L64) | [scripted_animation.rs L88](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/webapi/webapi_window/src/scripted_animation.rs#L88) | 已注册和正在执行的列表均需匹配，只有实际找到回调时发。 |
| `FireAnimationFrame` | `T X` | [frame_request_callback_collection.cc L114](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/frame_request_callback_collection.cc#L114) | [window_task_turn.rs L304](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/webapi/webapi/src/window_task_turn.rs#L304) · [scripted_animation.rs L212](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/script/webapi/webapi_window/src/scripted_animation.rs#L212) | 每个未取消回调一个区间。取出回调时保留 ID，不能用循环索引，也不能用整批 Page.RunAnimationFrameCallbacks 代替。 |
| `EventTiming` | `T b/e` | [window_performance.cc L1345](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/timing/window_performance.cc#L1345) | [window_performance.rs L439](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/interaction/interaction_default/src/core/timing/window_performance.rs#L439) | 以真实创建和呈现或回退时刻配对，贯穿交互 ID 和处理时刻。等待 EventTimingReady，不能等同于 EventDispatch。 |

### 样式、布局与绘制

| 事件 | 类别与相位 | Chromium | Rechrom 落点 | 实现与核对要点 |
|---|---|---|---|---|
| `ScheduleStyleRecalculation` | `D I` | [document.cc L2516](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/document.cc#L2516) | [document_lifecycle.rs L120](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/dom/dom_node/src/document_lifecycle.rs#L120) | 进入 VisualUpdatePending 且推进 style_version 时写 data.frame，同一轮脏标记不重复。 |
| `UpdateLayoutTree` | `blink,T X` | [document.cc L2771](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/document.cc#L2771) · [document.cc L2823](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/document.cc#L2823) | [frame_step.rs L72](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/lifecycle/frame_step.rs#L72) | 通过 active 和 StyleClean 判断后开始。beginData.frame，结束写 args.elementCount（本轮 StyleForElementCount 增量）。Page.ResolveStyles 包含提前返回。 |
| `InvalidateLayout` | `D I` | [local_frame_view.cc L1649](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/frame/local_frame_view.cc#L1649) · [local_frame_view.cc L1696](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/frame/local_frame_view.cc#L1696) | [layout_invalidation_tree.rs L34](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/layout/layout_base/src/internal/layout_tree_invalidation/layout_invalidation_tree.rs#L34) · [document_lifecycle.rs L159](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/dom/dom_node/src/document_lifecycle.rs#L159) | 全局在 DocumentLifecycle::ScheduleLayout 或样式变更实际令布局失效时写入文档节点。子树在重挂后首次登记待布局根时写入子树节点。保留 frame、nodeId。 |
| `Layout` | `T X` | [local_frame_view.cc L876](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/frame/local_frame_view.cc#L876) · [inspector_trace_events.cc L631](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L631) · [inspector_trace_events.cc L697](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L697) | [frame_step.rs L409](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/lifecycle/frame_step.rs#L409) · [layout_engine.rs L1445](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/layout/layout_base/src/layout_engine.rs#L1445) | 实际进入 PerformLayout 到 LayoutClean，排除复用及只发布绘制输入。beginData 写 frame、dirtyObjects、totalObjects、partialLayout，endData.layoutRoots 写节点和 quads。根和每根 quad 遵守上游各 10 项上限。 |
| `SetLayerTreeId` | `D I` | [local_frame_view.cc L2529](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/frame/local_frame_view.cc#L2529) · [inspector_trace_events.cc L1608](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L1608) | [paint_engine.rs L1527](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/paint/paint/src/paint_engine.rs#L1527) · [widget.rs L1423](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/widget.rs#L1423) | 进入 PrePaint 前写 data.frame、data.layerTreeId，使用同一个 cc host ID。由现有 widget 读取该值。 |
| `PrePaint` | `T X` | [local_frame_view.cc L2536](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/frame/local_frame_view.cc#L2536) · [inspector_trace_events.cc L1161](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L1161) | [paint_engine.rs L1527](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/paint/paint/src/paint_engine.rs#L1527) · [paint_engine.rs L1623](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/paint/paint/src/paint_engine.rs#L1623) | 包括合成输入和 PrePaint 两阶段。data 含 frame、page、主帧标识。现有 PrePaint.Walk 范围偏窄，执行续跑时不重复。 |
| `Paint` | `T X` | [paint_layer_painter.cc L52](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/paint/paint_layer_painter.cc#L52) · [paint_layer_painter.cc L426](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/paint/paint_layer_painter.cc#L426) · [inspector_trace_events.cc L1104](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L1104) | [paint_layer_painter.rs L699](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/paint/paint_walk/src/paint_layer_painter.rs#L699) | 裁剪和子序列缓存早退后开始，最外层及满足重绘和扩展裁剪条件的嵌套层报告。data 含 frame、nodeId、nodeName、clip 四边形和 layerId。 |
| `PaintImage` | `D X` | [image_painter.cc L246](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/paint/image_painter.cc#L246) · [nine_piece_image_painter.cc L236](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/paint/nine_piece_image_painter.cc#L236) · [inspector_trace_events.cc L1364](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L1364) | [box_fragment_painter.rs L6679](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/paint/paint_painter_box/src/box_fragment_painter.rs#L6679) · [nine_piece_image_painter.rs L459](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/paint/paint_painter_box/src/nine_piece_image_painter.rs#L459) | 使用 D，按图片类型保留 data 中的来源、节点及目标矩形，不能只留 dest_area。 |
| `Layerize` | `T X` | [local_frame_view.cc L3283](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/frame/local_frame_view.cc#L3283) · [inspector_trace_events.cc L1147](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L1147) | [widget.rs L1423](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/widget.rs#L1423) | 包住真实 PushPaintArtifactToCompositor 中的 PAC 更新，覆盖 fast path，排除后续滚动动画。data 带 frame、page 和主帧标识。 |
| `firstPaint / firstContentfulPaint` | `loading,rail,T R` | [paint_timing.cc L652](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/paint/timing/paint_timing.cc#L652) · [paint_timing.cc L670](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/paint/timing/paint_timing.cc#L670) · [inspector_trace_events.cc L283](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_trace_events.cc#L283) | [paint_timing.rs L146](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/browser/browser/src/page/paint_timing.rs#L146) | 复用首次绘制的 presentation callback，使用反馈时刻。args.frame 和 data.navigationId 保持一致，记录无真实呈现反馈时的限制。 |

### 合成器与栅格化

| 事件 | 类别与相位 | Chromium | Rechrom 落点 | 实现与核对要点 |
|---|---|---|---|---|
| `NeedsBeginFrameChanged` | `F I` | [scheduler.cc L386](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/scheduler/scheduler.cc#L386) · [devtools_instrumentation.h L236](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/base/devtools_instrumentation.h#L236) | [scheduler.rs L655](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor_scheduler/src/scheduler.rs#L655) | 在观察 BeginFrame 源的开关变化时记录 layerTreeId、data.needsBeginFrame，保留原有调度效果。 |
| `BeginFrame` | `F I` | [layer_tree_host_impl.cc L3648](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/trees/layer_tree_host_impl.cc#L3648) · [devtools_instrumentation.h L175](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/base/devtools_instrumentation.h#L175) | [begin_frame.rs L85](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor/src/runtime/begin_frame.rs#L85) | 直接按参数 time 记录 layerTreeId 和 frameSeqId，不能取回调到达时间。 |
| `RequestMainThreadFrame` | `F I` | [proxy_impl.cc L847](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/trees/proxy_impl.cc#L847) · [devtools_instrumentation.h L193](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/base/devtools_instrumentation.h#L193) | [proxy_impl.rs L234](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor/src/runtime/proxy_impl.rs#L234) | 在 PostToMain 完成后发 layerTreeId。 |
| `BeginMainThreadFrame` | `F I` | [layer_tree_host.cc L371](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/trees/layer_tree_host.cc#L371) · [devtools_instrumentation.h L220](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/base/devtools_instrumentation.h#L220) | [proxy_main.rs L499](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/layerize/layerize/src/runtime/proxy_main.rs#L499) | 在调用 BeginMainFrame 前记录。layerTreeId 在顶层，data.frameId 取 SourceFrameNumber。 |
| `Commit` | `D X` | [proxy_main.cc L434](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/trees/proxy_main.cc#L434) · [devtools_instrumentation.h L137](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/base/devtools_instrumentation.h#L137) | [proxy_main.rs L523](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/layerize/layerize/src/runtime/proxy_main.rs#L523) · [proxy_main.rs L356](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/layerize/layerize/src/runtime/proxy_main.rs#L356) | 在跳过提交的早退之后，从更新 layers 到主线程交接。scope 需跨 RunBeginMainFrame 返回，覆盖 Post，带 layerTreeId、frameSeqId。impl 线程的 Compositor.Tree.Commit 是另一个区间。 |
| `ActivateLayerTree` | `F I` | [layer_tree_impl.cc L2089](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/trees/layer_tree_impl.cc#L2089) · [devtools_instrumentation.h L167](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/base/devtools_instrumentation.h#L167) | [tree_environment.rs L121](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor/src/runtime/tree_environment.rs#L121) | 写 layerTreeId 和顶层 frameId（source frame number）。 |
| `RasterTask` | `cc,D X` | [tile_manager.cc L156](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/tiles/tile_manager.cc#L156) · [frame_viewer_instrumentation.cc L43](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/tiles/frame_viewer_instrumentation.cc#L43) | [tile_execution.rs L196](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor_trees/src/runtime/tile_execution.rs#L196) | 复用 worker scope，使用 tileData 嵌套 tileId.id_ref、tileResolution、sourceFrameNumber 和 layerId。 |
| `DrawFrame` | `F I` | [layer_tree_host_impl.cc L3025](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/trees/layer_tree_host_impl.cc#L3025) · [devtools_instrumentation.h L185](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/base/devtools_instrumentation.h#L185) | [host_metadata.rs L202](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor/src/runtime/host_metadata.rs#L202) | 记 layerTreeId 和来自 begin_frame_ack 的 frameSeqId。与 PresentReturn 及屏幕实际显示分开。 |
| `DroppedFrame` | `F I` | [compositor_frame_reporter.cc L1617](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/metrics/compositor_frame_reporter.cc#L1617) · [devtools_instrumentation.h L200](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/base/devtools_instrumentation.h#L200) | [metrics.rs L241](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor_trees/src/runtime/metrics.rs#L241) · [metrics.rs L253](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/compositor/compositor_trees/src/runtime/metrics.rs#L253) | 未接入。需先具备 IsDroppedAffectingSmoothness 的真实判定。记录原始帧时间、layerTreeId、frameSeqId、hasPartialUpdate，禁止将所有跳帧归为丢帧。 |

## 6. 验证记录和下一步验收

### CDP 拆包验证

- 用只链接 `devtools_backend` 的独立 Rust 宿主注入求值回调和模拟录制器。验证 `Runtime.evaluate` 返回宿主结果、257 条事件按 256 和 1 分批回传、断开通道会停止它持有的录制。
- Linux 上后端和 tracing 的 5 项单元测试、独立运行的适配器和报告模块 13 项测试、两项包分层检查都通过。桌面关闭默认特性后依赖树中没有 `devtools_backend`、`devtools_client` 和 `tungstenite`。嵌入库单开 `cdp` 不启用报告分析，桌面单开 UI 不引入 WebSocket。
- 用同一 Rechrom 进程检查目标发现、会话路由、DOM 变更、CSS、求值与异常、Network 退订、录制及报告。Network 和 tracing 的请求 ID 一致。内置 Performance 页录制两次点击，计数为 2，面板显示 269 个事件。
- Linux 桌面默认特性，iteration 配置覆盖为 `opt-level=0`。去符号后的可执行文件从 184,734,400 降至 184,706,240 字节，减少 27.5 KiB（0.015%）。这是拆包前后的同配置比较，未测量 release 或跨平台体积。

### Rechrom 时间线验证

Linux headless，1000 × 640，DPR 1。使用上游 154 的源码定位采集点，以第 6 节的 Chromium 156 样本核对。两次 Rechrom 录制合计命中 **39 / 40** 个目标事件名，至少一次具有相同的类别组和相位。类别组忽略成员顺序。该覆盖数不衡量耗时、调用次数或全部字段的一致性。

| 回放 | CDP 与操作 | 结果 |
|---|---|---|
| 默认类别 | WebSocket 页面会话，使用固定前端的默认类别和 ReportEvents。重载带 srcdoc iframe 的页面，通过脚本触发 click 改宽并读取 offsetWidth。未订阅 Network | 3 批 537 个事件。首次元数据有主、子两个 frame，重载后有提交和移除事件。click 内依次记录 ScheduleStyleRecalculation、UpdateLayoutTree、InvalidateLayout、Layout。测得宽度 185 px |
| 精简类别 | WebSocket 页面会话，使用内置面板的类别，同时开启 Network。确认重载后的新文档接管，再用鼠标点击、注册、取消和执行定时器与动画回调，插入子节点 | 9 批 2,248 个事件，4 对 EventTiming。5 个 URLLoader 请求分别与 Network 的发送、响应和完成 ID 对应。定时器和动画回调的取消 ID 与执行 ID 分离 |
| 内置工具页 | 通过 F12 挂载，在 Performance 点击 Record，在被检查页点击两次，再点击 Stop | 进程内通道开始、结束录制，计数为 2。面板汇总 264 个事件，可见 RunTask、RasterTask、UpdateLayoutTree、PrePaint、Layout、Paint 和 Layerize |

两次 WebSocket 录制均以 Tracing.tracingComplete 结束，dataLossOccurred 为 false。按批次拼接后时间戳非递减。两次均核对了导航 ID 与主文档请求、首次绘制标记的关联，确认重载后的布局线程带有 CrRendererMain，SetLayerTreeId 与 DrawFrame 有相同的合成树 ID。重载期间旧文档仍可被求值，仅凭同一 URL 和 readyState 不能区分新旧文档。

**尚未覆盖的部分**

- DroppedFrame 需要帧报告器给出影响流畅度的丢帧判定。当前没有该信号。普通跳帧不会产生这个事件。
- 资源按现有 URLLoader 的可见边界采集。重定向仅能读取 loader 提供的链条，缓存、独立传输路径、每跳完整计时和线上编码长度仍不完整。PaintImage 缺少部分图片来源和 HTML 属性。QuickJS 缺少上游 V8 的 sampleTraceId 和完整调用栈。
- 文档提交、样式失效、预绘制、嵌套绘制的时序和裁剪范围仍有引擎差异。实测中由样式引起的 InvalidateLayout 在 UpdateLayoutTree 结束后、Layout 开始前出现，Chromium 样本中在 UpdateLayoutTree 内部。尚未实现独立的异步合成帧报告器事件。
- 体积对比沿用本轮修改前已含原生代理的相同默认功能、Linux 低优化 iteration 构建。strip 后从 184,569,024 增至 184,734,400 字节，增加 165,376 字节，即 **161.5 KiB（0.090%）**。Cargo.lock 只增加三个包到已有 browser_tracing 的依赖边。未测 Release 大小及运行时开销。

### Rechrom 首轮验证（时间线改造前）

- Linux 上 `rechrom_app` 默认、无默认特性、单开 `cdp`、单开 `devtools-ui` 和单开 `devtools-remote` 均通过 `cargo check --locked`。检查 Cargo 依赖树，最小配置去掉了 devtools，只有启用远程服务的配置引入 tungstenite。DevTools 与 tracing 共 16 个单元测试通过。
- 使用降低优化级别的 iteration 构建在 Linux headless 下验证。未传端口时正常出帧且没有 TCP 监听。显式端口下，目标发现和两个独立 WebSocket 连接正常。旧网页和 HTTP 命令不可用。验证同 id 请求隔离、扁平子会话、录制归属、断连清理、bufferUsage、分批事件和唯一终止通知。
- 在 1000 × 640、DPR 1 的本地测试页上按 F12，工具页占用 460 px，发现列表仍只有一个页面。选择 h1 后显示匹配规则，将窗口缩为 805 px 时 Computed 宽度由 448 px 更新为 311 px。关闭工具页后网页恢复全宽，重新打开录制并关掉工具页，整窗 PNG 与打开前逐字节一致。
- 网络面板打开后重载测试页，主文档、外部 CSS 和脚本均显示 200，图标显示 404。逐个核对前三项的请求、响应、解码字节和完成事件。两个客户端可独立启用和关闭订阅。Console 显示两次点击计数，执行 `document.title` 和读取计数的表达式均返回正确值。Performance 面板本次展示 3,906 个事件，录制未报告丢失。
- 网页覆写 `getComputedStyle` 使它抛出异常后，独立客户端仍通过 CSS 命令取得内联颜色、h1 匹配规则、36 px 字号和全宽时的 908 px 元素宽度。更改属性和插入节点会发出 DOM 通知。重载后旧 nodeId 查询失败。切换到 Console 时出现过一次工具栏残影，切页恢复，随后未稳定复现。
- 相对于上一版已带四个面板和远程服务的构建，本次原生代理在 Linux 下使用相同默认功能和低优化 iteration 配置。去掉符号后文件从 184,403,232 字节变为 184,569,024 字节，增量 165,792 字节，约 161.9 KiB（0.09%）。这一差值只反映本次重构，不代表整个调试模块的大小或 Release 体积。
- 使用仓库 JS 驱动分别对 Chromium 和 Rechrom 的测试网页内容执行 `Page.captureScreenshot`，视口均为 540 × 640、DPR 1、滚动位置 0。像素比较有 8,618 个像素不同，集中在文字和按钮区域。这项对照只覆盖被检查的网页，尚未进行上游工具面板的像素对齐。Python 驱动单独验证了求值、截图、录制和快照。
- 本轮未验证 macOS 和 Windows 原生窗口、Wasm SDK 或 Release 性能。

### Chromium 上游交叉核对

**无调试端口的 CDP 验证**　在 Chromium 156.0.8078.79 的独立空白配置下，以 `--remote-debugging-pipe` 启动，经过 Target 域附加页面后发送 Tracing.start、Page.reload 和 Tracing.end。此次先收到 end 的响应，再收到一批 dataCollected（42 个事件）和一次 tracingComplete，未报告丢失。此实验验证 CDP 可以脱离 WebSocket 工作，也说明需要异步回传通道。管道是本次测试使用的传输方式，内置 F12 的宿主绑定路径见第 4 节。

**采集点样本**　在隔离配置的 Linux headless Chromium **156.0.8078.79** 上，用项目 [CDP 驱动](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/tools/browser_drivers.mjs#L280-L318) 的页面会话，按锁定前端的默认类别和 `-*` 过滤录制。此实验只核对事件形状，版本与目标选择均不同于锁定前端的完整启动流程。以上游 154 的调用点作为移植依据。

- 800 × 600，DPR 1，本地 HTTP 页面含 iframe 和 SVG。页面加载后开始录制，重载，再派发鼠标点击。处理函数把元素宽度从 50 px 改成 185 px 后读取 offsetWidth，注册并取消定时器和 rAF，保留各一个回调改变背景和高度。
- 收到 33 批、5,150 个事件，`dataLossOccurred=false`。表中 39 个名字出现了预期的类别和相位，未观察到 DroppedFrame。此处只统计 Chromium 样本。
- click 的 EventDispatch 内依次出现 ScheduleStyleRecalculation、UpdateLayoutTree、InvalidateLayout、Layout。InvalidateLayout 嵌在 UpdateLayoutTree 内，Layout 在样式更新结束后才开始。EventTiming 独立出现 11 对 b/e。应使用 [前端的异步事件规则](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/types/TraceEvents.ts#L2340-L2344) 识别，不要把事件分发耗时直接当作交互延迟。
- 同名 Commit 有两种来源。D 类的同步 X 在主线程，另有 `cc,benchmark,disabled-by-default-devtools.timeline.frame` 的异步 b/e，需单独对齐 [CompositorFrameReporter](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/metrics/compositor_frame_reporter.cc#L1623)。RunTask 除 X 外也观察到 I 和未配对的 B。读入时保留原相位，写出时依据生产端类型和完成状态决定，禁止仅按名字或 dur 判定。

### 实施顺序与通过条件

| 顺序 | 可独立验收的结果 |
|---|---|
| 1. 可选依赖 | 对第 2.4 节四种独立构建和 UI 与远程同时启用的组合检查 `cargo tree -p rechrom_app -e features`，独立编译后检查关掉的二进制无监听、工具资源或 WebKit 依赖。确认默认启动时无监听端口。 |
| 2. tracing | 复用 [已有回归](https://github.com/rechrom/rechrom/blob/a1be7ba0d2f357774a019310881db581a7490322/crates/base/tracing/src/lib.rs#L695) 验证过滤、嵌套、并发快照、满缓冲。针对复合类别、多个消费者竞争、断连、跨 stop 结束和停止时并发写入补边界验证。未录制或未命中时参数闭包执行次数为 0。 |
| 3. 可导入的文件 | 同一页面在固定版本 Chromium 和 Rechrom 各录一次。对比 frame 树、线程角色、请求 ID 链、点击强制布局的嵌套、干净帧不产生 Layout、缓存命中不虚增 Paint、frameSeqId 与 layerTreeId 的关联。在上游面板实际加载文件，能看到正确页面及各轨道，记录缺失字段。 |
| 4. 联机页面 | 在 Rechrom 中挂载真实工具页，验证标签数量不变、停靠尺寸和输入路由、工具页自身排除及关闭后恢复布局。固定前端从真实入口启动，验证附加、录制、重载、停止、导出和断线重连。对相同录制比对下载文件与所有 dataCollected 事件，除包装外一致。正常、空录制和溢出分别验证完成通知及丢失标志。再在相同视口和数据下对比页面截图。 |
| 5. 扩展覆盖 | 按同一格式扩展脚本调用、User Timing、LCP、LayoutShift、失效链、帧流水线与截图等探针。补真实滚动、子树布局、长任务、跨页切换、资源失败和可复现的丢帧场景。每项只有在触发条件、边界、参数和关联均通过时才标记对齐。 |

以上游源码和样本为参照，仍需继续核对未覆盖的字段、生命周期边界和像素结果。
