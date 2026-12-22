// cian.ime{} の helper として、Mac の入力ソースの ID を引数なしで表示し、引数の ID があれば切り替える。
// Windows では cian-ime.ps1 が同じ役目を持つ。どちらも OS の API を直接呼び、他のツールの導入を要らなくする。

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
// 有効な入力ソースから先に探す。入っているだけのソースは選べないため、選べない理由を自分で伝える。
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
