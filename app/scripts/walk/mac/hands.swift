// Eyes and hands for a walk in the real app on a Mac. Reads one JSON command per line and answers with one JSON line.
// It uses only what macOS offers to every accessibility tool, so the app needs no test hook.
//   swiftc -O hands.swift -o hands && ./hands <pid of the app>
import AppKit
import ApplicationServices
import Foundation

let pid = pid_t(CommandLine.arguments[1])!
let app = AXUIElementCreateApplication(pid)
let controlRoles: Set = ["AXButton", "AXLink", "AXTextField", "AXTextArea", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXComboBox", "AXMenuItem", "AXMenuButton", "AXSlider", "AXDisclosureTriangle", "AXSwitch", "AXTab"]

func get(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
  var value: CFTypeRef?
  return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}
func text(_ element: AXUIElement, _ name: String) -> String { (get(element, name) as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
func frame(_ element: AXUIElement) -> CGRect? {
  guard let position = get(element, "AXPosition"), let size = get(element, "AXSize") else { return nil }
  var origin = CGPoint.zero, extent = CGSize.zero
  AXValueGetValue(position as! AXValue, .cgPoint, &origin)
  AXValueGetValue(size as! AXValue, .cgSize, &extent)
  return CGRect(origin: origin, size: extent)
}
func children(_ element: AXUIElement) -> [AXUIElement] { get(element, "AXChildren") as? [AXUIElement] ?? [] }
func window() -> AXUIElement? { (get(app, "AXFocusedWindow") ?? get(app, "AXMainWindow")).map { $0 as! AXUIElement } ?? (get(app, "AXWindows") as? [AXUIElement])?.first }

/// All words inside an element, for a button whose name is its content.
func words(_ element: AXUIElement, _ depth: Int = 0) -> String {
  if text(element, "AXRole") == "AXStaticText" { return text(element, "AXValue") }
  return depth > 6 ? "" : children(element).map { words($0, depth + 1) }.filter { !$0.isEmpty }.joined(separator: " ")
}

func look() -> [String: Any] {
  guard let top = window(), let bounds = frame(top) else { return ["problem": "the app has no window"] }
  var controls: [[String: Any]] = [], texts: [[String: Any]] = [], seen = 0
  func visit(_ element: AXUIElement, _ depth: Int) {
    seen += 1
    guard seen < 6000, depth < 80 else { return }
    let role = text(element, "AXRole")
    let box = frame(element)
    let visible = box.map { $0.width > 0 && $0.height > 0 && $0.intersects(bounds) } ?? false
    let place: [String: Double] = box.map { ["x": $0.minX, "y": $0.minY, "width": $0.width, "height": $0.height] } ?? [:]
    if visible, role == "AXStaticText" {
      let value = text(element, "AXValue")
      if !value.isEmpty { texts.append(["text": value, "box": place]) }
    }
    // The window's own three buttons are the Mac's, not the app's.
    if visible, controlRoles.contains(role), !["AXCloseButton", "AXMinimizeButton", "AXFullScreenButton", "AXZoomButton"].contains(text(element, "AXSubrole")) {
      let own = [text(element, "AXTitle"), text(element, "AXDescription"), text(element, "AXPlaceholderValue")].first { !$0.isEmpty }
      let kind = text(element, "AXRoleDescription")
      var control: [String: Any] = ["role": kind.isEmpty ? role : kind, "name": own ?? words(element), "box": place, "field": role == "AXTextField" || role == "AXTextArea"]
      // WebKit shows the hint of an empty field as text inside it.
      let empty = control["field"] as? Bool == true && text(element, "AXValue").isEmpty
      let given = text(element, "AXPlaceholderValue"), hint = given.isEmpty && empty ? words(element) : given
      if !hint.isEmpty, hint != own { control["hint"] = hint }
      if get(element, "AXEnabled") as? Bool == false { control["disabled"] = true }
      if ["AXTextField", "AXTextArea", "AXPopUpButton", "AXComboBox"].contains(role), case let value = text(element, "AXValue"), !value.isEmpty { control["value"] = value }
      if (role == "AXCheckBox" || role == "AXRadioButton" || role == "AXSwitch"), (get(element, "AXValue") as? NSNumber)?.intValue == 1 { control["checked"] = true }
      controls.append(control)
    }
    for child in children(element) { visit(child, depth + 1) }
  }
  visit(top, 0)
  return ["controls": controls, "texts": texts, "window": ["x": bounds.minX, "y": bounds.minY, "width": bounds.width, "height": bounds.height], "elements": seen]
}

func mouse(_ kind: CGEventType, _ at: CGPoint) {
  CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: .left)!.post(tap: .cghidEventTap)
}
let codes: [String: CGKeyCode] = ["enter": 36, "return": 36, "tab": 48, "space": 49, "escape": 53, "backspace": 51, "delete": 117, "arrowleft": 123, "arrowright": 124, "arrowdown": 125, "arrowup": 126, "a": 0, "b": 11, "c": 8, "d": 2, "e": 14, "f": 3, "g": 5, "h": 4, "i": 34, "j": 38, "k": 40, "l": 37, "m": 46, "n": 45, "o": 31, "p": 35, "q": 12, "r": 15, "s": 1, "t": 17, "u": 32, "v": 9, "w": 13, "x": 7, "y": 16, "z": 6, ",": 43, "/": 44]
func press(_ keys: String) -> Bool {
  let parts = keys.lowercased().split(separator: "+").map(String.init)
  guard let code = codes[parts.last ?? ""] else { return false }
  var flags: CGEventFlags = []
  if parts.contains("mod") || parts.contains("meta") { flags.insert(.maskCommand) }
  if parts.contains("shift") { flags.insert(.maskShift) }
  if parts.contains("alt") { flags.insert(.maskAlternate) }
  if parts.contains("control") { flags.insert(.maskControl) }
  for down in [true, false] {
    let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)!
    event.flags = flags
    event.post(tap: .cghidEventTap)
    usleep(10_000)
  }
  return true
}
func type(_ value: String) {
  for character in value {
    let units = Array(String(character).utf16)
    for down in [true, false] {
      let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)!
      event.flags = []
      event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
      event.post(tap: .cghidEventTap)
    }
    usleep(12_000)
  }
}

// The SDK of macOS 15 hides this call, though the system still has it. ScreenCaptureKit would ask a person for leave.
typealias Capture = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
let capture = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage").map { unsafeBitCast($0, to: Capture.self) }
func pixels(_ area: CGRect) -> [UInt8]? {
  guard let image = capture?(area, 1, 0, 16)?.takeRetainedValue() else { return nil }
  let width = Int(area.width), height = Int(area.height)
  var bytes = [UInt8](repeating: 0, count: width * height)
  let context = CGContext(data: &bytes, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0)
  context?.interpolationQuality = .none
  context?.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
  return context == nil ? nil : bytes
}
/// A blinking caret changes about forty pixels, so fewer than this many is no change.
let enough = 80
func differs(_ a: [UInt8], _ b: [UInt8]) -> Bool {
  var count = 0
  for index in a.indices where abs(Int(a[index]) - Int(b[index])) > 12 {
    count += 1
    if count > enough { return true }
  }
  return false
}
func now() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1_000_000 }

/// Does something, then watches the window's pixels until they changed and came to rest.
func watch(_ limit: Double, _ act: () -> Void) -> [String: Any] {
  guard let area = window().flatMap(frame), let before = pixels(area) else {
    act()
    return ["blind": true]
  }
  let start = now()
  act()
  var last = before, first: Double?, changed = start, frames = 0
  while now() - start < limit {
    guard let next = pixels(area) else { break }
    let at = now()
    frames += 1
    if differs(last, next) {
      if first == nil { first = at - start }
      changed = at
      last = next
    }
    if at - changed > (first == nil ? limit : 300) { break }
    usleep(5_000)
  }
  return ["first": first.map { $0.rounded() } as Any? ?? NSNull(), "every": ((now() - start) / Double(max(frames, 1))).rounded()]
}

/// Drags a file out of the Finder's window, which is put beside the app first, and lets go of it at `target`.
func drag(_ name: String, _ finder: pid_t, _ target: CGPoint, _ picture: String) -> [String: Any] {
  let other = AXUIElementCreateApplication(finder)
  guard let shelf = (get(other, "AXWindows") as? [AXUIElement])?.first else { return ["problem": "the Finder has no window"] }
  var origin = CGPoint(x: 1320, y: 40), size = CGSize(width: 580, height: 600)
  AXUIElementSetAttributeValue(shelf, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!)
  AXUIElementSetAttributeValue(shelf, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!)
  usleep(800_000)
  func icon(_ element: AXUIElement, _ depth: Int = 0) -> CGRect? {
    if [text(element, "AXFilename"), text(element, "AXTitle"), text(element, "AXValue")].contains(name), let box = frame(element), box.minX > 1320, box.width > 0 { return box }
    guard depth < 14 else { return nil }
    for child in children(element) { if let box = icon(child, depth + 1) { return box } }
    return nil
  }
  guard let from = icon(shelf) else {
    var seen: [String] = []
    func note(_ element: AXUIElement, _ depth: Int = 0) {
      seen.append("\(text(element, "AXRole")):\(text(element, "AXFilename"))\(text(element, "AXTitle"))\(text(element, "AXValue"))")
      if depth < 14 { children(element).forEach { note($0, depth + 1) } }
    }
    note(shelf)
    return ["problem": "the Finder doesn't show \(name), only \(seen.joined(separator: " ").prefix(1500))"]
  }
  let start = CGPoint(x: from.midX, y: from.midY)
  mouse(.mouseMoved, start)
  usleep(200_000)
  mouse(.leftMouseDown, start)
  usleep(300_000)
  for step in 1...40 {
    let share = Double(step) / 40
    mouse(.leftMouseDragged, CGPoint(x: start.x + (target.x - start.x) * share, y: start.y + (target.y - start.y) * share))
    usleep(25_000)
  }
  usleep(500_000)
  // The file hangs on the pointer now: a picture of that, and the Mac's own word for what is being dragged.
  let shot = try? Process.run(URL(fileURLWithPath: "/usr/sbin/screencapture"), arguments: ["-x", "-C", picture])
  shot?.waitUntilExit()
  let carried = (NSPasteboard(name: .drag).readObjects(forClasses: [NSURL.self]) as? [URL] ?? []).map(\.lastPathComponent)
  guard carried == [name] else {
    mouse(.leftMouseUp, target)
    return ["problem": "the pointer carried \(carried), not \(name)"]
  }
  return watch(4000) { mouse(.leftMouseUp, target) }
}

func answer(_ command: [String: Any]) -> [String: Any] {
  let limit = command["limit"] as? Double ?? 4000
  switch command["do"] as? String {
  case "trusted": return ["trusted": AXIsProcessTrusted(), "sees": capture != nil]
  case "look": return look()
  case "front":
    AXUIElementSetAttributeValue(app, "AXFrontmost" as CFString, kCFBooleanTrue)
    if let top = window(), let width = command["width"] as? Double, let height = command["height"] as? Double {
      var size = CGSize(width: width, height: height), origin = CGPoint(x: 20, y: 40)
      AXUIElementSetAttributeValue(top, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!)
      AXUIElementSetAttributeValue(top, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!)
    }
    return [:]
  case "back":
    return watch(limit) {
      AXUIElementSetAttributeValue(app, "AXHidden" as CFString, kCFBooleanFalse)
      AXUIElementSetAttributeValue(app, "AXFrontmost" as CFString, kCFBooleanTrue)
    }
  case "move", "click":
    let at = CGPoint(x: command["x"] as! Double, y: command["y"] as! Double)
    mouse(.mouseMoved, at)
    usleep(60_000)
    if command["do"] as? String == "move" { return [:] }
    return watch(limit) { mouse(.leftMouseDown, at); usleep(30_000); mouse(.leftMouseUp, at) }
  case "drag":
    return drag(command["name"] as! String, pid_t(command["finder"] as! Int), CGPoint(x: command["x"] as! Double, y: command["y"] as! Double), command["picture"] as! String)
  case "scroll":
    return watch(limit) { CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(command["by"] as! Double), wheel2: 0, wheel3: 0)!.post(tap: .cghidEventTap) }
  case "press":
    var known = true
    let result = watch(limit) { known = press(command["key"] as! String) }
    return known ? result : ["problem": "no such key"]
  case "type":
    // The first letter is timed; a whole sentence would take longer to type than the watch lasts.
    let value = command["text"] as! String
    let result = watch(limit) { type(String(value.prefix(1))) }
    type(String(value.dropFirst()))
    return result
  default: return ["problem": "no such command"]
  }
}

while let line = readLine() {
  let command = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any] ?? [:]
  let data = try! JSONSerialization.data(withJSONObject: answer(command))
  FileHandle.standardOutput.write(data + Data("\n".utf8))
}
