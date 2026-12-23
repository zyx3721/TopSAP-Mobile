import { common } from '@kit.AbilityKit';
import { webview } from '@kit.ArkWeb';
import { TopSapBridge } from '../bridge/TopSapBridge';

@Entry
@Component
struct Index {
  private controller: webview.WebviewController = new webview.WebviewController();
  private bridge: TopSapBridge = new TopSapBridge();

  aboutToAppear(): void {
    const context = getContext(this) as common.UIAbilityContext;
    this.bridge.attach(context, this.controller, `${context.filesDir}/core`);
  }

  aboutToDisappear(): void {
    this.bridge.detach();
  }

  build() {
    Column() {
      Web({ src: $rawfile('ui/index.html'), controller: this.controller })
        .javaScriptAccess(true)
        .domStorageAccess(true)
        .fileAccess(true)
        .javaScriptProxy({
          object: this.bridge,
          name: 'TopSAPBridge',
          methodList: ['invoke'],
          controller: this.controller,
        })
        .width('100%')
        .height('100%')
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#0B0F14')
  }
}
