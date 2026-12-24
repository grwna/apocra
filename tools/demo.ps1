param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$OutDir
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class W {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32")] public static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
    [DllImport("user32")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32")] public static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
    public static IntPtr FindDlgItem(IntPtr parent, int id) {
        IntPtr direct = GetDlgItem(parent, id);
        if (direct != IntPtr.Zero) return direct;
        for (IntPtr c = GetWindow(parent, 5); c != IntPtr.Zero; c = GetWindow(c, 2)) {
            if (Cls(c) == "ApocraPage" && (GetWindowLong(c, -16) & 0x10000000) != 0) {
                IntPtr child = GetDlgItem(c, id);
                if (child != IntPtr.Zero) return child;
            }
        }
        return IntPtr.Zero;
    }
    [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32")] public static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32")] public static extern int GetDlgCtrlID(IntPtr h);
    [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder b, int n);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, StringBuilder l);
    [DllImport("user32")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32")] public static extern bool GetCursorPos(out POINT p);
    [DllImport("user32")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string title);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct NOTIFYICONIDENTIFIER { public uint cbSize; public IntPtr hWnd; public uint uID; public Guid guidItem; }
    [DllImport("shell32")] public static extern int Shell_NotifyIconGetRect(ref NOTIFYICONIDENTIFIER id, out RECT r);
    public static IntPtr VisibleByClass(string cls) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, _) => { if (IsWindowVisible(h) && Cls(h) == cls) { found = h; return false; } return true; }, IntPtr.Zero);
        return found;
    }
    public static List<IntPtr> TopLevel(uint pid) {
        var o = new List<IntPtr>();
        EnumWindows((h, _) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) o.Add(h); return true; }, IntPtr.Zero);
        return o;
    }
    public static string Cls(IntPtr h) { var b = new StringBuilder(64); GetClassName(h, b, 64); return b.ToString(); }
    public static string Text(IntPtr h) { var b = new StringBuilder(4096); SendMessage(h, 0x000D, (IntPtr)4096, b); return b.ToString(); }
    public static void SetText(IntPtr h, string s) { SendMessage(h, 0x000C, IntPtr.Zero, s); }
}
'@

[void][W]::SetProcessDpiAwarenessContext([IntPtr](-4)) # PER_MONITOR_AWARE_V2

$ID_OK = 1; $ID_BACK = 2; $ID_ERR = 12
$ID_MASTER = 20; $ID_CONFIRM = 21
$ID_SEARCH = 30; $ID_ADD = 31; $ID_SETTINGS = 32; $ID_LOCK = 33; $ID_QUIT = 35
$ID_PLATFORM = 40; $ID_USER = 41; $ID_PASS = 42; $ID_EMAIL = 44
$ID_LIST = 60
$ID_NAV_APPEARANCE = 162; $ID_THEME_DARK = 165
$ROW_BASE = 1000; $S_COPY = 2
$WM_TRAY = 0x8001; $NIN_SELECT = 0x400

$MASTER_PW = 'demo-master-2026'

$Work = Split-Path $Exe -Parent
$Vault = Join-Path $Work 'demo-vault.db'
if (Test-Path $Vault) { Remove-Item $Vault -Force }
if (Test-Path $OutDir) { Remove-Item $OutDir -Recurse -Force }
New-Item -ItemType Directory -Force $OutDir | Out-Null

$script:proc = $null
$script:main = [IntPtr]::Zero
$script:popup = [IntPtr]::Zero

function Windows { @([W]::TopLevel([uint32]$script:proc.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraWindow' }) }
function Launch {
    $script:proc = Start-Process -FilePath $Exe -ArgumentList @('--vault', "`"$Vault`"") -PassThru
    if (-not (WaitFor { (Windows).Count -ge 2 } 8000)) { throw 'app windows did not appear' }
    $tops = Windows
    $script:popup = $tops | Where-Object { ([W]::GetWindowLong($_, -20) -band 0x80) -ne 0 } | Select-Object -First 1
    $script:main = $tops | Where-Object { $_ -ne $script:popup } | Select-Object -First 1
}
function WaitFor([scriptblock]$cond, [int]$ms = 5000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $ms) {
        if (& $cond) { return $true }
        Start-Sleep -Milliseconds 25
    }
    return [bool](& $cond)
}
function Ctl([IntPtr]$parent, [int]$id) { [W]::FindDlgItem($parent, $id) }
function Sync([IntPtr]$hwnd) { [void][W]::SendMessage($hwnd, 0, [IntPtr]::Zero, [IntPtr]::Zero) }
function Has([IntPtr]$parent, [int]$id) { Sync $parent; (Ctl $parent $id) -ne [IntPtr]::Zero }
function Txt([IntPtr]$parent, [int]$id) { [W]::Text((Ctl $parent $id)) }
function Type-Into([IntPtr]$parent, [int]$id, [string]$s) { [W]::SetText((Ctl $parent $id), $s) }
function Click([IntPtr]$parent, [int]$id) {
    $c = Ctl $parent $id
    if ($c -eq [IntPtr]::Zero) { throw "control $id missing" }
    [void][W]::SendMessage($parent, 0x0111, [IntPtr][W]::GetDlgCtrlID($c), $c)
}
function RowCtl([IntPtr]$surface, [int]$row, [int]$slot) { Ctl (Ctl $surface $ID_LIST) ($ROW_BASE + $row * 10 + $slot) }
function VisibleRows([IntPtr]$surface) {
    $out = @()
    for ($i = 0; $i -lt 40; $i++) {
        $c = RowCtl $surface $i 0
        if ($c -eq [IntPtr]::Zero) { break }
        if ([W]::IsWindowVisible($c)) { $out += [W]::Text($c) }
    }
    ,$out
}
function Brightness([IntPtr]$hwnd) {
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($hwnd, [ref]$r)
    $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $dc = $g.GetHdc()
    [void][W]::PrintWindow($hwnd, $dc, 2)
    $g.ReleaseHdc($dc); $g.Dispose()
    $px = $bmp.GetPixel([int]($bmp.Width / 2), $bmp.Height - 30)
    $bmp.Dispose()
    if ($px.GetBrightness() -gt 0.5) { 'light' } else { 'dark' }
}
function AddAccountSeed([string]$name, [string]$email, [string]$user, [string]$password) {
    Click $script:main $ID_ADD
    if (-not (WaitFor { Has $script:main $ID_PASS })) { throw 'add page did not open' }
    Type-Into $script:main $ID_PLATFORM $name
    if ($email) { Type-Into $script:main $ID_EMAIL $email }
    Type-Into $script:main $ID_USER $user
    Type-Into $script:main $ID_PASS $password
    Click $script:main $ID_OK
    if (-not (WaitFor { Has $script:main $ID_SEARCH })) { throw "saving $name failed: $(Txt $script:main $ID_ERR)" }
}

# ---------- Recording state ----------
$script:frames = New-Object System.Collections.ArrayList
$script:times = New-Object System.Collections.ArrayList
$script:sw = New-Object Diagnostics.Stopwatch
$script:frameIndex = 0
$script:cw = 1024; $script:ch = 768
$script:framesDir = $OutDir
$script:capMode = 'window'
$script:capHwnd = [IntPtr]::Zero
$script:capSrcX = 0; $script:capSrcY = 0; $script:capSrcW = 0; $script:capSrcH = 0
$script:capOffX = 0; $script:capOffY = 0; $script:capCaption = ''
$script:useRealCursor = $false
$script:cursorX = 0.0; $script:cursorY = 0.0
$script:clickX = 0.0; $script:clickY = 0.0; $script:clickMs = -100000.0
$script:origCursor = $null
$script:pointer = @(
    @(0.0, 0.0), @(0.0, 16.5), @(4.2, 12.6), @(7.3, 19.4),
    @(9.4, 18.4), @(6.3, 11.7), @(11.5, 11.7)
)

function NowMs { return $script:sw.Elapsed.TotalMilliseconds }

function CaptureFrame {
    if ($script:useRealCursor) {
        $pt = New-Object W+POINT
        [void][W]::GetCursorPos([ref]$pt)
        $script:cursorX = $pt.X; $script:cursorY = $pt.Y
    }
    if ($script:capMode -eq 'window') {
        $wr = New-Object W+RECT
        [void][W]::GetWindowRect($script:capHwnd, [ref]$wr)
        $sx = $wr.L; $sy = $wr.T
        $swid = [Math]::Max(1, $wr.R - $wr.L)
        $shei = [Math]::Max(1, $wr.B - $wr.T)
        $win = New-Object Drawing.Bitmap $swid, $shei
        $wg = [Drawing.Graphics]::FromImage($win)
        $dc = $wg.GetHdc()
        [void][W]::PrintWindow($script:capHwnd, $dc, 2)
        $wg.ReleaseHdc($dc); $wg.Dispose()
    } else {
        $sx = $script:capSrcX; $sy = $script:capSrcY
        $swid = $script:capSrcW; $shei = $script:capSrcH
        $win = New-Object Drawing.Bitmap $swid, $shei
        $wg = [Drawing.Graphics]::FromImage($win)
        $wg.CopyFromScreen($sx, $sy, 0, 0, (New-Object Drawing.Size $swid, $shei))
        $wg.Dispose()
    }

    $canvas = New-Object Drawing.Bitmap $script:cw, $script:ch
    $g = [Drawing.Graphics]::FromImage($canvas)
    $g.Clear([Drawing.Color]::FromArgb(0x14, 0x17, 0x1D))
    $g.DrawImage($win, $script:capOffX, $script:capOffY, $swid, $shei)
    $win.Dispose()

    $g.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.TextRenderingHint = [Drawing.Text.TextRenderingHint]::AntiAliasGridFit

    if ($script:capCaption) {
        $font = New-Object Drawing.Font -ArgumentList 'Segoe UI', 12, ([Drawing.FontStyle]::Regular), ([Drawing.GraphicsUnit]::Point)
        $brush = New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(0x8A, 0x94, 0xA6))
        $sz = $g.MeasureString($script:capCaption, $font)
        $tx = ($script:cw - $sz.Width) / 2
        $ty = $script:capOffY - 40
        $g.DrawString($script:capCaption, $font, $brush, [single]$tx, [single]$ty)
        $brush.Dispose(); $font.Dispose()
    }

    $cx = $script:cursorX - $sx + $script:capOffX
    $cy = $script:cursorY - $sy + $script:capOffY

    $elapsed = $script:sw.Elapsed.TotalMilliseconds - $script:clickMs
    if ($elapsed -ge 0 -and $elapsed -lt 380) {
        $rx = $script:clickX - $sx + $script:capOffX
        $ry = $script:clickY - $sy + $script:capOffY
        $t = $elapsed / 380.0
        $rad = 5.0 + 20.0 * $t
        $a = [int](230 * (1.0 - $t))
        $pen = New-Object Drawing.Pen ([Drawing.Color]::FromArgb($a, 0x6C, 0xC4, 0x9B)), 2.5
        $g.DrawEllipse($pen, [single]($rx - $rad), [single]($ry - $rad), [single](2 * $rad), [single](2 * $rad))
        $pen.Dispose()
    }

    $sc = 1.5
    $pts = New-Object 'Drawing.PointF[]' $script:pointer.Count
    $shp = New-Object 'Drawing.PointF[]' $script:pointer.Count
    for ($i = 0; $i -lt $script:pointer.Count; $i++) {
        $px = $cx + $script:pointer[$i][0] * $sc
        $py = $cy + $script:pointer[$i][1] * $sc
        $pts[$i] = New-Object Drawing.PointF ([single]$px), ([single]$py)
        $shp[$i] = New-Object Drawing.PointF ([single]($px + 1.5)), ([single]($py + 1.5))
    }
    $shadowBrush = New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(90, 0, 0, 0))
    $g.FillPolygon($shadowBrush, $shp)
    $shadowBrush.Dispose()
    $g.FillPolygon([Drawing.Brushes]::White, $pts)
    $outline = New-Object Drawing.Pen ([Drawing.Color]::FromArgb(0x0B, 0x0D, 0x11)), 1.8
    $g.DrawPolygon($outline, $pts)
    $outline.Dispose()

    $script:frameIndex++
    $name = 'frame_{0:d5}.png' -f $script:frameIndex
    $path = Join-Path $script:framesDir $name
    $canvas.Save($path, [Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose()
    $canvas.Dispose()

    [void]$script:frames.Add($name)
    [void]$script:times.Add((NowMs))
}

function Hold([int]$ms) {
    $end = $script:sw.Elapsed.TotalMilliseconds + $ms
    do {
        CaptureFrame
        $remain = $end - $script:sw.Elapsed.TotalMilliseconds
        if ($remain -gt 0) { Start-Sleep -Milliseconds ([Math]::Min(35, [int]$remain)) }
    } while ($script:sw.Elapsed.TotalMilliseconds -lt $end)
}

function WaitCapturing([scriptblock]$cond, [int]$ms = 8000) {
    $end = $script:sw.Elapsed.TotalMilliseconds + $ms
    while ($script:sw.Elapsed.TotalMilliseconds -lt $end) {
        CaptureFrame
        if (& $cond) { return $true }
        Start-Sleep -Milliseconds 20
    }
    return [bool](& $cond)
}

function CenterOf([IntPtr]$hwnd) {
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($hwnd, [ref]$r)
    return @([int](($r.L + $r.R) / 2), [int](($r.T + $r.B) / 2))
}
function FieldPoint([IntPtr]$hwnd) {
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($hwnd, [ref]$r)
    $w = $r.R - $r.L
    $dx = [Math]::Min(70, [int]($w / 4))
    return @([int]($r.L + $dx), [int](($r.T + $r.B) / 2))
}

function MoveCursor([int]$tx, [int]$ty, [int]$ms) {
    $sx = $script:cursorX; $sy = $script:cursorY
    $start = $script:sw.Elapsed.TotalMilliseconds
    do {
        $t = ($script:sw.Elapsed.TotalMilliseconds - $start) / $ms
        if ($t -gt 1) { $t = 1 }
        if ($t -lt 0.5) { $e = 4 * $t * $t * $t } else { $e = 1 - [Math]::Pow(-2 * $t + 2, 3) / 2 }
        $script:cursorX = $sx + ($tx - $sx) * $e
        $script:cursorY = $sy + ($ty - $sy) * $e
        CaptureFrame
        Start-Sleep -Milliseconds 15
    } while ($t -lt 1)
    $script:cursorX = $tx; $script:cursorY = $ty
}

function ClickControl([IntPtr]$win, [int]$id) {
    $h = Ctl $win $id
    if ($h -eq [IntPtr]::Zero) { throw "control $id missing for click" }
    $c = CenterOf $h
    MoveCursor $c[0] $c[1] 340
    $script:clickX = $c[0]; $script:clickY = $c[1]; $script:clickMs = $script:sw.Elapsed.TotalMilliseconds
    CaptureFrame
    [void][W]::SendMessage($win, 0x0111, [IntPtr][W]::GetDlgCtrlID($h), $h)
}

function ClickField([IntPtr]$win, [int]$id) {
    $h = Ctl $win $id
    if ($h -eq [IntPtr]::Zero) { throw "field $id missing for click" }
    $c = FieldPoint $h
    MoveCursor $c[0] $c[1] 300
    $script:clickX = $c[0]; $script:clickY = $c[1]; $script:clickMs = $script:sw.Elapsed.TotalMilliseconds
    Hold 80
}

function TypeAnimated([IntPtr]$win, [int]$id, [string]$s, [int]$charMs = 18) {
    $h = Ctl $win $id
    for ($i = 1; $i -le $s.Length; $i++) {
        [W]::SetText($h, $s.Substring(0, $i))
        CaptureFrame
        Start-Sleep -Milliseconds $charMs
    }
    Hold 80
}

function BeginSegment([string]$name) {
    $script:framesDir = Join-Path $OutDir $name
    New-Item -ItemType Directory -Force $script:framesDir | Out-Null
    $script:frames = New-Object System.Collections.ArrayList
    $script:times = New-Object System.Collections.ArrayList
    $script:frameIndex = 0
    $script:clickMs = -100000.0
    $script:sw.Restart()
}

function EndSegment([string]$name) {
    $lines = New-Object System.Collections.Generic.List[string]
    for ($i = 0; $i -lt $script:frames.Count; $i++) {
        if ($i -lt $script:frames.Count - 1) { $dur = ($script:times[$i + 1] - $script:times[$i]) / 1000.0 } else { $dur = 0.7 }
        if ($dur -lt 0.001) { $dur = 0.001 }
        if ($dur -gt 0.25) { $dur = 0.25 }
        $lines.Add("file '$($script:frames[$i])'")
        $lines.Add(('duration {0:F4}' -f $dur))
    }
    $lines.Add("file '$($script:frames[$script:frames.Count - 1])'")
    [IO.File]::WriteAllLines((Join-Path $script:framesDir 'concat.txt'), $lines.ToArray())
    $timeline = New-Object System.Collections.Generic.List[string]
    for ($i = 0; $i -lt $script:frames.Count; $i++) {
        $timeline.Add(('{0}|{1}' -f $script:frames[$i], [int64][Math]::Round($script:times[$i])))
    }
    [IO.File]::WriteAllLines((Join-Path $script:framesDir 'timeline.txt'), $timeline.ToArray())
    Write-Output "  $name`: wrote $($script:frames.Count) frames, $([Math]::Round(($script:times[$script:times.Count - 1]) / 1000.0, 1)) s"
}

function Find-ApocraButton([IntPtr]$rootHwnd) {
    if ($rootHwnd -eq [IntPtr]::Zero) { return $null }
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($rootHwnd)
        $els = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        foreach ($el in $els) {
            $cur = $el.Current
            if ($cur.ControlType.ProgrammaticName -ne 'ControlType.Button') { continue }
            if ($cur.AutomationId -ne 'NotifyItemIcon') { continue }
            $name = $cur.Name
            if ($name -and $name.StartsWith('Apocra')) {
                $rect = $cur.BoundingRectangle
                if ($rect.Width -gt 0 -and $rect.Height -gt 0) {
                    return @{ X = [int]($rect.X + $rect.Width / 2); Y = [int]($rect.Y + $rect.Height / 2); Name = $name }
                }
            }
        }
    } catch {}
    return $null
}

function OverflowHwnd { return [W]::VisibleByClass('TopLevelWindowForOverflowXamlIsland') }

function Find-OverflowButton([IntPtr]$rootHwnd) {
    if ($rootHwnd -eq [IntPtr]::Zero) { return $null }
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($rootHwnd)
        $els = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        foreach ($el in $els) {
            $cur = $el.Current
            if ($cur.ControlType.ProgrammaticName -ne 'ControlType.Button') { continue }
            if ($cur.Name -ne 'Show Hidden Icons') { continue }
            $rect = $cur.BoundingRectangle
            if ($rect.Width -gt 0 -and $rect.Height -gt 0) {
                return @{ X = [int]($rect.X + $rect.Width / 2); Y = [int]($rect.Y + $rect.Height / 2); Name = $cur.Name }
            }
        }
    } catch {}
    return $null
}

function MoveRealCursor([int]$tx, [int]$ty, [int]$ms) {
    $pt = New-Object W+POINT
    [void][W]::GetCursorPos([ref]$pt)
    $sx = $pt.X; $sy = $pt.Y
    $start = $script:sw.Elapsed.TotalMilliseconds
    do {
        $t = ($script:sw.Elapsed.TotalMilliseconds - $start) / $ms
        if ($t -gt 1) { $t = 1 }
        if ($t -lt 0.5) { $e = 4 * $t * $t * $t } else { $e = 1 - [Math]::Pow(-2 * $t + 2, 3) / 2 }
        $x = [int]($sx + ($tx - $sx) * $e)
        $y = [int]($sy + ($ty - $sy) * $e)
        [void][W]::SetCursorPos($x, $y)
        CaptureFrame
        Start-Sleep -Milliseconds 15
    } while ($t -lt 1)
    [void][W]::SetCursorPos($tx, $ty)
    CaptureFrame
}

function RealClickAt([int]$x, [int]$y) {
    [void][W]::SetCursorPos($x, $y)
    Start-Sleep -Milliseconds 80
    $script:clickX = $x; $script:clickY = $y; $script:clickMs = $script:sw.Elapsed.TotalMilliseconds
    CaptureFrame
    [W]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 70
    [W]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Hold 120
}

try {
    Write-Output 'Seeding demo vault...'
    Launch
    if (-not (WaitFor { Has $script:main $ID_CONFIRM } 8000)) { throw 'setup page did not appear' }
    Type-Into $script:main $ID_MASTER $MASTER_PW
    Type-Into $script:main $ID_CONFIRM $MASTER_PW
    Click $script:main $ID_OK
    if (-not (WaitFor { Has $script:main $ID_SEARCH } 15000)) { throw "setup failed: $(Txt $script:main $ID_ERR)" }
    AddAccountSeed 'GitHub' 'demo@example.test' 'demo_user' 'Demo-GitHub-Pass1!'
    AddAccountSeed 'Proton Mail' 'demo@proton.example' 'demo' 'Demo-Proton-Pass1!'

    Click $script:main $ID_SETTINGS
    [void](WaitFor { Has $script:main $ID_NAV_APPEARANCE })
    Click $script:main $ID_NAV_APPEARANCE
    [void](WaitFor { Has $script:main $ID_THEME_DARK })
    Click $script:main $ID_THEME_DARK
    if (-not (WaitFor { (Brightness $script:main) -eq 'dark' } 3000)) { throw 'dark theme did not apply' }
    Click $script:main $ID_BACK
    [void](WaitFor { Has $script:main $ID_SEARCH })

    Click $script:main $ID_SETTINGS
    [void](WaitFor { Has $script:main $ID_QUIT })
    Click $script:main $ID_QUIT
    if (-not $script:proc.WaitForExit(5000)) { $script:proc.Kill() }
    Start-Sleep -Milliseconds 400
    Write-Output '  demo vault ready'

    Write-Output 'Recording main...'
    Launch
    if (-not (WaitFor { Has $script:main $ID_MASTER } 8000)) { throw 'unlock page did not appear' }
    if ((Brightness $script:main) -ne 'dark') { Write-Output '  warning: unlock page is not dark' }
    [void][W]::SetWindowPos($script:main, [IntPtr]::Zero, 260, 260, 1024, 768, 0x16)
    Start-Sleep -Milliseconds 150

    $mr = New-Object W+RECT
    [void][W]::GetWindowRect($script:main, [ref]$mr)
    $script:cw = $mr.R - $mr.L
    $script:ch = $mr.B - $mr.T
    Write-Output "  main rect $($mr.R - $mr.L)x$($mr.B - $mr.T) at $($mr.L),$($mr.T)"
    $script:capMode = 'window'
    $script:useRealCursor = $false
    $script:capHwnd = $script:main
    $script:capOffX = 0; $script:capOffY = 0; $script:capCaption = ''
    $script:cursorX = $mr.L + [int]($script:cw * 0.80)
    $script:cursorY = $mr.T + [int]($script:ch * 0.86)
    BeginSegment 'main'

    Hold 600
    ClickField $script:main $ID_MASTER
    TypeAnimated $script:main $ID_MASTER $MASTER_PW 18
    Hold 200
    ClickControl $script:main $ID_OK
    if (-not (WaitCapturing { Has $script:main $ID_SEARCH } 15000)) { throw "unlock failed: $(Txt $script:main $ID_ERR)" }
    Hold 800

    ClickControl $script:main $ID_ADD
    if (-not (WaitCapturing { Has $script:main $ID_PASS } 3000)) { throw 'add page did not open' }
    $script:clickMs = -100000.0
    Hold 250
    ClickField $script:main $ID_PLATFORM
    TypeAnimated $script:main $ID_PLATFORM 'Steam' 20
    ClickField $script:main $ID_EMAIL
    TypeAnimated $script:main $ID_EMAIL 'demo@steam.test' 18
    ClickField $script:main $ID_USER
    TypeAnimated $script:main $ID_USER 'demo_player' 18
    ClickField $script:main $ID_PASS
    TypeAnimated $script:main $ID_PASS 'DemoPass123!' 18
    Hold 150
    ClickControl $script:main $ID_OK
    if (-not (WaitCapturing { Has $script:main $ID_SEARCH } 5000)) { throw "saving failed: $(Txt $script:main $ID_ERR)" }
    $script:clickMs = -100000.0
    Hold 1000

    $rowH = RowCtl $script:main 0 0
    if ($rowH -ne [IntPtr]::Zero) {
        $c = CenterOf $rowH
        MoveCursor $c[0] $c[1] 380
    }
    Hold 500
    EndSegment 'main'

    Write-Output 'Preparing tray recording...'
    [void][W]::PostMessage($script:main, 0x0112, [IntPtr]0xF020, [IntPtr]::Zero)
    if (-not (WaitFor { [W]::IsIconic($script:main) } 3000)) { throw 'minimize failed' }
    Start-Sleep -Milliseconds 500

    $op = New-Object W+POINT
    [void][W]::GetCursorPos([ref]$op)
    $script:origCursor = @($op.X, $op.Y)

    $trayRoot = [W]::VisibleByClass('Shell_TrayWnd')
    $trayEl = Find-ApocraButton $trayRoot
    $hidden = $false
    if ($trayEl) {
        $target = $trayEl
        Write-Output '  tray icon is pinned on the taskbar'
    } else {
        $hidden = $true
        $chev = Find-OverflowButton $trayRoot
        if (-not $chev) { throw 'overflow chevron not found' }
        $target = $chev
        Write-Output '  tray icon is in the overflow area; will click the chevron first'
    }

    $cx = $target.X; $cy = $target.Y
    $screen = [Windows.Forms.Screen]::FromPoint((New-Object Drawing.Point $cx, $cy))
    $bounds = $screen.Bounds
    $origRw = 560
    $rw = [int]($origRw * 0.75) # 420 (cuts 25% off the right side)
    $rh = 570
    if ($rw -gt $bounds.Width) { $rw = $bounds.Width }
    if ($rh -gt $bounds.Height) { $rh = $bounds.Height }
    $rx = $cx - [int]($origRw / 2)
    if ($rx + $rw -gt $bounds.Right) { $rx = $bounds.Right - $rw }
    if ($rx -lt $bounds.Left) { $rx = $bounds.Left }
    $ry = $bounds.Bottom - $rh
    if ($ry -lt $bounds.Top) { $ry = $bounds.Top }

    $script:capMode = 'screen'
    $script:useRealCursor = $true
    $script:capSrcX = $rx; $script:capSrcY = $ry; $script:capSrcW = $rw; $script:capSrcH = $rh
    $script:capOffX = [int](($script:cw - $rw) / 2)
    $script:capOffY = [int](($script:ch - $rh) / 2)
    $script:capCaption = 'Tray'
    Write-Output "  tray region ${rw}x${rh} at $rx,$ry"

    $sx = [Math]::Min($bounds.Right - 80, $cx + 200)
    $sy = [Math]::Max($bounds.Top + 80, $ry + 460)
    [void][W]::SetCursorPos($sx, $sy)
    Start-Sleep -Milliseconds 120
    BeginSegment 'tray'
    Hold 450

    if ($hidden) {
        MoveRealCursor $target.X $target.Y 600
        Hold 450
        RealClickAt $target.X $target.Y
        if (-not (WaitCapturing { (OverflowHwnd) -ne [IntPtr]::Zero } 2500)) { throw 'overflow flyout did not open' }
        Hold 600
        $script:found = $null
        if (-not (WaitCapturing { $script:found = Find-ApocraButton (OverflowHwnd); ($null -ne $script:found) } 2500)) { throw 'Apocra icon not found in overflow' }
        $t2 = $script:found
        Write-Output "  overflow icon at $($t2.X),$($t2.Y) [$($t2.Name)]"
        MoveRealCursor $t2.X $t2.Y 600
        Hold 550
        RealClickAt $t2.X $t2.Y
    } else {
        MoveRealCursor $target.X $target.Y 600
        Hold 550
        RealClickAt $target.X $target.Y
    }

    if (-not (WaitCapturing { [W]::IsWindowVisible($script:popup) -and (VisibleRows $script:popup).Count -ge 3 } 3500)) { throw 'tray popup did not open after real click' }
    Hold 1000
    $copyH = RowCtl $script:popup 0 $S_COPY
    if ($copyH -ne [IntPtr]::Zero) {
        $c = CenterOf $copyH
        MoveRealCursor $c[0] $c[1] 450
    }
    Hold 900
    EndSegment 'tray'

}
finally {
    if ($script:origCursor) {
        try { [void][W]::SetCursorPos([int]$script:origCursor[0], [int]$script:origCursor[1]) } catch {}
    }
    if ($script:proc -and -not $script:proc.HasExited) {
        try { $script:proc.Kill() } catch {}
    }
}
