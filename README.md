# MyBatis SQL Log for OpenIDEA

一个独立的 OpenIDEA 社区插件。监听 Run / Debug 中的 MyBatis 日志，配对 Preparing 与 Parameters，在独立面板里显示还原后的 SQL。

版本 1.1.0，面向 OpenIDEA 0.1.64，使用插件 API 1.27 和 Rust SDK 构建。

![用示例日志渲染的 SQL 面板](preview.png)

## 安装与使用

1. 从 [GitHub Releases](https://github.com/heroWh/openidea-mybatis-log/releases) 下载签名安装包。进入设置 → 插件 → 齿轮菜单 → 从插件包文件安装（Install Plugin from Package File…），选择 `discovery.mybatis-log-1.1.0.oiplugin`，无需解压。自行运行 build.py 生成的是未签名包。升级时确认新增的 storage 权限，用于记住每个项目的启用状态。
2. 在受信任的项目里，**右键代码编辑器 → MyBatis Log Plugin · 启用 / 停用**。首次默认停用，启用后自动打开底部 MyBatis Log 面板。在面板内右键可以再次启停。工具 → MyBatis Log Plugin 可直接启用并打开。
3. 安装或升级后请重新启动应用的 Run / Debug 配置。原控制台保留完整输出，单击工具栏上的插件图标可切换监听。单击插件加下划线的 Parameters: 可启用并打开面板。启用前已经输出的日志需手动粘贴还原。普通终端启动的进程不在监听范围内。
4. 绿色注释显示序号和 Preparing 行的原日志前缀，红色显示填好参数的 SQL。左侧工具栏提供启停、字号和颜色设置、上一条和下一条、自动换行、跟随最新日志、格式化和清空。Ctrl+F 可筛选。右键可复制当前语句或按顺序复制筛选结果。
5. 点击可识别的 Mapper 方法名可跳转到同名 XML 语句或 Java 接口。多个候选、方法重载、动态生成的方法和不同文件名的 XML 可能无法唯一定位。

**快速试用**  打开源码包里的 `sample.log`，选中前两行，右键选“还原选中的 MyBatis 日志”，或在 SQL 面板中粘贴这两行。结果应包含 `genre = 'history'`。手动导入不改变实时监听开关。

OpenIDEA 0.1.64 的 Run / Debug 原始输出区使用固定右键菜单，插件开关位于工具栏、编辑器和插件面板。

## Spring Boot 开发环境

若控制台已有 Preparing 和 Parameters，保持现有配置即可。若应用使用 SLF4J，在本地开发配置中为实际 Mapper 包开启 DEBUG。例如在 application-dev.yml 中合并以下配置，并确认应用启用了 dev 环境。

```yaml
logging:
  level:
    com.example.mapper: DEBUG
```

将 com.example.mapper 替换为实际包名或 XML namespace 对应的前缀。MyBatis-Plus 输出相同日志格式时也能解析。若应用使用自定义日志格式，建议保留线程名和 Logger 名，使用固定前缀，时间戳放在行首。只写入文件或关闭 SQL 日志时请用手动导入。

## 数据、权限与边界

- run.output 用于接收 Run 和 Debug 输出，editor.read 用于读取手动选择的日志，storage 仅保存项目监听开关，project.read 用于区分项目和定位 Mapper，clipboard 用于用户点击复制时写剪贴板。插件不申请读取剪贴板、联网、执行程序或写项目文件的权限。
- SQL 会带有明文参数。请使用开发数据，分享前检查敏感信息。插件本身不把日志写入磁盘，不连接数据库，也不自动执行语句。宿主的 Output 和系统剪贴板按各自设置管理。
- 面板按项目在内存保存最近 300 条或约 512 KiB 的预览，两者先到为准。最多缓存 6 个项目，每个项目 8 条输出流。宿主回收空闲实例后历史可能重置。暂停后不补录，清空会同时清除当前项目的面板记录和插件的 Output 文本。
- 仅按一次 Preparing 配一次 Parameters，另支持独立 Executing。按运行、输出流、去除时间戳后的前缀和嵌套层级隔离。同前缀并发无法配对、数量不匹配、二进制数组和流参数不会强行还原。重复使用预编译语句或批处理时，只有 Parameters 的后续行会被忽略。
- 以换行分隔完整日志，单行上限 64 KiB，手动导入上限 256 KiB。OpenIDEA 可能截断超过 16 KiB 的单次输出块。参数内换行、字符串中恰好出现类型分隔符、数据库特殊运算符和反斜杠转义可能造成预览偏差。请对照原始日志核实。
- 日志前缀中的时间来自原始日志，不能作为数据库执行耗时。

## 重新构建

构建脚本使用 OpenIDEA v0.1.64 的官方 Rust SDK，保留上游 LICENSE 和 NOTICE。开发工具需要 Python 3.11+ 与支持 Rust 2024 的稳定版 Rust，首次构建需要下载 Cargo.lock 锁定的依赖。

```sh
rustup target add wasm32-wasip2
python build.py
```

脚本先运行 cargo test，再生成 dist/plugin.wasm 和可安装的 .oiplugin。若未附 SDK，脚本从官方 v0.1.64 标签下载源码，校验 SHA-256 后只解出 SDK。可另用同版 openidea-plugin check 检查安装包。

- [OpenIDEA 插件开发与安装说明](https://github.com/l0ng-ai/openidea/blob/v0.1.64/plugins/README.md)
- [MyBatis 日志配置](https://mybatis.org/mybatis-3/logging.html)



## 许可证

本项目使用 Apache License 2.0，详见 [LICENSE](LICENSE) 和 [NOTICE](NOTICE)。
