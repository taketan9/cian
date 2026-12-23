// cian.ime{} の helper に指定する macOS 用のツールである。引数が無ければ今の入力ソースの ID を表示し、ID があれば切り替える。
// Windows では cian-ime.ps1 を使う。どちらも OS の API を直接呼ぶため、ほかのツールは不要である。

import Carbon
import Foundation

func currentSourceID() -> String {
    guard let src = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue(),
          let raw = TISGetInputSourceProperty(src, kTISPropertyInputSourceID)
    else { return "" }
    return Unmanaged<CFString>.fromOpaque(raw).takeUnretainedValue() as String
}

let args = CommandLine.arguments
guard args.count > 1 else {
    print(currentSourceID())
    exit(0)
}

let wanted = args[1]
// 有効な入力ソースを先に探し、無ければ、インストールだけされている入力ソースも探す。有効でない入力ソースには切り替えられず、理由を表示する。
func find(_ id: String, installedToo: Bool) -> TISInputSource? {
    let filter = [kTISPropertyInputSourceID as String: id] as CFDictionary
    let list = TISCreateInputSourceList(filter, installedToo)?.takeRetainedValue()
    return (list as? [TISInputSource])?.first
}

guard let source = find(wanted, installedToo: false) ?? find(wanted, installedToo: true) else {
    FileHandle.standardError.write(
        "cian-ime: no input source \"\(wanted)\" (current: \(currentSourceID()))\n"
            .data(using: .utf8)!)
    exit(1)
}

let status = TISSelectInputSource(source)
if status != noErr {
    FileHandle.standardError.write(
        "cian-ime: could not select \"\(wanted)\" (OSStatus \(status))\n".data(using: .utf8)!)
    exit(2)
}
