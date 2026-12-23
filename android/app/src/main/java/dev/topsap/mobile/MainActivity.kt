package dev.topsap.mobile

import android.app.Activity
import android.content.Intent
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient

/** WebView 宿主 Activity：负责加载共享界面与 VPN 授权流程 */
class MainActivity : Activity() {
    private lateinit var webView: WebView
    private var bridge: WebBridge? = null
    private var pendingVpnConfig: String? = null
    private var pendingVpnHandle: Long = 0L

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        webView = WebView(this)
        setContentView(webView)
        configureWebView()
        val webBridge = WebBridge(this, webView)
        bridge = webBridge
        webView.addJavascriptInterface(webBridge, "TopSAPBridge")
        webView.loadUrl("file:///android_asset/ui/index.html")
        if (Build.VERSION.SDK_INT >= 33) {
            requestPermissions(arrayOf("android.permission.POST_NOTIFICATIONS"), 1001)
        }
    }

    private fun configureWebView() {
        webView.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = true
            allowContentAccess = false
            setSupportZoom(false)
            builtInZoomControls = false
            displayZoomControls = false
            mediaPlaybackRequiresUserGesture = true
        }
        webView.setBackgroundColor(android.graphics.Color.parseColor("#0b0f14"))
        webView.webChromeClient = WebChromeClient()
        webView.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val scheme = request.url.scheme ?: return true
                return !(scheme == "file" || scheme == "about" || scheme == "data")
            }
        }
    }

    fun postToMain(block: () -> Unit) {
        runOnUiThread {
            if (!isFinishing && !isDestroyed) block()
        }
    }

    fun requestVpnStart(configJson: String, handle: Long) {
        pendingVpnConfig = configJson
        pendingVpnHandle = handle
        val consent = VpnService.prepare(this)
        if (consent != null) {
            startActivityForResult(consent, VPN_REQUEST_CODE)
        } else {
            startVpnService(configJson, handle)
        }
    }

    private fun startVpnService(configJson: String, handle: Long) {
        val intent = Intent(this, TopSapVpnService::class.java)
            .setAction(TopSapVpnService.ACTION_START)
            .putExtra(TopSapVpnService.EXTRA_CONFIG, configJson)
            .putExtra(TopSapVpnService.EXTRA_HANDLE, handle)
        if (Build.VERSION.SDK_INT >= 26) {
            startForegroundService(intent)
        } else {
            startService(intent)
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != VPN_REQUEST_CODE) return
        val configJson = pendingVpnConfig
        val handle = pendingVpnHandle
        pendingVpnConfig = null
        pendingVpnHandle = 0L
        if (configJson == null || handle == 0L) return
        if (resultCode == RESULT_OK) {
            startVpnService(configJson, handle)
        } else {
            NativeBridge.nativeAttachVpnFailed(handle, "用户拒绝 VPN 授权")
        }
    }

    fun vpnAttachFailed(handle: Long, message: String) {
        NativeBridge.nativeAttachVpnFailed(handle, message)
    }

    override fun onDestroy() {
        bridge?.close()
        bridge = null
        if (isFinishing) {
            TopSapVpnService.stop(this)
        }
        super.onDestroy()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (::webView.isInitialized && webView.canGoBack()) {
            webView.goBack()
        } else {
            super.onBackPressed()
        }
    }

    companion object {
        private const val VPN_REQUEST_CODE = 2001
    }
}
