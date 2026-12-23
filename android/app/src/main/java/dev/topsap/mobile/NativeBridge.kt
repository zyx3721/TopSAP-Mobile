package dev.topsap.mobile

/** Rust 核心动态库的 JNI 入口封装 */
object NativeBridge {
    init {
        System.loadLibrary("topsap_mobile")
    }

    @JvmStatic
    external fun nativeCreate(dataDir: String): Long

    @JvmStatic
    external fun nativeDestroy(handle: Long)

    @JvmStatic
    external fun nativeCall(handle: Long, command: String, argsJson: String): String?

    @JvmStatic
    external fun nativePollEvent(handle: Long, timeoutMs: Int): String?

    @JvmStatic
    external fun nativeAttachVpn(handle: Long): Int

    @JvmStatic
    external fun nativeAttachVpnFailed(handle: Long, error: String)

    @JvmStatic
    external fun nativeVpnUplink(handle: Long, data: ByteArray): Int

    @JvmStatic
    external fun nativeVpnDownlinkWait(handle: Long, timeoutMs: Int): ByteArray?
}
