import SwiftUI

/// First launch: one way in. The sign-in page itself offers Apple, Google, GitHub and email, as on desktop.
struct WelcomeView: View {
    @Environment(AppStore.self) private var store
    var body: some View {
        let state = store.account?.state
        VStack(spacing: 14) {
            Spacer()
            Image("AppIconImage").resizable().frame(width: 96, height: 96).clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
            Text("PuppyOne").font(.largeTitle.weight(.bold))
            Text("Your Agents, on all your computers").foregroundStyle(.secondary)
            Spacer()
            if let error = store.startError ?? store.account?.error {
                Text(error).font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
            }
            if state == .signingIn {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Finish signing in on the page that opened")
                }
                .font(.subheadline).foregroundStyle(.secondary)
                Button("Cancel") { store.cancelSignIn() }.controlSize(.large)
            } else {
                Button { store.signIn() } label: { Text("Sign In").frame(maxWidth: .infinity) }
                    .buttonStyle(.glassProminent).controlSize(.large)
                    .disabled(store.startError != nil || state == .blocked)
            }
            Text("By continuing you agree to the Terms and Privacy Policy.").font(.footnote).foregroundStyle(.secondary).padding(.top, 6)
        }
        .padding(24)
    }
}
