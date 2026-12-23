import Foundation
import UIKit
import WebKit

/** WKWebView 脚本消息桥：本地处理凭据与系统命令，其余命令代理到 Provider */
final class NativeBridge: NSObject, WKScriptMessageHandler {
    weak var webView: WKWebView?
    private let keychain = KeychainStore.shared
    private var currentUser = ""

    override init() {
        super.init()
        ProviderClient.shared.onEvent = { [weak self] raw in
            self?.evaluate("window.__topsapEvent(\(raw))")
        }
    }

    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage
    ) {
        guard let body = message.body as? [String: Any],
              let id = body["id"] as? String,
              let command = body["command"] as? String else {
            return
        }
        let args = body["args"] as? [String: Any] ?? [:]
        handle(id: id, command: command, args: args)
    }

    private func handle(id: String, command: String, args: [String: Any]) {
        switch command {
        case "load_password":
            let user = args["user"] as? String ?? ""
            resolve(id: id, data: keychain.load(user: user) ?? NSNull())
        case "has_saved_password":
            let user = args["user"] as? String ?? ""
            resolve(id: id, data: keychain.has(user: user))
        case "delete_password":
            let user = args["user"] as? String ?? ""
            keychain.delete(user: user)
            resolve(id: id, data: NSNull())
        case "open_url":
            let urlText = args["url"] as? String ?? ""
            guard let url = URL(string: urlText),
                  let scheme = url.scheme?.lowercased(),
                  scheme == "http" || scheme == "https" else {
                reject(id: id, message: "仅支持打开 HTTP/HTTPS 链接")
                return
            }
            DispatchQueue.main.async {
                UIApplication.shared.open(url)
            }
            resolve(id: id, data: NSNull())
        case "open_log_dir":
            let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
                .appendingPathComponent("core/logs")
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            resolve(id: id, data: dir.path)
        default:
            let form = args["form"] as? [String: Any]
            let user = (form?["user"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let password = form?["password"] as? String ?? ""
            let remember = form?["remember"] as? Bool ?? false
            ProviderClient.shared.invoke(id: id, command: command, args: args) { [weak self] result in
                guard let self else { return }
                switch result {
                case .success(let data):
                    if command == "connect", !user.isEmpty {
                        self.currentUser = user
                        if remember && !password.isEmpty {
                            _ = self.keychain.save(user: user, password: password)
                        } else {
                            self.keychain.delete(user: user)
                        }
                    } else if command == "change_password" {
                        if !self.currentUser.isEmpty {
                            self.keychain.delete(user: self.currentUser)
                        }
                    } else if command == "change_password_for_login" || command == "reset_password" {
                        let target = (args["user"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                        if !target.isEmpty {
                            self.keychain.delete(user: target)
                        }
                    }
                    self.resolve(id: id, data: data)
                case .failure(let error):
                    self.reject(id: id, message: error.localizedDescription)
                }
            }
        }
    }

    private func evaluate(_ script: String) {
        DispatchQueue.main.async { [weak self] in
            self?.webView?.evaluateJavaScript(script, completionHandler: nil)
        }
    }

    private func resolve(id: String, data: Any) {
        evaluate("window.__topsapResolve(\(jsQuote(id)), \(jsonLiteral(data)))")
    }

    private func reject(id: String, message: String) {
        evaluate("window.__topsapReject(\(jsQuote(id)), \(jsQuote(message)))")
    }

    private func jsonLiteral(_ value: Any) -> String {
        if value is NSNull {
            return "null"
        }
        if let text = value as? String {
            return jsQuote(text)
        }
        if let number = value as? NSNumber {
            if CFGetTypeID(number) == CFBooleanGetTypeID() {
                return number.boolValue ? "true" : "false"
            }
            return number.stringValue
        }
        if JSONSerialization.isValidJSONObject(value),
           let data = try? JSONSerialization.data(withJSONObject: value),
           let text = String(data: data, encoding: .utf8) {
            return text
        }
        return jsQuote(String(describing: value))
    }

    private func jsQuote(_ value: String) -> String {
        var out = "\""
        for scalar in value.unicodeScalars {
            switch scalar {
            case "\\": out += "\\\\"
            case "\"": out += "\\\""
            case "\n": out += "\\n"
            case "\r": out += "\\r"
            case "\t": out += "\\t"
            default:
                if scalar.value < 0x20 {
                    out += String(format: "\\u%04x", scalar.value)
                } else {
                    out.unicodeScalars.append(scalar)
                }
            }
        }
        out += "\""
        return out
    }
}
