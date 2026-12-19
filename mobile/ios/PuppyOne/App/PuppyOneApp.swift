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
        ApprovalBridge.handle = { chatId, requestId, decision in
            appStore.decide(chatId, decision == "deny" ? .deny : .once, requestId: requestId)
        }
        AppDelegate.register = { token in await appStore.registerPush(token) }
        AppDelegate.reconcile = { appStore.reload() }
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(store)
                .environment(\.computerShapes, store.shapes)
                .task(id: phase == .active && store.signedIn) {
                    guard phase == .active, store.signedIn else { return }
                    while !Task.isCancelled {
                        do { try await Task.sleep(for: .seconds(30)) } catch { return }
                        if store.signedIn && !store.signingOut { store.refreshPersonal() }
                    }
                }
                // Asked once the account's computers are on screen: never over the sign-in page, nor while
                // a saved sign-in is still being checked (it may turn out expired).
                .task(id: store.askForNotifications) {
                    guard store.askForNotifications else { return }
                    _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])
                    #if PUPPYONE_MOBILE_PUSH
                    // Registration also lets us retire a previous grant after revocation.
                    UIApplication.shared.registerForRemoteNotifications()
                    #endif
                }
        }
        .onChange(of: store.preferences.notifyNeedsMe) { Task { await store.registerPush() } }
        .onChange(of: store.preferences.notifyFinish) { Task { await store.registerPush() } }
        .onChange(of: phase) { _, p in
            if p != .active { store.navigator.tookOver.removeAll() }
            if p == .background, let cid = store.navigator.currentComputer { store.navigator.stopAgentPicker(on: cid) }
            if p == .active {
                LiveActivities.sync(store)
                store.reload()
                #if PUPPYONE_MOBILE_PUSH
                if store.askForNotifications { UIApplication.shared.registerForRemoteNotifications() }
                #endif
                Task { await store.registerPush() }
            }
        }
    }
}

/// Portrait everywhere; the full-screen remote screen turns the phone sideways.
final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    static var register: ((String) async -> Void)?
    static var reconcile: (() -> Void)?

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken data: Data) {
        let token = data.map { String(format: "%02x", $0) }.joined()
        Task { await Self.register?(token) }
    }

    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }
    func application(_ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        MainActor.assumeIsolated { Orientation.lock }
    }
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        if response.notification.request.trigger is UNPushNotificationTrigger {
            await MainActor.run { Self.reconcile?() }
        }
    }
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        if notification.request.trigger is UNPushNotificationTrigger {
            await MainActor.run { Self.reconcile?() }
            return []
        }
        return [.banner, .sound]
    }
}
