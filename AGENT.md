# MaperLur Agent Blueprint

本文档是 MaperLur 后续开发的项目蓝图。以后无论由人还是 agent 推进，都应优先遵循这里的目标、路线和约束；README、ROADMAP 和 docs 负责展开细节，但不能把项目方向改成更小或更容易的目标。

## 项目北极星

MaperLur 的最终目标是做成一个开源、免费、可长期维护的 Windows 多座席软件，目标体验可参考成熟多座席产品，但实现、构建和运行不得依赖任何付费产品：

- 一台 Windows 电脑可以被多个人同时使用。
- 每个人有独立的显示器、键盘、鼠标、音频设备和 Windows 用户/会话。
- 两个或多个用户互不干扰，互不抢焦点，互不共享输入。
- 最终需要支持高性能场景，包括多用户同时游戏、GPU/编码器/音频/控制器等资源共用。
- 项目必须功能明确、无无用功能，代码优雅易读，模块化、可测试、可维护。

核心方向：不要把“两个窗口”当成目标。用户明确要求的是原生双显示器、双外设、双 Windows 用户/会话和底层隔离。ASTER 只能作为静态能力边界研究材料，不得成为运行时、可选后端、库、服务、部署依赖或许可前提；MaperLur 必须在没有 ASTER 安装/许可时独立工作。

## 当前真实状态

当前项目仍处在实验和准备阶段，不是完整多座席产品。

已实现的基础能力：

- Rust workspace：`maperlur-core`、`maperlur-gui`、`maperlur-agent`、`maperlur-service`、`maperlur-seat-host`。
- Windows 设备扫描：Raw Input 键盘、鼠标、HID，显示器，音频设备。
- GUI 座席管理：座席、外设、显示器、音频、启动命令、Windows 用户字段。
- 中文 GUI 字体和部分中文文案维护。
- 输入设备识别：设备触发闪烁、最近触发列表、单座席采集键鼠、双座席顺序采集键鼠。
- 原生双座席诊断：双显示器、双 ready 座席、双 Windows 用户、双 WTS 会话；RDS/TermService/RDP/防火墙仅作为可选远程路线单独预检。
- 输入过滤路线：结构化键鼠策略、Interception/自研 KMDF 能力探测、service broker、GUI 隔离向导；HidHide 仅保留为手柄/HID 研究和负能力检测，不能声称支持键盘/鼠标隔离。
- Interception 已具备只读控制设备清单、Raw Input 一对一映射、250–10000 ms 抑制/原路回注 loopback；所有执行都要求绝对 DLL、显式确认恢复输入、短时 hold、清理保护和事件日志。
- 已实现首条跨会话输入原型链：session-0 broker 捕获映射设备，使用版本化命名管道包发送给目标 Windows 会话内的 seat-host，目标 `SendInput` 成功并返回序列号匹配 ACK 后才抑制原始事件；连接、解码、UIPI、注入或 ACK 失败时回注原始事件。
- seat-host 和 broker 双向校验命名管道端点的 Windows session id；服务端拒绝远程客户端并只接受 session 0 客户端。已通过 Windows 本机建管道/连接/session-id 冒烟测试。当前仍是原型，生产版本还需要显式 logon-SID DACL 和服务身份认证。
- LocalSystem session launcher 和输入 router 均有独立、按需启动的 SCM 服务骨架及 install/start/query/delete dry-run；不会静默创建服务、安装驱动或修改 Windows 策略。
- 双座席诊断已将 Windows Home 的 RDP Host 限制限定为“可选 RDP 路线阻塞”，不会再错误阻塞未来原生本地多座席路线。
- 会话证据已拆分为“可在已登录会话中启动进程”和“已有可见交互工作位”：Disconnected 会话只能在显式 `--allow-disconnected-staging` 下做进程暂存，不能通过原生双座席最终门槛，输入路由也会拒绝向不可见会话注入。
- 已加入 Parsec VDD 后台控制器：默认命令只读查询现有驱动；只有显式 `--execute --hold`/`--hold-ms` 才创建虚拟屏并每 50 ms 保活，进程停止时自动移除。它不安装或启用驱动，也不自动修改 Windows 扩展桌面拓扑。
- 已加入 Windows CCD 显示拓扑计划器：默认 `display-topology` 只运行 `QueryDisplayConfig` 与非修改性的 `SDC_VALIDATE`，输出活动源矩形并识别 Parsec/`PSCCDD0`。临时扩展和数据库回滚是各自独立的双重显式确认操作；apply 前在内存中捕获活动 CCD 路径/模式，最长等待 5 秒形成两个非重叠矩形，验证失败时先用 supplied config 精确恢复，失败才回退 CCD 数据库。
- `two-seat-plan`（旧 `aster-plan` 兼容别名）已接入同一份 CCD 证据：当 Parsec 目标存在但仍镜像/重叠时，不再笼统要求新接物理显示器，而是推荐后台只读 `maperlur-service display-topology --json`，并明确真实 extend 只能在前台游戏/录制停止且操作员批准后执行。JSON 同时携带完整 change plan 与探测错误字段。
- 新增厂商无关的 `native-workplace-plan`：固定报告 `open_source_only=true`、`external_paid_backend_used=false`、`windows_home_rdp_host_required=false`，把显示 fabric、驱动 ABI/工具链、第二交互会话、`WinSta0\\default`、会话显示绑定、输入隔离和 session launcher 分阶段输出。旧 `aster-*` 名称只是 MaperLur 自研规划代码的兼容别名，主入口改为 `two-seat-*`/`native-workplace-plan`，不会调用 ASTER。
- 已定义 MaperLur 自研 workplace ABI v1：固定 24 字节请求头/能力响应、7 个有界操作、LocalSystem/管理员控制设备 ACL、凭据禁止进入驱动、broker 负责认证/会话生命周期、内核负责显示/输入执行边界。Rust 与 C 头有同步测试。
- 已加入 `drivers/maperlur-workplace` 惰性 KMDF 源码工程：当前只实现 `QueryCapabilities`，其余 prepare/attach/activate/deactivate/destroy 一律返回 `STATUS_NOT_IMPLEMENTED`；显式构建脚本不会自动下载工具，也不会安装/加载驱动。
- 已实现无凭据 native-workplace broker 状态机/结构化 contract：拒绝 session 0、目标用户不匹配、非 `WinSta0\\default`、跨 session 绑定和缺少 display/input 绑定的激活；失败后必须 reset 才能复用。它目前只约束流程，不会冒充已实现的第二会话创建器。
- 文档：RDS 参考、HidHide 设置、隔离实验、GUI 中文维护。

2026-07-13 本机只读证据：

- 系统为 Windows Home，当前进程/管理员桌面在 session 1；session 0 只有服务，没有第二个可交互用户会话。
- 已配置 `Administrator` 与 `laper` 两个座席用户，但只有 `Administrator` 有活动 Console 会话。
- 本机已安装并启动 Parsec Virtual Display Adapter 0.45.0.0；`maperlur-service parsec-vdd` 已实测打开控制通道并返回 minor 45。
- 用户指定的 EasyVirtualDisplay 0.1.1 已显式创建 `PSCCDD0 #0`。后台 CCD 查询读到 433 条候选路径，归一化后有两个 available/active 目标：物理 `DISPLAY1`（165.014 Hz）和 ParsecVDA `DISPLAY22`（60 Hz）；但两者源矩形均为 `(0,0) 1920x1080`，属于镜像/重叠，`EnumDisplayMonitors` 仍只暴露一个桌面矩形。`SDC_VALIDATE|SDC_TOPOLOGY_EXTEND` 已只读验证通过，临时扩展计划 ready，但用户游戏期间没有执行 apply/rollback；Seat 2 仍不能计为可用扩展工作位。
- 最新后台双座席 plan JSON 实测完成 2/10 阶段、0 个 ready seat：Seat 2 配置仍是已失效的 `DISPLAY2`，实际 Parsec 源为 `DISPLAY22`；`laper` 账户 enabled 但没有匹配会话。推荐动作已变为 `PrepareDisplayTopology`/只读 topology 查询，没有启动窗口、会话或显示变更。
- 最新 `display-topology --json` 只读实测成功捕获当前精确恢复点：2 条 active path、6 条 mode；当前仍是 2 个 active target、1 个唯一源矩形且 `ready_for_temporary_extend=true`。捕获过程没有调用 `SDC_APPLY`，也没有执行恢复。
- 最新 `native-workplace-plan --json` 后台实测：路线为 `maperlur_native_local`，2 个 enabled seat、2 个不同配置用户、1 个 logged-on/interactive 用户会话；CCD 为 2 个 active target 但仅 1 个唯一矩形；原生实验明确为 `false`，没有启动窗口、切换用户或改变显示。
- 本机有 Windows SDK 10.0.26100.0、VS 2026 MSBuild/MSVC 和 SignTool，但没有 WDK kernel headers/libs、KMDF headers 或 Inf2Cat。官方 WDK NuGet 工程已按 `10.0.28000.1839` 建好；完整构建准确失败于 `MSB8020 WindowsKernelModeDriver10.0` 缺失。Windows 游戏模式把低优先级 BITS 依赖下载暂停在 0 字节，未绕过为全速下载。共享 C ABI 已用 MSVC `/W4 /WX` 编译通过；没有生成、签名、安装、加载或启动 `.sys`。
- 本轮 native-workplace、显示拓扑和既有功能回归已通过 `cargo test --workspace` 共 191 项测试、`cargo check --workspace`、agent/GUI/service 构建、MSVC C ABI `/W4 /WX` 编译与 `git diff --check`。完整 Rust 回归以单并发、低优先级运行，未启动 GUI 或抢占前台。
- `laper` 账户已启用，但当前仍只有 `Administrator` 的 active Console session 1；没有第二个可交互用户会话。用户游戏期间不得抢焦点、切换用户或修改显示拓扑，后续验证必须在后台或第二虚拟屏中进行。
- 未检测到 Interception 控制设备，测试 DLL 不存在，四个座席键鼠尚无唯一映射。
- `interception-route --dry-run --json` 同时正确报告显示、会话、设备映射、DLL、恢复输入和 session-0 服务上下文阻塞；输入 router 的四个 SCM 生命周期命令均只打印 dry-run，没有修改系统。

尚未实现：

- 真正两个 Windows 用户同时在两个显示器上独立登录和使用。
- 真实硬件上已验证的 OS 级键鼠隔离。
- 真实双用户会话上的每座席独立系统鼠标/键盘注入证据；代码链已存在，但本机前置条件不满足，不能声称完成。
- 每座席真实音频路由。
- GPU/GPU-P/编码器/游戏级性能路径。
- 自研签名 HID/KMDF 过滤驱动。
- 可构建/签名但默认不安装的 `MaperLurWorkplace.sys`；当前只有通过 Rust/MSVC ABI 验证的源代码骨架。
- 能让第二个 Windows 用户取得独立 session id 和系统创建的交互 `WinSta0\\default` 的原生 broker/session-manager；Credential Provider 只能收集/序列化凭据，不等于该能力。
- 成熟安装器、权限提升、服务生命周期和升级流程。

## 实现路线

### 1. 不重复造轮子

实现功能前先查找可复用开源实现和官方文档，尤其是：

- 输入过滤：Interception、Windows 键盘/鼠标类过滤驱动、HID/Raw Input/SetupAPI/WDK；HidHide 官方明确不支持隐藏键盘和鼠标，只能作为手柄等受支持设备的参考。
- 多会话/RDS：RDP Wrapper、SuperRDP、DuoStream/Duo、Windows WTS API。
- GPU/游戏：Hyper-V GPU-P、Parsec/Sunshine/Moonlight 类 streaming 路线、WDDM/编码器能力。
- 音频：WASAPI/MMDevice。

必须优先使用官方文档、项目源码和已知开源实现进行验证。不能凭记忆把高风险系统行为写死。

### 2. 先打通最小真实体验

短期体验目标不是“两个窗口”，而是：

1. 检测可真正截获并阻断键盘/鼠标的后端；短期评估 Interception，长期优先签名 MaperLur KMDF 键鼠过滤驱动。
2. GUI 采集两套真实键鼠。
3. 生成输入隔离向导，确认后端能力、设备映射和回退条件。
4. `过滤观察` 检查 Raw Input 路由。
5. 只有在 Interception 或签名 MaperLur 键鼠过滤后端真实可用时，才允许做短时底层输入隔离实验；HidHide 不得用于该键鼠实验。
6. 记录实验结果，明确哪些设备/API/场景有效。

这条路径必须保持可回退、短时、显式触发。不能静默安装驱动，不能静默改系统策略。

### 3. 原生双座席路线必须围绕真实 Windows 用户/会话

MaperLur 原生路线的基本条件：

- 至少两个物理显示器或两个可用显示矩形。
- 至少两个 enabled + ready 座席。
- 每个座席有一套键盘/鼠标/显示器/音频/启动命令。
- 每个座席绑定不同 Windows 用户。
- 至少两个 active/connected Windows 会话。
- 本机原生 workplace 路线不要求 RDP Host；Windows Home 的 RDP Host 缺失只能阻塞可选 RDP 路线，不能替代原生 broker/driver 能力判断。
- 若选择远程/虚拟化路线，宿主必须属于受支持的并发会话路线：正确授权和配置的 Windows Server RDS、Azure Virtual Desktop multi-session，或每座席独立且正确授权的 Windows VM；Windows Home/普通客户端版不得通过补丁绕过并发限制。

第二桌面必须属于第二个 Windows 用户。不要把同一用户会话里的两个普通窗口包装成最终方案。

### 4. 分阶段推进

推荐阶段：

- Phase 0：设备发现与 GUI 管理。
- Phase 1：用户态输入路由和可视化验证。
- Phase 1.5：seat host surface，只作为过渡实验，不作为最终目标。
- Phase 2：service 拥有配置、热插拔、生命周期、日志和特权边界。
- Phase 3：隔离实验矩阵，比较 HID filter、RDS/session、VM/streaming、Win32 desktop boundary。
- Phase 4：游戏级路线，覆盖 GPU、编码器、控制器、全屏模式、反作弊、延迟和音频。

每个阶段都要明确“已实现”“仅原型”“不可声称完成”的边界。

## 技术架构约束

- 高效率语言优先：核心、服务和 GUI 继续以 Rust 为主。
- `maperlur-core` 放纯模型、计划、检测、策略生成和可测试逻辑。
- `maperlur-gui` 只做管理界面和显式用户操作入口，不拥有长期特权状态。
- `maperlur-agent` 提供 CLI 诊断、实验和 JSON 输出。
- `maperlur-service` 逐步成为特权 owner：配置、热插拔、键鼠过滤 broker、session launcher、日志、IPC。
- `maperlur-seat-host` 是实验 surface，不得被描述为最终原生多座席隔离。
- 新功能优先做结构化模型和 JSON 输出，再接 GUI 文案。
- 可测试逻辑尽量放在 core，不要藏在 GUI 回调里。
- 重要诊断必须 CLI 和 GUI 都能触达。

## 安全和系统边界

这些操作必须显式、可见、可撤回，不能静默执行：

- 安装或启用驱动。
- 修改 HidHide 持久配置。
- 修改 RDS/RDP、防火墙、组策略、注册表。
- 创建/启动/删除 Windows 服务。
- GPU-P、Hyper-V、虚拟化、固件、显示驱动相关改动。

HidHide 如用于受支持的手柄/HID 研究，必须优先使用 session blacklist owner 模式，避免修改用户永久配置；但它不得被标记为键盘/鼠标隔离后端。键鼠执行路径应有 dry-run、短时 hold、日志、紧急回退和清晰错误。

项目不能承诺绕过 Windows 授权、RDS 限制、反作弊、DRM 或厂商策略。涉及 RDS、多会话、GPU、反作弊时必须明确合法性和兼容性风险。

## GUI 体验约束

- GUI 要面向管理员实际配置，不做营销页。
- 优先让用户完成真实流程：安装/检测后端、采集两套键鼠、绑定显示器、绑定 Windows 用户、检查会话、短时隔离实验。
- 设备识别必须直观：触发设备闪烁、最近触发列表、采集流程可见。
- 中文界面必须可读，不能出现乱码；中文文案尽量集中在 `gui_text` 等可测试模块。
- 对驱动/服务/RDS/GPU 等危险动作，GUI 只能提供显式按钮和说明，不自动静默执行。

## 文档和可维护性约束

- 任何新增系统级能力都要同步更新 README、ROADMAP 或 docs。
- 每次推进都必须维护本文件：把新完成且有证据的能力写入“当前真实状态”，保留未完成边界，并按新的真实阻塞调整“当前优先级”；不能让 `AGENT.md` 落后于代码、测试或本机实验结果。
- 新实验要记录目标、命令、预期、实际、风险和回退方式。
- 不能删除或弱化“尚未实现”的说明来制造完成感。
- 不能把过渡实现包装成最终实现。
- 重要引用要保留来源链接，例如 HidHide、RDS/RDP 相关开源项目和官方文档。

## 验证要求

每次推进后尽量运行与改动相关的命令：

```powershell
cargo fmt --all
cargo test -p maperlur-core -- --nocapture
cargo test -p maperlur-gui -- --nocapture
cargo test -p maperlur-agent -- --nocapture
cargo test -p maperlur-service -- --nocapture
cargo check -p maperlur-gui
cargo build -p maperlur-agent -p maperlur-gui -p maperlur-service
git diff --check
```

按改动范围选择最相关子集。涉及原生双座席/session 路线时优先运行：

```powershell
maperlur-agent native-workplace-plan
maperlur-agent native-workplace-plan --json
maperlur-agent two-seat-plan --json
maperlur-agent two-seat-setup --dry-run
maperlur-agent rds-diagnostics
maperlur-agent rdp-login-plan --route windows-server-rds --target HOST --user USER --json
maperlur-agent sessions
```

涉及输入隔离时优先运行：

```powershell
maperlur-agent input-filter-guide
maperlur-agent input-baseline-check
maperlur-agent hidhide-status
maperlur-agent input-filter-plan
maperlur-agent interception-inventory --json
maperlur-agent interception-mapping --json
maperlur-agent input-filter-apply --backend hidhide --dry-run
maperlur-service input-filter-broker --dry-run --observe-ms 5000
maperlur-service input-filter-broker --dry-run --observe-ms 5000 --observation-output .\input-routing-observation.json
maperlur-agent input-baseline-check --observation .\input-routing-observation.json
maperlur-agent input-routing-observation --path .\input-routing-observation.json
maperlur-agent experiment-log import-input-routing --observation .\input-routing-observation.json --create
```

## 当前优先级

1. 在用户继续前台游戏期间只推进后台源码：完善 `MaperLurWorkplace` 的 `QueryCapabilities` 惰性驱动、ABI 验证和无凭据 broker 状态机，不做显示 apply/rollback、用户切换、服务/驱动安装或抢焦点。Windows 游戏模式暂停依赖下载时不得绕过；等空闲窗口再用官方 WDK NuGet 恢复依赖并只构建/检查 `.sys`，仍不安装加载。
2. 优先打通 MaperLur 原生“第二本地登录工作位”：broker 负责受支持的 Winlogon/LSA 登录边界和 session 生命周期，驱动只接收 session/workplace/display/input 标识；明确在 Windows Home 上创建/激活第二个本地交互会话、独立系统 `WinSta0\\default` 和显示输出所需边界。不得依赖 ASTER、退回 RDPWrap、两个普通窗口或同一会话双窗口。
3. 用户停止前台游戏并明确允许显示变更后，执行一次有自动回滚保护的临时 extend，验证物理 `DISPLAY1` 与 Parsec `DISPLAY22` 形成两个非重叠活动源矩形；成功后让设备扫描和 Seat 2 配置采用实际 `DISPLAY22`。在此之前只允许后台 query/validate。
4. 完成可安全验证的最小双用户环境：在第二个非重叠显示矩形可用后，让 `Administrator` 与 `laper` 同时出现为两个真实登录会话；Disconnected 只计为进程暂存证据，只有各自可见交互工作位才计为完成。随后由 session launcher 把两个 seat-host 放进各自目标会话。人工登录/凭据缺口必须明确报告，不得伪造通过。
5. 在用户显式批准安装/启用 Interception 且有独立恢复输入后，用 GUI `Capture 2 seats` 采集两套真实键鼠，跑 `interception-inventory`、`interception-mapping`、短时 loopback，再执行 session-0 `interception-route`，记录每座席 ACK、回退和交叉输入证据。
6. 加固跨会话输入原型：显式 logon-SID/System 命名管道 DACL、服务身份认证、服务停止取消、设备热插拔/断线重连、目标 seat-host 崩溃回退和结构化实验日志；继续签名 MaperLur KMDF 键鼠过滤/虚拟输入长期路线。双会话、双显示和双键鼠隔离有真实证据后，再进入音频、焦点/剪贴板/进程边界及 GPU/游戏兼容性。

## 完成标准

只有当以下条件被当前代码和实测证据证明时，才可以声称项目达成核心目标：

- 至少两个 Windows 用户可同时登录并各自拥有可见桌面。
- 至少两个显示器分别绑定到不同座席。
- 每个座席的键盘/鼠标只影响自己的用户/会话。
- 用户之间不抢焦点、不共享输入、不互相干扰。
- 音频、进程、窗口、剪贴板等边界有明确策略或验证结果。
- 对游戏场景有 GPU、输入 API、全屏、编码器、音频、控制器、反作弊兼容性验证。
- 安装、卸载、服务、驱动、日志、错误恢复、文档完整。

在此之前，只能称为原型、实验、准备度检查或短时隔离验证。
