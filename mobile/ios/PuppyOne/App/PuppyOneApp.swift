import SwiftUI
import UIKit
import UserNotifications

@main
struct PuppyOneApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @Environment(\.scenePhase) private var phase
    private let store: AppStore = {
        #if DEBUG
        if ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil {
            return AppStore.sample()
        }
        if let mode = ByoDemoLaunch.mode {
            return AppStore.byoDemo(mode: mode)
        }
        // `-PuppyOneSampleData`: the design's sample computers and chats, no account (screenshots).
        if ProcessInfo.processInfo.arguments.contains("-PuppyOneSampleData") {
            return AppStore.sample()
        }
        #endif
        return AppStore.live()
    }()

    init() {
        let appStore = store
        ApprovalBridge.handle = { chatId, decision in
            appStore.decide(chatId, decision == "deny" ? .deny : .once)
        }
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(store)
                .environment(\.computerShapes, store.shapes)
                // Asked once the account's computers are on screen: never over the sign-in page, nor while
                // a saved sign-in is still being checked (it may turn out expired).
                .task(id: store.askForNotifications) {
                    if store.askForNotifications { _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) }
                }
        }
        .onChange(of: phase) { _, p in if p == .active { LiveActivities.sync(store) } }
    }
}

/// Portrait everywhere; the full-screen remote screen turns the phone sideways.
final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }
    func application(_ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        MainActor.assumeIsolated { Orientation.lock }
    }
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .sound]
    }
}
