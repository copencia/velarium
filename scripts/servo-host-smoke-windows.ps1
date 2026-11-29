# Acceptance smoke tests for the Velarium host on Windows. The Windows
# counterpart of scripts/servo-host-smoke.sh, servo-host-ipc-smoke.sh and
# servo-host-m2-smoke.sh: same fixtures, same host markers, same expectations.
#
#   pwsh scripts/servo-host-smoke-windows.ps1 -Suite M1|IPC|M2
#
# Real input goes through the window system: the cursor is moved with
# SetCursorPos, clicks and keys are injected with SendInput, the window is
# resized with SetWindowPos and closed by posting WM_CLOSE, so the host sees
# the same messages a user would generate. This needs an interactive desktop
# session. Results are read back from the page's DOM report (VELARIUM_DOM).
#
# Requires scripts/servo-host-windows.ps1 to have built the host, and Node.js
# with npm for the IPC and M2 suites.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [ValidateSet('M1', 'IPC', 'M2')] [string] $Suite
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'host\target' }
$hostExe = Join-Path $targetDir 'debug\velarium-host.exe'
$out = Join-Path $root 'artifacts'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$name = $Suite.ToLowerInvariant()
$log = Join-Path $out "windows-$name-host.log"
$errLog = Join-Path $out "windows-$name-host.stderr.log"

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class VelariumWin32 {
    delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint cmd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out RECT r);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out RECT r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hwnd, ref POINT p);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", SetLastError = true)] static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern short VkKeyScan(char c);
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint code, uint mapType);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();

    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Explicit)] struct INPUTUNION { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
    [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public INPUTUNION u; }

    const uint INPUT_MOUSE = 0, INPUT_KEYBOARD = 1;
    const uint MOUSEEVENTF_LEFTDOWN = 0x2, MOUSEEVENTF_LEFTUP = 0x4;
    const uint KEYEVENTF_KEYUP = 0x2;
    const ushort VK_SHIFT = 0x10, VK_MENU = 0x12;
    const uint WM_CLOSE = 0x10;
    const uint SWP_NOMOVE = 0x2, SWP_NOZORDER = 0x4, SWP_NOACTIVATE = 0x10;

    /// The visible, unowned top-level window of a process, or zero.
    public static IntPtr FindMainWindow(int pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, l) => {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner == (uint)pid && IsWindowVisible(hwnd) && GetWindow(hwnd, 4) == IntPtr.Zero) {
                found = hwnd;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static string Title(IntPtr hwnd) {
        var s = new StringBuilder(512);
        GetWindowText(hwnd, s, s.Capacity);
        return s.ToString();
    }

    public static int[] ClientSize(IntPtr hwnd) {
        RECT r;
        GetClientRect(hwnd, out r);
        return new[] { r.Right - r.Left, r.Bottom - r.Top };
    }

    /// Screen rectangle of the client area: left, top, width, height.
    public static int[] ClientScreenRect(IntPtr hwnd) {
        var size = ClientSize(hwnd);
        var p = new POINT();
        ClientToScreen(hwnd, ref p);
        return new[] { p.X, p.Y, size[0], size[1] };
    }

    static void Send(INPUT[] inputs) {
        uint sent = SendInput((uint)inputs.Length, inputs, Marshal.SizeOf(typeof(INPUT)));
        if (sent != inputs.Length)
            throw new InvalidOperationException("SendInput injected " + sent + " of " + inputs.Length + " events (error " + Marshal.GetLastWin32Error() + ")");
    }

    static INPUT Key(ushort vk, bool up) {
        var i = new INPUT { type = INPUT_KEYBOARD };
        i.u.ki.wVk = vk;
        i.u.ki.wScan = (ushort)MapVirtualKey(vk, 0);
        i.u.ki.dwFlags = up ? KEYEVENTF_KEYUP : 0;
        return i;
    }

    static INPUT Mouse(uint flags) {
        var i = new INPUT { type = INPUT_MOUSE };
        i.u.mi.dwFlags = flags;
        return i;
    }

    /// Brings the window to the foreground. A tapped Alt key lifts the
    /// foreground lock that otherwise stops a background process doing this.
    public static bool Activate(IntPtr hwnd) {
        Send(new[] { Key(VK_MENU, false), Key(VK_MENU, true) });
        SetForegroundWindow(hwnd);
        return GetForegroundWindow() == hwnd;
    }

    /// Left click at a point in client coordinates (device pixels).
    public static void Click(IntPtr hwnd, int x, int y) {
        var p = new POINT { X = x, Y = y };
        ClientToScreen(hwnd, ref p);
        if (!SetCursorPos(p.X, p.Y))
            throw new InvalidOperationException("SetCursorPos failed (error " + Marshal.GetLastWin32Error() + ")");
        System.Threading.Thread.Sleep(150);
        Send(new[] { Mouse(MOUSEEVENTF_LEFTDOWN) });
        System.Threading.Thread.Sleep(50);
        Send(new[] { Mouse(MOUSEEVENTF_LEFTUP) });
    }

    /// Types text as virtual-key presses on the current keyboard layout.
    public static void Type(string text, int delayMs) {
        foreach (char c in text) {
            short scan = VkKeyScan(c);
            if (scan == -1) throw new ArgumentException("no key for character " + (int)c);
            ushort vk = (ushort)(scan & 0xff);
            bool shift = (scan & 0x100) != 0;
            if (shift) Send(new[] { Key(VK_SHIFT, false) });
            Send(new[] { Key(vk, false), Key(vk, true) });
            if (shift) Send(new[] { Key(VK_SHIFT, true) });
            System.Threading.Thread.Sleep(delayMs);
        }
    }

    public static void Press(ushort vk) { Send(new[] { Key(vk, false), Key(vk, true) }); }

    /// Resizes the window so that its client area is width x height.
    public static void ResizeClient(IntPtr hwnd, int width, int height) {
        RECT w, c;
        GetWindowRect(hwnd, out w);
        GetClientRect(hwnd, out c);
        int frameW = (w.Right - w.Left) - (c.Right - c.Left);
        int frameH = (w.Bottom - w.Top) - (c.Bottom - c.Top);
        if (!SetWindowPos(hwnd, IntPtr.Zero, 0, 0, width + frameW, height + frameH, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE))
            throw new InvalidOperationException("SetWindowPos failed (error " + Marshal.GetLastWin32Error() + ")");
    }

    /// Asks the window to close, as the title bar's close button does.
    public static void Close(IntPtr hwnd) {
        if (!PostMessage(hwnd, WM_CLOSE, IntPtr.Zero, IntPtr.Zero))
            throw new InvalidOperationException("PostMessage failed (error " + Marshal.GetLastWin32Error() + ")");
    }
}
'@
# Work in device pixels, as the host's layout hook does after scaling.
[void][VelariumWin32]::SetProcessDPIAware()

$script:proc = $null

function Read-Log {
    if (-not (Test-Path $log)) { return @() }
    # The host still has the file open for writing.
    $fs = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite, Delete')
    try {
        $reader = New-Object IO.StreamReader($fs, [Text.Encoding]::UTF8)
        return $reader.ReadToEnd() -split "`r?`n"
    } finally {
        $fs.Dispose()
    }
}

function Fail([string] $message) {
    Write-Host "$Suite SMOKE FAILED: $message"
    Write-Host '--- host stdout (tail) ---'
    Read-Log | Select-Object -Last 40 | ForEach-Object { Write-Host $_ }
    Write-Host '--- host stderr (tail) ---'
    if (Test-Path $errLog) { Get-Content $errLog -Tail 80 | ForEach-Object { Write-Host $_ } }
    if ($script:proc -and -not $script:proc.HasExited) { $script:proc.Kill() }
    exit 1
}

# First line starting with a marker (a regular expression), or $null.
function Find-Line([string] $pattern) {
    Read-Log | Where-Object { $_ -match "^$pattern" } | Select-Object -First 1
}

function Wait-For([string] $pattern, [int] $seconds) {
    for ($i = 0; $i -lt $seconds; $i++) {
        $line = Find-Line $pattern
        if ($line) { return $line }
        if ($script:proc.HasExited) { Fail "host exited (code $($script:proc.ExitCode)) before $pattern" }
        Start-Sleep -Seconds 1
    }
    Fail "timed out waiting for $pattern"
}

function Marker-Json([string] $marker) {
    $line = Find-Line "$marker "
    if (-not $line) { return $null }
    return $line.Substring($marker.Length + 1)
}

function Start-Host([string[]] $hostArgs) {
    if (-not (Test-Path $hostExe)) { Fail "host not built: $hostExe" }
    $quoted = $hostArgs | ForEach-Object { '"' + $_ + '"' }
    $script:proc = Start-Process -FilePath $hostExe -ArgumentList $quoted -PassThru -NoNewWindow `
        -RedirectStandardOutput $log -RedirectStandardError $errLog
    # Touch the handle now so ExitCode is still available after exit.
    $null = $script:proc.Handle
    $script:started = Get-Date
}

function Get-Window {
    for ($i = 0; $i -lt 30; $i++) {
        $hwnd = [VelariumWin32]::FindMainWindow($script:proc.Id)
        if ($hwnd -ne [IntPtr]::Zero) { return $hwnd }
        if ($script:proc.HasExited) { Fail 'host exited before showing a window' }
        Start-Sleep -Seconds 1
    }
    Fail 'no visible window'
}

function Save-Screenshot([IntPtr] $hwnd, [string] $file) {
    try {
        $r = [VelariumWin32]::ClientScreenRect($hwnd)
        $bitmap = New-Object System.Drawing.Bitmap($r[2], $r[3])
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $graphics.CopyFromScreen($r[0], $r[1], 0, 0, $bitmap.Size)
        $bitmap.Save((Join-Path $out $file), [System.Drawing.Imaging.ImageFormat]::Png)
        $graphics.Dispose(); $bitmap.Dispose()
    } catch {
        Write-Host "screenshot failed (non-fatal): $_"
    }
}

# Posts WM_CLOSE and requires a clean exit with the exit marker.
function Close-Host([IntPtr] $hwnd) {
    [VelariumWin32]::Close($hwnd)
    if (-not $script:proc.WaitForExit(30000)) { Fail 'host did not exit within 30s of close' }
    if ($script:proc.ExitCode -ne 0) { Fail "host exited with status $($script:proc.ExitCode)" }
    if (-not (Find-Line 'VELARIUM_HOST_EXIT')) { Fail 'no clean-exit marker' }
}

# Evaluates named checks against the report and fails listing every miss.
function Assert-Report($report, [System.Collections.Specialized.OrderedDictionary] $checks) {
    $failed = @()
    foreach ($entry in $checks.GetEnumerator()) {
        $ok = $false
        try { $ok = [bool](& $entry.Value $report) } catch { $ok = $false }
        if (-not $ok) { $failed += $entry.Key }
    }
    if ($failed) { Fail ("report did not match: " + ($failed -join ', ')) }
}

function Has($object, [string] $property) {
    $null -ne $object -and $object.PSObject.Properties.Name -contains $property
}

function Get-Layout {
    $json = Marker-Json 'VELARIUM_LAYOUT'
    Write-Host "layout: $json"
    $layout = $json | ConvertFrom-Json
    if ($null -eq $layout -or (Has $layout 'error')) { Fail "layout hook failed: $json" }
    return $layout
}

# Layout is in CSS px; input needs device px.
function To-Device($layout, $point) {
    $d = [double]$layout.devicePixelRatio
    return @([int][Math]::Round($point.x * $d), [int][Math]::Round($point.y * $d))
}

function Invoke-Npm([string] $dir, [string] $logName) {
    Push-Location $dir
    try {
        & npm ci --ignore-scripts --no-audit --no-fund *> (Join-Path $out "$logName-ci.log")
        if ($LASTEXITCODE -ne 0) { Get-Content (Join-Path $out "$logName-ci.log"); throw "npm ci failed in $dir" }
        & npm run build *> (Join-Path $out "$logName-build.log")
        if ($LASTEXITCODE -ne 0) { Get-Content (Join-Path $out "$logName-build.log"); throw "npm run build failed in $dir" }
    } finally {
        Pop-Location
    }
}

switch ($Suite) {
    'M1' {
        # A mouse click increments the counter, typed text (including a space)
        # reaches the input, a resize reaches the page, the window closes cleanly.
        $text = 'velarium 1'
        Start-Host @('--serve', "https://velarium.localhost=$root\fixtures\m1")
        $null = Wait-For 'VELARIUM_FIRST_PAINT' 240
        $null = Wait-For 'VELARIUM_LAYOUT' 120
        Write-Host "first paint and layout after $([int]((Get-Date) - $script:started).TotalSeconds)s"
        $layout = Get-Layout
        $hwnd = Get-Window
        Write-Host "window: '$([VelariumWin32]::Title($hwnd))' client $([VelariumWin32]::ClientSize($hwnd) -join 'x')"
        Write-Host "foreground: $([VelariumWin32]::Activate($hwnd))"
        Start-Sleep -Seconds 1
        $b = To-Device $layout $layout.increment
        $i = To-Device $layout $layout.input
        [VelariumWin32]::Click($hwnd, $b[0], $b[1]); Start-Sleep -Seconds 1
        [VelariumWin32]::Click($hwnd, $i[0], $i[1]); Start-Sleep -Seconds 1
        [VelariumWin32]::Type($text, 60); Start-Sleep -Seconds 1
        [VelariumWin32]::ResizeClient($hwnd, 1000, 700); Start-Sleep -Seconds 3
        Write-Host "client after resize: $([VelariumWin32]::ClientSize($hwnd) -join 'x')"
        Save-Screenshot $hwnd 'windows-m1-fixture.png'
        Close-Host $hwnd
        $json = Marker-Json 'VELARIUM_DOM'
        if (-not $json) { Fail 'no DOM report' }
        Write-Host "dom: $json"
        $times = [char]0x00D7
        Assert-Report ($json | ConvertFrom-Json) ([ordered]@{
            'count == 1'          = { param($r) $r.count -eq '1' }
            "input == '$text'"    = { param($r) $r.input -ceq $text }
            'size == 1000 x 700'  = { param($r) $r.size -eq "1000 $times 700" }
        })
        Write-Host 'M1 smoke passed: paint, mouse click, keyboard text, resize and clean exit verified via DOM.'
    }
    'IPC' {
        # Session handshake, a granted call, deny-by-default, a forged token,
        # and a hostile cross-origin frame (ADR 0003).
        Invoke-Npm (Join-Path $root 'sdk\typescript') 'windows-sdk'
        $sdk = Join-Path $root 'fixtures\ipc\sdk'
        if (Test-Path $sdk) { Remove-Item -Recurse -Force $sdk }
        Copy-Item -Recurse (Join-Path $root 'sdk\typescript\dist') $sdk
        Start-Host @(
            '--serve', "https://velarium.localhost=$root\fixtures\ipc",
            '--serve', "https://untrusted.velarium.localhost=$root\fixtures\ipc\untrusted",
            '--grant', 'https://velarium.localhost=velarium.runtime.info',
            '--grant', 'https://untrusted.velarium.localhost=velarium.runtime.info')
        $null = Wait-For 'VELARIUM_TITLE done' 240
        Start-Sleep -Seconds 1
        $hwnd = Get-Window
        Save-Screenshot $hwnd 'windows-ipc-fixture.png'
        Close-Host $hwnd
        $json = Marker-Json 'VELARIUM_DOM'
        if (-not $json) { Fail 'no report' }
        Write-Host "report: $json"
        # The untrusted origin is deliberately granted the same capability: the
        # frame must still fail, proving the denial comes from session/origin binding.
        Assert-Report ($json | ConvertFrom-Json) ([ordered]@{
            'handshake ok'              = { param($r) $r.handshake -eq 'ok' }
            'info.protocol == 1'        = { param($r) $r.info.protocol -eq 1 }
            'info.version is a string'  = { param($r) $r.info.version -is [string] }
            'unknown not_permitted'     = { param($r) $r.unknown -eq 'not_permitted' }
            'forged invalid_session'    = { param($r) $r.forged -eq 'invalid_session' }
            'frame handshake denied'    = { param($r) $r.frame.handshake -eq 'denied 403' }
            'stolen token rejected'     = { param($r) $r.frame.stolenToken -eq 'invalid_session' }
            'no error'                  = { param($r) -not (Has $r 'error') }
        })
        Write-Host 'IPC smoke passed: session, granted call, deny-by-default, forged token and cross-origin frame verified.'
    }
    'M2' {
        # React SPA: Home, a click to Details, history back/forward (called by
        # the fixture's hooks), focus + typing + Enter submit, localStorage
        # across a reload, a same-origin fetch, CSS grid and system font.
        $text = 'velarium m2'
        $fixture = Join-Path $root 'fixtures\m2'
        if (Test-Path "$fixture\dist") { Remove-Item -Recurse -Force "$fixture\dist" }
        Invoke-Npm $fixture 'windows-m2'
        Start-Host @('--serve', "https://velarium.localhost=$fixture\dist")
        $null = Wait-For 'VELARIUM_FIRST_PAINT' 240
        $null = Wait-For 'VELARIUM_LAYOUT' 120
        $layout = Get-Layout
        if ($layout.phase -ne 'home' -or $null -eq $layout.details -or $null -eq $layout.input) {
            Fail 'fixture was not rendered at first load'
        }
        $hwnd = Get-Window
        Write-Host "foreground: $([VelariumWin32]::Activate($hwnd))"
        Start-Sleep -Seconds 1
        $d = To-Device $layout $layout.details
        $i = To-Device $layout $layout.input
        [VelariumWin32]::Click($hwnd, $d[0], $d[1])
        $null = Wait-For 'VELARIUM_TITLE velarium-m2-(history|done)' 30
        if (-not (Find-Line 'VELARIUM_TITLE velarium-m2-history')) { Fail 'history steps did not complete' }
        Start-Sleep -Seconds 1
        [VelariumWin32]::Click($hwnd, $i[0], $i[1]); Start-Sleep -Seconds 1
        [VelariumWin32]::Type($text, 60); Start-Sleep -Seconds 1
        [VelariumWin32]::Press(0x0D) # VK_RETURN
        $null = Wait-For 'VELARIUM_TITLE velarium-m2-done' 60
        Start-Sleep -Seconds 2
        Save-Screenshot $hwnd 'windows-m2-fixture.png'
        Close-Host $hwnd
        $json = Marker-Json 'VELARIUM_DOM'
        if (-not $json) { Fail 'no DOM report' }
        Write-Host "report: $json"
        Set-Content -Path (Join-Path $out 'windows-m2-report.json') -Value $json -Encoding utf8
        Assert-Report ($json | ConvertFrom-Json) ([ordered]@{
            'phase done, no error'     = { param($r) $r.phase -eq 'done' -and -not (Has $r 'error') }
            'two loads'                = { param($r) $r.loads -eq 2 }
            'initial Home'             = { param($r) $r.initial.view -eq 'Home' -and $r.initial.hash -eq '' }
            'click to Details'         = { param($r) $r.details.view -eq 'Details' -and $r.details.hash -eq '#/details' }
            'history back'             = { param($r) $r.back.view -eq 'Home' -and $r.back.hash -eq '' }
            'history forward'          = { param($r) $r.forward.view -eq 'Details' -and $r.forward.hash -eq '#/details' }
            'focused input, submit'    = { param($r) $r.submit.focusedInput -and $r.submit.defaultPrevented }
            'typed and stored'         = { param($r) $r.submit.input -ceq $text -and $r.submit.stored -ceq $text -and $r.submit.localStorage -ceq $text }
            'localStorage after reload'= { param($r) $r.reload.stored -ceq $text -and $r.reload.view -eq 'Details' }
            'same-origin fetch'        = { param($r) $r.reload.fetch -eq 'ok' }
            'CSS grid'                 = { param($r) $r.styles.mainDisplay -eq 'grid' -and $r.styles.mainRowGap -eq '16px' }
            'system-ui font'           = { param($r) $r.styles.bodyFontFamily -match 'system-ui' -and $r.styles.bodyFontSize -eq '18px' }
            'heading has size'         = { param($r) $r.styles.headingSize.width -gt 0 -and $r.styles.headingSize.height -gt 0 }
        })
        Write-Host 'M2 smoke passed: Home, Details click, back/forward, focus + typing + Enter submit, localStorage across reload, same-origin fetch, CSS grid and system font verified via DOM.'
    }
}
