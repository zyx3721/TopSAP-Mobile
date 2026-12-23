import Foundation
import NetworkExtension

/** iOS PacketTunnelProvider：在扩展进程内运行共享核心并桥接 packetFlow */
final class PacketTunnelProvider: NEPacketTunnelProvider {
    private let queue = DispatchQueue(label: "dev.topsap.packet-tunnel")
    private let eventCondition = NSCondition()
    private var events: [String] = []
    private var handle: OpaquePointer?
    private var running = false
    private var attached = false
    private var pollThread: Thread?
    private var downlinkThread: Thread?

    override func startTunnel(
        options: [String: NSObject]?,
        completionHandler: @escaping (Error?) -> Void
    ) {
        let base = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: "group.dev.topsap.mobile"
        ) ?? URL(fileURLWithPath: NSTemporaryDirectory())
        let dataDir = base.appendingPathComponent("core")
        try? FileManager.default.createDirectory(at: dataDir, withIntermediateDirectories: true)
        let created = dataDir.path.withCString { topsap_create($0) }
        guard let created else {
            completionHandler(
                NSError(
                    domain: "TopSAP",
                    code: 1,
                    userInfo: [NSLocalizedDescriptionKey: "无法初始化共享核心"]
                )
            )
            return
        }
        handle = created
        running = true
        let thread = Thread { [weak self] in self?.pollCoreEvents() }
        pollThread = thread
        thread.start()
        completionHandler(nil)
    }

    override func stopTunnel(
        with reason: NEProviderStopReason,
        completionHandler: @escaping () -> Void
    ) {
        running = false
        attached = false
        pollThread?.cancel()
        downlinkThread?.cancel()
        eventCondition.lock()
        eventCondition.broadcast()
        eventCondition.unlock()
        if let current = handle {
            topsap_destroy(current)
            handle = nil
        }
        completionHandler()
    }

    override func handleAppMessage(_ messageData: Data, completionHandler: ((Data?) -> Void)?) {
        guard let completionHandler else { return }
        guard let object = try? JSONSerialization.jsonObject(with: messageData) as? [String: Any],
              let action = object["action"] as? String else {
            completionHandler(nil)
            return
        }
        if action == "poll" {
            let timeoutMs = object["timeoutMs"] as? Int ?? 500
            queue.async {
                let event = self.popEvent(timeoutMs: timeoutMs)
                let payload: [String: Any] = ["event": event ?? NSNull()]
                completionHandler(try? JSONSerialization.data(withJSONObject: payload))
            }
            return
        }
        if action == "invoke",
           let id = object["id"] as? String,
           let command = object["command"] as? String {
            let args = object["args"] ?? [:]
            completionHandler(try? JSONSerialization.data(withJSONObject: ["ok": true]))
            DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                self?.runCommand(id: id, command: command, args: args)
            }
            return
        }
        completionHandler(nil)
    }

    private func runCommand(id: String, command: String, args: Any) {
        guard let current = handle else {
            pushBridgeResponse(id: id, ok: false, data: NSNull(), error: "核心句柄为空")
            return
        }
        let argsData = try? JSONSerialization.data(withJSONObject: args, options: [.fragmentsAllowed])
        let argsText = argsData.flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
        let raw = command.withCString { commandPtr in
            argsText.withCString { argsPtr in
                topsap_call(current, commandPtr, argsPtr)
            }
        }
        guard let raw else {
            pushBridgeResponse(id: id, ok: false, data: NSNull(), error: "核心未返回结果")
            return
        }
        let text = String(cString: raw)
        topsap_free_string(raw)
        if let data = text.data(using: .utf8),
           let envelope = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            let ok = envelope["ok"] as? Bool ?? false
            let payload = envelope["data"] ?? NSNull()
            let error = envelope["error"] as? String
            pushBridgeResponse(id: id, ok: ok, data: payload, error: error)
        } else {
            pushBridgeResponse(id: id, ok: false, data: NSNull(), error: "核心返回格式异常")
        }
    }

    private func pollCoreEvents() {
        while running {
            guard let current = handle else {
                Thread.sleep(forTimeInterval: 0.2)
                continue
            }
            guard let raw = topsap_poll_event(current, 200) else { continue }
            let text = String(cString: raw)
            topsap_free_string(raw)
            handleCoreEvent(text)
        }
    }

    private func handleCoreEvent(_ raw: String) {
        pushEvent(raw)
        guard let data = raw.data(using: .utf8),
              let event = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return
        }
        let kind = event["kind"] as? String
        if kind == "vpn_required", let config = event["config"] as? [String: Any] {
            applyVpnConfig(config)
        } else if kind == "state" {
            let state = event["state"] as? String
            if state == "idle" || state == "failed" {
                stopPacketPump()
            }
        }
    }

    private func applyVpnConfig(_ config: [String: Any]) {
        guard let current = handle else { return }
        let vip = config["vip"] as? String ?? ""
        let mask = config["vip_mask"] as? String ?? "255.255.255.0"
        let dns1 = config["dns1"] as? String ?? ""
        let dns2 = config["dns2"] as? String ?? ""
        let mtu = config["mtu"] as? Int ?? 1400
        let gatewayIp = config["gateway_ip"] as? String ?? ""
        let gateway = gatewayIp.isEmpty ? (config["gateway"] as? String ?? "127.0.0.1") : gatewayIp
        guard !vip.isEmpty else {
            attachFailed("核心未下发虚拟 IP")
            return
        }
        let settings = NEPacketTunnelNetworkSettings(tunnelRemoteAddress: gateway)
        let ipv4 = NEIPv4Settings(addresses: [vip], subnetMasks: [mask])
        var included: [NEIPv4Route] = []
        if let routes = config["routes"] as? [[String: Any]] {
            for route in routes {
                guard let dest = route["dest"] as? String,
                      let routeMask = route["mask"] as? String,
                      !dest.isEmpty, !routeMask.isEmpty else { continue }
                if !gatewayIp.isEmpty && routeContains(dest: dest, mask: routeMask, ip: gatewayIp) {
                    continue
                }
                included.append(NEIPv4Route(destinationAddress: dest, subnetMask: routeMask))
            }
        }
        ipv4.includedRoutes = included
        if isIPv4(gatewayIp) {
            ipv4.excludedRoutes = [NEIPv4Route(destinationAddress: gatewayIp, subnetMask: "255.255.255.255")]
        }
        settings.ipv4Settings = ipv4
        let dnsServers = [dns1, dns2].filter { !$0.isEmpty }
        if !dnsServers.isEmpty {
            settings.dnsSettings = NEDNSSettings(servers: Array(Set(dnsServers)))
        }
        settings.mtu = NSNumber(value: mtu)
        setTunnelNetworkSettings(settings) { [weak self] error in
            guard let self else { return }
            if let error {
                self.attachFailed(error.localizedDescription)
            } else {
                self.attachPacketFlow()
            }
        }
    }

    private func attachPacketFlow() {
        guard let current = handle, running, !attached else { return }
        if topsap_attach_vpn(current) != 1 {
            attachFailed("核心未接受 VPN 通道")
            return
        }
        attached = true
        let thread = Thread { [weak self] in self?.downlinkLoop() }
        downlinkThread = thread
        thread.start()
        readPackets()
    }

    private func readPackets() {
        guard running, attached, let current = handle else { return }
        packetFlow.readPackets { [weak self] packets, _ in
            guard let self, self.running, self.attached else { return }
            for packet in packets {
                packet.withUnsafeBytes { raw in
                    if let base = raw.bindMemory(to: UInt8.self).baseAddress {
                        _ = topsap_vpn_uplink(current, base, packet.count)
                    }
                }
            }
            self.readPackets()
        }
    }

    private func downlinkLoop() {
        guard let current = handle else { return }
        var buffer = [UInt8](repeating: 0, count: 65535)
        while running && attached {
            let length = buffer.withUnsafeMutableBufferPointer { pointer in
                topsap_vpn_downlink_wait(
                    current,
                    pointer.baseAddress,
                    pointer.count,
                    200
                )
            }
            if length > 0 {
                let packet = Data(buffer.prefix(Int(length)))
                packetFlow.writePackets([packet], withProtocols: [NSNumber(value: AF_INET)])
            }
        }
    }

    private func stopPacketPump() {
        guard attached else { return }
        attached = false
        downlinkThread?.cancel()
        downlinkThread = nil
        setTunnelNetworkSettings(nil) { _ in }
    }

    private func attachFailed(_ message: String) {
        if let current = handle {
            message.withCString { _ = topsap_attach_vpn_failed(current, $0) }
        }
    }

    private func pushBridgeResponse(id: String, ok: Bool, data: Any, error: String?) {
        var event: [String: Any] = [
            "kind": "bridge_response",
            "id": id,
            "ok": ok,
            "data": data,
        ]
        if let error {
            event["error"] = error
        }
        if let encoded = try? JSONSerialization.data(withJSONObject: event),
           let text = String(data: encoded, encoding: .utf8) {
            pushEvent(text)
        }
    }

    private func pushEvent(_ raw: String) {
        eventCondition.lock()
        events.append(raw)
        if events.count > 2048 {
            events.removeFirst(events.count - 2048)
        }
        eventCondition.broadcast()
        eventCondition.unlock()
    }

    private func popEvent(timeoutMs: Int) -> String? {
        eventCondition.lock()
        defer { eventCondition.unlock() }
        if events.isEmpty {
            let deadline = Date().addingTimeInterval(Double(timeoutMs) / 1000.0)
            while events.isEmpty {
                if !eventCondition.wait(until: deadline) {
                    break
                }
            }
        }
        return events.isEmpty ? nil : events.removeFirst()
    }

    private func isIPv4(_ value: String) -> Bool {
        let parts = value.split(separator: ".")
        guard parts.count == 4 else { return false }
        return parts.allSatisfy { part in
            guard let number = Int(part) else { return false }
            return number >= 0 && number <= 255
        }
    }

    private func ipv4Value(_ value: String) -> UInt32? {
        let parts = value.split(separator: ".")
        guard parts.count == 4 else { return nil }
        var result: UInt32 = 0
        for part in parts {
            guard let octet = UInt32(part), octet <= 255 else { return nil }
            result = (result << 8) | octet
        }
        return result
    }

    private func routeContains(dest: String, mask: String, ip: String) -> Bool {
        guard let destValue = ipv4Value(dest),
              let maskValue = ipv4Value(mask),
              let ipValue = ipv4Value(ip) else {
            return false
        }
        return (destValue & maskValue) == (ipValue & maskValue)
    }
}
