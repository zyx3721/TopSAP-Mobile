import { Want } from '@kit.AbilityKit';
import { VpnExtensionAbility } from '@kit.AbilityKit';

/**
 * HarmonyOS VPN 扩展入口。
 *
 * 目标 SDK 中 VpnExtensionAbility 的创建连接、配置路由/DNS 与获取 TUN 通道 API
 * 需在 DevEco Studio 按实际 API 版本补齐，并通过 NAPI 模块调用 topsapAttachVpn /
 * uplink / downlink 与核心交换 IP 包。
 */
export default class TopSapVpnExtension extends VpnExtensionAbility {
  onCreate(_want: Want): void {
    console.info('TopSapVpnExtension created');
  }

  onDestroy(): void {
    console.info('TopSapVpnExtension destroyed');
  }
}
