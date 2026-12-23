import Foundation
import NetworkExtension

/** 宿主 App 与 PacketTunnelProvider 之间的消息客户端 */
final class ProviderClient {
    static let shared = ProviderClient()

    private let queue = DispatchQueue(label: "dev.topsap.provider.client")
    private let lock = NSLock()
    private var manager: NETunnelProviderManager?
    private var pending: [String: (Result<Any, Error>) -> Void] = [:]
    private var polling = false
    private(set) var isPolling = false
    var onEvent: ((String) -> Void)?

    private init() {}

    func ensureStarted(completion: @escaping (Error?) -> Void) {
        queue.async {
            self.loadManager { manager, error in
                if let error {
                    completion(error)
                    return
                }
                guard let manager else {
                    completion(NSError(domain: "TopSAP", code: 2, userInfo: [NSLocalizedDescriptionKey: "无法加载 VPN 配置"]))
                    return
                }
                self.lock.lock()
                self.manager = manager
                self.lock.unlock()
                let status = manager.connection.status
                if status == .connected || status == .connecting {
                    self.startPolling()
                    completion(nil)
                    return
                }
                do {
                    try manager.connection.startVPNTunnel()
                    self.startPolling()
                    completion(nil)
                } catch {
                    completion(error)
                }
            }
        }
    }

    func invoke(
        id: String,
        command: String,
        args: [String: Any],
        completion: @escaping (Result<Any, Error>) -> Void
    ) {
        lock.lock()
        pending[id] = completion
        lock.unlock()
        ensureStarted { [weak self] error in
            guard let self else { return }
            if let error {
                self.finish(id: id, result: .failure(error))
                return
            }
            let payload: [String: Any] = [
                "action": "invoke",
                "id": id,
                "command": command,
                "args": args,
            ]
            self.send(payload) { sendError in
                if let sendError {
                    self.finish(id: id, result: .failure(sendError))
                }
            }
        }
    }

    private func loadManager(completion: @escaping (NETunnelProviderManager?, Error?) -> Void) {
        NETunnelProviderManager.loadAllFromPreferences { managers, error in
            if let error {
                completion(nil, error)
                return
            }
            if let existing = managers?.first {
                completion(existing, nil)
                return
            }
            let manager = NETunnelProviderManager()
            let proto = NETunnelProviderProtocol()
            proto.providerBundleIdentifier = "dev.topsap.mobile.PacketTunnel"
            proto.serverAddress = "TopSAP"
            manager.protocolConfiguration = proto
            manager.localizedDescription = "TopSAP VPN"
            manager.isEnabled = true
            manager.saveToPreferences { saveError in
                if let saveError {
                    completion(nil, saveError)
                    return
                }
                manager.loadFromPreferences { loadError in
                    if let loadError {
                        completion(nil, loadError)
                    } else {
                        completion(manager, nil)
                    }
                }
            }
        }
    }

    private func send(_ payload: [String: Any], completion: @escaping (Error?) -> Void) {
        guard let session = currentSession() else {
            completion(NSError(domain: "TopSAP", code: 3, userInfo: [NSLocalizedDescriptionKey: "VPN 控制通道未建立"]))
            return
        }
        guard let data = try? JSONSerialization.data(withJSONObject: payload) else {
            completion(NSError(domain: "TopSAP", code: 4, userInfo: [NSLocalizedDescriptionKey: "消息序列化失败"]))
            return
        }
        do {
            try session.sendProviderMessage(data) { response in
                if let response,
                   let object = try? JSONSerialization.jsonObject(with: response) as? [String: Any],
                   let error = object["error"] as? String {
                    completion(NSError(domain: "TopSAP", code: 5, userInfo: [NSLocalizedDescriptionKey: error]))
                    return
                }
                completion(nil)
            }
        } catch {
            completion(error)
        }
    }

    private func currentSession() -> NETunnelProviderSession? {
        lock.lock()
        let current = manager
        lock.unlock()
        return current?.connection as? NETunnelProviderSession
    }

    private func startPolling() {
        lock.lock()
        if polling {
            lock.unlock()
            return
        }
        polling = true
        isPolling = true
        lock.unlock()
        DispatchQueue.global(qos: .background).async { [weak self] in
            while let self, self.isPolling {
                let semaphore = DispatchSemaphore(value: 0)
                var event: String?
                self.pollOnce { raw in
                    event = raw
                    semaphore.signal()
                }
                _ = semaphore.wait(timeout: .now() + 3)
                if let event {
                    self.handleEvent(event)
                } else {
                    Thread.sleep(forTimeInterval: 0.2)
                }
            }
        }
    }

    private func pollOnce(completion: @escaping (String?) -> Void) {
        guard let session = currentSession() else {
            completion(nil)
            return
        }
        let payload: [String: Any] = ["action": "poll", "timeoutMs": 400]
        guard let data = try? JSONSerialization.data(withJSONObject: payload) else {
            completion(nil)
            return
        }
        do {
            try session.sendProviderMessage(data) { response in
                guard let response,
                      let object = try? JSONSerialization.jsonObject(with: response) as? [String: Any] else {
                    completion(nil)
                    return
                }
                if let event = object["event"] as? String, !event.isEmpty {
                    completion(event)
                } else {
                    completion(nil)
                }
            }
        } catch {
            completion(nil)
        }
    }

    private func handleEvent(_ raw: String) {
        guard let data = raw.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            onEvent?(raw)
            return
        }
        if (object["kind"] as? String) == "bridge_response" {
            let id = object["id"] as? String ?? ""
            let ok = object["ok"] as? Bool ?? false
            if ok {
                finish(id: id, result: .success(object["data"] ?? NSNull()))
            } else {
                let message = object["error"] as? String ?? "原生调用失败"
                finish(id: id, result: .failure(NSError(domain: "TopSAP", code: 6, userInfo: [NSLocalizedDescriptionKey: message])))
            }
            return
        }
        DispatchQueue.main.async { [weak self] in
            self?.onEvent?(raw)
        }
    }

    private func finish(id: String, result: Result<Any, Error>) {
        lock.lock()
        let completion = pending.removeValue(forKey: id)
        lock.unlock()
        completion?(result)
    }
}
