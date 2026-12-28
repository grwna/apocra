# End-to-end test of the real Windows app. See tests/e2e/run.sh (Windows) and
# tests/e2e/run-wine.sh (Linux).
#
# Drives the app with window messages, not synthetic input, so it cannot type
# into or click on whatever else is on the desktop. Uses a throwaway vault and
# captures only the app's own windows. It must use the real clipboard: text on
# it is saved first and put back afterwards.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$OutDir,
    # Comma-separated parts: main, import, profiles. Default: all.
    # Each part stands alone. The sections inside a part share state.
    [string]$Only = '',
    # Under Wine PrintWindow gives blank images, so the screen is captured. Only
    # on a private display: this sees whatever is on top.
    [switch]$Wine
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class W {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32")] public static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
    [DllImport("user32")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32")] public static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
    public static IntPtr FindDlgItem(IntPtr parent, int id) {
        IntPtr direct = GetDlgItem(parent, id);
        if (direct != IntPtr.Zero) return direct;
        // Walk only direct children so hidden cached ApocraPage containers are never matched.
        for (IntPtr c = GetWindow(parent, 5 /*GW_CHILD*/); c != IntPtr.Zero; c = GetWindow(c, 2 /*GW_HWNDNEXT*/)) {
            if (Cls(c) == "ApocraPage" && (GetWindowLong(c, -16 /*GWL_STYLE*/) & 0x10000000 /*WS_VISIBLE*/) != 0) {
                IntPtr child = GetDlgItem(c, id);
                if (child != IntPtr.Zero) return child;
            }
        }
        return IntPtr.Zero;
    }
    [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int cy, uint flags);
    [DllImport("user32")] public static extern bool IsWindow(IntPtr h);
    [DllImport("user32")] public static extern bool IsWindowEnabled(IntPtr h);
    [DllImport("user32")] public static extern int GetDlgCtrlID(IntPtr h);
    [DllImport("user32")] public static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32")] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder b, int n);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, StringBuilder l);
    [DllImport("user32")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32")] public static extern bool OpenClipboard(IntPtr h);
    [DllImport("user32")] public static extern bool CloseClipboard();
    [DllImport("user32")] public static extern IntPtr GetClipboardOwner();
    [StructLayout(LayoutKind.Sequential)] public struct GuiInfo { public int Size, Flags; public IntPtr Active, Focus, Capture, Menu, Move, Caret; public RECT Caret2; }
    [DllImport("user32")] public static extern bool GetGUIThreadInfo(uint t, ref GuiInfo i);
    [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
    public static string FocusInfo(IntPtr main) {
        var i = new GuiInfo(); i.Size = Marshal.SizeOf(i); uint p;
        GetGUIThreadInfo(GetWindowThreadProcessId(main, out p), ref i);
        return "foreground=" + (GetForegroundWindow() == main) + " control=" + (i.Focus == IntPtr.Zero ? "none" : GetDlgCtrlID(i.Focus) + "/" + Cls(i.Focus));
    }
    public static uint ClipboardOwnerPid() { uint p = 0; var h = GetClipboardOwner(); if (h != IntPtr.Zero) GetWindowThreadProcessId(h, out p); return p; }
    [DllImport("user32")] public static extern uint EnumClipboardFormats(uint f);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern int GetClipboardFormatName(uint f, StringBuilder b, int n);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }

    public static List<IntPtr> TopLevel(uint pid) {
        var o = new List<IntPtr>();
        EnumWindows((h, _) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) o.Add(h); return true; }, IntPtr.Zero);
        return o;
    }
    public static List<IntPtr> Children(IntPtr parent) {
        var o = new List<IntPtr>();
        EnumChildWindows(parent, (h, _) => { o.Add(h); return true; }, IntPtr.Zero);
        return o;
    }
    public static string Cls(IntPtr h) { var b = new StringBuilder(64); GetClassName(h, b, 64); return b.ToString(); }
    public static string Text(IntPtr h) {
        var b = new StringBuilder(4096);
        SendMessage(h, 0x000D /*WM_GETTEXT*/, (IntPtr)4096, b);
        return b.ToString();
    }
    public static void SetText(IntPtr h, string s) { SendMessage(h, 0x000C /*WM_SETTEXT*/, IntPtr.Zero, s); }
    public static List<string> ClipboardFormatNames() {
        var o = new List<string>();
        for (int i = 0; i < 50 && !OpenClipboard(IntPtr.Zero); i++) System.Threading.Thread.Sleep(20);
        uint f = 0;
        while ((f = EnumClipboardFormats(f)) != 0) {
            var b = new StringBuilder(128);
            if (GetClipboardFormatName(f, b, 128) > 0) o.Add(b.ToString());
        }
        CloseClipboard();
        return o;
    }
}
'@

# Control ids, from crates/win/src/ui/pages.rs and crates/win/src/ui/list.rs.
# Prefixed because PowerShell variable names ignore case.
$ID_OK = 1; $ID_BACK = 2; $ID_ERR = 12; $ID_STATUS = 13; $ID_TITLE = 10
$ID_MASTER = 20; $ID_CONFIRM = 21; $ID_CURRENT = 22
$ID_SEARCH = 30; $ID_ADD = 31; $ID_SETTINGS = 32; $ID_LOCK = 33; $ID_OPEN = 34; $ID_QUIT = 35; $ID_CHANGE = 36
$ID_FILTER = 37; $ID_TAGS = 38
$ID_PLATFORM = 40; $ID_USER = 41; $ID_PASS = 42; $ID_SHOW = 43
$ID_EMAIL = 44; $ID_TAG_PICK = 45; $ID_TAG_NEW = 46; $ID_TAG_ADD = 47; $ID_OPEN_EXISTING = 48
$ID_CACHE = 50; $ID_AUTOLOCK = 51; $ID_CLIPCLEAR = 52; $ID_LIST = 60; $ID_SUGGEST = 61
$ID_FILTER_PLATFORM = 80; $ID_FILTER_EMAIL = 81; $ID_FILTER_TAGS = 82; $ID_FILTER_CLEAR = 83
$ID_START_FRESH = 90; $ID_LEAVE = 91
$ID_TAGS_LIST = 100; $ID_TAG_NAME = 101; $ID_TAG_SAVE = 102; $ID_TAG_DELETE = 103
$ID_PROFILE_PICKER = 120; $ID_PROFILE_ADD = 121; $ID_PROFILE_REMOVE = 122; $ID_PROFILE_NAME = 123
$ID_NAV_PROFILE = 124; $ID_PROFILE_RENAME = 125; $ID_PROFILE_DELETE = 126
$ID_NAV_GENERAL = 160; $ID_NAV_SECURITY = 161; $ID_NAV_APPEARANCE = 162
$ID_THEME_SYSTEM = 163; $ID_THEME_LIGHT = 164; $ID_THEME_DARK = 165
$ID_CLOSE_TRAY = 166; $ID_CLOSE_QUIT = 167
$ID_TAB_ACCOUNTS = 217; $ID_TAB_SECRETS = 218
$ID_SECRET_NAME = 219; $ID_SECRET_KEY = 220; $ID_SECRET_VALUE = 221
$ID_SECRET_VISIBLE = 222; $ID_SECRET_HIDDEN = 223; $ID_SECRET_SECRET = 224
$ID_REQUIRED_NOTE = 230; $ID_FILTER_POPUP_SEARCH = 231; $ID_FILTER_POPUP_LIST = 232; $ID_TAGS_SEARCH = 233
$ROW_BASE = 1000; $S_PLATFORM = 0; $S_EMAIL = 1; $S_COPY = 2; $S_EDIT = 3; $S_DELETE = 4
$S_COPY_EMAIL = 5; $S_COPY_USER = 6; $S_SEP = 7; $S_USER = 8
$WM_TRAY = 0x8001; $NIN_SELECT = 0x400

$script:pass = 0; $script:fail = 0
function Check([string]$what, [bool]$ok) {
    if ($ok) { $script:pass++; Write-Output "  ok    $what" }
    else { $script:fail++; Write-Output "  FAIL  $what" }
}
function WaitFor([scriptblock]$cond, [int]$ms = 5000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $ms) {
        if (& $cond) { return $true }
        Start-Sleep -Milliseconds 25
    }
    return [bool](& $cond)
}

$WORK = Join-Path $env:TEMP ("apocra-e2e\run-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force $WORK | Out-Null
$VAULT = Join-Path $WORK 'vault.db'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$script:proc = $null

function Launch([string[]]$extra = @()) {
    $script:proc = Start-Process -FilePath $Exe -ArgumentList (@('--vault', "`"$VAULT`"") + $extra) -PassThru
    if (-not (WaitFor { (Windows).Count -ge 2 })) { throw 'app windows did not appear' }
    $tops = Windows
    $script:popup = $tops | Where-Object { ([W]::GetWindowLong($_, -20) -band 0x80) -ne 0 } | Select-Object -First 1
    $script:main = $tops | Where-Object { $_ -ne $script:popup } | Select-Object -First 1
}
function Windows { @([W]::TopLevel([uint32]$script:proc.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraWindow' }) }
function Ctl([IntPtr]$parent, [int]$id) { [W]::FindDlgItem($parent, $id) }
# A synchronous WM_NULL returns only once the UI thread has finished its current
# message, so a page being built is never observed half made.
function Sync([IntPtr]$hwnd) { [void][W]::SendMessage($hwnd, 0, [IntPtr]::Zero, [IntPtr]::Zero) }
function Has([IntPtr]$parent, [int]$id) { Sync $parent; (Ctl $parent $id) -ne [IntPtr]::Zero }
function Txt([IntPtr]$parent, [int]$id) { [W]::Text((Ctl $parent $id)) }
function Type-Into([IntPtr]$parent, [int]$id, [string]$s) { [W]::SetText((Ctl $parent $id), $s) }
# Sends what a clicked button sends to its window. BM_CLICK is no use here: it
# sometimes does nothing while the window isn't active, as its documentation
# warns, and tests can't rely on that, or on it moving the focus. Like a real
# button, this does nothing while the control is hidden, disabled or missing.
function CanClick([IntPtr]$control) { ($control -ne [IntPtr]::Zero) -and [W]::IsWindowVisible($control) -and [W]::IsWindowEnabled($control) }
function SendClick([IntPtr]$window, [IntPtr]$control) {
    if (CanClick $control) { [void][W]::SendMessage($window, 0x0111 <#WM_COMMAND#>, [IntPtr][W]::GetDlgCtrlID($control), $control) }
}
function PostClick([IntPtr]$window, [IntPtr]$control) {
    if (CanClick $control) { [void][W]::PostMessage($window, 0x0111 <#WM_COMMAND#>, [IntPtr][W]::GetDlgCtrlID($control), $control) }
}
function Click([IntPtr]$parent, [int]$id) { SendClick $parent (Ctl $parent $id) }
function RowCtl([IntPtr]$surface, [int]$row, [int]$slot) { Ctl (Ctl $surface $ID_LIST) ($ROW_BASE + $row * 10 + $slot) }
function ClickRow([IntPtr]$surface, [int]$row, [int]$slot) { SendClick $surface (RowCtl $surface $row $slot) }
function PressKey([IntPtr]$hwnd, [int]$vk) {
    [void][W]::PostMessage($hwnd, 0x100, [IntPtr]$vk, [IntPtr]1)
    [void][W]::PostMessage($hwnd, 0x101, [IntPtr]$vk, [IntPtr]::new(0xC0000001L))
}
function Select-Combo([IntPtr]$surface, [int]$id, [int]$seconds) {
    $combo = Ctl $surface $id
    $count = [int][W]::SendMessage($combo, 0x146 <#CB_GETCOUNT#>, [IntPtr]::Zero, [IntPtr]::Zero)
    for ($i = 0; $i -lt $count; $i++) {
        if ([int][W]::SendMessage($combo, 0x150 <#CB_GETITEMDATA#>, [IntPtr]$i, [IntPtr]::Zero) -eq $seconds) {
            [void][W]::SendMessage($combo, 0x14E <#CB_SETCURSEL#>, [IntPtr]$i, [IntPtr]::Zero)
            # CBN_SELCHANGE to the parent, as a real selection would send.
            [void][W]::SendMessage($surface, 0x111, [IntPtr]($id -bor (1 -shl 16)), $combo)
            return
        }
    }
    throw "no preset $seconds in combo $id"
}
function ComboValue([IntPtr]$surface, [int]$id) {
    $combo = Ctl $surface $id
    $at = [W]::SendMessage($combo, 0x147 <#CB_GETCURSEL#>, [IntPtr]::Zero, [IntPtr]::Zero)
    [int][W]::SendMessage($combo, 0x150, $at, [IntPtr]::Zero)
}
function IsChecked([IntPtr]$surface, [int]$id) {
    ([int][W]::SendMessage((Ctl $surface $id), 0x00F0 <#BM_GETCHECK#>, [IntPtr]::Zero, [IntPtr]::Zero)) -eq 1
}
function Shot([IntPtr]$hwnd, [string]$name) {
    # Renders the window itself: never captures anything else on screen.
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($hwnd, [ref]$r)
    $bmp = New-Object Drawing.Bitmap ([Math]::Max(1, $r.R - $r.L)), ([Math]::Max(1, $r.B - $r.T))
    $g = [Drawing.Graphics]::FromImage($bmp)
    if ($Wine) {
        $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
    } else {
        $dc = $g.GetHdc()
        [void][W]::PrintWindow($hwnd, $dc, 2)
        $g.ReleaseHdc($dc)
    }
    $g.Dispose()
    $bmp.Save((Join-Path $OutDir "$name.png"), [Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}
# 'light' or 'dark', read from the window's actual pixels.
function Brightness([IntPtr]$hwnd) {
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($hwnd, [ref]$r)
    $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [Drawing.Graphics]::FromImage($bmp)
    if ($Wine) {
        $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
    } else {
        $dc = $g.GetHdc()
        [void][W]::PrintWindow($hwnd, $dc, 2)
        $g.ReleaseHdc($dc)
    }
    $g.Dispose()
    # Near the bottom middle: plain background on every page.
    $px = $bmp.GetPixel([int]($bmp.Width / 2), $bmp.Height - 30)
    $bmp.Dispose()
    if ($px.GetBrightness() -gt 0.5) { 'light' } else { 'dark' }
}
# The app keeps its log open for writing, so it must be opened with shared access.
function ReadShared([string]$path) {
    $stream = [IO.File]::Open($path, 'Open', 'Read', 'ReadWrite')
    $reader = New-Object IO.StreamReader($stream, [Text.Encoding]::UTF8)
    try { $reader.ReadToEnd() } finally { $reader.Dispose() }
}
function Clip { try { [Windows.Forms.Clipboard]::GetText() } catch { '<busy>' } }
function SetClip([string]$s) {
    for ($i = 0; $i -lt 20; $i++) {
        try { [Windows.Forms.Clipboard]::SetText($s); return } catch { Start-Sleep -Milliseconds 50 }
    }
}
function AddAccount([string]$name, [string]$user, [string]$password, [string]$email = '') {
    Click $main $ID_ADD
    if (-not (WaitFor { Has $main $ID_PASS })) { throw 'add page did not open' }
    Type-Into $main $ID_PLATFORM $name
    if ($email) { Type-Into $main $ID_EMAIL $email }
    Type-Into $main $ID_USER $user
    Type-Into $main $ID_PASS $password
    Click $main $ID_OK
    if (-not (WaitFor { Has $main $ID_SEARCH })) { throw "saving $name failed: $(Txt $main $ID_ERR)" }
}
function VisibleRows([IntPtr]$surface) {
    $out = @()
    for ($i = 0; $i -lt 40; $i++) {
        $c = RowCtl $surface $i $S_PLATFORM
        if ($c -eq [IntPtr]::Zero) { break }
        if ([W]::IsWindowVisible($c)) { $out += [W]::Text($c) }
    }
    ,$out
}
function AllWindowText {
    $texts = @()
    foreach ($top in (Windows)) {
        $texts += [W]::Text($top)
        foreach ($c in [W]::Children($top)) { $texts += [W]::Text($c) }
    }
    $texts -join "`n"
}

# ---- Helpers for the parts that run in profiles mode. They use --data-dir in
# the temporary folder ($DATA), never the real profiles.
function LaunchData([string[]]$extra = @()) {
    $script:proc = Start-Process -FilePath $Exe -ArgumentList (@('--data-dir', "`"$DATA`"") + $extra) -PassThru
    if (-not (WaitFor { (Windows).Count -ge 2 } 10000)) { throw 'profile windows did not appear' }
    $tops = Windows
    $script:popup = $tops | Where-Object { ([W]::GetWindowLong($_, -20) -band 0x80) -ne 0 } | Select-Object -First 1
    $script:main = $tops | Where-Object { $_ -ne $script:popup } | Select-Object -First 1
    if ($extra -notcontains '--tray') { [void](WaitFor { [W]::IsWindowVisible($main) }) }
    Sync $main
}
function QuitApp {
    [void][W]::PostMessage($main, 0x8004 <#WM_APP_QUIT#>, [IntPtr]::Zero, [IntPtr]::Zero)
    if (-not $proc.WaitForExit(6000)) { throw 'the app did not quit' }
}
function DarkApplied { ([regex]::Matches((ReadShared $PLOG), 'theme applied: dark')).Count }
function PickerItems([IntPtr]$surface) {
    Sync $surface
    $combo = Ctl $surface $ID_PROFILE_PICKER
    $count = [int][W]::SendMessage($combo, 0x146, [IntPtr]::Zero, [IntPtr]::Zero)
    $out = @()
    for ($i = 0; $i -lt $count; $i++) {
        $b = New-Object Text.StringBuilder 256
        [void][W]::SendMessage($combo, 0x148 <#CB_GETLBTEXT#>, [IntPtr]$i, $b)
        $out += $b.ToString()
    }
    ,$out
}
function Pick([IntPtr]$surface, [string]$name) {
    $at = [array]::IndexOf((PickerItems $surface), $name)
    if ($at -lt 0) { throw "no profile $name in the picker" }
    $combo = Ctl $surface $ID_PROFILE_PICKER
    # As choosing by keyboard does: open it, move, Enter. Merely closing it would be a cancel.
    [void][W]::SendMessage($combo, 0x14F <#CB_SHOWDROPDOWN#>, [IntPtr]1, [IntPtr]::Zero)
    [void][W]::SendMessage($combo, 0x14E, [IntPtr]$at, [IntPtr]::Zero)
    PressKey $combo 0x0D <#VK_RETURN#>
    Start-Sleep -Milliseconds 400; Sync $surface
}
function Picked([IntPtr]$surface) { Sync $surface; Txt $surface $ID_PROFILE_PICKER }
function NewProfile([string]$name, [string]$pw) {
    Type-Into $main $ID_PROFILE_NAME $name
    Type-Into $main $ID_MASTER $pw; Type-Into $main $ID_CONFIRM $pw
    Click $main $ID_OK
    if (-not (WaitFor { Has $main $ID_SEARCH } 10000)) { throw "creating $name failed: $(Txt $main $ID_ERR)" }
}
function Unlock([IntPtr]$surface, [string]$pw) {
    Type-Into $surface $ID_MASTER $pw
    Click $surface $ID_OK
    WaitFor { Has $surface $ID_SEARCH } 10000
}
function LockApp { Click $main $ID_LOCK; if (-not (WaitFor { Has $main $ID_PROFILE_PICKER })) { throw 'did not lock' } }
function FolderOf([string]$name) {
    Get-ChildItem (Join-Path $DATA 'profiles') -Directory | Where-Object {
        (Test-Path (Join-Path $_.FullName 'vault.db')) -and (Get-Content -Raw -Encoding UTF8 (Join-Path $_.FullName 'name')).Trim() -eq $name
    } | Select-Object -First 1
}
function FindModal {
    [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraModal' -and [W]::IsWindowVisible($_) } | Select-Object -First 1
}
function FindBox([int]$processId) {
    [W]::TopLevel([uint32]$processId) | Where-Object { [W]::Cls($_) -eq '#32770' -and [W]::IsWindowVisible($_) } | Select-Object -First 1
}
function OpenPopup {
    Start-Sleep -Milliseconds 300
    [void][W]::PostMessage($main, $WM_TRAY, [IntPtr]::Zero, [IntPtr]$NIN_SELECT)
    if (-not (WaitFor { [W]::IsWindowVisible($popup) })) { throw 'the popup did not open' }
    Sync $popup
}
function OpenProfileSettings {
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_PROFILE })
    Click $main $ID_NAV_PROFILE
    if (-not (WaitFor { Has $main $ID_PROFILE_DELETE })) { throw 'Profile settings did not open' }
}
# The settings fit test: the control's whole box is inside the window.
function Inside([IntPtr]$window, [int]$id) {
    $outer = New-Object W+RECT; $inner = New-Object W+RECT
    [void][W]::GetWindowRect($window, [ref]$outer)
    [void][W]::GetWindowRect((Ctl $window $id), [ref]$inner)
    ($inner.R -gt $inner.L) -and ($inner.L -ge $outer.L) -and ($inner.R -le $outer.R) -and ($inner.T -ge $outer.T) -and ($inner.B -le $outer.B)
}
# X on the main window: does it quit, or hide to the tray? A hidden one is brought back.
function XQuits {
    [void][W]::PostMessage($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    [void](WaitFor { $proc.HasExited -or -not [W]::IsWindowVisible($main) } 5000)
    if ($proc.WaitForExit(1500)) { return $true }
    $again = Start-Process -FilePath $Exe -ArgumentList @('--data-dir', "`"$DATA`"") -PassThru
    [void]$again.WaitForExit(6000)
    [void](WaitFor { [W]::IsWindowVisible($main) })
    Start-Sleep -Milliseconds 300
    return $false
}

# ---- Which parts to run.
$PARTS = @('main', 'import', 'profiles')
$selected = if ($Only) { $Only -split ',' } else { $PARTS }
foreach ($part in $selected) { if ($PARTS -notcontains $part) { throw "no part named $part" } }
function Part([string]$name) { $selected -contains $name }

$savedClipboard = $null
$hadText = $false
try { $hadText = [Windows.Forms.Clipboard]::ContainsText(); if ($hadText) { $savedClipboard = [Windows.Forms.Clipboard]::GetText() } } catch {}

$MASTER_PW = 'correct horse battery staple'
$PW1 = 'Sw0rdf1sh!-e2e-only'
# Latin, CJK and an emoji outside the BMP. Built from code points because
# PowerShell 5.1 reads scripts without a BOM as ANSI.
$PW2 = "p@ss w$([char]0xF6)rd-$([char]0x65E5)$([char]0x672C)$([char]0x8A9E)-" + [char]::ConvertFromUtf32(0x1F511)

try {
    if (Part 'main') {
    Write-Output 'First run'
    Launch
    Check 'setup page shows when no vault exists' (Has $main $ID_CONFIRM)
    Shot $main '01-setup'
    Type-Into $main $ID_MASTER 'short'; Type-Into $main $ID_CONFIRM 'short'; Click $main $ID_OK
    Check 'short master password refused' (WaitFor { (Txt $main $ID_ERR) -match 'at least 8' })
    Type-Into $main $ID_MASTER $MASTER_PW; Type-Into $main $ID_CONFIRM 'different password'; Click $main $ID_OK
    Check 'mismatched confirmation refused' (WaitFor { (Txt $main $ID_ERR) -match "don't match" })
    Check 'no vault created yet' (-not (Test-Path $VAULT))
    Shot $main '02-setup-error'
    Type-Into $main $ID_MASTER $MASTER_PW; Type-Into $main $ID_CONFIRM $MASTER_PW; Click $main $ID_OK
    Check 'vault created and unlocked' (WaitFor { Has $main $ID_SEARCH })
    Check 'vault file on disk' (Test-Path $VAULT)
    Shot $main '03-empty-list'

    Write-Output 'Accounts'
    Click $main $ID_ADD
    Check 'new-account page opens' (WaitFor { Has $main $ID_PASS })
    Type-Into $main $ID_PLATFORM 'NoPassword'; Click $main $ID_OK
    Check 'account without a password refused' (WaitFor { (Txt $main $ID_ERR) -match 'Enter a password' })
    Type-Into $main $ID_PASS 'typed-secret-value'
    Check 'other processes cannot read a masked field' ((Txt $main $ID_PASS) -ne 'typed-secret-value')
    Shot $main '04-new-account'
    Click $main $ID_SHOW
    Check 'Show reveals while creating' (WaitFor { (Txt $main $ID_SHOW) -eq 'Hide' })
    Shot $main '05-new-account-shown'
    Click $main $ID_BACK
    Check 'Cancel discards' (WaitFor { Has $main $ID_SEARCH })
    Check 'nothing was added' ((VisibleRows $main).Count -eq 0)

    AddAccount 'GitHub' 'octo@example.test' $PW1
    AddAccount 'Bank & Savings' '' $PW2
    AddAccount 'alpha' 'first' 'pw-alpha-e2e'
    $rows = VisibleRows $main
    Check 'accounts listed, sorted, names with & intact' (($rows -join '|') -eq 'alpha|Bank & Savings|GitHub')
    Start-Sleep -Milliseconds 150
    Shot $main '06-list'

    Write-Output 'Copy'
    SetClip 'before-copy'
    ClickRow $main 2 $S_COPY
    Check 'copy puts the password on the clipboard' (WaitFor { (Clip) -ceq $PW1 })
    Check 'button confirms the copy' (WaitFor { [W]::Text((RowCtl $main 2 $S_COPY)) -eq 'Copied' })
    Check 'status explains the clipboard clears' ((Txt $main $ID_STATUS) -match 'clears in 30')
    Start-Sleep -Milliseconds 100
    Shot $main '07-copied'
    $formats = [W]::ClipboardFormatNames()
    Check 'excluded from clipboard history' ($formats -contains 'CanIncludeInClipboardHistory')
    Check 'excluded from cloud clipboard' ($formats -contains 'CanUploadToCloudClipboard')
    Check 'excluded from clipboard monitors' ($formats -contains 'ExcludeClipboardContentFromMonitorProcessing')
    Check 'button reverts' (WaitFor { [W]::Text((RowCtl $main 2 $S_COPY)) -eq 'Copy' } 3000)
    ClickRow $main 1 $S_COPY
    Check 'unicode password survives intact' (WaitFor { (Clip) -ceq $PW2 })
    ClickRow $main 1 $S_COPY
    ClickRow $main 1 $S_COPY
    Check 'repeat presses keep working' (WaitFor { (Clip) -ceq $PW2 })
    $text = AllWindowText
    Check 'no password appears in any window text' (-not ($text.Contains($PW1) -or $text.Contains($PW2) -or $text.Contains('pw-alpha-e2e')))

    Write-Output 'Edit never reveals'
    ClickRow $main 2 $S_EDIT
    Check 'edit page opens with details' (WaitFor { (Has $main $ID_PASS) -and (Txt $main $ID_PLATFORM) -eq 'GitHub' })
    Click $main $ID_SHOW
    Check 'Show on edit reveals no stored password' (WaitFor { (Txt $main $ID_SHOW) -eq 'Hide' })
    Check 'password field starts empty' ((Txt $main $ID_PASS) -eq '')
    Start-Sleep -Milliseconds 100
    Shot $main '08-edit'
    Type-Into $main $ID_USER 'renamed@example.test'
    Click $main $ID_OK
    Check 'edit saved' (WaitFor { Has $main $ID_SEARCH })
    Check 'new username shown' ([W]::Text((RowCtl $main 2 $S_USER)) -eq 'renamed@example.test')
    ClickRow $main 2 $S_COPY
    Check 'blank password on edit keeps the old one' (WaitFor { (Clip) -ceq $PW1 })
    ClickRow $main 0 $S_EDIT
    [void](WaitFor { Has $main $ID_PASS })
    Type-Into $main $ID_PASS 'pw-alpha-changed'
    Click $main $ID_OK
    [void](WaitFor { Has $main $ID_SEARCH })
    ClickRow $main 0 $S_COPY
    Check 'changed password replaces the old one, even inside the cache window' (WaitFor { (Clip) -ceq 'pw-alpha-changed' })

    Write-Output 'Search'
    Type-Into $main $ID_SEARCH 'RENAMED'
    Check 'search matches username, ignoring case' (WaitFor { ((VisibleRows $main) -join '|') -eq 'GitHub' })
    ClickRow $main 0 $S_COPY
    Check 'copy uses the filtered row, not the unfiltered position' (WaitFor { (Clip) -ceq $PW1 })
    Type-Into $main $ID_SEARCH 'zzzz'
    Check 'no match hides all rows' (WaitFor { (VisibleRows $main).Count -eq 0 })
    Start-Sleep -Milliseconds 100
    Shot $main '09-no-match'
    Type-Into $main $ID_SEARCH ''
    Check 'clearing search restores' (WaitFor { (VisibleRows $main).Count -eq 3 })

    Write-Output 'Delete'
    AddAccount 'to-delete' '' 'pw-delete'
    $idx = [array]::IndexOf((VisibleRows $main), 'to-delete')
    $btn = RowCtl $main $idx $S_DELETE
    PostClick $main $btn
    $dialog = $null
    [void](WaitFor {
        $script:dialog = [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraModal' } | Select-Object -First 1
        ($null -ne $script:dialog) -and [W]::IsWindowVisible($script:dialog) -and (CanClick (Ctl $script:dialog 2))
    })
    Check 'delete asks for confirmation' ($null -ne $script:dialog)
    PostClick $script:dialog (Ctl $script:dialog 2)  # Cancel
    [void](WaitFor { -not [W]::IsWindow($script:dialog) })
    Check 'answering Cancel keeps it' ((VisibleRows $main) -contains 'to-delete')
    PostClick $main $btn
    $script:dialog = $null
    [void](WaitFor {
        $script:dialog = [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraModal' } | Select-Object -First 1
        ($null -ne $script:dialog) -and [W]::IsWindowVisible($script:dialog) -and (CanClick (Ctl $script:dialog 6))
    })
    PostClick $script:dialog (Ctl $script:dialog 6)  # Delete
    [void](WaitFor { -not [W]::IsWindow($script:dialog) })
    Check 'answering Delete removes it' (WaitFor { -not ((VisibleRows $main) -contains 'to-delete') })

    Write-Output 'Settings'
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_SECURITY })
    Click $main $ID_NAV_SECURITY
    Check 'settings Security section opens' (WaitFor { Has $main $ID_AUTOLOCK })
    Check 'defaults: auto-lock 5 min' ((ComboValue $main $ID_AUTOLOCK) -eq 300)
    Check 'defaults: cache 5 s' ((ComboValue $main $ID_CACHE) -eq 5)
    Check 'defaults: clipboard 30 s' ((ComboValue $main $ID_CLIPCLEAR) -eq 30)
    Select-Combo $main $ID_CLIPCLEAR 10
    Select-Combo $main $ID_CACHE 2
    Select-Combo $main $ID_AUTOLOCK 0
    Start-Sleep -Milliseconds 150
    Shot $main '10-settings'
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    Write-Output 'Clipboard clearing'
    ClickRow $main 2 $S_COPY
    [void](WaitFor { (Clip) -ceq $PW1 })
    Check 'status reflects the new setting' ((Txt $main $ID_STATUS) -match 'clears in 10')
    Start-Sleep -Seconds 8
    Check 'still there before the timeout' ((Clip) -ceq $PW1)
    Check 'cleared after the timeout' (WaitFor { (Clip) -eq '' } 4000)
    ClickRow $main 2 $S_COPY
    [void](WaitFor { (Clip) -ceq $PW1 })
    SetClip 'something the user copied'
    Start-Sleep -Seconds 11
    Check 'never erases what the user copied afterwards' ((Clip) -ceq 'something the user copied')

    Write-Output 'Manual lock and unlock'
    ClickRow $main 2 $S_COPY
    Check 'Copy before locking fills the clipboard' (WaitFor { (Clip) -ceq $PW1 })
    Click $main $ID_LOCK
    Check 'lock shows the unlock page' (WaitFor { (Has $main $ID_MASTER) -and -not (Has $main $ID_SEARCH) })
    Check 'lock heading says Apocra is locked' ((Txt $main $ID_TITLE) -eq 'Apocra is locked')
    $cleared = WaitFor { (Clip) -eq '' } 2000
    $now = Clip
    # Never prints the content: it may be something the user really copied.
    $ownerPid = [W]::ClipboardOwnerPid()
    $owner = if ($ownerPid -eq 0) { 'nobody' } elseif ($ownerPid -eq $proc.Id) { 'the app' } elseif ($ownerPid -eq $PID) { 'this test' } else { "process $((Get-Process -Id $ownerPid -ErrorAction SilentlyContinue).ProcessName)" }
    $state = if ($cleared) { 'empty' } elseif ($now -ceq $PW1) { 'STILL THE PASSWORD' } elseif ($now -eq '<busy>') { 'clipboard busy when read' } elseif ($now -ceq 'something the user copied') { 'the earlier test text' } else { "other text, $($now.Length) chars" }
    Check "lock clears the clipboard ($state, owner: $owner)" $cleared
    Check 'no account names left in any window' (-not ((AllWindowText).Contains('GitHub')))
    Shot $main '11-locked'
    Type-Into $main $ID_MASTER 'not the right password'
    Click $main $ID_OK
    Check 'wrong password refused' (WaitFor { (Txt $main $ID_ERR) -match 'Wrong' })
    Check 'field wiped after an attempt' (([int][W]::SendMessage((Ctl $main $ID_MASTER), 0x000E, [IntPtr]::Zero, [IntPtr]::Zero)) -eq 0)
    Start-Sleep -Milliseconds 100
    Shot $main '12-wrong-password'
    Type-Into $main $ID_MASTER $MASTER_PW
    PressKey (Ctl $main $ID_MASTER) 0x0D
    $unlocked = WaitFor { Has $main $ID_SEARCH } 8000
    Check 'Enter in the field unlocks' $unlocked
    if (-not $unlocked) { Write-Output "        focus: $([W]::FocusInfo($main)); error text: [$(Txt $main $ID_ERR)]; field chars: $([int][W]::SendMessage((Ctl $main $ID_MASTER), 0x000E, [IntPtr]::Zero, [IntPtr]::Zero))" }
    Check 'accounts return' ((VisibleRows $main).Count -eq 3)

    Write-Output 'Tray popup'
    Check 'popup starts hidden' (-not [W]::IsWindowVisible($popup))
    [void][W]::PostMessage($main, 0x0112 <#WM_SYSCOMMAND#>, [IntPtr]0xF020 <#SC_MINIMIZE#>, [IntPtr]::Zero)
    Check 'minimise goes to the taskbar' (WaitFor { [W]::IsIconic($main) })
    Check 'minimised window stays on the taskbar, not hidden' ([W]::IsWindowVisible($main))
    Check 'process keeps running' (-not $proc.HasExited)
    # Windows activates another window as the minimise finishes, which would close
    # a popup opened in that instant, as losing focus should.
    Start-Sleep -Milliseconds 400
    [void][W]::PostMessage($main, $WM_TRAY, [IntPtr]::Zero, [IntPtr]$NIN_SELECT)
    Check 'tray click opens the popup' (WaitFor { [W]::IsWindowVisible($popup) })
    Check 'popup lists accounts' (WaitFor { (VisibleRows $popup).Count -eq 3 })
    Check 'popup has copy buttons' ([W]::IsWindowVisible((RowCtl $popup 0 $S_COPY)))
    Check 'popup has no edit or delete buttons' ((RowCtl $popup 0 $S_EDIT) -eq [IntPtr]::Zero)
    Start-Sleep -Milliseconds 150
    Shot $popup '13-popup'
    $r = New-Object W+RECT; [void][W]::GetWindowRect($popup, [ref]$r)
    $bounds = [Windows.Forms.Screen]::FromHandle($popup).WorkingArea
    Check 'popup is fully on screen' ($r.L -ge $bounds.Left -and $r.T -ge $bounds.Top -and $r.R -le $bounds.Right -and $r.B -le $bounds.Bottom)
    ClickRow $popup 2 $S_COPY
    Check 'copy from the popup works' (WaitFor { (Clip) -ceq $PW1 })
    Type-Into $popup $ID_SEARCH 'alpha'
    $filtered = WaitFor { ((VisibleRows $popup) -join '|') -eq 'alpha' }
    Check "popup search filters (popup visible=$([W]::IsWindowVisible($popup)))" $filtered
    Start-Sleep -Milliseconds 100
    Shot $popup '14-popup-copied'
    PressKey (Ctl $popup $ID_SEARCH) 0x1B
    Check 'Esc closes the popup' (WaitFor { -not [W]::IsWindowVisible($popup) })
    Start-Sleep -Milliseconds 300
    [void][W]::PostMessage($main, $WM_TRAY, [IntPtr]::Zero, [IntPtr]$NIN_SELECT)
    Check 'popup reopens' (WaitFor { [W]::IsWindowVisible($popup) })
    Check 'search is reset on open' (WaitFor { (VisibleRows $popup).Count -eq 3 })
    Click $popup $ID_LOCK
    Check 'lock from the popup' (WaitFor { (Has $popup $ID_MASTER) -and (Has $main $ID_MASTER) })
    Start-Sleep -Milliseconds 100
    Shot $popup '15-popup-locked'
    Type-Into $popup $ID_MASTER $MASTER_PW
    Click $popup $ID_OK
    Check 'unlock from the popup updates both windows' (WaitFor { (Has $popup $ID_SEARCH) -and (Has $main $ID_SEARCH) } 8000)
    Click $popup $ID_OPEN
    Check 'Open window swaps popup for main' (WaitFor { [W]::IsWindowVisible($main) -and -not [W]::IsWindowVisible($popup) })
    Check 'and restores it from minimised' (WaitFor { -not [W]::IsIconic($main) })

    Write-Output 'Pages rebuilt while minimised'
    Start-Sleep -Milliseconds 200
    [void][W]::PostMessage($main, 0x0112, [IntPtr]0xF020, [IntPtr]::Zero)
    [void](WaitFor { [W]::IsIconic($main) })
    Start-Sleep -Milliseconds 200
    [void][W]::PostMessage($main, $WM_TRAY, [IntPtr]::Zero, [IntPtr]$NIN_SELECT)
    [void](WaitFor { [W]::IsWindowVisible($popup) })
    Click $popup $ID_LOCK
    Check 'locks while minimised' (WaitFor { (Has $main $ID_MASTER) -and (Has $popup $ID_MASTER) })
    Type-Into $popup $ID_MASTER $MASTER_PW
    Click $popup $ID_OK
    Check 'unlocks while minimised' (WaitFor { (Has $main $ID_SEARCH) -and (Has $popup $ID_SEARCH) } 8000)
    Click $popup $ID_OPEN
    [void](WaitFor { -not [W]::IsIconic($main) })
    Check 'list is laid out after restoring' (WaitFor {
        $sr = New-Object W+RECT
        [void][W]::GetClientRect((Ctl $main $ID_LIST), [ref]$sr)
        $sr.B -gt 100 -and (VisibleRows $main).Count -eq 3 -and [W]::IsWindowVisible((RowCtl $main 0 $S_COPY))
    })
    Start-Sleep -Milliseconds 150
    Shot $main '13b-restored-after-minimised-unlock'

    Write-Output 'Close and single instance'
    # Window managers such as komorebi can re-show a window hidden within
    # milliseconds of it appearing, which no person could do. Let it settle.
    Start-Sleep -Milliseconds 200
    [void][W]::PostMessage($main, 0x0010 <#WM_CLOSE#>, [IntPtr]::Zero, [IntPtr]::Zero)
    $hidden = WaitFor { -not [W]::IsWindowVisible($main) }
    Check "X goes to the tray, not exit (hidden=$hidden, exited=$($proc.HasExited))" ($hidden -and -not $proc.HasExited)
    $second = Start-Process -FilePath $Exe -ArgumentList @('--vault', "`"$VAULT`"") -PassThru
    Check 'a second launch exits' ($second.WaitForExit(5000))
    Check 'and brings up the first' (WaitFor { [W]::IsWindowVisible($main) })

    Write-Output 'Scrolling and many accounts'
    foreach ($i in 1..40) { AddAccount ("bulk {0:d2}" -f $i) "user$i" "pw-bulk-$i" }
    $list = Ctl $main $ID_LIST
    $firstBefore = (VisibleRows $main)[0]
    # Four statics per row (platform, email, separator, username), plus the empty-list message.
    # Rows never exceed what the window can show, however many accounts exist. Row height is 56 at 96 DPI.
    $rowsNow = ((([W]::Children($list) | Where-Object { [W]::Cls($_) -eq 'Static' }).Count) - 1) / 4
    $lr = New-Object W+RECT; [void][W]::GetClientRect($list, [ref]$lr)
    $fits = [int][math]::Floor($lr.B * 96 / [W]::GetDpiForWindow($list) / 56) + 1
    Check "row controls are pooled ($rowsNow rows for a window fitting $fits)" ($rowsNow -le $fits)
    foreach ($i in 1..5) { [void][W]::SendMessage($list, 0x115 <#WM_VSCROLL#>, [IntPtr]1, [IntPtr]::Zero) }
    Start-Sleep -Milliseconds 100
    $afterScroll = VisibleRows $main
    Check 'scrolling moves the list' ($afterScroll[0] -ne $firstBefore)
    Shot $main '16-scrolled'
    $target = $afterScroll[0]
    ClickRow $main 0 $S_COPY
    $expected = "pw-bulk-" + [int]($target -replace 'bulk 0?', '')
    Check "copy after scrolling hits the row shown ($target)" (WaitFor { (Clip) -ceq $expected })
    [void][W]::SendMessage($list, 0x115, [IntPtr]7, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 100
    $atEnd = VisibleRows $main
    Check 'can scroll to the last account' ($atEnd[-1] -eq 'GitHub')
    [void][W]::SendMessage($list, 0x115, [IntPtr]6, [IntPtr]::Zero)

    Write-Output 'No flicker while scrolling'
    # Samples the window's own surface from another thread while the list scrolls,
    # which catches half-painted states that a screenshot taken afterwards can't.
    Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Threading;
public static class Flicker {
    [DllImport("user32")] static extern IntPtr GetDCEx(IntPtr h, IntPtr r, uint f);
    [DllImport("user32")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
    [DllImport("gdi32")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32")] static extern bool DeleteObject(IntPtr o);
    [DllImport("gdi32")] static extern bool BitBlt(IntPtr d, int x, int y, int w, int h, IntPtr s, int sx, int sy, uint op);
    [DllImport("gdi32")] static extern IntPtr CreateDIBSection(IntPtr dc, ref Bmi b, uint u, out IntPtr bits, IntPtr sec, uint off);
    [DllImport("user32")] static extern bool GetWindowRect(IntPtr h, out Rc r);
    [DllImport("user32")] static extern bool GetClientRect(IntPtr h, out Rc r);
    [DllImport("user32")] static extern bool ClientToScreen(IntPtr h, ref Pt p);
    [DllImport("user32")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32")] static extern IntPtr GetDlgItem(IntPtr h, int id);
    [StructLayout(LayoutKind.Sequential)] struct Rc { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] struct Pt { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct Bmi { public int Size, W, H; public short Planes, Bits; public int Comp, Img, X, Y, Used, Imp; }
    public class Result { public int Samples, Changes, Blanked; }
    public static Result Measure(IntPtr main, IntPtr list, Action drive) {
        Rc wr, cr; GetWindowRect(main, out wr); GetClientRect(list, out cr);
        Pt o = new Pt(); ClientToScreen(list, ref o);
        int w = cr.R, h = cr.B, ox = o.X - wr.L, oy = o.Y - wr.T;
        var labels = new List<Rc>();
        for (int row = 0; row < 60; row++) {
            IntPtr n = GetDlgItem(list, 1000 + row * 10);
            if (n == IntPtr.Zero) break;
            Rc r; GetWindowRect(n, out r);
            if (r.B - o.Y > h) break;
            labels.Add(new Rc { L = r.L - o.X, T = r.T - o.Y, R = r.R - o.X, B = r.B - o.Y });
        }
        var res = new Result(); bool stop = false;
        var t = new Thread(() => {
            IntPtr dc = GetDCEx(main, IntPtr.Zero, 3 /*DCX_WINDOW|DCX_CACHE*/), mem = CreateCompatibleDC(dc), bits;
            var bmi = new Bmi { Size = 40, W = w, H = -h, Planes = 1, Bits = 32 };
            IntPtr bmp = CreateDIBSection(dc, ref bmi, 0, out bits, IntPtr.Zero, 0);
            SelectObject(mem, bmp);
            int[] px = new int[w * h]; ulong last = 0; bool first = true;
            while (!Volatile.Read(ref stop)) {
                BitBlt(mem, 0, 0, w, h, dc, ox, oy, 0x00CC0020);
                Marshal.Copy(bits, px, 0, px.Length);
                ulong hash = 14695981039346656037UL;
                for (int i = 0; i < px.Length; i += 3) { hash ^= (uint)px[i]; hash *= 1099511628211UL; }
                res.Samples++;
                if (!first && hash != last) res.Changes++;
                last = hash; first = false;
                int bg = px[w * 2 + 2]; bool blank = false;
                foreach (var l in labels) {
                    bool ink = false;
                    for (int y = l.T; y < l.B && !ink; y++) for (int x = l.L; x < l.R; x++) if (px[y * w + x] != bg) { ink = true; break; }
                    if (!ink) blank = true;
                }
                if (blank) res.Blanked++;
            }
            DeleteObject(bmp); DeleteDC(mem); ReleaseDC(main, dc);
        });
        t.Start(); Thread.Sleep(150); drive(); Thread.Sleep(250);
        Volatile.Write(ref stop, true); t.Join();
        return res;
    }
    public static void Wheel(IntPtr list, int delta, int count, int gapMs) {
        Rc r; GetWindowRect(list, out r);
        IntPtr at = (IntPtr)((((r.T + r.B) / 2) << 16) | (((r.L + r.R) / 2) & 0xFFFF));
        for (int i = 0; i < count; i++) { PostMessage(list, 0x20A, (IntPtr)((delta & 0xFFFF) << 16), at); Thread.Sleep(gapMs); }
    }
    public static void Lines(IntPtr list, int count, int gapMs) {
        for (int i = 0; i < count; i++) { PostMessage(list, 0x115, (IntPtr)1, IntPtr.Zero); Thread.Sleep(gapMs); }
    }
}
'@
    # Lets the "Copied" label from the check above go back first.
    Start-Sleep -Seconds 2
    $firstBefore = (VisibleRows $main)[0]
    $r = [Flicker]::Measure($main, $list, [Action]{ [Flicker]::Wheel($list, -3, 10, 12) }.GetNewClosure())
    Check "the check can see the list ($($r.Samples) samples)" ($r.Samples -gt 20)
    Check "trackpad movement under one row repaints nothing ($($r.Changes) image changes)" ($r.Changes -eq 0)
    Check 'and the list stays where it was' ((VisibleRows $main)[0] -eq $firstBefore)
    [void][W]::SendMessage($list, 0x115, [IntPtr]6, [IntPtr]::Zero); Start-Sleep -Milliseconds 300
    # 40 x delta 3 at the default of 3 lines per notch is 3 rows.
    $r = [Flicker]::Measure($main, $list, [Action]{ [Flicker]::Wheel($list, -3, 40, 8) }.GetNewClosure())
    Check 'a slow trackpad swipe still scrolls' ((VisibleRows $main)[0] -ne $firstBefore)
    Check "with one clean image per row ($($r.Changes) changes, $($r.Blanked) blanked)" ($r.Changes -le 4 -and $r.Blanked -eq 0)
    [void][W]::SendMessage($list, 0x115, [IntPtr]6, [IntPtr]::Zero); Start-Sleep -Milliseconds 300
    $r = [Flicker]::Measure($main, $list, [Action]{ [Flicker]::Lines($list, 5, 60) }.GetNewClosure())
    Check "scroll bar steps paint one clean image each ($($r.Changes) changes for 5, $($r.Blanked) blanked)" ($r.Changes -le 6 -and $r.Blanked -eq 0)
    [void][W]::SendMessage($list, 0x115, [IntPtr]7, [IntPtr]::Zero); Start-Sleep -Milliseconds 300
    $r = [Flicker]::Measure($main, $list, [Action]{ [Flicker]::Wheel($list, -120, 5, 60) }.GetNewClosure())
    Check "the wheel at the end of the list repaints nothing ($($r.Changes) changes)" ($r.Changes -eq 0)
    [void][W]::SendMessage($list, 0x115, [IntPtr]6, [IntPtr]::Zero)

    Write-Output 'Change master password'
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_SECURITY })
    Click $main $ID_NAV_SECURITY
    [void](WaitFor { Has $main $ID_CHANGE })
    Click $main $ID_CHANGE
    [void](WaitFor { Has $main $ID_CURRENT })
    Shot $main '17-change-master'
    $NEW_MASTER = 'a brand new master password'
    Type-Into $main $ID_CURRENT 'wrong current password'; Type-Into $main $ID_MASTER $NEW_MASTER; Type-Into $main $ID_CONFIRM $NEW_MASTER
    Click $main $ID_OK
    Check 'wrong current password refused' (WaitFor { (Txt $main $ID_ERR) -match 'current master password is wrong' } 8000)
    Type-Into $main $ID_CURRENT $MASTER_PW; Type-Into $main $ID_MASTER $NEW_MASTER; Type-Into $main $ID_CONFIRM $NEW_MASTER
    Click $main $ID_OK
    Check 'master password changed' (WaitFor { (Has $main $ID_AUTOLOCK) -and (Txt $main $ID_ERR) -match 'changed' } 8000)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    Write-Output 'Footprint'
    Start-Sleep -Seconds 3  # let work from the previous step settle
    $proc.Refresh()
    $before = $proc.TotalProcessorTime
    Start-Sleep -Seconds 5
    $proc.Refresh()
    $cpuMs = ($proc.TotalProcessorTime - $before).TotalMilliseconds
    $mb = [math]::Round($proc.WorkingSet64 / 1MB, 1)
    $privateMb = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1)
    Write-Output "        idle CPU over 5 s: $cpuMs ms; working set $mb MB; private $privateMb MB; handles $($proc.HandleCount)"
    Check 'practically no CPU while idle' ($cpuMs -lt 100)

    Write-Output 'Quit, restart, persistence'
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_SECURITY })
    Click $main $ID_NAV_SECURITY
    [void](WaitFor { Has $main $ID_AUTOLOCK })
    Select-Combo $main $ID_AUTOLOCK 60
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    ClickRow $main 0 $S_COPY
    Start-Sleep -Milliseconds 200
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_QUIT })
    Check 'Quit button says Quit Apocra' ((Txt $main $ID_QUIT) -eq 'Quit Apocra')
    Click $main $ID_QUIT
    Check 'Quit ends the process' ($proc.WaitForExit(5000))
    Check 'quitting clears our clipboard contents' (WaitFor { (Clip) -eq '' } 2000)
    $bytes = [IO.File]::ReadAllBytes($VAULT)
    $latin = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
    $leak = @('GitHub', 'octo', 'renamed', $PW1, 'pw-alpha', 'bulk', $MASTER_PW, $NEW_MASTER) | Where-Object { $latin.Contains($_) }
    Check "vault file contains no plaintext ($($bytes.Length) bytes)" ($leak.Count -eq 0)

    Launch @('--tray')
    Check '--tray starts without showing the window' (WaitFor { -not [W]::IsWindowVisible($main) })
    Start-Sleep -Milliseconds 300
    Check 'starts locked' (Has $main $ID_MASTER)
    [void][W]::PostMessage($main, $WM_TRAY, [IntPtr]::Zero, [IntPtr]$NIN_SELECT)
    [void](WaitFor { [W]::IsWindowVisible($popup) })
    Type-Into $popup $ID_MASTER $MASTER_PW
    Click $popup $ID_OK
    Check 'old master password no longer works' (WaitFor { (Txt $popup $ID_ERR) -match 'Wrong' } 8000)
    Type-Into $popup $ID_MASTER $NEW_MASTER
    Click $popup $ID_OK
    Check 'new master password works after restart' (WaitFor { Has $popup $ID_SEARCH } 8000)
    # A hidden window's buttons can't be pressed, so open it as a user would.
    Click $popup $ID_OPEN
    [void](WaitFor { [W]::IsWindowVisible($main) })
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_SECURITY })
    Click $main $ID_NAV_SECURITY
    [void](WaitFor { Has $main $ID_AUTOLOCK })
    $kept = "$(ComboValue $main $ID_AUTOLOCK)/$(ComboValue $main $ID_CACHE)/$(ComboValue $main $ID_CLIPCLEAR)"
    Check "settings survive restart (auto-lock/cache/clipboard = $kept)" ($kept -eq '60/2/10')
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    Write-Output 'Theme'
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_CLOSE_TRAY })
    Check 'X defaults to the tray' (IsChecked $main $ID_CLOSE_TRAY)
    $sr = New-Object W+RECT; $qr = New-Object W+RECT
    [void][W]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1, 1, 0x16)  # clamped to the minimum size
    Sync $main
    [void][W]::GetClientRect($main, [ref]$sr)
    [void][W]::GetWindowRect((Ctl $main $ID_QUIT), [ref]$qr)
    $winRect = New-Object W+RECT; [void][W]::GetWindowRect($main, [ref]$winRect)
    Check "settings General fits at the smallest window ($($sr.B) px client height)" (($qr.B - $winRect.T) -lt ($winRect.B - $winRect.T))
    [void][W]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 760, 640, 0x16)
    Click $main $ID_NAV_APPEARANCE
    [void](WaitFor { Has $main $ID_THEME_SYSTEM })
    Check 'theme defaults to following Windows' (IsChecked $main $ID_THEME_SYSTEM)
    $sysDark = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize').AppsUseLightTheme -eq 0
    $sysTheme = if ($sysDark) { 'dark' } else { 'light' }
    Start-Sleep -Milliseconds 200
    Check "following Windows gives $sysTheme" ((Brightness $main) -eq $sysTheme)
    Click $main $ID_THEME_LIGHT
    Check 'choosing Light applies immediately' (WaitFor { (Brightness $main) -eq 'light' } 2000)
    [void][W]::PostMessage($main, $WM_TRAY, [IntPtr]::Zero, [IntPtr]$NIN_SELECT)
    [void](WaitFor { [W]::IsWindowVisible($popup) })
    Check 'the popup changes too' (WaitFor { (Brightness $popup) -eq 'light' } 2000)
    [void][W]::PostMessage($popup, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    [void](WaitFor { -not [W]::IsWindowVisible($popup) })
    Start-Sleep -Milliseconds 200
    Shot $main '18-light-settings'
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    Start-Sleep -Milliseconds 200
    Shot $main '19-light-list'
    ClickRow $main 0 $S_COPY
    Start-Sleep -Milliseconds 200
    Shot $main '20-light-copied'
    Click $main $ID_ADD
    [void](WaitFor { Has $main $ID_PASS })
    Type-Into $main $ID_PASS 'visual-check'
    Start-Sleep -Milliseconds 200
    Shot $main '21-light-edit'
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_APPEARANCE })
    Click $main $ID_NAV_APPEARANCE
    [void](WaitFor { Has $main $ID_THEME_DARK })
    Click $main $ID_THEME_DARK
    Check 'choosing Dark applies immediately' (WaitFor { (Brightness $main) -eq 'dark' } 2000)
    Click $main $ID_THEME_LIGHT
    [void](WaitFor { (Brightness $main) -eq 'light' } 2000)
    Check 'changing the theme keeps the page open' (Has $main $ID_THEME_LIGHT)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    Write-Output 'Auto-lock (one minute, real time)'
    ClickRow $main 0 $S_COPY
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds 25
    # Focus moving is not activity: this must not postpone anything.
    [void][W]::PostMessage((Ctl $main $ID_SEARCH), 0x0008 <#WM_KILLFOCUS#>, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Seconds 25
    Check 'still unlocked before the deadline' (Has $main $ID_SEARCH)
    # Activity must push the deadline back: this is at about 50 s.
    Click $main $ID_SETTINGS
    Check 'settings reachable for the activity check' (WaitFor { Has $main $ID_QUIT })
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    $sw.Restart()
    Start-Sleep -Seconds 50
    Check 'activity postponed the lock' (Has $main $ID_SEARCH)
    $locked = WaitFor { (Has $main $ID_MASTER) -and -not (Has $main $ID_SEARCH) } 15000
    Check "auto-locks after inactivity (at $([int]$sw.Elapsed.TotalSeconds) s)" $locked
    if (-not $locked) { Write-Output "        foreground input to the window postpones this; still unlocked at $([int]$sw.Elapsed.TotalSeconds) s" }
    Check 'auto-lock wiped the screen' (-not ((AllWindowText).Contains('GitHub')))

    Write-Output 'Preferences apply before unlocking, and X can close the app'
    [void][W]::PostMessage($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Check 'X while locked still goes to the tray' ((WaitFor { -not [W]::IsWindowVisible($main) }) -and -not $proc.HasExited)
    $second = Start-Process -FilePath $Exe -ArgumentList @('--vault', "`"$VAULT`"") -PassThru
    [void]$second.WaitForExit(5000)
    [void](WaitFor { [W]::IsWindowVisible($main) })
    Start-Sleep -Milliseconds 200

    Type-Into $main $ID_MASTER $NEW_MASTER
    Click $main $ID_OK
    [void](WaitFor { Has $main $ID_SEARCH } 8000)
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_CLOSE_QUIT })
    Click $main $ID_CLOSE_QUIT
    Start-Sleep -Milliseconds 200
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    ClickRow $main 0 $S_COPY
    [void](WaitFor { (Clip) -ne '' })
    Start-Sleep -Milliseconds 200
    [void][W]::PostMessage($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Check 'with Close the app chosen, X ends the process' ($proc.WaitForExit(5000))
    Check 'closing this way also clears the clipboard' (WaitFor { (Clip) -eq '' } 2000)

    Launch @('--tray')
    Start-Sleep -Milliseconds 300
    [void][W]::PostMessage($main, $WM_TRAY, [IntPtr]::Zero, [IntPtr]$NIN_SELECT)
    [void](WaitFor { [W]::IsWindowVisible($popup) })
    Check 'locked popup uses the chosen theme after a restart' (WaitFor { (Brightness $popup) -eq 'light' } 2000)
    Start-Sleep -Milliseconds 150
    Shot $popup '22-light-popup-locked'
    Type-Into $popup $ID_MASTER $NEW_MASTER
    Click $popup $ID_OK
    [void](WaitFor { Has $popup $ID_SEARCH } 8000)
    Start-Sleep -Milliseconds 150
    Shot $popup '23-light-popup'
    Click $popup $ID_OPEN
    [void](WaitFor { [W]::IsWindowVisible($main) })
    Start-Sleep -Milliseconds 200
    [void][W]::PostMessage($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Check 'the X choice survives a restart' ($proc.WaitForExit(5000))

    Write-Output 'Debug mode'
    # Reads a process's console from a separate hidden process, because attaching
    # to one means leaving this script's own. -Interrupt then sends it Ctrl+C.
    $peekScript = Join-Path $WORK 'peek.ps1'
    Set-Content -Path $peekScript -Value @'
param([int]$TargetPid, [string]$Out, [switch]$Interrupt, [switch]$CloseWindow)
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public static class C {
  [DllImport("kernel32")] public static extern bool FreeConsole();
  [DllImport("kernel32", SetLastError=true)] public static extern bool AttachConsole(uint p);
  [DllImport("kernel32")] public static extern IntPtr GetConsoleWindow();
  [DllImport("user32")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("kernel32")] public static extern bool SetConsoleCtrlHandler(IntPtr h, bool add);
  [DllImport("kernel32")] public static extern bool GenerateConsoleCtrlEvent(uint e, uint g);
  [DllImport("kernel32", CharSet=CharSet.Unicode)] public static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr p, uint d, uint f, IntPtr t);
  [DllImport("kernel32", CharSet=CharSet.Unicode)] public static extern bool ReadConsoleOutputCharacter(IntPtr h, StringBuilder b, uint n, uint coord, out uint read);
  [StructLayout(LayoutKind.Sequential)] public struct Info { public short W, H, X, Y; public ushort Attr; public short L, T, R, B, MaxW, MaxH; }
  [DllImport("kernel32")] public static extern bool GetConsoleScreenBufferInfo(IntPtr h, out Info i);
  public static string Read() {
    IntPtr h = CreateFile("CONOUT$", 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
    Info info; if (!GetConsoleScreenBufferInfo(h, out info)) return "";
    var o = new StringBuilder();
    for (int y = 0; y <= info.Y; y++) { var b = new StringBuilder(info.W + 1); uint r; if (!ReadConsoleOutputCharacter(h, b, (uint)info.W, (uint)y << 16, out r)) break; o.AppendLine(b.ToString(0, (int)r).TrimEnd()); }
    return o.ToString();
  }
}
"@
[void][C]::FreeConsole()
if (-not [C]::AttachConsole([uint32]$TargetPid)) { [IO.File]::WriteAllText($Out, "NO CONSOLE, error $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"); exit }
$text = [C]::Read()
[IO.File]::WriteAllText($Out, $text)
if ($Interrupt) {
    [void][C]::SetConsoleCtrlHandler([IntPtr]::Zero, $true)
    [IO.File]::WriteAllText("$Out.sent", [string][C]::GenerateConsoleCtrlEvent(0, 0))
}
if ($CloseWindow) {
    [IO.File]::WriteAllText("$Out.sent", [string][C]::PostMessage([C]::GetConsoleWindow(), 0x0010, [IntPtr]::Zero, [IntPtr]::Zero))
}
'@
    function Peek([int]$target, [string]$action) {
        $script:peekOut = Join-Path $WORK ('peek-' + [guid]::NewGuid() + '.txt')
        $peekArgs = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$peekScript`"", '-TargetPid', $target, '-Out', "`"$script:peekOut`"")
        if ($action) { $peekArgs += "-$action" }
        # The shell running this script: powershell.exe, or pwsh.exe under Wine.
        Start-Process ((Get-Process -Id $PID).Path) -ArgumentList $peekArgs -WindowStyle Hidden -Wait
        Get-Content -Raw -Encoding UTF8 -LiteralPath $script:peekOut
    }
    # The helper occasionally ends without confirming that it sent anything, and
    # closing a terminal ends the helper too. So this retries only while the app
    # is still running and no send was confirmed: an app that ignores an event
    # which was really sent still fails the checks after this.
    function SendToTerminal([string]$action) {
        for ($try = 1; $try -le 3; $try++) {
            $seen = Peek $proc.Id $action
            $sent = "$script:peekOut.sent"
            if ((Test-Path $sent) -and (Get-Content -Raw $sent) -match 'True') { return $true }
            if ($proc.WaitForExit(1500)) { return $true }
            Write-Output "  note  helper did not confirm $action (try $try): $($seen.Substring(0, [Math]::Min(40, $seen.Length)).Trim())" | Out-Host
        }
        $false
    }

    Launch @('--tray')
    Check 'without --debug there is no terminal' ((Peek $proc.Id) -match 'NO CONSOLE')
    $proc.Kill(); [void]$proc.WaitForExit(3000)

    $LOGFILE = Join-Path $WORK 'debug.log'
    Launch @('--debug', '--tray', '--log-file', "`"$LOGFILE`"")
    [void][W]::PostMessage($main, $WM_TRAY, [IntPtr]::Zero, [IntPtr]$NIN_SELECT)
    [void](WaitFor { [W]::IsWindowVisible($popup) })
    Type-Into $popup $ID_MASTER 'a wrong master password'
    Click $popup $ID_OK
    [void](WaitFor { (Txt $popup $ID_ERR) -match 'Wrong' } 8000)
    Type-Into $popup $ID_MASTER $NEW_MASTER
    Click $popup $ID_OK
    [void](WaitFor { Has $popup $ID_SEARCH } 8000)
    # Two quick presses on one account: the debounce should decrypt only once.
    ClickRow $popup 0 $S_COPY
    [void](WaitFor { (Clip) -ne '' })
    ClickRow $popup 0 $S_COPY
    Start-Sleep -Milliseconds 300
    Click $popup $ID_OPEN
    [void](WaitFor { [W]::IsWindowVisible($main) })
    Start-Sleep -Milliseconds 200
    AddAccount 'CANARY-debug-name' 'CANARY-debug-user' 'CANARY-debug-password'
    Start-Sleep -Milliseconds 500

    $log = (ReadShared $LOGFILE)
    $has = { param($pattern) $log -match $pattern }
    Check 'log: startup and vault path' (& $has 'started, existing .*vault\.db')
    Check 'log: a rejected unlock' (& $has 'unlock rejected')
    Check 'log: Argon2id with its cost and timing' ((& $has 'Argon2id started \(64 MiB, 3 passes') -and (& $has 'Argon2id finished in'))
    Check 'log: the tray click' (& $has 'tray icon: left click')
    Check 'log: button presses name the account by id only' (& $has 'pressed Copy for account [0-9a-f]{8} \(tray popup\)')
    Check 'log: ciphertext read from the database' (& $has 'SELECT accounts\.password of account [0-9a-f]{8}: \d+ B \[[0-9a-f]{8}\.\.[0-9a-f]{8}\]')
    Check 'log: the decryption' (& $has 'decrypted password of account [0-9a-f]{8} from \d+ B')
    Check 'log: the clipboard write' (& $has 'password written, \d+ B, excluded from history')
    Check 'log: the debounce hit' (& $has 'hit for account [0-9a-f]{8}, no decryption needed')
    $gets = ([regex]::Matches($log, 'pressed Copy')).Count
    $decrypts = ([regex]::Matches($log, 'decrypted password')).Count
    Check "log: $gets presses caused $decrypts decryption" ($gets -eq 2 -and $decrypts -eq 1)
    Check 'log: writing a new account' ((& $has 'encrypted password of account') -and (& $has 'INSERT accounts of account'))
    Check 'log: timers' ((& $has 'clipboard clear in') -and (& $has 'plaintext cache expiry in'))
    Check 'log file has no colour codes' (-not $log.Contains([string][char]27))
    $leaked = @($NEW_MASTER, 'a wrong master password', $MASTER_PW, $PW1, $PW2, 'pw-alpha', 'GitHub', 'octo', 'renamed', 'Bank', 'CANARY') | Where-Object { $log.Contains($_) }
    Check "log contains no secrets or account details (leaked: $($leaked -join ', '))" ($leaked.Count -eq 0)

    $screen = Peek $proc.Id
    Check 'the terminal really shows the log' (($screen -match 'Apocra debug log') -and ($screen -match 'decrypted password of account'))
    Check 'the terminal shows no secrets either' (-not ($screen.Contains($NEW_MASTER) -or $screen.Contains($PW1) -or $screen.Contains('CANARY')))
    [IO.File]::WriteAllText((Join-Path $OutDir 'debug-terminal.txt'), $screen)
    [IO.File]::WriteAllText((Join-Path $OutDir 'debug-log.txt'), $log)
    $rendered = '' + ($screen -split "`n" | Where-Object { $_ -match 'decrypted password' } | Select-Object -First 1)
    Check 'escape codes render instead of printing' (-not ($rendered -match '\[3\d?m'))
    Check 'the terminal shows arrows, not mis-decoded UTF-8' ($rendered.Contains([string][char]0x2192))
    $header = '' + ($screen -split "`n" | Where-Object { $_ -match 'time \(s\)' } | Select-Object -First 1)
    Check 'the column header lines up with the rows' ($rendered -and $header.IndexOf('what') -eq $rendered.IndexOf('decrypted'))

    # A password on the clipboard must not outlive the terminal being closed.
    ClickRow $main 0 $S_COPY
    [void](WaitFor { (Clip) -ne '' })
    Start-Sleep -Milliseconds 200
    Check 'Ctrl+C was delivered to the terminal' (SendToTerminal 'Interrupt')
    $exited = $proc.WaitForExit(6000)
    Check 'Ctrl+C in the terminal quits the app' $exited
    # Read right away, so that the clipboard timer can't pass this for the app.
    Check 'and that was a clean exit: clipboard cleared' ($exited -and (Clip) -eq '')
    Check 'the log records the shutdown, fully flushed' ((ReadShared $LOGFILE) -match 'stopping')

    function LaunchUnlockedWithCopy([string[]]$extra) {
        Launch $extra
        [void](WaitFor { (Has $main $ID_MASTER) -and (CanClick (Ctl $main $ID_OK)) } 5000)
        Type-Into $main $ID_MASTER $NEW_MASTER
        Click $main $ID_OK
        if (-not (WaitFor { Has $main $ID_SEARCH } 8000)) { throw 'unlock failed' }
        ClickRow $main 0 $S_COPY
        if (-not (WaitFor { (Clip) -ne '' })) { throw 'Copy did not fill the clipboard' }
        Start-Sleep -Milliseconds 200
    }

    # What most people will really do to end a debug session.
    LaunchUnlockedWithCopy @('--debug', '--log-file', "`"$LOGFILE`"")
    Check 'the close request reached the terminal window' (SendToTerminal 'CloseWindow')
    $exited = $proc.WaitForExit(6000)
    Check 'closing the terminal window quits the app' $exited
    Check 'with the clipboard cleared, not left holding the password' ($exited -and (Clip) -eq '')
    Check 'and the log records the shutdown' ((ReadShared $LOGFILE) -match 'stopping')
    if (-not $proc.HasExited) { $proc.Kill(); [void]$proc.WaitForExit(3000) }

    Write-Output 'Quit while another program holds the clipboard'
    LaunchUnlockedWithCopy @()
    if (-not [W]::OpenClipboard([IntPtr]::Zero)) { throw 'could not hold the clipboard' }
    [void][W]::PostMessage($main, 0x8004 <#WM_APP_QUIT#>, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 800
    [void][W]::CloseClipboard()
    $exited = $proc.WaitForExit(6000)
    Check 'the app still exits' $exited
    Check 'the password is not left on the clipboard' ($exited -and (Clip) -eq '')

    Write-Output 'Connected accounts: suggestions, duplicates, tags, filters, copy icons'
    Launch @()
    [void](WaitFor { (Has $main $ID_MASTER) -and (CanClick (Ctl $main $ID_OK)) } 5000)
    Type-Into $main $ID_MASTER $NEW_MASTER
    Click $main $ID_OK
    if (-not (WaitFor { Has $main $ID_SEARCH } 8000)) { throw 'unlock failed' }
    Check 'popup has no filter arrow' (-not (Has $popup $ID_FILTER))
    Check 'popup has no tags button' (-not (Has $popup $ID_TAGS))
    AddAccount 'ConnSvc' 'connuser' 'pw-conn-1' 'conn@example.test'

    Click $main $ID_ADD
    if (-not (WaitFor { Has $main $ID_PLATFORM })) { throw 'add page did not open' }
    Type-Into $main $ID_PLATFORM 'Conn'
    Check 'suggestion listbox shows for matching platform' (WaitFor { [W]::IsWindowVisible((Ctl $main $ID_SUGGEST)) } 2000)
    PressKey (Ctl $main $ID_PLATFORM) 0x1B <#VK_ESCAPE#>
    Check 'Esc closes suggestion listbox without leaving Edit' (WaitFor { (-not [W]::IsWindowVisible((Ctl $main $ID_SUGGEST))) -and (Has $main $ID_PLATFORM) } 2000)

    Type-Into $main $ID_PLATFORM 'ConnSvc'
    Type-Into $main $ID_EMAIL 'conn@example.test'
    Type-Into $main $ID_PASS 'pw-dup'
    Click $main $ID_OK
    Check 'duplicate save shows Open existing button' (WaitFor { [W]::IsWindowVisible((Ctl $main $ID_OPEN_EXISTING)) } 2000)
    Click $main $ID_OPEN_EXISTING
    Check 'Open existing navigates to existing account' (WaitFor { (Has $main $ID_PLATFORM) -and (Txt $main $ID_EMAIL) -eq 'conn@example.test' } 2000)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    Click $main $ID_TAGS
    Check 'tags page opens' (WaitFor { Has $main $ID_TAGS_LIST } 2000)
    Type-Into $main $ID_TAG_NAME 'work'
    Click $main $ID_TAG_SAVE
    [void](WaitFor { [int][W]::SendMessage((Ctl $main $ID_TAGS_LIST), 0x18B <#LB_GETCOUNT#>, [IntPtr]::Zero, [IntPtr]::Zero) -ge 1 } 2000)
    Type-Into $main $ID_TAG_NAME 'personal'
    Click $main $ID_TAG_SAVE
    [void](WaitFor { [int][W]::SendMessage((Ctl $main $ID_TAGS_LIST), 0x18B <#LB_GETCOUNT#>, [IntPtr]::Zero, [IntPtr]::Zero) -ge 2 } 2000)
    Type-Into $main $ID_TAGS_SEARCH 'work'
    Check 'tags search filters tag list' (WaitFor { [int][W]::SendMessage((Ctl $main $ID_TAGS_LIST), 0x18B <#LB_GETCOUNT#>, [IntPtr]::Zero, [IntPtr]::Zero) -eq 1 } 2000)
    Type-Into $main $ID_TAGS_SEARCH ''
    Check 'clearing tags search restores tag list' (WaitFor { [int][W]::SendMessage((Ctl $main $ID_TAGS_LIST), 0x18B <#LB_GETCOUNT#>, [IntPtr]::Zero, [IntPtr]::Zero) -eq 2 } 2000)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    Click $main $ID_FILTER
    Check 'filter panel opens' (WaitFor { [W]::IsWindowVisible((Ctl $main $ID_FILTER_PLATFORM)) } 2000)
    Click $main $ID_FILTER_PLATFORM
    $filterPopup = $null
    [void](WaitFor {
        $script:filterPopup = [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraFilterPopup' -and [W]::IsWindowVisible($_) } | Select-Object -First 1
        ($null -ne $script:filterPopup) -and (Has $script:filterPopup $ID_FILTER_POPUP_SEARCH) -and (Has $script:filterPopup $ID_FILTER_POPUP_LIST)
    } 2000)
    Check 'filter button opens custom ApocraFilterPopup' ($null -ne $script:filterPopup)
    if ($null -ne $script:filterPopup) {
        Click $main $ID_FILTER_PLATFORM
        Check 'clicking filter button again closes popup' (WaitFor { -not [W]::IsWindowVisible($script:filterPopup) } 2000)
    }
    Click $main $ID_FILTER_CLEAR
    Click $main $ID_FILTER

    Click $main $ID_TAB_SECRETS
    Check 'secrets tab opens' (WaitFor { Has $main $ID_ADD } 2000)
    Click $main $ID_ADD
    Check 'new secret page opens' (WaitFor { Has $main $ID_SECRET_VALUE } 2000)
    Type-Into $main $ID_SECRET_NAME 'E2E API Key'
    Type-Into $main $ID_SECRET_KEY 'API_KEY'
    Type-Into $main $ID_SECRET_VALUE 'secret-value-e2e'
    Click $main $ID_OK
    Check 'saving a secret returns to list without crashing' (WaitFor { (-not $proc.HasExited) -and (Has $main $ID_SEARCH) } 3000)
    Check 'saved secret appears in secrets list' (WaitFor { (VisibleRows $main) -contains 'E2E API Key' } 2000)
    Click $main $ID_TAB_ACCOUNTS
    [void](WaitFor { (VisibleRows $main).Count -ge 1 } 2000)

    Type-Into $main $ID_SEARCH 'ConnSvc'
    [void](WaitFor { (VisibleRows $main).Count -eq 1 })
    ClickRow $main 0 $S_COPY_EMAIL
    Check 'copy email icon writes email to clipboard' (WaitFor { (Clip) -eq 'conn@example.test' } 2000)
    ClickRow $main 0 $S_COPY_USER
    Check 'copy username icon writes username to clipboard' (WaitFor { (Clip) -eq 'connuser' } 2000)
    [void][W]::PostMessage($main, 0x8004 <#WM_APP_QUIT#>, [IntPtr]::Zero, [IntPtr]::Zero)
    [void]$proc.WaitForExit(6000)

    Write-Output 'Invalid vault screen'
    $BAD_VAULT = Join-Path $WORK 'bad-vault.db'
    [IO.File]::WriteAllText($BAD_VAULT, 'not a sqlite database')
    $script:proc = Start-Process -FilePath $Exe -ArgumentList @('--vault', "`"$BAD_VAULT`"", '--tray') -PassThru
    if (-not (WaitFor { (Windows).Count -ge 2 })) { throw 'invalid vault windows did not appear' }
    $tops = Windows
    $script:popup = $tops | Where-Object { ([W]::GetWindowLong($_, -20) -band 0x80) -ne 0 } | Select-Object -First 1
    $script:main = $tops | Where-Object { $_ -ne $script:popup } | Select-Object -First 1
    Check 'invalid vault screen shows even with --tray' (WaitFor { (Has $main $ID_START_FRESH) -and (Has $main $ID_LEAVE) -and [W]::IsWindowVisible($main) } 3000)
    Click $main $ID_START_FRESH
    Check 'Start fresh goes to setup' (WaitFor { Has $main $ID_CONFIRM } 3000)
    $moved = @(Get-ChildItem $WORK -Filter 'bad-vault.db.invalid-*')
    Check 'Start fresh sets aside invalid file' ($moved.Count -eq 1)
    [void][W]::PostMessage($main, 0x8004 <#WM_APP_QUIT#>, [IntPtr]::Zero, [IntPtr]::Zero)
    [void]$proc.WaitForExit(6000)

    } # main

    if (Part 'import') {
    Write-Output 'Import by keyboard'
    $VAULT = Join-Path $WORK 'import.db'
    Launch @()
    [void](WaitFor { CanClick (Ctl $main $ID_OK) })
    Type-Into $main $ID_MASTER $MASTER_PW; Type-Into $main $ID_CONFIRM $MASTER_PW; Click $main $ID_OK
    [void](WaitFor { Has $main $ID_SEARCH } 10000)
    AddAccount 'Existing' 'same' 'pw-existing'
    $csv = Join-Path $WORK 'import.csv'
    [IO.File]::WriteAllText($csv, "platform,email,username,password`nExisting,,same,x`nImported,,new,y`n")
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main 206 })
    Click $main 206
    [void](WaitFor { Has $main 207 })
    PostClick $main (Ctl $main 207)
    $fileDialog = $null
    [void](WaitFor { $script:fileDialog = [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq '#32770' -and [W]::IsWindowVisible($_) } | Select-Object -First 1; $null -ne $script:fileDialog } 8000)
    Start-Sleep -Milliseconds 700
    $nameBox = [W]::GetDlgItem($script:fileDialog, 0x480)
    if ($nameBox -eq [IntPtr]::Zero) { $nameBox = [W]::GetDlgItem($script:fileDialog, 0x47C) }
    [W]::SetText($nameBox, $csv)
    [void][W]::PostMessage($script:fileDialog, 0x111, [IntPtr]1, [IntPtr]::Zero)
    Check 'import preview shows' (WaitFor { CanClick (Ctl $main 209) } 8000)
    [void][W]::PostMessage((Ctl $main 208), 0x201 <#WM_LBUTTONDOWN#>, [IntPtr]1, [IntPtr]0x00050005)
    [void][W]::PostMessage((Ctl $main 208), 0x202, [IntPtr]::Zero, [IntPtr]0x00050005)
    Start-Sleep -Milliseconds 300
    [void][W]::PostMessage($main, 0x111, [IntPtr]1, [IntPtr]::Zero)  # Enter, as IsDialogMessage sends it
    Check 'Enter imports without crashing' (WaitFor { (-not $proc.HasExited) -and (CanClick (Ctl $main 211)) } 6000)
    [void][W]::PostMessage($main, 0x8004, [IntPtr]::Zero, [IntPtr]::Zero)
    [void]$proc.WaitForExit(6000)

    } # import

    if (Part 'profiles') {
    Write-Output 'Profiles'
    # Uses --data-dir inside the temporary folder, never the real profiles.
    $DATA = Join-Path $WORK 'data dir'
    $PLOG = Join-Path $WORK 'profiles.log'
    $ALICE_PW = 'alice master password'
    $BOB_PW = 'bob master password'
    $PALICE = 'pw-only-alice-has'
    LaunchData @('--log-file', "`"$PLOG`"", '--tray')
    Check 'profiles: first run shows the window even with --tray' (WaitFor { [W]::IsWindowVisible($main) })
    Check 'profiles: first run asks for a name' (Has $main $ID_PROFILE_NAME)
    Check 'profiles: first run has no Cancel' (-not (Has $main $ID_BACK))
    Check 'profiles: nothing written before Create' (-not (Test-Path (Join-Path $DATA 'profiles')))
    Shot $main 'p01-first-run'
    Type-Into $main $ID_MASTER $ALICE_PW; Type-Into $main $ID_CONFIRM $ALICE_PW; Click $main $ID_OK
    Check 'profiles: a name is required' (WaitFor { (Txt $main $ID_ERR) -match 'Enter a profile name' })
    NewProfile 'Alice CANARYNAME' $ALICE_PW
    $ALICE = 'Alice CANARYNAME'
    Check 'profiles: Create unlocks' (Has $main $ID_LOCK)
    Check 'profiles: vault is under an id folder' ($null -ne (FolderOf $ALICE) -and (FolderOf $ALICE).Name -match '^[0-9a-f]{16}$')
    AddAccount 'AliceOnlySite' 'alice' $PALICE
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_APPEARANCE })
    Check 'profiles: Settings has a Profile section' (Has $main $ID_NAV_PROFILE)
    Click $main $ID_NAV_APPEARANCE
    [void](WaitFor { Has $main $ID_THEME_DARK })
    Click $main $ID_THEME_DARK
    Click $main $ID_NAV_SECURITY
    [void](WaitFor { Has $main $ID_AUTOLOCK })
    Select-Combo $main $ID_AUTOLOCK 900
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    LockApp
    Check 'profiles: picker shows with one profile' (((PickerItems $main) -join '|') -eq $ALICE)
    Check 'profiles: picker is in the popup too' (Has $popup $ID_PROFILE_PICKER)
    Check 'profiles: popup has no Add or Remove' (-not (Has $popup $ID_PROFILE_ADD) -and -not (Has $popup $ID_PROFILE_REMOVE))
    Shot $main 'p02-lock-one'

    Click $main $ID_PROFILE_ADD
    Check 'profiles: Add profile opens' (WaitFor { (Has $main $ID_PROFILE_NAME) -and (Has $main $ID_BACK) })
    Shot $main 'p03-add'
    Click $main $ID_BACK
    Check 'profiles: Cancel returns to the lock screen' (WaitFor { Has $main $ID_PROFILE_PICKER })
    Click $main $ID_PROFILE_ADD
    [void](WaitFor { Has $main $ID_PROFILE_NAME })
    Type-Into $main $ID_PROFILE_NAME 'ALICE canaryname'
    Type-Into $main $ID_MASTER $BOB_PW; Type-Into $main $ID_CONFIRM $BOB_PW; Click $main $ID_OK
    Check 'profiles: a name used in other case is refused' (WaitFor { (Txt $main $ID_ERR) -match 'already exists' })
    NewProfile 'Bob' $BOB_PW
    Check 'profiles: new profile has no accounts of the other' ((VisibleRows $main).Count -eq 0)
    Check 'profiles: no other profile data in any window' (-not (AllWindowText).Contains('AliceOnlySite'))
    Start-Sleep -Milliseconds 150
    Check 'profiles: new profile has its own theme' ((Brightness $main) -eq 'light')
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_SECURITY })
    Click $main $ID_NAV_SECURITY
    [void](WaitFor { Has $main $ID_AUTOLOCK })
    Check 'profiles: new profile has its own settings' ((ComboValue $main $ID_AUTOLOCK) -eq 300)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    LockApp
    Check 'profiles: both listed, by name' (((PickerItems $main) -join '|') -eq "$ALICE|Bob")
    Check 'profiles: the one just used stays selected' ((Picked $main) -eq 'Bob')

    Type-Into $main $ID_MASTER 'half typed'
    $darkBefore = DarkApplied
    Pick $main $ALICE
    Check 'profiles: switching clears the field' (([int][W]::SendMessage((Ctl $main $ID_MASTER), 0x000E, [IntPtr]::Zero, [IntPtr]::Zero)) -eq 0)
    Check 'profiles: both windows agree' ((Picked $popup) -eq $ALICE)
    Start-Sleep -Milliseconds 500
    Check 'profiles: picking does not change the theme' ((Brightness $main) -eq 'light')
    Check 'profiles: choosing from the list moves focus to the password' ([W]::FocusInfo($main) -match "control=$ID_MASTER/")
    Shot $main 'p04-picked-dark-profile'
    Type-Into $main $ID_MASTER 'wrong password'; Click $main $ID_OK
    Check 'profiles: wrong password refused' (WaitFor { (Txt $main $ID_ERR) -match 'Wrong' } 10000)
    Check 'profiles: controls return after a failure' ([W]::IsWindowEnabled((Ctl $main $ID_PROFILE_PICKER)) -and [W]::IsWindowEnabled((Ctl $main $ID_OK)) -and [W]::IsWindowEnabled((Ctl $popup $ID_OK)))
    Check 'profiles: a wrong password does not change the theme' ((Brightness $main) -eq 'light')
    [void][W]::SendMessage($main, 0x001A <#WM_SETTINGCHANGE#>, [IntPtr]::Zero, 'ImmersiveColorSet')
    Start-Sleep -Milliseconds 500
    Check 'profiles: nor does a Windows theme change while picking' ((Brightness $main) -eq 'light')
    Pick $main 'Bob'
    Check 'profiles: switching clears the error' ((Txt $main $ID_ERR) -eq '')

    # Keys act on the focused control, so get there as a user would: Tab from
    # the password through Unlock, Add and Remove round to the picker.
    for ($i = 0; $i -lt 8; $i++) {
        if ([W]::FocusInfo($main) -match "control=$ID_PROFILE_PICKER/") { break }
        $gui = New-Object W+GuiInfo; $gui.Size = [Runtime.InteropServices.Marshal]::SizeOf($gui); [uint32]$owner = 0
        [void][W]::GetGUIThreadInfo([W]::GetWindowThreadProcessId($main, [ref]$owner), [ref]$gui)
        PressKey $gui.Focus 0x09 <#VK_TAB#>
        Start-Sleep -Milliseconds 120
    }
    Check 'profiles: Tab reaches the picker' ([W]::FocusInfo($main) -match "control=$ID_PROFILE_PICKER/")
    $combo = Ctl $main $ID_PROFILE_PICKER
    PressKey $combo 0x26 <#VK_UP#>
    Check 'profiles: arrow key switches' (WaitFor { (Has $main $ID_PROFILE_PICKER) -and (Picked $main) -eq $ALICE -and (Picked $popup) -eq $ALICE })
    Check 'profiles: arrow key keeps focus on the picker' (WaitFor { [W]::FocusInfo($main) -match "control=$ID_PROFILE_PICKER/" })
    PressKey (Ctl $main $ID_PROFILE_PICKER) 0x28 <#VK_DOWN#>
    Check 'profiles: dark never flashed while picking' ((DarkApplied) -eq $darkBefore)
    Check 'profiles: and again, the other way' (WaitFor { (Has $main $ID_PROFILE_PICKER) -and (Picked $main) -eq 'Bob' -and (Picked $popup) -eq 'Bob' })

    Type-Into $main $ID_MASTER $BOB_PW
    Click $main $ID_OK
    # Argon2 takes long enough to look, but not much longer.
    Check 'profiles: pickers disabled while unlocking' (WaitFor { -not [W]::IsWindowEnabled((Ctl $main $ID_PROFILE_PICKER)) -and -not [W]::IsWindowEnabled((Ctl $popup $ID_PROFILE_PICKER)) } 1000)
    # A change already on its way when they were disabled.
    $combo = Ctl $popup $ID_PROFILE_PICKER
    [void][W]::SendMessage($combo, 0x14E, [IntPtr]::Zero, [IntPtr]::Zero)
    [void][W]::SendMessage($popup, 0x111, [IntPtr]($ID_PROFILE_PICKER -bor (1 -shl 16)), $combo)
    Check 'profiles: unlock lands on the profile it was for' ((WaitFor { Has $main $ID_SEARCH } 10000) -and (VisibleRows $main).Count -eq 0)
    LockApp
    Check 'profiles: still on that profile' ((Picked $main) -eq 'Bob')

    Pick $main $ALICE
    Check 'profiles: same window unlocks the other profile' (Unlock $main $ALICE_PW)
    Check 'profiles: with its own accounts' (((VisibleRows $main) -join '|') -eq 'AliceOnlySite')
    Check 'profiles: unlocking applies its theme' (WaitFor { (Brightness $main) -eq 'dark' } 2000)
    ClickRow $main 0 $S_COPY
    Check 'profiles: copy works' (WaitFor { (Clip) -ceq $PALICE })
    LockApp
    Check 'profiles: lock clears the clipboard' (WaitFor { (Clip) -eq '' } 2000)
    Check 'profiles: locking keeps that theme' (WaitFor { (Brightness $main) -eq 'dark' } 2000)

    OpenPopup
    Shot $popup 'p05-popup-lock'
    Check 'profiles: popup picker fits' ((Inside $popup $ID_PROFILE_PICKER) -and (Inside $popup $ID_OPEN))
    Pick $popup 'Bob'
    Check 'profiles: popup switches both windows' ((Picked $popup) -eq 'Bob' -and (Picked $main) -eq 'Bob')
    Check 'profiles: popup stays open while switching' ([W]::IsWindowVisible($popup))
    Start-Sleep -Milliseconds 500
    Check 'profiles: picking in the popup does not change the theme' ((Brightness $popup) -eq 'dark')
    Check 'profiles: unlock from the popup' (Unlock $popup $BOB_PW)
    Check 'profiles: unlocking there applies its theme' (WaitFor { (Brightness $popup) -eq 'light' } 2000)
    Click $popup $ID_OPEN
    [void](WaitFor { -not [W]::IsWindowVisible($popup) })
    AddAccount 'BobOnlySite' 'bob' 'pw-only-bob-has'

    # A question about one profile must not be answered in another.
    PostClick $main (RowCtl $main 0 $S_DELETE)
    Check 'profiles: delete asks' (WaitFor { $null -ne (FindModal) })
    OpenPopup
    Click $popup $ID_LOCK
    Check 'profiles: locking closes the open question' (WaitFor { $null -eq (FindModal) })
    [void](WaitFor { Has $popup $ID_PROFILE_PICKER })
    Check 'profiles: and main can be used again' ([W]::IsWindowEnabled($main))
    Check 'profiles: nothing was deleted' ((Unlock $popup $BOB_PW) -and (((VisibleRows $popup) -join '|') -eq 'BobOnlySite'))
    Click $popup $ID_OPEN
    [void](WaitFor { -not [W]::IsWindowVisible($popup) })

    OpenProfileSettings
    Check 'profiles: settings show the name' ((Txt $main $ID_PROFILE_NAME) -eq 'Bob')
    Shot $main 'p06-settings'
    Type-Into $main $ID_PROFILE_NAME $ALICE.ToLower(); Click $main $ID_PROFILE_RENAME
    Check 'profiles: rename to a used name refused' (WaitFor { (Txt $main $ID_ERR) -match 'already exists' })
    Type-Into $main $ID_PROFILE_NAME '  Robert CANARYRENAME '; Click $main $ID_PROFILE_RENAME
    Check 'profiles: renamed' (WaitFor { (Txt $main $ID_ERR) -match 'renamed' })
    $ROBERT = 'Robert CANARYRENAME'
    Check 'profiles: renamed on disk, same folder rules' ($null -ne (FolderOf $ROBERT))
    [void][W]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1, 1, 0x16)
    Sync $main
    Check 'profiles: settings fit the smallest window' ((Inside $main $ID_PROFILE_DELETE) -and (Inside $main $ID_PROFILE_RENAME) -and (Inside $main $ID_NAV_PROFILE))
    Shot $main 'p07-settings-min'
    [void][W]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 760, 640, 0x16)
    Click $main $ID_PROFILE_DELETE
    Check 'profiles: delete asks for the password' (WaitFor { Has $main $ID_CURRENT })
    Shot $main 'p08-delete'
    Type-Into $main $ID_CURRENT 'wrong password'; Click $main $ID_OK
    Check 'profiles: wrong password deletes nothing' ((WaitFor { (Txt $main $ID_ERR) -match 'Nothing was deleted' } 10000) -and $null -ne (FolderOf $ROBERT))
    Type-Into $main $ID_CURRENT $BOB_PW; PostClick $main (Ctl $main $ID_OK)
    Check 'profiles: right password still confirms' (WaitFor { $null -ne (FindModal) } 10000)
    Start-Sleep -Milliseconds 150
    Shot (FindModal) 'p09-delete-confirm'
    OpenPopup
    Click $popup $ID_LOCK
    Check 'profiles: lock during confirmation deletes nothing' ((WaitFor { $null -eq (FindModal) }) -and $null -ne (FolderOf $ROBERT))
    [void](WaitFor { Has $popup $ID_PROFILE_PICKER })
    Check 'profiles: renamed in the picker' ((Picked $popup) -eq $ROBERT)
    Check 'profiles: still unlocks after that' (Unlock $popup $BOB_PW)
    Click $popup $ID_OPEN
    [void](WaitFor { -not [W]::IsWindowVisible($popup) })

    OpenProfileSettings
    Click $main $ID_PROFILE_DELETE
    [void](WaitFor { Has $main $ID_CURRENT })
    Type-Into $main $ID_CURRENT $BOB_PW; PostClick $main (Ctl $main $ID_OK)
    [void](WaitFor { $null -ne (FindModal) } 10000)
    $modal = FindModal
    PostClick $modal (Ctl $modal 2)
    Check 'profiles: Cancel keeps the profile' ((WaitFor { $null -eq (FindModal) }) -and $null -ne (FolderOf $ROBERT))
    # A file another program holds: the profile goes, and says files remain.
    $robertDir = (FolderOf $ROBERT).FullName
    $held = [IO.File]::Open((Join-Path $robertDir 'held.txt'), 'Create', 'Write', 'None')
    Type-Into $main $ID_CURRENT $BOB_PW; PostClick $main (Ctl $main $ID_OK)
    [void](WaitFor { $null -ne (FindModal) } 10000)
    $modal = FindModal
    PostClick $modal (Ctl $modal 6)
    Check 'profiles: after delete, the lock screen' (WaitFor { Has $main $ID_PROFILE_PICKER } 10000)
    $said = Txt $main $ID_ERR
    if (Test-Path $robertDir) {
        # Windows refuses to move the folder, so it must still be listed.
        Check 'profiles: failed delete stays listed' ($said -match 'Could not delete' -and ((PickerItems $main) -contains $ROBERT))
        $held.Dispose()
        [void](Unlock $main $BOB_PW)
        OpenProfileSettings
        Click $main $ID_PROFILE_DELETE
        [void](WaitFor { Has $main $ID_CURRENT })
        Type-Into $main $ID_CURRENT $BOB_PW; PostClick $main (Ctl $main $ID_OK)
        [void](WaitFor { $null -ne (FindModal) } 10000)
        $modal = FindModal
        PostClick $modal (Ctl $modal 6)
        [void](WaitFor { Has $main $ID_PROFILE_PICKER } 10000)
    } else {
        Check 'profiles: says files remain' ($said -match 'some files remain')
        Shot $main 'p10-files-remain'
        $held.Dispose()
    }
    Check 'profiles: only that profile is gone' (((PickerItems $main) -join '|') -eq $ALICE)
    QuitApp
    $plog = ReadShared $PLOG
    Check 'profiles: log has the lifecycle' (($plog -match 'profile [0-9a-f]{8} created') -and ($plog -match 'profile [0-9a-f]{8} selected') -and ($plog -match 'profile [0-9a-f]{8} renamed') -and ($plog -match 'profile [0-9a-f]{8} deleted'))
    Check 'profiles: log has no names or secrets' (-not ($plog -match 'CANARY|AliceOnly|BobOnly|Robert|master password\b.*alice|pw-only'))

    LaunchData
    Check 'profiles: leftovers erased at the next start' (@(Get-ChildItem (Join-Path $DATA 'deleting') -ErrorAction SilentlyContinue).Count -eq 0)
    $second = Start-Process -FilePath $Exe -ArgumentList @('--data-dir', "`"$DATA\.`"") -PassThru
    Check 'profiles: one process per data directory' ($second.WaitForExit(6000))
    $singlePath = Join-Path $WORK 'single.db'
    $single = Start-Process -FilePath $Exe -ArgumentList @('--vault', "`"$singlePath`"") -PassThru
    [void](WaitFor { @([W]::TopLevel([uint32]$single.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraWindow' }).Count -ge 2 })
    $singleMain = [W]::TopLevel([uint32]$single.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraWindow' -and ([W]::GetWindowLong($_, -20) -band 0x80) -eq 0 } | Select-Object -First 1
    Check 'profiles: --vault still runs beside it' (WaitFor { Has $singleMain $ID_CONFIRM })
    Check 'profiles: --vault has no profile controls' (-not (Has $singleMain $ID_PROFILE_NAME) -and -not (Has $singleMain $ID_PROFILE_PICKER))
    [void](WaitFor { [W]::IsWindowVisible($singleMain) })
    Type-Into $singleMain $ID_MASTER $BOB_PW; Type-Into $singleMain $ID_CONFIRM $BOB_PW; Click $singleMain $ID_OK
    [void](WaitFor { Has $singleMain $ID_SETTINGS } 10000)
    Click $singleMain $ID_SETTINGS
    [void](WaitFor { Has $singleMain $ID_NAV_GENERAL })
    Check 'profiles: --vault has no Profile section' (-not (Has $singleMain $ID_NAV_PROFILE))
    $single.Kill(); [void]$single.WaitForExit(3000)

    Click $main $ID_PROFILE_ADD
    [void](WaitFor { Has $main $ID_PROFILE_NAME })
    # The same password on two profiles is allowed.
    NewProfile 'Carol' $ALICE_PW
    Check 'profiles: same password on two profiles' ((VisibleRows $main).Count -eq 0)
    LockApp
    Click $main $ID_PROFILE_REMOVE
    Check 'profiles: Remove asks for the name' (WaitFor { (Has $main $ID_PROFILE_NAME) -and (Has $main $ID_BACK) })
    Shot $main 'p11-remove'
    Type-Into $main $ID_PROFILE_NAME 'Caro'; Click $main $ID_OK
    Check 'profiles: wrong name removes nothing' ((WaitFor { (Txt $main $ID_ERR) -match 'Nothing was removed' }) -and $null -ne (FolderOf 'Carol'))
    $carolId = (FolderOf 'Carol').Name
    Type-Into $main $ID_PROFILE_NAME 'carol'; Click $main $ID_OK
    Check 'profiles: right name removes' (WaitFor { (Has $main $ID_PROFILE_PICKER) -and ((PickerItems $main) -join '|') -eq $ALICE })
    Check 'profiles: and says it was not erased' ((Txt $main $ID_ERR) -match 'not erased')
    $aside = @(Get-ChildItem (Join-Path $DATA 'removed') -Directory | Where-Object { $_.Name -like "$carolId-*" })
    Check 'profiles: whole folder moved aside' ($aside.Count -eq 1 -and (Test-Path (Join-Path $aside[0].FullName 'vault.db')))
    QuitApp
    Move-Item $aside[0].FullName (Join-Path (Join-Path $DATA 'profiles') $carolId)
    LaunchData
    Pick $main 'Carol'
    Check 'profiles: restoring by hand works' (Unlock $main $ALICE_PW)
    QuitApp

    $carolVault = Join-Path (Join-Path (Join-Path $DATA 'profiles') $carolId) 'vault.db'
    [IO.File]::WriteAllText($carolVault, ('not a database ' * 300))
    LaunchData @('--tray')
    Check 'profiles: invalid profile shows even with --tray' (WaitFor { (Has $main $ID_START_FRESH) -and [W]::IsWindowVisible($main) })
    Shot $main 'p12-invalid'
    OpenPopup
    Check 'profiles: popup keeps the picker when invalid' ((Has $popup $ID_PROFILE_PICKER) -and -not (Has $popup $ID_MASTER) -and (Has $popup $ID_OPEN))
    Shot $popup 'p13-popup-invalid'
    Click $popup $ID_OPEN
    [void](WaitFor { -not [W]::IsWindowVisible($popup) })
    Click $main $ID_START_FRESH
    Check 'profiles: Start fresh fills in the old name' (WaitFor { (Has $main $ID_PROFILE_NAME) -and (Txt $main $ID_PROFILE_NAME) -eq 'Carol' })
    Check 'profiles: nothing moved yet' ((Test-Path $carolVault))
    Shot $main 'p14-start-fresh'
    Click $main $ID_BACK
    Check 'profiles: Cancel returns to the invalid screen' ((WaitFor { Has $main $ID_START_FRESH }) -and (Test-Path $carolVault))
    Click $main $ID_LEAVE
    Check 'profiles: Leave selects another profile' (WaitFor { (Has $main $ID_PROFILE_PICKER) -and (Picked $main) -eq $ALICE })
    Pick $main 'Carol'
    Check 'profiles: picking an invalid profile shows its screen' (WaitFor { Has $main $ID_START_FRESH })
    Click $main $ID_START_FRESH
    [void](WaitFor { Has $main $ID_CONFIRM })
    NewProfile 'Carol' $BOB_PW
    Check 'profiles: Start fresh sets the old file aside' (-not (Test-Path $carolVault) -and @(Get-ChildItem (Split-Path $carolVault) -Filter 'vault.db.invalid-*').Count -eq 1)
    LockApp
    Check 'profiles: and lists the name once' (((PickerItems $main) -join '|') -eq "$ALICE|Carol")
    QuitApp

    $carolVault = Join-Path (FolderOf 'Carol').FullName 'vault.db'
    $bytes = [IO.File]::ReadAllBytes($carolVault)
    $bytes[63] = 9  # schema version
    [IO.File]::WriteAllBytes($carolVault, $bytes)
    LaunchData
    Check 'profiles: newer profile offers only Leave' ((WaitFor { Has $main $ID_LEAVE }) -and -not (Has $main $ID_START_FRESH))
    [void][W]::PostMessage($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Check 'profiles: X on that screen quits' ($proc.WaitForExit(6000))
    $bytes[63] = 2
    [IO.File]::WriteAllBytes($carolVault, $bytes)

    $held = [IO.File]::Open($carolVault, 'Open', 'ReadWrite', 'None')
    LaunchData
    Check 'profiles: a profile that cannot open is not fatal' ((Has $main $ID_PROFILE_PICKER) -and (Txt $main $ID_ERR) -match 'Could not open this profile')
    Shot $main 'p15-cannot-open'
    Pick $main $ALICE
    Check 'profiles: the others still work' (Unlock $main $ALICE_PW)
    LockApp
    Pick $main 'Carol'
    # SQLite retries the held file for over a second before giving up.
    Check 'profiles: switching to it shows the error' (WaitFor { (Picked $popup) -eq 'Carol' -and (Txt $main $ID_ERR) -match 'Could not open this profile' } 8000)
    $held.Dispose()
    Check 'profiles: Unlock retries once it is free' (Unlock $main $BOB_PW)
    QuitApp

    # A vault left by, or later created by, a version without profiles.
    $stray = Join-Path $DATA 'vault.db'
    Copy-Item $carolVault $stray
    $older = Start-Process -FilePath $Exe -ArgumentList @('--vault', "`"$stray`"") -PassThru
    [void](WaitFor { @([W]::TopLevel([uint32]$older.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraWindow' }).Count -ge 2 })
    $script:proc = Start-Process -FilePath $Exe -ArgumentList @('--data-dir', "`"$DATA`"") -PassThru
    Check 'profiles: adoption refuses while the old one runs' (WaitFor { $null -ne (FindBox $proc.Id) } 6000)
    $box = FindBox $proc.Id
    Check 'profiles: and moves nothing' (Test-Path $stray)
    if ($box) { [void][W]::PostMessage($box, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) }
    Check 'profiles: other profiles still open then' (WaitFor { (Windows).Count -ge 2 } 6000)
    $proc.Kill(); [void]$proc.WaitForExit(3000)
    $older.Kill(); [void]$older.WaitForExit(3000)
    LaunchData
    Check 'profiles: stray vault becomes Default' (-not (Test-Path $stray) -and (PickerItems $main) -contains 'Default')
    QuitApp
    Copy-Item $carolVault $stray
    LaunchData
    Check 'profiles: the next becomes Default 2' ((PickerItems $main) -contains 'Default 2')
    Pick $main 'Default 2'
    Check 'profiles: adopted vault unlocks' (Unlock $main $BOB_PW)
    QuitApp

    $DATA = Join-Path $WORK 'upgrade'
    [void](New-Item -ItemType Directory -Force $DATA)
    $stray = Join-Path $DATA 'vault.db'
    Copy-Item $carolVault $stray
    $older = Start-Process -FilePath $Exe -ArgumentList @('--vault', "`"$stray`"") -PassThru
    [void](WaitFor { @([W]::TopLevel([uint32]$older.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraWindow' }).Count -ge 2 })
    $script:proc = Start-Process -FilePath $Exe -ArgumentList @('--data-dir', "`"$DATA`"") -PassThru
    Check 'profiles: upgrade never shows setup over a vault' ((WaitFor { $null -ne (FindBox $proc.Id) } 6000) -and (Windows).Count -eq 0)
    $box = FindBox $proc.Id
    if ($box) { [void][W]::PostMessage($box, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) }
    Check 'profiles: and exits, having moved nothing' ($proc.WaitForExit(6000) -and (Test-Path $stray))
    $older.Kill(); [void]$older.WaitForExit(3000)
    LaunchData
    Check 'profiles: upgrade gives one Default profile' (((PickerItems $main) -join '|') -eq 'Default')
    Shot $main 'p16-upgraded'
    Click $main $ID_PROFILE_REMOVE
    [void](WaitFor { Has $main $ID_PROFILE_NAME })
    Type-Into $main $ID_PROFILE_NAME 'Default'; Click $main $ID_OK
    Check 'profiles: first run when none remain' (WaitFor { (Has $main $ID_CONFIRM) -and (Has $main $ID_PROFILE_NAME) -and -not (Has $main $ID_BACK) })
    QuitApp

    $script:proc = Start-Process -FilePath $Exe -ArgumentList @('--data-dir') -PassThru
    Check 'profiles: --data-dir without a value is an error' (WaitFor { $null -ne (FindBox $proc.Id) } 6000)
    Check 'profiles: and opens nothing' ((Windows).Count -eq 0)
    $box = FindBox $proc.Id
    if ($box) { [void][W]::PostMessage($box, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) }
    [void]$proc.WaitForExit(6000)

    Write-Output 'Profiles: edge cases'
    $DATA = Join-Path $WORK 'edge'
    LaunchData
    NewProfile 'Ann' $ALICE_PW
    AddAccount 'Shared Site' 'one' 'pw-ann-1' 'ann-private@example.test'
    AddAccount 'Other Site' 'two' 'pw-ann-2' 'ann-private@example.test'

    Click $main $ID_FILTER
    [void](WaitFor { CanClick (Ctl $main $ID_FILTER_EMAIL) })
    Click $main $ID_FILTER_EMAIL
    $script:fp = $null
    [void](WaitFor { $script:fp = [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraFilterPopup' -and [W]::IsWindowVisible($_) } | Select-Object -First 1; $null -ne $script:fp })
    $fpList = [W]::GetDlgItem($script:fp, $ID_FILTER_POPUP_LIST)
    Check 'edge: filter popup holds values while open' ([int][W]::SendMessage($fpList, 0x18B, [IntPtr]::Zero, [IntPtr]::Zero) -gt 1)
    Type-Into $script:fp $ID_FILTER_POPUP_SEARCH 'ann-private'
    LockApp
    Check 'edge: lock empties the filter popup' (([int][W]::SendMessage($fpList, 0x18B, [IntPtr]::Zero, [IntPtr]::Zero) -eq 0) -and (Txt $script:fp $ID_FILTER_POPUP_SEARCH) -eq '')

    [void](Unlock $main $ALICE_PW)
    $row = [array]::IndexOf((VisibleRows $main), 'Shared Site')
    ClickRow $main $row $S_EDIT
    [void](WaitFor { Has $main $ID_EMAIL })
    Type-Into $main $ID_EMAIL 'changed@example.test'
    PostClick $main (Ctl $main $ID_OK)
    Check 'edge: shared-email question opens' (WaitFor { $null -ne (FindBox $proc.Id) })
    OpenPopup
    Click $popup $ID_LOCK
    Check 'edge: lock closes that question' (WaitFor { $null -eq (FindBox $proc.Id) })
    Check 'edge: main is usable again' (WaitFor { [W]::IsWindowEnabled($main) -and (Has $main $ID_PROFILE_PICKER) })
    [void][W]::PostMessage($popup, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    [void](WaitFor { -not [W]::IsWindowVisible($popup) })

    OpenPopup
    Type-Into $popup $ID_MASTER $ALICE_PW
    [void][W]::PostMessage($popup, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    [void](WaitFor { -not [W]::IsWindowVisible($popup) })
    Check 'edge: hiding the popup wipes a typed master password' ([int][W]::SendMessage((Ctl $popup $ID_MASTER), 0x000E, [IntPtr]::Zero, [IntPtr]::Zero) -eq 0)
    Type-Into $main $ID_MASTER $ALICE_PW
    [void][W]::PostMessage($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    [void](WaitFor { -not [W]::IsWindowVisible($main) })
    Check 'edge: so does hiding the window' ([int][W]::SendMessage((Ctl $main $ID_MASTER), 0x000E, [IntPtr]::Zero, [IntPtr]::Zero) -eq 0)
    $again = Start-Process -FilePath $Exe -ArgumentList @('--data-dir', "`"$DATA`"") -PassThru
    [void]$again.WaitForExit(6000)
    [void](WaitFor { [W]::IsWindowVisible($main) })

    Click $main $ID_PROFILE_ADD
    [void](WaitFor { Has $main $ID_BACK })
    NewProfile 'Ben' $BOB_PW
    LockApp
    Type-Into $main $ID_MASTER 'typed before the list'
    $combo = Ctl $main $ID_PROFILE_PICKER
    [void][W]::SendMessage($combo, 0x14F <#CB_SHOWDROPDOWN#>, [IntPtr]1, [IntPtr]::Zero)
    PressKey $combo 0x26 <#VK_UP#>
    Start-Sleep -Milliseconds 250
    PressKey $combo 0x1B <#VK_ESCAPE#>
    Start-Sleep -Milliseconds 500
    Check 'edge: Esc in the open list keeps the profile' ((Picked $main) -eq 'Ben' -and (Picked $popup) -eq 'Ben')
    Check 'edge: and what was typed' ([int][W]::SendMessage((Ctl $main $ID_MASTER), 0x000E, [IntPtr]::Zero, [IntPtr]::Zero) -gt 0)
    $good = Join-Path (FolderOf 'Ben').FullName 'vault.db'
    QuitApp

    $DATA = Join-Path $WORK 'theme'
    LaunchData
    NewProfile 'Dora' $ALICE_PW
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_APPEARANCE })
    Click $main $ID_NAV_APPEARANCE
    [void](WaitFor { Has $main $ID_THEME_DARK })
    Click $main $ID_THEME_DARK
    Click $main $ID_NAV_GENERAL
    [void](WaitFor { Has $main $ID_CLOSE_QUIT })
    Click $main $ID_CLOSE_QUIT
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    LockApp
    Click $main $ID_PROFILE_ADD
    [void](WaitFor { Has $main $ID_BACK })
    Check 'edge: Add profile keeps the current theme' (WaitFor { (Brightness $main) -eq 'dark' } 2000)
    NewProfile 'Evan' $BOB_PW
    Check 'edge: creating applies the new profile theme' (WaitFor { (Brightness $main) -eq 'light' } 2000)
    LockApp
    # Evan (light, tray) unlocked last. Dora is dark and quits on X.
    Pick $main 'Dora'
    $quit = XQuits
    Check 'edge: picking a Quit profile does not make X quit' (-not $quit)
    if ($quit) { LaunchData; Pick $main 'Dora' }
    Type-Into $main $ID_MASTER 'wrong password'; Click $main $ID_OK
    [void](WaitFor { (Txt $main $ID_ERR) -match 'Wrong' } 9000)
    $quit = XQuits
    Check 'edge: nor does a wrong password for it' (-not $quit)
    if ($quit) { LaunchData }
    OpenPopup
    Pick $popup 'Dora'
    Click $popup $ID_OPEN
    [void](WaitFor { -not [W]::IsWindowVisible($popup) })
    $quit = XQuits
    Check 'edge: nor picking it in the popup' (-not $quit)
    if ($quit) { LaunchData; Pick $main 'Dora' }
    QuitApp

    LaunchData
    Start-Sleep -Milliseconds 500
    Check 'edge: restart keeps the last unlocked theme, not the last picked' ((Picked $main) -eq 'Evan' -and (Brightness $main) -eq 'light')
    $quit = XQuits
    Check 'edge: restart keeps the last unlocked X choice' (-not $quit)
    if ($quit) { LaunchData }
    Pick $main 'Dora'
    [void](Unlock $main $ALICE_PW)
    LockApp
    Pick $main 'Evan'
    $quit = XQuits
    Check 'edge: X still quits after picking a Tray profile' $quit
    if (-not $quit) { QuitApp }
    LaunchData
    Check 'edge: and the other way round' ((Picked $main) -eq 'Dora' -and (WaitFor { (Brightness $main) -eq 'dark' } 2000))
    Pick $main 'Evan'
    Click $main $ID_PROFILE_ADD
    [void](WaitFor { Has $main $ID_BACK })
    $quit = XQuits
    Check 'edge: and X on Add profile follows it too' $quit
    if (-not $quit) { QuitApp }

    # The last unlocked profile, unreadable at start.
    $doraVault = Join-Path (FolderOf 'Dora').FullName 'vault.db'
    $held = [IO.File]::Open($doraVault, 'Open', 'ReadWrite', 'None')
    LaunchData
    # Brightness reads the screen, and the window fades in.
    Check 'edge: unreadable last unlocked profile gives defaults' ((WaitFor { (Txt $main $ID_ERR) -match 'Could not open' }) -and (WaitFor { (Brightness $main) -eq 'light' } 4000))
    Shot $main 'p18-unreadable'

    $held.Dispose()
    Click $main $ID_OK
    Check 'edge: readable again gives its theme before unlocking' (WaitFor { (Brightness $main) -eq 'dark' } 4000)
    Shot $main 'p19-readable'

    Click $main $ID_PROFILE_REMOVE
    [void](WaitFor { Has $main $ID_BACK })
    Type-Into $main $ID_PROFILE_NAME 'Dora'; Click $main $ID_OK
    Check 'edge: removing the last unlocked profile drops its theme' (WaitFor { (Has $main $ID_PROFILE_PICKER) -and (Brightness $main) -eq 'light' } 3000)
    $quit = XQuits
    Check 'edge: and its X choice' (-not $quit)
    if (-not $quit) { QuitApp }

    $DATA = Join-Path $WORK 'empty-wal'
    [void](New-Item -ItemType Directory -Force $DATA)
    Copy-Item $good (Join-Path $DATA 'vault.db')
    [IO.File]::WriteAllBytes((Join-Path $DATA 'vault.db-wal'), (New-Object byte[] 0))
    LaunchData
    Check 'edge: an empty WAL does not block the upgrade' ((PickerItems $main) -contains 'Default')
    QuitApp

    $DATA = Join-Path $WORK 'unmovable'
    [void](New-Item -ItemType Directory -Force (Join-Path $DATA 'vault.db-wal'))
    [IO.File]::WriteAllText((Join-Path $DATA 'vault.db'), ('not a database ' * 300))
    LaunchData
    Check 'edge: an invalid vault that cannot move gets the invalid screen' (WaitFor { Has $main $ID_START_FRESH })
    QuitApp

    foreach ($bad in @(@('--log-file', '--data-dir', 'x'), @('--data-dir=x'), @('--vault=x.db'), @('--data-dri', 'x'), @('--data-dir', 'x', 'stray'), @('--tray', '--Debug'))) {
        $script:proc = Start-Process -FilePath $Exe -ArgumentList $bad -PassThru
        Check "edge: refused: $($bad -join ' ')" ((WaitFor { $null -ne (FindBox $proc.Id) } 6000) -and (Windows).Count -eq 0)
        if (($bad -contains '--data-dri') -and ($null -ne (FindBox $proc.Id))) {
            Start-Sleep -Milliseconds 400
            Shot (FindBox $proc.Id) 'p17-unknown-option'
        }
        $proc.Kill(); [void]$proc.WaitForExit(3000)
    }
    } # profiles
}
catch {
    $script:fail++
    Write-Output "  FAIL  aborted: $_ at line $($_.InvocationInfo.ScriptLineNumber)"
    if ($script:proc -and $script:proc.HasExited) {
        Write-Output ("        the app itself has exited, code 0x{0:X8}" -f $script:proc.ExitCode)
    } elseif ($script:main) {
        Write-Output "        controls: $(([W]::Children($script:main) | ForEach-Object { '{0}:{1}' -f [W]::GetDlgCtrlID($_), [W]::Cls($_) }) -join ' ')"
        Shot $script:main 'zz-at-abort'
    }
}
finally {
    if ($script:proc -and -not $script:proc.HasExited) {
        $script:proc.Kill()
        [void]$script:proc.WaitForExit(3000)
    }
    if ($hadText) { SetClip $savedClipboard } else { try { [Windows.Forms.Clipboard]::Clear() } catch {} }
    Remove-Item -Recurse -Force $WORK -ErrorAction SilentlyContinue
}

Write-Output ""
Write-Output "$($script:pass) passed, $($script:fail) failed"
exit $(if ($script:fail -gt 0) { 1 } else { 0 })
