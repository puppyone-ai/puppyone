import Foundation
import Observation

/// Observable navigation stack and transient UI chrome state (sheets, computer detail tabs, screen island).
@MainActor @Observable
final class Navigator {
    var path: [Route] = []
    var showNewChat = false
    var newChatPlace: Place?
    var newChatText = ""
    var computerTab: [String: ComputerTab] = [:]
    var islandExpanded = false
    var tookOver: Set<String> = []

    func startNewChat(_ cid: String, folder: String?, text: String = "") {
        newChatPlace = Place(cid: cid, folder: folder)
        newChatText = text
        showNewChat = true
    }

    func clearNewChatDraft() {
        newChatPlace = nil
        newChatText = ""
    }

    func openComputerDetails(_ cid: String, tab: ComputerTab) {
        computerTab[cid] = tab
        path.append(.computerDetails(cid))
    }

    func toggleTakeOver(_ cid: String) {
        if tookOver.contains(cid) {
            tookOver.remove(cid)
        } else {
            tookOver.insert(cid)
        }
    }

    func removeChatRoutes(_ chatId: String) {
        path.removeAll { $0 == .chat(chatId) }
    }

    func removeComputerRoutes(_ cid: String) {
        path.removeAll { $0.computerId == cid }
    }

    func reset() {
        path = []
        showNewChat = false
        newChatPlace = nil
        newChatText = ""
        computerTab = [:]
        islandExpanded = false
        tookOver = []
    }
}
