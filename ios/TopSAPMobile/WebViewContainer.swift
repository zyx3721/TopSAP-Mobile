import SwiftUI
import UIKit
import WebKit

/** 承载共享 React 界面的 WKWebView 容器 */
struct WebViewContainer: UIViewRepresentable {
    let bridge: NativeBridge

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.userContentController.add(bridge, name: "topsap")
        configuration.defaultWebpagePreferences.allowsContentJavaScript = true
        let webView = WKWebView(frame: .zero, configuration: configuration)
        webView.isOpaque = false
        webView.backgroundColor = UIColor(red: 0.043, green: 0.059, blue: 0.078, alpha: 1)
        webView.scrollView.backgroundColor = webView.backgroundColor
        webView.scrollView.keyboardDismissMode = .interactive
        bridge.webView = webView
        if let index = Bundle.main.url(forResource: "index", withExtension: "html", subdirectory: "ui") {
            webView.loadFileURL(index, allowingReadAccessTo: index.deletingLastPathComponent())
        } else {
            webView.loadHTMLString(
                "<html><body style=\"background:#0b0f14;color:#e7eef7;font-family:sans-serif\"><h2>UI bundle missing</h2><p>请先执行 npm run build 并同步 ui/dist 到 Resources/ui</p></body></html>",
                baseURL: nil
            )
        }
        return webView
    }

    func updateUIView(_ uiView: WKWebView, context: Context) {}
}
