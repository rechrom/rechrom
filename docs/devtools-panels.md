# Rechrom DevTools 四个面板的实现清单

Elements 要能选中并修改节点，Console 要能展开对象，Network 要能解释请求为何慢，Performance 要能定位一次交互中最耗时的工作。前三个面板直接消费 CDP 查询和事件。只有 Performance 的时间线要求启动录制。

## 同页验证

在 Linux headless、1000 × 640、DPR 1 下，使用本地 HTML、CSS、JS 样例。Chromium 列沿用 156.0.8078.79 的同页基线，Rechrom 列来自本次 iteration 构建。新增的重定向、二进制 fetch、XHR 和会话隔离场景仅在 Rechrom 上验证。

| 操作 | Chromium 基线 | Rechrom 实测 |
|---|---|---|
| 展开 DOM 并选中 h1 | `DOM.requestChildNodes` 触发 `DOM.setChildNodes`，支持高亮和盒模型 | 按需展开并取得盒模型。`Overlay.highlightNode` 的截图差异范围与标题内容框一致，隐藏后像素完全恢复 |
| 把作者规则的字号从 36px 改成 38px | 样例读出 485 项计算值，提交编辑后复查得到 38px | 读出 437 项计算值，按 `styleSheetId` 和范围编辑成功，复查为 38px，返回更新后的源码范围 |
| 执行 `({answer:42})` | 返回预览和对象句柄，展开后读到 42 | 展开后读到 42，嵌套对象可以继续展开，未运行测试 getter。释放或跨会话读取该句柄会失败 |
| 在定时器中抛出错误 | 收到 `Runtime.exceptionThrown` | 收到一次异常事件，Log 未重复报告同一异常 |
| 在标题文字上拾取 | 高亮并跳转到所在元素 | 拾取 ID 与查询得到的 h1 一致，Esc 取消后收到一次通知 |
| 等待 Promise | 求值返回结果或异常详情 | 等待期间另一次求值正常返回。按句柄等待得到 234。拒绝的 Promise 通过 `exceptionDetails` 返回，未重复触发页面异常 |
| 查看 styles.css | 200、6 个响应头、有 timing，能取到正文 | 同样收到 200、6 个响应头，可读正文和部分阶段耗时。未知的 DNS 和连接耗时仍为 -1 |
| 录制导航和点击 | 样式表请求 ID 与 trace 一致，未报告丢失 | 请求 ID 一致，`dataLossOccurred=false`。一次主文档提交只产生一个 `FrameCommittedInBrowser`，片段导航保留原节点 ID |

通过 `/json/list` 发现页面后，页面 WebSocket 验证覆盖 43 种命令，观察到 24 种通知。重定向返回 302，XHR POST 正文与二进制 fetch 响应可以回读。另从 `/json/version` 获取浏览器 WebSocket 地址，经 `Target.getTargets`、`Target.attachToTarget({targetId, flatten:true})` 连接页面，确认响应携带对应的 sessionId，解绑后旧会话无法再求值。

在 Rechrom 内按 F12 打开挂载页，使用本地 CDP 通道检查元素拾取、控制台对象预览、请求详情、本地指标和重载录制。重载录制在主文档加载后自动停止并生成时间线。此操作独立于上述协议脚本。

下文的**已有**指当前路径可完成所述操作，**部分**指仍有字段或行为缺口，**待接**指需要增加实现。各节的验收目标包括后续工作。

## 共同入口与生命周期

```text
devtools/client   面板文档 → 本地 send → CDPBackend ← 可选的宿主 WebSocket
devtools/backend  按目标和会话分发 → agent → 注入的页面操作或 TraceBackend
browser_app       窗口命令与文档队列 → 借用 DOM、样式、脚本等引擎
内核              引擎原生事件 → 按需通知 inspector 或写入 browser_tracing
```

- **目标**　宿主为内置页调用 `get_cdp`，直接附加被检查的标签。远程浏览器连接可用 `Target.getTargets`、`Target.attachToTarget({targetId, flatten:true})`、`Target.detachFromTarget`。当前支持活动页和一个扁平子会话。用 `sessionId` 路由，命令用 `id` 配对。工具页自己的 PageId 仅用于挂载。
- **导航**　`Page.getFrameTree` 提供已提交帧，`Page.getResourceTree` 另列出 Network 观察到的当前 loader 资源。帧提交、分离和主文档的 DOMContentLoaded、load 对应 `frameNavigated`、`frameDetached`、`domContentEventFired`、`loadEventFired`。子帧在首次提交时报告 `frameAttached`。完整导航替换节点和对象句柄。同文档导航触发 `navigatedWithinDocument` 并保留句柄。
- **订阅**　挂载工具页时启用 Runtime、Log、Page、Network、DOM、CSS、Overlay。Runtime 和 Log 各保留最多 100 项，Network 从订阅开始采集。关闭通道释放其录制、订阅和对象组。
- **三类数据**　读当前状态时向对应引擎查询。内容改变时推送增量事件。只有分析历史时写 trace。内核保留真实采集点，协议层负责组装 CDP 数据。未录制且无 Network 订阅时跳过请求记录，避免为普通浏览多保存一份正文。

上游依据　[资源树入口](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/ResourceTreeModel.ts#L56-L80) ｜ [帧树](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/public/devtools_protocol/domains/Page.pdl#L827-L832) ｜ [资源树协议](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/public/devtools_protocol/domains/Page.pdl#L873-L880)

## Elements

**交互目标**　左侧为可展开的 DOM 树和面包屑，右侧为 Styles、Computed 和盒模型。窄停靠区改为上下排列。选中节点要同时更新树、路径和规则，异步返回的旧选择不能覆盖新选择。

| 状态 | 操作与采集位置 | 必要命令与通知 | 关键数据与行为 |
|---|---|---|---|
| 已有 | 文档建立和按需展开 | `DOM.getDocument`、`describeNode`、`requestChildNodes`、`setChildNodes`、`pushNodesByBackendIdsToFrontend`、`querySelector`、`querySelectorAll` | nodeId 在文档内稳定。展开结果只发回请求会话 |
| 部分 | 属性、文本和子节点变更 | `DOM.documentUpdated`、`attributeModified`、`attributeRemoved`、`characterDataModified`、`childNodeInserted`、`childNodeRemoved`、`childNodeCountUpdated` | 已加载分支按父节点、前一兄弟及节点 ID 更新。未知分支和部分文本变更合并刷新 |
| 部分 | 样式匹配和编辑 | `CSS.getMatchedStylesForNode`、`getComputedStyleForNode`、`getStyleSheetText`、`setStyleTexts`、`styleSheetChanged` | 计算值按当前构建注册的长属性枚举，跳过内部、已访问状态和无法序列化的属性。用解析器的 UTF-16 范围定位普通顶层作者规则，一次写一个声明块。嵌套规则、批量修改、伪状态和完整继承链仍待补 |
| 部分 | 命中测试和布局 | `DOM.getNodeForLocation`、`getBoxModel`、`getContentQuads` | 复用主文档命中测试与布局四边形。多片段盒模型取首片段。`Overlay.setInspectMode` 开启鼠标拾取，`inspectNodeRequested` 返回后端节点 ID，Esc 触发 `inspectModeCanceled`。`highlightNode` 和 `hideHighlight` 通过浏览器 UI 高亮内容框。跨帧坐标、滚动中跟踪和触摸拾取仍待补 |
| 部分 | 修改节点 | `DOM.getAttributes`、`setAttributeValue`、`removeAttribute`、`setNodeValue`、`getOuterHTML`、`setOuterHTML`、`removeNode` | 调用 Page 的 DOM 变更入口。双击属性或单一文本，点 + Attribute 添加属性，element.style 编辑行内样式。支持 CSS 选择器查找和路径跳转。撤销和重做待接 |

**验收目标**　从页面点选标题，悬停高亮应随滚动移动。编辑字号后页面与 Computed 要一起变为 38px。另一个脚本改变属性时保持树展开。重载后旧 ID 不得指到新节点。

Rechrom 入口　`devtools/backend/src/agents/{dom,css}.rs`、`crates/browser/browser_app/src/inspector/mod.rs`、`crates/browser/browser/src/page/inspector.rs`。

上游依据　[面板分区](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/elements/ElementsPanel.ts#L240-L299) ｜ [树的更新](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/elements/ElementsTreeOutline.ts#L2019-L2032) ｜ [展开节点](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/DOMModel.ts#L758-L778) ｜ [节点变更](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_dom_agent.cc#L2774-L2875) ｜ [规则匹配](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/CSSModel.ts#L310-L347) ｜ [写样式](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_css_agent.cc#L3081-L3135) ｜ [声明位置](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/public/devtools_protocol/domains/CSS.pdl#L233-L287) ｜ [选取](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_overlay_agent.cc#L1778-L1828)

## Console

**交互目标**　顶部保留上下文选择、清空、日志级别和过滤器。消息行展示来源、值、可展开对象与调用栈。下方提示符保留历史和键盘操作。日志清空、筛选和释放对象是三个不同动作。

| 状态 | 操作与采集位置 | 必要命令与通知 | 关键数据与行为 |
|---|---|---|---|
| 已有 | 主文档求值 | `Runtime.enable`、`evaluate`、`awaitPromise` | 支持 `awaitPromise:true` 和按句柄等待 Promise。文档线程在任务结束后交付结果，会话仍能执行其他命令。每个连接最多等待 64 项。`returnByValue` 支持可 JSON 序列化的对象 |
| 部分 | 控制台和浏览器日志 | `Runtime.consoleAPICalled`、`Log.enable`、`entryAdded` | 保留参数类型和时间。`console.log` 的对象参数提供最多 5 个属性的快照。求值结果支持交互展开。支持分组、级别和文本过滤、保留日志 |
| 部分 | 脚本上下文和未捕获异常 | `Runtime.executionContextCreated`、`executionContextDestroyed`、`executionContextsCleared`、`exceptionThrown` | 连接时发送当前上下文。脚本错误带可得的来源、行列和 QuickJS 栈帧，去掉重复的 JS 错误日志。Worker、隔离世界和子帧求值待接 |
| 部分 | 对象展开 | `Runtime.evaluate`、`getProperties`、`releaseObject`、`releaseObjectGroup` | 对象绑定会话和文档，每文档最多 1024 个。预览前 5 个自有可枚举字符串属性，单次展开最多 512 个。跳过 getter，拒绝 Proxy 展开。完整原型链仍待接 |
| 已有 | 清空消息 | `Runtime.discardConsoleEntries`、`Log.clear` | 工具页同时释放 console 对象组，旧消息不会在重新连接时回放 |

**验收目标**　输入对象后展开看到 answer 为 42。定时器报错只显示一次且可定位来源。切换文档后旧对象失效。清空后重新附加不会回放已清空的消息。

Rechrom 入口　`devtools/backend/src/agents/runtime.rs`、`devtools/backend/src/probes.rs`、`crates/browser/browser_app/src/inspector/runtime.rs` 和 `page_runtime.rs`。

上游依据　[输入区和列表](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/console/ConsoleView.ts#L538-L621) ｜ [消息模型](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/ConsoleModel.ts#L110-L161) ｜ [求值参数](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/RuntimeModel.ts#L639-L658) ｜ [展开属性](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/RemoteObject.ts#L391-L427) ｜ [异常和日志](https://github.com/v8/v8/blob/96550751177dbdb761b1708431616374148bc0eb/src/inspector/v8-console-message.cc#L318-L409) ｜ [句柄管理](https://github.com/v8/v8/blob/96550751177dbdb761b1708431616374148bc0eb/src/inspector/v8-runtime-agent-impl.cc#L577-L656) ｜ [诊断消息](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_log_agent.cc#L114-L141)

## Network

**交互目标**　列表显示名称、状态、类型、发起者、大小、耗时和 Waterfall。选中请求后并排或上下展示 Headers、Payload、Preview、Response、Initiator、Timing。只在有相应数据时呈现内容。

| 状态 | 操作与采集位置 | 必要命令与通知 | 关键数据与行为 |
|---|---|---|---|
| 已有 | 启用监听、刷新、结束与失败 | `Network.enable`、`disable`、`Page.reload`。事件依次为 `requestWillBeSent` → `responseReceived` → `dataReceived` → `loadingFinished`，失败走 `loadingFailed` | 用 `requestId` 关联请求和 trace。取消、无正文和早期失败允许省略中间事件。HTTP 404 是响应，不能一概当作传输失败 |
| 部分 | 请求、重定向、响应 | `requestWillBeSent`、`responseReceived` | 传递 frameId、loaderId、可见请求头及原始响应头。转发最终响应中的重定向链，复用 requestId。逐跳头、独立时钟、完整 initiator 和缓存命中仍待补 |
| 部分 | 耗时和大小 | `response.timing`、`dataReceived`、`loadingFinished` | 传输层提供发送开始和响应头到达时间。未知 DNS、TLS 等阶段用 -1。按实际交付分块统计解码长度，结束长度优先读取 Content-Length，缺失时回退到正文长度。尚无完整线上字节计数 |
| 已有 | 受限正文缓存 | `Network.getRequestPostData`、`getResponseBody` | 每个目标最多 256 条、8 MiB，单个响应 1 MiB、请求 64 KiB。只保存加载器直接提供的上传字节。UTF-8 文本直接返回，二进制使用 Base64。超限返回错误，最后一个 Network 订阅释放缓存 |
| 部分 | 工具栏的网络控制 | `Network.setCacheDisabled`、`setBypassServiceWorker` 等按引擎能力接入 | 已有暂停与继续、保留日志、资源类型和反向过滤、列排序、概览、请求详情。支持 `method:`、`status-code:`、`mime-type:` 和 `is:running`。缓存、限速和绕过 Service Worker 仍待接 |

**验收目标**　重载外部 CSS 和 JS，状态与总耗时立即可见。选中样式表能看真实头和正文，不多发请求。再分别检查重定向、缓存、传输失败与取消。与录制同时开启时，两处 ID 一致，单开 Network 也能采集。

Rechrom 入口　`crates/browser/browser/src/browser_context/network.rs`、`crates/browser/browser_app/src/inspector/network.rs`、`devtools/backend/src/agents/network.rs`。

上游依据　[面板分区](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/network/NetworkPanel.ts#L297-L334) ｜ [分段瀑布](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/network/NetworkWaterfallColumn.ts#L580-L627) ｜ [请求详情](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/network/NetworkItemView.ts#L173-L241) ｜ [重定向](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/NetworkManager.ts#L970-L1026) ｜ [响应和数据块](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/inspector/inspector_network_agent.cc#L1623-L1788) ｜ [额外头信息](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/protocol/network_handler.cc#L3987-L4045) ｜ [阶段时间](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/public/devtools_protocol/domains/Network.pdl#L111-L167) ｜ [传输字段](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/public/devtools_protocol/domains/Network.pdl#L1245-L1256) ｜ [正文](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/core/sdk/NetworkManager.ts#L356-L376)

## Performance

**交互目标**　上方为录制控制和概览，中央为 Network、Frames、Main 与线程轨道，底部为选中区间的 Summary、Bottom-up、Call tree、Event log。选择、拖动和缩放在同一时间范围内联动。

| 状态 | 操作与采集位置 | 必要协议或 trace 事件 | 关键数据与行为 |
|---|---|---|---|
| 已有 | 录制、停止与排空 | `Tracing.start` 选择 `ReportEvents` 和 `recordUntilFull`。按需 `Page.reload`，接收 `Tracing.bufferUsage`、发送 `Tracing.end`、收集 `Tracing.dataCollected.value`，以 `Tracing.tracingComplete` 结束 | Reload & record 在启动成功后导航，主文档 load 后等待 1.5 秒再停止，期间可手动结束。批次可能跨线程和区间，保留到完成并检查 `dataLossOccurred`。普通录制无需 `Performance.snapshot` |
| 已有 | 任务、脚本和导航 | `thread_name`、`TracingStartedInBrowser`、`FrameCommittedInBrowser`、`navigationStart`、`RunTask`、`ParseHTML`、`EvaluateScript`、`FunctionCall`、`RunMicrotasks`、`EventDispatch` | 按 pid 和 tid 分轨，保留区间、参数和异步端点。函数级采样和完整调用栈仍有缺口 |
| 部分 | 样式失效到帧提交、激活和绘制 | `UpdateLayoutTree`、`Layout`、`PrePaint`、`Paint`、`Layerize`、`RasterTask`、`BeginFrame`、`Commit`、`ActivateLayerTree`、`DrawFrame` | 按源帧、合成帧及各自的标识关联。文档 frame ID 不等于 BeginFrame 序号。缺少判定信号时不能把未绘制的一帧标为 `DroppedFrame` |
| 部分 | 加载、首绘与交互 | `ResourceSendRequest`、`ResourceReceiveResponse`、`ResourceReceivedData`、`ResourceFinish`、`firstPaint`、`firstContentfulPaint`、`EventTiming` | 录制内的 Network 轨道从 trace 重建，离线也能看。按请求 ID 关联资源，按异步 ID 配对交互端点。保留输入到呈现的时间关系 |
| 部分 | 页面体验和诊断 | `largestContentfulPaint::Candidate`、`LayoutShift` | 在候选内容真正呈现、布局偏移计分时采集。录制后从事件重建 LCP、FCP、布局偏移、网络请求和帧区间。Profile、ProfileChunk、内存和截图轨道尚未接入 |

**本地指标**　首次打开 Performance 时调用 `PerformanceTimeline.enable`，订阅 `largest-contentful-paint` 和 `layout-shift`，空列表取消订阅。窗口复用 PerformanceObserver 所用的条目，先回放缓冲区，再通知新条目。`PerformanceTimeline.timelineEventAdded` 的时间为 Unix 秒。`Performance.getMetrics` 提供 Timestamp、NavigationStart、Nodes、Frames。另有 Rechrom 指标 TimeOrigin，单位为 Unix 秒，用于计算 LCP 相对时间。CLS 排除最近有输入的偏移，取相邻间隔小于 1 秒且总长小于 5 秒的窗口中的最大累计值。本地指标无需启动 Tracing。

**客户端**　消费 M、X、I、i、R 和异步 b/e。按线程和起止时间构建嵌套区间。缩放后先裁剪区间，再扣除直接子区间的时间。Summary、Bottom-up、Call tree 和 Event log 使用同一选区。交互单独分轨，跨线程累计时间可大于选区长度。事件列表一次显示前 300 条，点击事件查看参数。尚未支持加载外部 B/E 文件。

**验收目标**　重载并点一次按钮，选择一个实际事件，能看到它的线程、起止、时长、调用关系和对应帧。缩放到同一选区后 Summary 和 Call tree 使用相同范围。资源条可通过请求 ID 关联。同一份离线 trace 也能重建主轨道。

Rechrom 入口　`devtools/backend/src/agents/tracing.rs`、`crates/browser/browser_app/src/inspector/tracing.rs`、`crates/base/tracing/src/timeline.rs`。逐点对照见[时间线映射第 5 节](devtools-tracing.md#5-采集点映射)。此前两份 Rechrom 录制合计观察到清单中 39/40 个事件名。这项统计没有检验全部字段、时序或面板兼容性。

上游依据　[录制策略](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/timeline/TimelineController.ts#L207-L244) ｜ [录制参数](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/services/tracing/TracingManager.ts#L74-L106) ｜ [启动录制](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/devtools/protocol/tracing_handler.cc#L850-L879) ｜ [主帧](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/handlers/MetaHandler.ts#L201-L236) ｜ [任务树](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/handlers/RendererHandler.ts#L305-L355) ｜ [资源](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/handlers/NetworkRequestsHandler.ts#L150-L175) ｜ [交互](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/handlers/UserInteractionsHandler.ts#L84-L114) ｜ [采样](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/models/trace/handlers/SamplesHandler.ts#L181-L216) ｜ [火焰图](https://github.com/ChromeDevTools/devtools-frontend/blob/843cc0298b46117caf45fd01c0cef17eae26f1fe/front_end/panels/timeline/TimelineFlameChartDataProvider.ts#L482-L516)

## 后续工作

1. 继续对照 Chromium 的工具栏、侧边栏和停靠尺寸。
2. 验证跨文档及子帧切换、长列表、搜索、键盘焦点和失效句柄。
3. 继续补齐跨帧拾取、样式批量写入、Console 日志对象句柄、网络控制、INP 和独立 CPU 采样。
4. **以交互结果验收**。固定页面、停靠宽度、缩放和主题，先对比能否完成同一操作，再对照 Chromium 的布局、行高、文字截断、选中状态和键盘行为。将截图差异与协议缺字段分开记录。此清单针对这四个面板，直接加载上游整个前端还需要更多域和目标管理能力。

**时间单位**　Network 的 `timestamp` 为单调秒，`wallTime` 为 Unix 秒，`timing.requestTime` 为基准秒，其余阶段通常是相对毫秒。Runtime 和 Log 的时间戳是 Unix 毫秒，trace 的 `ts/dur` 是微秒。当前 Network 使用独立的本地时钟原点，跨面板先用身份关联，不能直接相减。

**参考版本**　源码以 [Chromium 154 6c1d401](https://github.com/chromium/chromium/tree/6c1d401fcca5e1b0030563a90c2f2bba168e0c15) 及其 DEPS 固定的 [DevTools frontend 843cc02](https://github.com/ChromeDevTools/devtools-frontend/tree/843cc0298b46117caf45fd01c0cef17eae26f1fe) 和 [V8 9655075](https://github.com/v8/v8/tree/96550751177dbdb761b1708431616374148bc0eb) 为准。浏览器实测使用本机 Chromium 156。只核对了上述场景，未进行 Chromium DevTools 前端像素验收。
