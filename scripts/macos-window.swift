// Small window-system helper for the macOS smoke tests
// (scripts/servo-host-smoke-macos.sh), standing in for the parts of xdotool
// the Linux tests use. Build with `swiftc -O macos-window.swift`.
//
//   access        print whether this process may post events, use
//                 accessibility and capture the screen (TCC preflight checks)
//   screens       print each display's frame (points) and backing scale
//   bounds PID    print "x y width height titlebar" in global points for the
//                 first on-screen normal window owned by PID
//   click X Y     post a real left click (move, down, up) at global points
import AppKit
import ApplicationServices
import CoreGraphics

func fail(_ message: String) -> Never {
    FileHandle.standardError.write((message + "\n").data(using: .utf8)!)
    exit(1)
}

let args = CommandLine.arguments
switch args.count > 1 ? args[1] : "" {
case "access":
    print("accessibility=\(AXIsProcessTrusted())",
          "post_event=\(CGPreflightPostEventAccess())",
          "screen_capture=\(CGPreflightScreenCaptureAccess())")
case "screens":
    for screen in NSScreen.screens {
        let f = screen.frame
        print("screen \(Int(f.width))x\(Int(f.height)) at \(Int(f.minX)),\(Int(f.minY))",
              "scale=\(screen.backingScaleFactor)")
    }
case "bounds":
    guard args.count == 3, let pid = Int32(args[2]) else { fail("usage: bounds PID") }
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                             kCGNullWindowID) as? [[String: Any]] ?? []
    for window in windows {
        guard (window[kCGWindowOwnerPID as String] as? Int32) == pid,
              (window[kCGWindowLayer as String] as? Int) == 0,
              let dict = window[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: dict) else { continue }
        // Height of a standard title bar: the bounds include it, the content
        // view (and so the page) starts below it.
        let style: NSWindow.StyleMask = [.titled, .closable, .miniaturizable, .resizable]
        let content = NSRect(x: 0, y: 0, width: 100, height: 100)
        let titlebar = NSWindow.frameRect(forContentRect: content, styleMask: style).height - 100
        print(Int(rect.minX), Int(rect.minY), Int(rect.width), Int(rect.height), Int(titlebar))
        exit(0)
    }
    fail("no on-screen window for pid \(pid)")
case "click":
    guard args.count == 4, let x = Double(args[2]), let y = Double(args[3]) else {
        fail("usage: click X Y")
    }
    let point = CGPoint(x: x, y: y)
    let source = CGEventSource(stateID: .hidSystemState)
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        guard let event = CGEvent(mouseEventSource: source, mouseType: type,
                                  mouseCursorPosition: point, mouseButton: .left) else {
            fail("could not create mouse event")
        }
        event.post(tap: .cghidEventTap)
        usleep(100_000)
    }
default:
    fail("usage: macos-window access | screens | bounds PID | click X Y")
}
