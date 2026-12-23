package dev.topsap.mobile

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import org.json.JSONObject
import java.io.FileInputStream
import java.io.FileOutputStream

/** Android VpnService：按核心配置建立 TUN，并在 TUN 与核心内存通道间转发 IP 包 */
class TopSapVpnService : VpnService() {
    private var tun: ParcelFileDescriptor? = null
    private var coreHandle: Long = 0L
    private var uplinkThread: Thread? = null
    private var downlinkThread: Thread? = null
    @Volatile
    private var running = false
    @Volatile
    private var threadRun = false

    override fun onCreate() {
        super.onCreate()
        instance = this
        createNotificationChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                stopVpn()
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_START -> {
                startForeground(NOTIFICATION_ID, buildNotification())
                if (!running) {
                    startVpn(intent)
                }
                return START_STICKY
            }
            else -> return START_NOT_STICKY
        }
    }

    private fun startVpn(intent: Intent) {
        coreHandle = intent.getLongExtra(EXTRA_HANDLE, 0L)
        val configJson = intent.getStringExtra(EXTRA_CONFIG)
        if (coreHandle == 0L || configJson.isNullOrBlank()) {
            stopSelf()
            return
        }
        try {
            val config = JSONObject(configJson)
            val builder = Builder()
                .setSession("TopSAP")
                .setMtu(config.optInt("mtu", 1400))
                .setBlocking(true)
            val vip = config.optString("vip")
            val prefix = maskToPrefix(config.optString("vip_mask"))
            if (vip.isNotEmpty()) {
                builder.addAddress(vip, prefix)
            }
            val dns1 = config.optString("dns1")
            val dns2 = config.optString("dns2")
            if (dns1.isNotEmpty()) builder.addDnsServer(dns1)
            if (dns2.isNotEmpty() && dns2 != dns1) builder.addDnsServer(dns2)
            val routes = config.optJSONArray("routes")
            if (routes != null) {
                for (index in 0 until routes.length()) {
                    val route = routes.optJSONObject(index) ?: continue
                    val dest = route.optString("dest")
                    val routePrefix = route.optInt("prefix", -1)
                    if (dest.isNotEmpty() && routePrefix in 0..32) {
                        builder.addRoute(dest, routePrefix)
                    }
                }
            }
            val pfd = builder.establish() ?: error("建立 TUN 失败")
            tun = pfd
            if (NativeBridge.nativeAttachVpn(coreHandle) != 1) {
                error("核心未接受 VPN 通道")
            }
            startPump(pfd)
            running = true
        } catch (error: Throwable) {
            NativeBridge.nativeAttachVpnFailed(coreHandle, error.message ?: "建立系统 VPN 失败")
            stopVpn()
            stopSelf()
        }
    }

    private fun startPump(pfd: ParcelFileDescriptor) {
        threadRun = true
        val input = FileInputStream(pfd.fileDescriptor)
        val output = FileOutputStream(pfd.fileDescriptor)
        uplinkThread = Thread({
            val buffer = ByteArray(32767)
            while (threadRun) {
                try {
                    val length = input.read(buffer)
                    if (length <= 0) break
                    val packet = buffer.copyOf(length)
                    if (NativeBridge.nativeVpnUplink(coreHandle, packet) == 0) {
                        break
                    }
                } catch (_: Throwable) {
                    break
                }
            }
        }, "topsap-uplink").also { it.start() }

        downlinkThread = Thread({
            while (threadRun) {
                try {
                    val packet = NativeBridge.nativeVpnDownlinkWait(coreHandle, 500)
                    if (packet == null) continue
                    output.write(packet)
                    output.flush()
                } catch (_: Throwable) {
                    break
                }
            }
        }, "topsap-downlink").also { it.start() }
    }

    private fun stopVpn() {
        running = false
        threadRun = false
        val pfd = tun
        tun = null
        runCatching { pfd?.close() }
        uplinkThread?.interrupt()
        downlinkThread?.interrupt()
        uplinkThread = null
        downlinkThread = null
        if (Build.VERSION.SDK_INT >= 24) {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } else {
            @Suppress("DEPRECATION")
            stopForeground(true)
        }
    }

    override fun onRevoke() {
        val handle = coreHandle
        stopVpn()
        stopSelf()
        if (handle != 0L) {
            Thread { NativeBridge.nativeCall(handle, "disconnect", "{}") }.start()
        }
        super.onRevoke()
    }

    override fun onDestroy() {
        stopVpn()
        if (instance === this) instance = null
        super.onDestroy()
    }

    private fun createNotificationChannel() {
        val manager = getSystemService(NotificationManager::class.java)
        val channel = NotificationChannel(
            CHANNEL_ID,
            getString(R.string.vpn_notification_title),
            NotificationManager.IMPORTANCE_LOW,
        )
        channel.setShowBadge(false)
        manager.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val activityIntent = Intent(this, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        val contentIntent = PendingIntent.getActivity(
            this,
            0,
            activityIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stopIntent = Intent(this, TopSapVpnService::class.java).setAction(ACTION_STOP)
        val stopPending = PendingIntent.getService(
            this,
            1,
            stopIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val builder = if (Build.VERSION.SDK_INT >= 26) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setContentTitle(getString(R.string.vpn_notification_title))
            .setContentText(getString(R.string.vpn_notification_text))
            .setSmallIcon(R.drawable.ic_stat_vpn)
            .setContentIntent(contentIntent)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .addAction(0, getString(R.string.disconnect), stopPending)
            .build()
    }

    private fun maskToPrefix(mask: String): Int {
        val parts = mask.split(".")
        if (parts.size != 4) return 32
        var value = 0L
        for (part in parts) {
            val octet = part.toIntOrNull() ?: return 32
            if (octet !in 0..255) return 32
            value = (value shl 8) or octet.toLong()
        }
        var prefix = 0
        for (bit in 31 downTo 0) {
            if ((value and (1L shl bit)) == 0L) break
            prefix += 1
        }
        return prefix
    }

    companion object {
        const val ACTION_START = "dev.topsap.mobile.action.START"
        const val ACTION_STOP = "dev.topsap.mobile.action.STOP"
        const val EXTRA_CONFIG = "config"
        const val EXTRA_HANDLE = "handle"
        private const val CHANNEL_ID = "topsap_vpn"
        private const val NOTIFICATION_ID = 1001

        @Volatile
        private var instance: TopSapVpnService? = null

        /** 供 Rust 核心在建立隧道套接字前调用 VpnService.protect(fd) */
        @JvmStatic
        fun protectSocket(fd: Int): Boolean {
            val service = instance ?: return false
            if (!service.protect(fd)) {
                throw IllegalStateException("VpnService.protect 失败")
            }
            return true
        }

        fun stop(context: Context) {
            runCatching {
                context.stopService(Intent(context, TopSapVpnService::class.java))
            }
        }
    }
}
