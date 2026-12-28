// Run from the repository root with swift tests/regression/workbench/native/macos/onboarding.swift
// A real WebKit snapshot catches empty SVG clip paths and hidden ancestors, even
// if the laptop and phone both contain the expected text nodes.
import AppKit
import WebKit

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let frame = NSRect(x: 0, y: 0, width: 1180, height: 760)
let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
let config = WKWebViewConfiguration()
config.websiteDataStore = .nonPersistent()
let web = WKWebView(frame: frame, configuration: config)
window.contentView = web

func scene(_ name: String) throws -> String {
    try String(contentsOfFile: "desktop/app/src/app/ade_intro/scene/" + name, encoding: .utf8)
}

let scripts = try ["assets", "marks", "text", "kit", "net", "film", "desktop"]
    .map { try scene($0 + ".js") }.joined(separator: "\n")
let document = """
<!doctype html><style>\(try scene("style.css"))</style><body class="dark">
<div id="stage"><div id="fit"><div id="main" class="win"></div></div></div>
<script>
const CONFIG = {mac:true, inset:0, chinese:true, reduced:true, replay:false};
const account = {signed:true, peer:null, agents:[], workspace:null};
let rendered = false;
function post(action) {
    if (action === 'status') applyStatus(account);
    if (action === 'ready') {
        document.querySelector('.start').click();
        document.querySelector('.leaf.on [data-a=next]').click();
        applyStatus({...account,peer:'Office'});
        rendered = true;
    }
}
\(scripts)
</script>
"""

func verifyScreens(_ image: NSImage) {
    let bitmap = NSBitmapImageRep(data: image.tiffRepresentation!)!
    let scale = CGFloat(bitmap.pixelsWide) / frame.width
    // Interior only. Neither a device outline nor the phone camera qualifies.
    for (device, box) in [("laptop", CGRect(x: 240, y: 100, width: 290, height: 95)),
                          ("phone", CGRect(x: 285, y: 511, width: 207, height: 63))] {
        var ink = 0
        for y in Int(box.minY)..<Int(box.maxY) {
            for x in Int(box.minX)..<Int(box.maxX) {
                let color = bitmap.colorAt(x: Int(CGFloat(x) * scale), y: Int(CGFloat(y) * scale))
                if let rgb = color?.usingColorSpace(.sRGB), rgb.greenComponent > 0.35 { ink += 1 }
            }
        }
        precondition(ink > 300, "No visible desktop inside \(device): \(ink) pixels")
        print("\(device): \(ink) visible pixels")
    }
}

func check() {
    web.evaluateJavaScript("window.document.readyState === 'complete' && typeof rendered !== 'undefined' && rendered") { result, error in
        precondition(error == nil, String(describing: error))
        guard result as? Bool == true else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { check() }
            return
        }
        web.takeSnapshot(with: nil) { image, error in
            guard let image else { fatalError(String(describing: error)) }
            verifyScreens(image)
            // The two-screen demo must lead straight to the team cloud,
            // regardless of sign-in state or whether a second PC is online.
            web.evaluateJavaScript("""
                (() => {
                    const click = action => document.querySelector('.leaf.on [data-a=' + action + ']').click();
                    const onCloud = () => film.st.step === 'cloud' && film.at === 'team';
                    click('next');
                    if (!onCloud()) return false;
                    navigateIntro(true);
                    if (film.st.step !== 'computers' || film.at !== 'duo') return false;
                    applyStatus({...account, signed:false});
                    click('later');
                    if (!onCloud()) return false;
                    navigateIntro(true);
                    click('sign');
                    if (film.at !== 'duo') return false;
                    applyStatus(account);
                    return onCloud();
                })()
                """) { result, error in
                precondition(result as? Bool == true, "Unexpected onboarding route: " + String(describing: error))
                print("Continue, skip and login lead directly to cloud")
                exit(0)
            }
        }
    }
}

web.loadHTMLString(document, baseURL: nil)
check()
DispatchQueue.main.asyncAfter(deadline: .now() + 20) { fatalError("Onboarding did not render") }
app.run()
