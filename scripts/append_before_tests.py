#!/usr/bin/env python3
"""Rust のファイルの末尾ではなく、`#[cfg(test)]` のテストモジュールの前に、別のファイルの中身を足す。
テストモジュールの後ろに足した項目は、Rust の lint が警告として拒否するためである。
"""
import sys
path, block_file = sys.argv[1], sys.argv[2]
s = open(path).read()
block = open(block_file).read()
i = s.rfind('#[cfg(test)]')
if i < 0:
    open(path, 'w').write(s.rstrip('\n') + '\n' + block)
else:
    open(path, 'w').write(s[:i] + block.strip('\n') + '\n\n' + s[i:])
