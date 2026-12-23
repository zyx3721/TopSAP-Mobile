import SwiftUI

@main
struct TopSAPApp: App {
    @StateObject private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            ContentView(bridge: model.bridge)
                .preferredColorScheme(.dark)
                .ignoresSafeArea(.keyboard, edges: .bottom)
        }
    }
}

final class AppModel: ObservableObject {
    let bridge = NativeBridge()

    init() {
        ProviderClient.shared.ensureStarted { _ in }
    }
}

struct ContentView: View {
    let bridge: NativeBridge

    var body: some View {
        WebViewContainer(bridge: bridge)
            .background(Color(red: 0.043, green: 0.059, blue: 0.078))
    }
}
