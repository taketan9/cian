# cian.ime{} の helper に指定するツールで、最前面のウィンドウの IME を操作する。引数が無ければ状態を "on" か "off" で表示し、あれば切り替える。
# Windows の IME はウィンドウごとにオンとオフを切り替える。macOS 用の cian-ime.swift と違い、入力ソースの ID は使わない。

param([string]$Want)

$sig = @'
using System;
using System.Runtime.InteropServices;

public static class CianIme {
    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();

    // The IME's own window for a given one. Everything below hangs off it.
    [DllImport("imm32.dll")]
    public static extern IntPtr ImmGetDefaultIMEWnd(IntPtr hWnd);

    [DllImport("user32.dll", CharSet = CharSet.Auto)]
    public static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    // WM_IME_CONTROL, with the two sub-commands that read and write the
    // open/closed state. 0x005 is get, 0x006 is set.
    const uint WM_IME_CONTROL = 0x0283;
    static readonly IntPtr IMC_GETOPENSTATUS = (IntPtr)0x005;
    static readonly IntPtr IMC_SETOPENSTATUS = (IntPtr)0x006;

    public static bool IsOpen() {
        IntPtr ime = ImmGetDefaultIMEWnd(GetForegroundWindow());
        if (ime == IntPtr.Zero) { return false; }
        return SendMessage(ime, WM_IME_CONTROL, IMC_GETOPENSTATUS, IntPtr.Zero) != IntPtr.Zero;
    }

    public static bool Set(bool open) {
        IntPtr ime = ImmGetDefaultIMEWnd(GetForegroundWindow());
        if (ime == IntPtr.Zero) { return false; }
        SendMessage(ime, WM_IME_CONTROL, IMC_SETOPENSTATUS, (IntPtr)(open ? 1 : 0));
        return true;
    }
}
'@

Add-Type -TypeDefinition $sig -Language CSharp | Out-Null

if ([string]::IsNullOrWhiteSpace($Want)) {
    # 引数が無い場合は今の状態を表示する。cian は表示された値を記録し、元に戻すときに引数として渡す。
    if ([CianIme]::IsOpen()) { Write-Output "on" } else { Write-Output "off" }
    exit 0
}

$want = $Want.Trim().ToLowerInvariant()
if ($want -ne "on" -and $want -ne "off") {
    # on・off 以外の引数は、エラーを表示して終了する。
    Write-Error "cian-ime: expected 'on' or 'off', got '$Want'"
    exit 1
}

if (-not [CianIme]::Set($want -eq "on")) {
    Write-Error "cian-ime: the focused window has no IME to switch"
    exit 1
}
exit 0
