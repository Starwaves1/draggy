import Cocoa
import WebKit

// Loads index.html from draggy://localhost/ in a WKWebView, serving files the way draggy_scheme.rs does
// (always 206, ranges, a Content-Type chosen by ?type=), and prints what the page posts back.
let dir = CommandLine.arguments[1]

final class Scheme: NSObject, WKURLSchemeHandler {
  func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
    let url = task.request.url!
    let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
    let forced = comps?.queryItems?.first(where: { $0.name == "type" })?.value
    // /x/<name> serves <name> with no extension in the URL, like draggy://video/<hash>; /e/<file> keeps it.
    var path = url.path
    if path.hasPrefix("/x/") || path.hasPrefix("/e/") { path = "/" + String(path.dropFirst(3)) }
    for ext in [".webm", ".mp4"] where FileManager.default.fileExists(atPath: dir + path + ext) { path += ext }
    let range = task.request.value(forHTTPHeaderField: "Range") ?? "-"
    FileHandle.standardError.write("REQ \(path) type=\(forced ?? "-") range=\(range)\n".data(using: .utf8)!)
    guard let data = try? Data(contentsOf: URL(fileURLWithPath: dir + path)) else {
      task.didReceive(HTTPURLResponse(url: url, statusCode: 404, httpVersion: "HTTP/1.1", headerFields: [:])!)
      task.didFinish()
      return
    }
    if path.hasSuffix(".html") {
      task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1",
        headerFields: ["Content-Type": "text/html", "Content-Length": "\(data.count)"])!)
      task.didReceive(data)
      task.didFinish()
      return
    }
    let size = data.count
    var start = 0
    var end = min(size - 1, 4 * 1024 * 1024 - 1)
    if range.hasPrefix("bytes=") {
      let spec = range.dropFirst(6).split(separator: ",")[0]
      let parts = spec.split(separator: "-", omittingEmptySubsequences: false)
      if parts[0].isEmpty, let n = Int(parts[1]) { start = size - min(n, size); end = size - 1 }
      else if let s = Int(parts[0]) { start = s; end = parts[1].isEmpty ? size - 1 : min(Int(parts[1]) ?? size - 1, size - 1) }
    }
    end = min(end, start + 4 * 1024 * 1024 - 1)
    let body = data.subdata(in: start..<(end + 1))
    let headers = [
      "Content-Type": forced ?? "video/mp4",
      "Accept-Ranges": "bytes",
      "Content-Range": "bytes \(start)-\(end)/\(size)",
      "Content-Length": "\(body.count)",
      "Access-Control-Expose-Headers": "Content-Range",
      "Access-Control-Allow-Methods": "GET, HEAD, OPTIONS",
      "Access-Control-Allow-Headers": "*",
      "Cross-Origin-Resource-Policy": "cross-origin",
      "Cross-Origin-Embedder-Policy": "credentialless",
    ]
    task.didReceive(HTTPURLResponse(url: url, statusCode: 206, httpVersion: "HTTP/1.1", headerFields: headers)!)
    task.didReceive(body)
    task.didFinish()
  }
  func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

final class Out: NSObject, WKScriptMessageHandler {
  func userContentController(_ c: WKUserContentController, didReceive message: WKScriptMessage) {
    let text = "\(message.body)"
    print("PROBE " + text)
    fflush(stdout)
    if text == "DONE" { exit(0) }
  }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let config = WKWebViewConfiguration()
let scheme = Scheme()
let out = Out()
config.setURLSchemeHandler(scheme, forURLScheme: "draggy")
// The app's page lives on tauri://localhost, so its videos on draggy:// are cross-origin.
config.setURLSchemeHandler(scheme, forURLScheme: "tauri")
config.userContentController.add(out, name: "out")
// With "novp9", switch off WebKit's VP9 decoder features through WKPreferences' internal feature list,
// to stand in for a macOS VM that has no VP9 decoder.
if CommandLine.arguments.count > 2 && CommandLine.arguments[2] == "novp9" {
  let features = ((WKPreferences.self as AnyObject).perform(NSSelectorFromString("_features"))?.takeUnretainedValue() as? [NSObject]) ?? []
  typealias SetFn = @convention(c) (AnyObject, Selector, Bool, AnyObject) -> Void
  let sel = NSSelectorFromString("_setEnabled:forFeature:")
  guard config.preferences.responds(to: sel), !features.isEmpty else { print("PROBE no feature API"); exit(4) }
  let set = unsafeBitCast(config.preferences.method(for: sel), to: SetFn.self)
  for feature in features {
    let key = (feature.value(forKey: "key") as? String) ?? ""
    let low = key.lowercased()
    if low.contains("vp9") { set(config.preferences, sel, false, feature); print("PROBE disabled feature \(key)") }
    else if low.contains("vp8") || low.contains("webm") || low.contains("swvp") { print("PROBE kept feature \(key)") }
  }
}
let web = WKWebView(frame: NSRect(x: 0, y: 0, width: 480, height: 320), configuration: config)
let window = NSWindow(contentRect: NSRect(x: 40, y: 40, width: 480, height: 320), styleMask: [.titled], backing: .buffered, defer: false)
window.title = "draggy video probe"
window.contentView = web
window.orderFrontRegardless()
web.load(URLRequest(url: URL(string: "tauri://localhost/index.html")!))
DispatchQueue.main.asyncAfter(deadline: .now() + 240) {
  print("PROBE TIMEOUT")
  exit(3)
}
app.run()
