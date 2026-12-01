# 二进制使用与修改许可

Copyright (c) 2026 Astriva contributors

本说明明确 Astriva 自有程序的二进制修改权限，与发行包中的 [MIT License](../LICENSE) 一同适用，不增加对 MIT 授权的限制。

## 允许的操作

取得 Astriva 主控、Rust agent 或随附安装维护脚本的用户，无需另行申请，即可免费：

- 下载、安装、运行、复制和备份，包括个人或商业用途。
- 为修改所取得的程序而进行分析、反汇编、反编译、二进制补丁、功能调整及兼容性适配。
- 合并、重新打包、发布、分发、再许可或销售原版或修改版。

这些权限适用于发行文件本身，不以获得额外的开发文件为前提。修改后的程序仍可由修改者自行使用和部署。

## 再分发

对 Astriva 的复制品或实质性部分进行再分发时，应保留 `LICENSE` 中的版权与许可声明。建议随包保留本说明和 `NOTICE`，并清楚注明自己的修改、版本与维护方，方便接收者区分发行版本。

许可不授予冒用他人商标或宣称获得官方背书的权利。软件按现状提供，免责声明及责任范围以 `LICENSE` 为准；本说明不承诺对修改后的程序提供维护或兼容性保证。

## 第三方组件

此授权仅覆盖 Astriva 贡献者有权授权的部分，不替代第三方许可证，也不限制第三方许可证已授予的权利。

- **sing-box**：遵循 GPL-3.0-or-later 及其原有声明。安装包提供 `releases/sing-box-source.tar.gz`、`sing-box-LICENSE` 和构建清单；分发原版或修改后的内核时，应按该许可提供与所分发内核相对应的源码及必要的构建材料，并保留许可和版权声明。
- **Xray-core**：遵循 MPL-2.0。安装包提供 `releases/xray-source.tar.gz`、`xray-LICENSE` 和构建清单；分发修改后的内核时，应按该许可提供受 MPL 覆盖的对应源码并告知接收者获取方式。
- **其他依赖**：各自的许可证和版权声明继续适用，参见 `NOTICE` 及组件内的许可文件。

第三方组件的修改和再分发应以其完整许可证为准。Astriva 主控与 agent 的 MIT 许可不会把 sing-box 或 Xray 改成 MIT 许可。

许可原文与说明：[MIT](https://opensource.org/license/mit)、[GNU GPL v3](https://www.gnu.org/licenses/gpl-3.0.html)、[Mozilla MPL 2.0](https://www.mozilla.org/en-US/MPL/2.0/)。
