package dev.topsap.mobile

import android.content.Intent
import android.net.Uri
import android.webkit.JavascriptInterface
import android.webkit.WebView
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors

/** WebView 与 Rust 核心之间的异步桥接实现 */
class WebBridge(
    private val activity: MainActivity,
    private val webView: WebView,
) {
    private val credentials = CredentialStore(activity)
    private val executor = Executors.newCachedThreadPool()
    private val handle: Long = NativeBridge.nativeCreate(File(activity.filesDir, "core").absolutePath)
    @Volatile
    private var running = true
    @Volatile
    private var currentUser: String = ""

    private val eventThread = Thread({ pollEvents() }, "topsap-events")

    init {
        if (handle != 0L) {
            eventThread.start()
        }
    }

    fun coreHandle(): Long = handle

    fun close() {
        running = false
        eventThread.interrupt()
        if (handle != 0L) {
            NativeBridge.nativeDestroy(handle)
        }
        executor.shutdownNow()
    }

    @JavascriptInterface
    fun invoke(id: String, command: String, argsJson: String) {
        executor.execute {
            val result = runCatching { dispatch(command, argsJson) }
            result.fold(
                onSuccess = { payload -> resolve(id, payload) },
                onFailure = { error ->
                    reject(id, error.message ?: "原生调用失败")
                },
            )
        }
    }

    private fun dispatch(command: String, argsJson: String): String {
        if (handle == 0L) error("核心句柄为空")
        val args = runCatching { JSONObject(argsJson.ifBlank { "{}" }) }.getOrElse { JSONObject() }
        return when (command) {
            "load_password" -> jsonLiteral(credentials.loadPassword(args.optString("user")))
            "has_saved_password" -> credentials.hasPassword(args.optString("user")).toString()
            "delete_password" -> {
                credentials.deletePassword(args.optString("user"))
                "null"
            }
            "open_url" -> {
                val url = args.optString("url")
                val uri = Uri.parse(url)
                if (uri.scheme != "http" && uri.scheme != "https") {
                    error("仅支持打开 HTTP/HTTPS 链接")
                }
                val intent = Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                activity.startActivity(intent)
                "null"
            }
            "open_log_dir" -> {
                val dir = File(activity.filesDir, "core/logs")
                dir.mkdirs()
                jsonLiteral(dir.absolutePath)
            }
            "connect" -> {
                val form = args.optJSONObject("form")
                val user = form?.optString("user")?.trim().orEmpty()
                val password = form?.optString("password").orEmpty()
                val remember = form?.optBoolean("remember", false) ?: false
                val response = callCore(command, argsJson)
                if (remember && user.isNotEmpty() && password.isNotEmpty()) {
                    credentials.savePassword(user, password)
                } else if (user.isNotEmpty()) {
                    credentials.deletePassword(user)
                }
                if (user.isNotEmpty()) currentUser = user
                response
            }
            "change_password" -> {
                val response = callCore(command, argsJson)
                if (currentUser.isNotEmpty()) credentials.deletePassword(currentUser)
                response
            }
            "change_password_for_login", "reset_password" -> {
                val response = callCore(command, argsJson)
                val user = args.optString("user").trim()
                if (user.isNotEmpty()) credentials.deletePassword(user)
                response
            }
            else -> callCore(command, argsJson)
        }
    }

    private fun callCore(command: String, argsJson: String): String {
        val raw = NativeBridge.nativeCall(handle, command, argsJson)
            ?: error("核心未返回结果")
        val envelope = JSONObject(raw)
        if (!envelope.optBoolean("ok", false)) {
            error(envelope.optString("error", "核心调用失败"))
        }
        return jsonLiteral(envelope.opt("data"))
    }

    private fun pollEvents() {
        while (running && handle != 0L) {
            val raw = runCatching { NativeBridge.nativePollEvent(handle, 500) }.getOrNull()
            if (raw != null) {
                handleEvent(raw)
            }
        }
    }

    private fun handleEvent(raw: String) {
        val event = runCatching { JSONObject(raw) }.getOrNull() ?: return
        val kind = event.optString("kind")
        if (kind == "vpn_required") {
            val config = event.optJSONObject("config")?.toString() ?: return
            activity.postToMain {
                activity.requestVpnStart(config, handle)
            }
        }
        if (kind == "state") {
            val state = event.optString("state")
            if (state == "idle" || state == "failed") {
                TopSapVpnService.stop(activity)
            }
        }
        activity.postToMain {
            webView.evaluateJavascript("window.__topsapEvent($raw)", null)
        }
    }

    private fun resolve(id: String, payloadJson: String) {
        activity.postToMain {
            webView.evaluateJavascript(
                "window.__topsapResolve(${jsQuote(id)}, $payloadJson)",
                null,
            )
        }
    }

    private fun reject(id: String, message: String) {
        activity.postToMain {
            webView.evaluateJavascript(
                "window.__topsapReject(${jsQuote(id)}, ${jsQuote(message)})",
                null,
            )
        }
    }

    private fun jsonLiteral(value: Any?): String = when (value) {
        null, JSONObject.NULL -> "null"
        is String -> jsQuote(value)
        is JSONObject, is JSONArray -> value.toString()
        is Boolean, is Number -> value.toString()
        else -> jsQuote(value.toString())
    }

    private fun jsQuote(value: String): String {
        val out = StringBuilder(value.length + 2)
        out.append('"')
        for (ch in value) {
            when (ch) {
                '\\' -> out.append("\\\\")
                '"' -> out.append("\\\"")
                '\n' -> out.append("\\n")
                '\r' -> out.append("\\r")
                '\t' -> out.append("\\t")
                '\b' -> out.append("\\b")
                '\u000C' -> out.append("\\f")
                else -> if (ch.code < 0x20) out.append(String.format("\\u%04x", ch.code)) else out.append(ch)
            }
        }
        out.append('"')
        return out.toString()
    }
}
