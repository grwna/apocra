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
    # Comma-separated parts: main, import, profiles, settings, generator. Default: all.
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
    [DllImport("user32")] public static extern bool SetProcessDPIAware();
    [DllImport("user32")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(IntPtr cls, string title);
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
    public static List<IntPtr> AllOfClass(string cls) {
        var o = new List<IntPtr>();
        EnumWindows((h, _) => { if (Cls(h) == cls) o.Add(h); return true; }, IntPtr.Zero);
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
# Otherwise window rectangles are virtualised above 100% and don't match the DPI.
[void][W]::SetProcessDPIAware()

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
$ID_LABEL_BASE = 70; $ID_OS_LOCK = 176; $ID_STARTUP = 177; $ID_COMPACT = 178; $ID_STARTUP_LINK = 179
$ID_GEN = 191; $ID_GEN_OPTS = 192; $ID_GEN_LEN = 193; $ID_GEN_LOWER = 194; $ID_GEN_UPPER = 195
$ID_GEN_DIGITS = 196; $ID_GEN_SYMBOLS = 197; $ID_GEN_LOOKALIKES = 198; $ID_COPY_NEW = 199
$ID_IMPORT_CSV = 206; $ID_IMPORT_CHOOSE = 207
$ID_COPY_CURRENT = 215
$ID_TAB_ACCOUNTS = 217; $ID_TAB_SECRETS = 218
$ID_SECRET_NAME = 219; $ID_SECRET_KEY = 220; $ID_SECRET_VALUE = 221
$ID_SECRET_VISIBLE = 222; $ID_SECRET_HIDDEN = 223; $ID_SECRET_SECRET = 224
$ID_PENDING_SAVE = 225; $ID_PENDING_DISCARD = 226
$ID_REQUIRED_NOTE = 230; $ID_FILTER_POPUP_SEARCH = 231; $ID_FILTER_POPUP_LIST = 232; $ID_TAGS_SEARCH = 233
$ID_GEN_ERROR = 241
$ROW_BASE = 1000; $S_PLATFORM = 0; $S_EMAIL = 1; $S_COPY = 2; $S_EDIT = 3; $S_DELETE = 4
$S_COPY_EMAIL = 5; $S_COPY_USER = 6; $S_SEP = 7; $S_USER = 8; $S_SHOW = 9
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
function ThemeApplied([string]$name) { ([regex]::Matches((ReadShared $PLOG), "theme applied: $name")).Count }
$sysLightVal = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' -ErrorAction SilentlyContinue).AppsUseLightTheme
$SYS_THEME = if ($null -ne $sysLightVal -and $sysLightVal -eq 0) { 'dark' } else { 'light' }
$OTHER_THEME = if ($SYS_THEME -eq 'dark') { 'light' } else { 'dark' }
$ID_THEME_OTHER = if ($OTHER_THEME -eq 'dark') { $ID_THEME_DARK } else { $ID_THEME_LIGHT }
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

function FindSurfaces {
    $tops = Windows
    $script:popup = $tops | Where-Object { ([W]::GetWindowLong($_, -20) -band 0x80) -ne 0 } | Select-Object -First 1
    $script:main = $tops | Where-Object { $_ -ne $script:popup } | Select-Object -First 1
}
$OS_EVENTS = @(@('session lock', 0x2B1, 7), @('suspend', 0x218, 4), @('resume', 0x218, 18))
# Sent, as from Windows, so it can land inside a modal or menu loop.
function SendOs($event) { [int64][W]::SendMessage($main, [uint32]$event[1], [IntPtr]$event[2], [IntPtr]::Zero) }
function FieldLength([IntPtr]$surface, [int]$id) { [int][W]::SendMessage((Ctl $surface $id), 0x000E <#WM_GETTEXTLENGTH#>, [IntPtr]::Zero, [IntPtr]::Zero) }
function MenuOpen {
    $null -ne ([W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq '#32768' -and [W]::IsWindowVisible($_) } | Select-Object -First 1)
}
function OpenSection([int]$nav, [int]$expect) {
    if (-not (Has $main $ID_NAV_GENERAL)) {
        Click $main $ID_SETTINGS
        if (-not (WaitFor { Has $main $ID_NAV_GENERAL })) { throw 'Settings did not open' }
    }
    Click $main $nav
    if (-not (WaitFor { Has $main $expect })) { throw "settings section $nav did not open" }
}
function TabTo([int]$id) {
    $g = New-Object W+GuiInfo
    $g.Size = [Runtime.InteropServices.Marshal]::SizeOf($g)
    for ($i = 0; $i -lt 20; $i++) {
        if ([W]::FocusInfo($main) -match "control=$id/") { return $true }
        $p = [uint32]0
        $thread = [W]::GetWindowThreadProcessId($main, [ref]$p)
        [void][W]::GetGUIThreadInfo($thread, [ref]$g)
        if ($g.Focus -eq [IntPtr]::Zero) { return $false }
        PressKey $g.Focus 0x09 <#VK_TAB#>
        Start-Sleep -Milliseconds 150
    }
    return $false
}
# The tray click toggles, so a popup still open from before is closed first.
function ReopenPopup {
    if ([W]::IsWindowVisible($popup)) {
        [void][W]::SendMessage($popup, 0x0010 <#WM_CLOSE#>, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not (WaitFor { -not [W]::IsWindowVisible($popup) })) { throw 'the popup did not close' }
    }
    OpenPopup
    if (-not [W]::IsWindowVisible($popup)) { throw 'the popup did not stay open' }
}
# Only the app may put itself in front, so this uses its own Open window.
function BringForward {
    for ($attempt = 0; $attempt -lt 4; $attempt++) {
        MinimiseLogWindow
        ReopenPopup
        if ($Wine) { HideWineTray }
        Click $popup $ID_OPEN
        [void](WaitFor { [W]::GetForegroundWindow() -eq $main } 3000)
        # The window manager can hand it straight back to the window before.
        Start-Sleep -Milliseconds 500
        if ([W]::GetForegroundWindow() -eq $main) { return }
    }
    throw 'the window would not come to the front'
}
# With no tray to dock in, Wine floats a small window of its own for the icons,
# which can take the focus when the popup hides. Only ever called under Wine: on
# Windows this class is the real taskbar.
function HideWineTray {
    foreach ($tray in [W]::AllOfClass('Shell_TrayWnd')) { [void][W]::ShowWindow($tray, 0 <#SW_HIDE#>) }
}
# It would otherwise take the focus back, and cover what is captured.
function MinimiseLogWindow {
    [void](WaitFor { [W]::FindWindow([IntPtr]::Zero, 'Apocra debug log') -ne [IntPtr]::Zero } 3000)
    $window = [W]::FindWindow([IntPtr]::Zero, 'Apocra debug log')
    if ($window -ne [IntPtr]::Zero) { [void][W]::ShowWindow($window, 6 <#SW_MINIMIZE#>) }
}
function MouseClick([IntPtr]$control) {
    $at = [IntPtr](12 * 65536 + 12)
    [void][W]::PostMessage($control, 0x0201 <#WM_LBUTTONDOWN#>, [IntPtr]1, $at)
    [void][W]::PostMessage($control, 0x0202 <#WM_LBUTTONUP#>, [IntPtr]::Zero, $at)
}
function AddSecret([string]$name, [string]$key, [string]$value, [int]$level) {
    Click $main $ID_ADD
    if (-not (WaitFor { Has $main $ID_SECRET_VALUE })) { throw 'secret page did not open' }
    Click $main $level
    Start-Sleep -Milliseconds 150
    Type-Into $main $ID_SECRET_NAME $name
    Type-Into $main $ID_SECRET_KEY $key
    Type-Into $main $ID_SECRET_VALUE $value
    Click $main $ID_OK
    if (-not (WaitFor { Has $main $ID_SEARCH })) { throw "saving $name failed: $(Txt $main $ID_ERR)" }
}
function Rect([IntPtr]$hwnd) {
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($hwnd, [ref]$r)
    $r
}
function Scaled([int]$v) { [int][math]::Floor($v * [W]::GetDpiForWindow($main) / 96 + 0.5) }
# The distance between two rows' Copy buttons.
function RowPitch([IntPtr]$surface) {
    Sync $surface
    (Rect (RowCtl $surface 1 $S_COPY)).T - (Rect (RowCtl $surface 0 $S_COPY)).T
}
# The platform and these slots are visible, in this order, on one line, without
# overlapping, and left of Copy.
function OneLine([IntPtr]$surface, [int]$row, [int[]]$slots) {
    Sync $surface
    $before = Rect (RowCtl $surface $row $S_PLATFORM)
    $middle = ($before.T + $before.B) / 2
    foreach ($slot in $slots) {
        $control = RowCtl $surface $row $slot
        if (-not [W]::IsWindowVisible($control)) { return $false }
        $now = Rect $control
        if (($now.L -lt $before.R) -or ($now.R -le $now.L)) { return $false }
        if ([math]::Abs(($now.T + $now.B) / 2 - $middle) -gt (Scaled 3)) { return $false }
        $before = $now
    }
    $before.R -le (Rect (RowCtl $surface $row $S_COPY)).L
}
# A setting's title and description end before its control begins.
function ClearOf([IntPtr]$surface, [int]$label, [int]$control) {
    Sync $surface
    $edge = (Rect (Ctl $surface $control)).L
    foreach ($text in @($label, ($label + 1))) {
        if ((Rect (Ctl $surface $text)).R -gt $edge) { return $false }
    }
    return $true
}
function PoolCovers([IntPtr]$surface, [int]$height) {
    Sync $surface
    $client = New-Object W+RECT
    [void][W]::GetClientRect((Ctl $surface $ID_LIST), [ref]$client)
    $last = [int][math]::Floor($client.B / (Scaled $height))
    $control = RowCtl $surface $last $S_PLATFORM
    ($control -ne [IntPtr]::Zero) -and [W]::IsWindowVisible($control)
}
function RevealCount { ([regex]::Matches((ReadShared $SLOG), 'secret reveal expiry in')).Count }
function ScrollEnd([IntPtr]$surface) {
    [void][W]::SendMessage((Ctl $surface $ID_LIST), 0x0115 <#WM_VSCROLL#>, [IntPtr]7 <#SB_BOTTOM#>, [IntPtr]::Zero)
}
function StartAndQuit([string]$path, [string]$arguments) {
    $script:proc = Start-Process -FilePath $path -ArgumentList $arguments -PassThru
    if (-not (WaitFor { (Windows).Count -ge 2 } 10000)) { throw "$path did not start" }
    FindSurfaces
    Start-Sleep -Milliseconds 300
    QuitApp
}

# ---- The startup entry. Any launch with --data-dir may repair it and the
# settings part writes it, so both values are saved first and put back at the end.
$RUN_KEY = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$APPROVED_KEY = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
function RegSave([string]$key) {
    $item = Get-Item -LiteralPath $key -ErrorAction SilentlyContinue
    if ($null -eq $item -or ($item.GetValueNames() -notcontains 'Apocra')) { return @{ Key = $key; Present = $false } }
    return @{
        Key = $key; Present = $true
        Kind = $item.GetValueKind('Apocra')
        Value = $item.GetValue('Apocra', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    }
}
function RegPut([string]$key, $value, [string]$kind) {
    if (-not (Test-Path -LiteralPath $key)) { New-Item -Path $key -Force | Out-Null }
    Set-ItemProperty -LiteralPath $key -Name 'Apocra' -Value $value -Type $kind
}
function RegDrop([string]$key) { Remove-ItemProperty -LiteralPath $key -Name 'Apocra' -ErrorAction SilentlyContinue }
# Also on disk, so a run that was killed is undone by the next one.
$REG_BACKUP = Join-Path $env:TEMP 'apocra-e2e-startup-backup.xml'
function RegBackup {
    if (Test-Path -LiteralPath $REG_BACKUP) { return Import-Clixml -LiteralPath $REG_BACKUP }
    $saved = @{}
    foreach ($name in @('Run', 'Approved')) {
        $one = RegSave $(if ($name -eq 'Run') { $RUN_KEY } else { $APPROVED_KEY })
        if ($one.Present) { $one.Kind = [string]$one.Kind }
        $saved[$name] = $one
    }
    Export-Clixml -LiteralPath $REG_BACKUP -InputObject $saved
    return $saved
}
function RegUndo($saved) {
    $undone = $true
    foreach ($name in @('Run', 'Approved')) {
        try { RegRestore $saved[$name] } catch {
            $undone = $false
            Write-Output "  could not restore the startup $name value: $_ (backup: $REG_BACKUP)"
        }
    }
    if ($undone) { Remove-Item -LiteralPath $REG_BACKUP -Force }
}
function RegRestore($saved) {
    if ($saved.Present) { RegPut $saved.Key $(if ([string]$saved.Kind -eq 'Binary') { [byte[]]$saved.Value } else { $saved.Value }) $saved.Kind } else { RegDrop $saved.Key }
}
function RegRun {
    $saved = RegSave $RUN_KEY
    if ($saved.Present) { [string]$saved.Value } else { $null }
}
function RegApproved {
    $saved = RegSave $APPROVED_KEY
    if ($saved.Present) { $saved.Value }
}
function RegSetRun([string]$value) { RegPut $RUN_KEY $value 'String' }
function RegSetApproved($bytes) {
    if ($null -eq $bytes) { RegDrop $APPROVED_KEY } else { RegPut $APPROVED_KEY ([byte[]]$bytes) 'Binary' }
}
function RegClear { RegDrop $RUN_KEY; RegDrop $APPROVED_KEY }

# ---- Which parts to run.
$PARTS = @('main', 'import', 'profiles', 'settings', 'generator')
$selected = if ($Only) { $Only -split ',' } else { $PARTS }
foreach ($part in $selected) { if ($PARTS -notcontains $part) { throw "no part named $part" } }
function Part([string]$name) { $selected -contains $name }

$savedClipboard = $null
$savedStartup = RegBackup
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
    [void](WaitFor { Has $main $ID_THEME_OTHER })
    Click $main $ID_THEME_OTHER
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
    Check 'profiles: new profile has its own theme' ((Brightness $main) -eq $SYS_THEME)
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
    $otherBefore = ThemeApplied $OTHER_THEME
    Pick $main $ALICE
    Check 'profiles: switching clears the field' (([int][W]::SendMessage((Ctl $main $ID_MASTER), 0x000E, [IntPtr]::Zero, [IntPtr]::Zero)) -eq 0)
    Check 'profiles: both windows agree' ((Picked $popup) -eq $ALICE)
    Start-Sleep -Milliseconds 500
    Check 'profiles: picking does not change the theme' ((Brightness $main) -eq $SYS_THEME)
    Check 'profiles: choosing from the list moves focus to the password' ([W]::FocusInfo($main) -match "control=$ID_MASTER/")
    Shot $main 'p04-picked-other-theme-profile'
    Type-Into $main $ID_MASTER 'wrong password'; Click $main $ID_OK
    Check 'profiles: wrong password refused' (WaitFor { (Txt $main $ID_ERR) -match 'Wrong' } 10000)
    Check 'profiles: controls return after a failure' ([W]::IsWindowEnabled((Ctl $main $ID_PROFILE_PICKER)) -and [W]::IsWindowEnabled((Ctl $main $ID_OK)) -and [W]::IsWindowEnabled((Ctl $popup $ID_OK)))
    Check 'profiles: a wrong password does not change the theme' ((Brightness $main) -eq $SYS_THEME)
    [void][W]::SendMessage($main, 0x001A <#WM_SETTINGCHANGE#>, [IntPtr]::Zero, 'ImmersiveColorSet')
    Start-Sleep -Milliseconds 500
    Check 'profiles: nor does a Windows theme change while picking' ((Brightness $main) -eq $SYS_THEME)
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
    Check "profiles: $OTHER_THEME never flashed while picking" ((ThemeApplied $OTHER_THEME) -eq $otherBefore)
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
    Check 'profiles: unlocking applies its theme' (WaitFor { (Brightness $main) -eq $OTHER_THEME } 2000)
    ClickRow $main 0 $S_COPY
    Check 'profiles: copy works' (WaitFor { (Clip) -ceq $PALICE })
    LockApp
    Check 'profiles: lock clears the clipboard' (WaitFor { (Clip) -eq '' } 2000)
    Check 'profiles: locking keeps that theme' (WaitFor { (Brightness $main) -eq $OTHER_THEME } 2000)

    OpenPopup
    Shot $popup 'p05-popup-lock'
    Check 'profiles: popup picker fits' ((Inside $popup $ID_PROFILE_PICKER) -and (Inside $popup $ID_OPEN))
    Pick $popup 'Bob'
    Check 'profiles: popup switches both windows' ((Picked $popup) -eq 'Bob' -and (Picked $main) -eq 'Bob')
    Check 'profiles: popup stays open while switching' ([W]::IsWindowVisible($popup))
    Start-Sleep -Milliseconds 500
    Check 'profiles: picking in the popup does not change the theme' ((Brightness $popup) -eq $OTHER_THEME)
    Check 'profiles: unlock from the popup' (Unlock $popup $BOB_PW)
    Check 'profiles: unlocking there applies its theme' (WaitFor { (Brightness $popup) -eq $SYS_THEME } 2000)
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
    [void](WaitFor { Has $main $ID_THEME_OTHER })
    Click $main $ID_THEME_OTHER
    Click $main $ID_NAV_GENERAL
    [void](WaitFor { Has $main $ID_CLOSE_QUIT })
    Click $main $ID_CLOSE_QUIT
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    LockApp
    Click $main $ID_PROFILE_ADD
    [void](WaitFor { Has $main $ID_BACK })
    Check 'edge: Add profile keeps the current theme' (WaitFor { (Brightness $main) -eq $OTHER_THEME } 2000)
    NewProfile 'Evan' $BOB_PW
    Check 'edge: creating applies the new profile theme' (WaitFor { (Brightness $main) -eq $SYS_THEME } 2000)
    LockApp
    # Evan (system theme, tray) unlocked last. Dora uses the opposite theme and quits on X.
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
    Check 'edge: restart keeps the last unlocked theme, not the last picked' ((Picked $main) -eq 'Evan' -and (Brightness $main) -eq $SYS_THEME)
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
    Check 'edge: and the other way round' ((Picked $main) -eq 'Dora' -and (WaitFor { (Brightness $main) -eq $OTHER_THEME } 2000))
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
    Check 'edge: unreadable last unlocked profile gives defaults' ((WaitFor { (Txt $main $ID_ERR) -match 'Could not open' }) -and (WaitFor { (Brightness $main) -eq $SYS_THEME } 4000))
    Shot $main 'p18-unreadable'

    $held.Dispose()
    Click $main $ID_OK
    Check 'edge: readable again gives its theme before unlocking' (WaitFor { (Brightness $main) -eq $OTHER_THEME } 4000)
    Shot $main 'p19-readable'

    Click $main $ID_PROFILE_REMOVE
    [void](WaitFor { Has $main $ID_BACK })
    Type-Into $main $ID_PROFILE_NAME 'Dora'; Click $main $ID_OK
    Check 'edge: removing the last unlocked profile drops its theme' (WaitFor { (Has $main $ID_PROFILE_PICKER) -and (Brightness $main) -eq $SYS_THEME } 3000)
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

    if (Part 'settings') {
    Write-Output 'New settings: lock with Windows'
    $DATA = Join-Path $WORK 'settings data'
    $SLOG = Join-Path $WORK 'settings.log'
    $SET_PW = 'settings master password'
    $SET_PW2 = 'second settings password'
    $COPY_PW = 'settings-copy-pass'
    $version = [Diagnostics.FileVersionInfo]::GetVersionInfo($Exe)
    Check 'settings: the exe names itself Apocra' (($version.FileDescription -eq 'Apocra') -and ($version.ProductName -eq 'Apocra'))
    Check "settings: and its version ($($version.ProductVersion))" (($version.ProductVersion -match '^\d+\.\d+\.\d+') -and ($version.FileVersion -eq $version.ProductVersion))
    LaunchData @('--log-file', "`"$SLOG`"")
    MinimiseLogWindow
    NewProfile 'Sol' $SET_PW
    AddAccount 'Alpha' 'alpha-user' $COPY_PW 'alpha@example.test'
    Click $main $ID_TAGS
    [void](WaitFor { Has $main $ID_TAG_NAME })
    Type-Into $main $ID_TAG_NAME 'work'
    Click $main $ID_TAG_SAVE
    Start-Sleep -Milliseconds 300
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    OpenSection $ID_NAV_SECURITY $ID_OS_LOCK
    Check 'settings: lock with Windows is on by default' (IsChecked $main $ID_OS_LOCK)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    foreach ($event in $OS_EVENTS) {
        SetClip 'before'
        ClickRow $main 0 $S_COPY
        [void](WaitFor { (Clip) -eq $COPY_PW })
        $answer = SendOs $event
        Check "settings: $($event[0]) locks" (WaitFor { Has $main $ID_PROFILE_PICKER })
        Check "settings: $($event[0]) empties the clipboard" (WaitFor { (Clip) -eq '' })
        Check "settings: $($event[0]) locks the popup and shows no data" ((Has $popup $ID_PROFILE_PICKER) -and -not (AllWindowText).Contains('alpha@example.test'))
        if ($event[1] -eq 0x218) { Check "settings: $($event[0]) is answered TRUE" ($answer -eq 1) }
        if (-not (Unlock $main $SET_PW)) { throw 'unlock failed' }
    }
    [void][W]::SendMessage($main, 0x2B1, [IntPtr]8, [IntPtr]1)
    [void][W]::SendMessage($main, 0x218, [IntPtr]10, [IntPtr]::Zero)
    [void][W]::SendMessage($popup, 0x218, [IntPtr]4, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 300
    Check 'settings: other session and power messages, and the popup copy of one, do nothing' (Has $main $ID_LOCK)

    # Every page that can be showing while unlocked.
    $pages = @(
        @('list', { }, $ID_SEARCH),
        @('new account', { Click $main $ID_ADD; [void](WaitFor { Has $main $ID_PASS }); Type-Into $main $ID_PASS 'half-typed' }, $ID_PASS),
        @('edit account', { ClickRow $main 0 $S_EDIT; [void](WaitFor { Has $main $ID_PASS }) }, $ID_PASS),
        @('new secret', { Click $main $ID_TAB_SECRETS; Start-Sleep -Milliseconds 200; Click $main $ID_ADD; [void](WaitFor { Has $main $ID_SECRET_VALUE }) }, $ID_SECRET_VALUE),
        @('tags', { Click $main $ID_TAGS; [void](WaitFor { Has $main $ID_TAG_NAME }) }, $ID_TAG_NAME),
        @('general', { OpenSection $ID_NAV_GENERAL $ID_STARTUP }, $ID_STARTUP),
        @('security', { OpenSection $ID_NAV_SECURITY $ID_OS_LOCK }, $ID_OS_LOCK),
        @('appearance', { OpenSection $ID_NAV_APPEARANCE $ID_COMPACT }, $ID_COMPACT),
        @('profile', { OpenSection $ID_NAV_PROFILE $ID_PROFILE_DELETE }, $ID_PROFILE_DELETE),
        @('delete profile', { OpenSection $ID_NAV_PROFILE $ID_PROFILE_DELETE; Click $main $ID_PROFILE_DELETE; [void](WaitFor { Has $main $ID_CURRENT }) }, $ID_CURRENT),
        @('change password', { OpenSection $ID_NAV_SECURITY $ID_CHANGE; Click $main $ID_CHANGE; [void](WaitFor { Has $main $ID_CURRENT }) }, $ID_CURRENT),
        @('import', { OpenSection $ID_NAV_GENERAL $ID_IMPORT_CSV; Click $main $ID_IMPORT_CSV; [void](WaitFor { Has $main $ID_IMPORT_CHOOSE }) }, $ID_IMPORT_CHOOSE),
        @('popup', { ReopenPopup }, $ID_SEARCH)
    )
    foreach ($case in $pages) {
        & $case[1]
        $where = if ($case[0] -eq 'popup') { $popup } else { $main }
        $reached = WaitFor { (Has $where $case[2]) -and [W]::IsWindowVisible((Ctl $where $case[2])) }
        [void](SendOs $OS_EVENTS[0])
        Check "settings: reached the $($case[0]) page" $reached
        Check "settings: locks from the $($case[0]) page" ((WaitFor { (Has $main $ID_PROFILE_PICKER) -and (Has $where $ID_MASTER) -and -not (Has $where $case[2]) }) -and -not $proc.HasExited)
        if (-not (Unlock $main $SET_PW)) { throw "unlock after $($case[0]) failed" }
        Click $main $ID_TAB_ACCOUNTS
        Start-Sleep -Milliseconds 200
    }

    # The lock arrives as a sent message, which alone doesn't end a modal loop.
    PostClick $main (RowCtl $main 0 $S_DELETE)
    Check 'settings: delete asks' (WaitFor { $null -ne (FindModal) })
    [void](SendOs $OS_EVENTS[0])
    Check 'settings: a question closes at once on lock' ((WaitFor { $null -eq (FindModal) } 2000) -and (Has $main $ID_PROFILE_PICKER))
    Check 'settings: and the window is usable again' ([W]::IsWindowEnabled($main))
    if (-not (Unlock $main $SET_PW)) { throw 'unlock after the question failed' }
    Check 'settings: and it deleted nothing' ((VisibleRows $main) -contains 'Alpha')

    Click $main $ID_ADD
    [void](WaitFor { Has $main $ID_TAG_PICK })
    PostClick $main (Ctl $main $ID_TAG_PICK)
    Check 'settings: tag menu opens' (WaitFor { MenuOpen })
    [void](SendOs $OS_EVENTS[1])
    Check 'settings: a menu closes on lock' ((WaitFor { -not (MenuOpen) } 3000) -and (WaitFor { Has $main $ID_PROFILE_PICKER }))
    if (-not (Unlock $main $SET_PW)) { throw 'unlock after the menu failed' }

    OpenSection $ID_NAV_GENERAL $ID_IMPORT_CSV
    Click $main $ID_IMPORT_CSV
    [void](WaitFor { Has $main $ID_IMPORT_CHOOSE })
    PostClick $main (Ctl $main $ID_IMPORT_CHOOSE)
    Check 'settings: file dialog opens' (WaitFor { $null -ne (FindBox $proc.Id) } 10000)
    [void](SendOs $OS_EVENTS[2])
    Check 'settings: a file dialog closes on lock' ((WaitFor { $null -eq (FindBox $proc.Id) } 5000) -and (WaitFor { Has $main $ID_PROFILE_PICKER }))
    if (-not (Unlock $main $SET_PW)) { throw 'unlock after the file dialog failed' }

    Write-Output 'New settings: option off'
    OpenSection $ID_NAV_SECURITY $ID_OS_LOCK
    Click $main $ID_OS_LOCK
    Check 'settings: the lock toggle turns off' (WaitFor { -not (IsChecked $main $ID_OS_LOCK) })
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    SetClip 'before'
    ClickRow $main 0 $S_COPY
    [void](WaitFor { (Clip) -eq $COPY_PW })
    PostClick $main (RowCtl $main 0 $S_DELETE)
    [void](WaitFor { $null -ne (FindModal) })
    foreach ($event in $OS_EVENTS) { [void](SendOs $event) }
    Start-Sleep -Milliseconds 500
    Check 'settings: off, stays unlocked' (Has $main $ID_LOCK)
    Check 'settings: off, an open question stays open' ($null -ne (FindModal))
    Check 'settings: off, the clipboard is left alone' ((Clip) -eq $COPY_PW)
    $modal = FindModal
    [void][W]::PostMessage($modal, 0x0010 <#WM_CLOSE#>, [IntPtr]::Zero, [IntPtr]::Zero)
    [void](WaitFor { $null -eq (FindModal) })

    Write-Output 'New settings: lock during unlock'
    # The option is off now, and can't be read while locked: it must not matter.
    foreach ($event in $OS_EVENTS) {
        LockApp
        Type-Into $main $ID_MASTER $SET_PW
        Click $main $ID_OK
        $pending = WaitFor { -not [W]::IsWindowEnabled((Ctl $main $ID_OK)) } 2000
        [void](SendOs $event)
        Check "settings: $($event[0]) arrived during derivation" $pending
        Check "settings: $($event[0]) during unlock gives Unlock back" (WaitFor { [W]::IsWindowEnabled((Ctl $main $ID_OK)) } 10000)
        Check "settings: $($event[0]) during unlock stays locked, without a message" ((Has $main $ID_PROFILE_PICKER) -and -not (Has $main $ID_SEARCH) -and (Txt $main $ID_ERR) -eq '')
        if (-not (Unlock $main $SET_PW)) { throw 'unlock after a cancelled one failed' }
    }
    LockApp
    ReopenPopup
    Type-Into $popup $ID_MASTER $SET_PW
    Click $popup $ID_OK
    $pending = WaitFor { -not [W]::IsWindowEnabled((Ctl $popup $ID_OK)) } 2000
    [void](SendOs $OS_EVENTS[0])
    Check 'settings: and it arrived during that derivation' $pending
    Check 'settings: lock during an unlock from the popup stays locked' ((WaitFor { [W]::IsWindowEnabled((Ctl $popup $ID_OK)) } 10000) -and -not (Has $popup $ID_SEARCH))

    Type-Into $main $ID_MASTER 'typed but not sent'
    Type-Into $popup $ID_MASTER 'typed but not sent'
    Check 'settings: master passwords are typed in both windows' (((FieldLength $main $ID_MASTER) -gt 0) -and ((FieldLength $popup $ID_MASTER) -gt 0))
    [void](SendOs $OS_EVENTS[0])
    Check 'settings: typed master passwords are wiped in both windows' (((FieldLength $main $ID_MASTER) -eq 0) -and ((FieldLength $popup $ID_MASTER) -eq 0))
    Click $main $ID_PROFILE_ADD
    [void](WaitFor { Has $main $ID_CONFIRM })
    Type-Into $main $ID_MASTER 'a new one'; Type-Into $main $ID_CONFIRM 'a new one'
    Check 'settings: passwords are typed on Add profile' (((FieldLength $main $ID_MASTER) -gt 0) -and ((FieldLength $main $ID_CONFIRM) -gt 0))
    [void](SendOs $OS_EVENTS[1])
    Check 'settings: and on the Add profile page' (((FieldLength $main $ID_MASTER) -eq 0) -and ((FieldLength $main $ID_CONFIRM) -eq 0))
    NewProfile 'Luna' $SET_PW2
    OpenSection $ID_NAV_SECURITY $ID_OS_LOCK
    Check 'settings: another profile has its own lock setting' (IsChecked $main $ID_OS_LOCK)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    LockApp
    Pick $main 'Sol'
    if (-not (Unlock $main $SET_PW)) { throw 'unlock Sol failed' }

    Write-Output 'New settings: toggles'
    OpenSection $ID_NAV_SECURITY $ID_OS_LOCK
    Check 'settings: the lock setting was kept' (-not (IsChecked $main $ID_OS_LOCK))
    BringForward
    Check 'settings: Tab reaches the lock toggle' (TabTo $ID_OS_LOCK)
    PressKey (Ctl $main $ID_OS_LOCK) 0x20 <#VK_SPACE#>
    Check 'settings: Space turns it on' (WaitFor { IsChecked $main $ID_OS_LOCK } 3000)
    Start-Sleep -Milliseconds 300
    Shot $main 's00-toggle-focused'
    PressKey (Ctl $main $ID_OS_LOCK) 0x0D <#VK_RETURN#>
    Check 'settings: Enter turns it off' (WaitFor { -not (IsChecked $main $ID_OS_LOCK) } 3000)
    MouseClick (Ctl $main $ID_OS_LOCK)
    Check 'settings: a mouse click turns it on' (WaitFor { IsChecked $main $ID_OS_LOCK } 3000)
    Check 'settings: a toggle has a name for screen readers' ((Txt $main $ID_OS_LOCK) -eq 'Lock when Windows locks or sleeps')
    Click $main $ID_NAV_APPEARANCE
    [void](WaitFor { Has $main $ID_COMPACT })
    Check 'settings: compact is off by default' (-not (IsChecked $main $ID_COMPACT))
    Check 'settings: Tab reaches the compact toggle' (TabTo $ID_COMPACT)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    Write-Output 'New settings: compact rows'
    foreach ($n in 1..22) { AddAccount ('Site {0:d2}' -f $n) "user$n" 'filler-pass' $(if ($n % 3) { "u$n@example.test" } else { '' }) }
    AddAccount 'An extraordinarily long platform name that cannot fit' 'an-extraordinarily-long-username-that-cannot-fit' 'filler-pass' 'an.extraordinarily.long.address@example-domain.test'
    Click $main $ID_TAB_SECRETS
    Start-Sleep -Milliseconds 200
    AddSecret 'A visible keyed' 'KEY_A' 'value-visible-keyed' $ID_SECRET_VISIBLE
    AddSecret 'B visible bare' '' 'value-visible-bare' $ID_SECRET_VISIBLE
    AddSecret 'C hidden keyed' 'KEY_C' 'value-hidden-keyed' $ID_SECRET_HIDDEN
    AddSecret 'D hidden bare' '' 'value-hidden-bare' $ID_SECRET_HIDDEN
    AddSecret 'E secret keyed' 'KEY_E' 'value-secret-keyed' $ID_SECRET_SECRET
    Check 'settings: normal rows are 56' ((RowPitch $main) -eq (Scaled 56))
    Check 'settings: normal rows show a visible value' ((AllWindowText).Contains('value-visible-bare'))
    Shot $main 's01-secrets-normal'

    ClickRow $main 3 $S_SHOW
    Check 'settings: Show reveals' (WaitFor { (AllWindowText).Contains('value-hidden-bare') })
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_NAV_APPEARANCE })
    Check 'settings: leaving the list takes a revealed value out of every control' (-not (AllWindowText).Contains('value-hidden-bare'))
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    ClickRow $main 3 $S_SHOW
    [void](WaitFor { (AllWindowText).Contains('value-hidden-bare') })
    Type-Into $main $ID_SEARCH 'A visible'
    Check 'settings: filtering out a revealed value takes it out of every control' (WaitFor { -not (AllWindowText).Contains('value-hidden-bare') })
    Type-Into $main $ID_SEARCH ''
    [void](WaitFor { (VisibleRows $main).Count -eq 5 })
    ClickRow $main 3 $S_SHOW
    [void](WaitFor { (AllWindowText).Contains('value-hidden-bare') })

    OpenSection $ID_NAV_APPEARANCE $ID_COMPACT
    Click $main $ID_COMPACT
    Check 'settings: compact turns on' (WaitFor { IsChecked $main $ID_COMPACT })
    $values = '(value-(visible|hidden|secret)-(keyed|bare))'
    Check 'settings: compact takes every value out of every control at once, even of the hidden list' (-not ((AllWindowText) -match $values))
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    Check 'settings: compact secrets are 40 high' ((RowPitch $main) -eq (Scaled 40))
    $all = AllWindowText
    Check 'settings: compact secrets hold no value and no mask' (-not ($all -match $values) -and -not $all.Contains([string][char]0x2022 * 8))
    Check 'settings: compact secrets show name and key' (((VisibleRows $main) -contains 'C hidden keyed') -and [W]::IsWindowVisible((RowCtl $main 2 $S_EMAIL)) -and [W]::Text((RowCtl $main 2 $S_EMAIL)) -eq 'KEY_C')
    Check 'settings: name and key are one line' (OneLine $main 2 @($S_EMAIL))
    $extras = 0
    foreach ($r in 0..4) { foreach ($slot in @($S_SHOW, $S_SEP, $S_USER)) { if ([W]::IsWindowVisible((RowCtl $main $r $slot))) { $extras++ } } }
    Check 'settings: compact secrets have no Show, value or separator' ($extras -eq 0)
    $reveals = RevealCount
    [void][W]::SendMessage($main, 0x0111, [IntPtr]($ROW_BASE + 30 + $S_SHOW), (RowCtl $main 3 $S_SHOW))
    Start-Sleep -Milliseconds 700
    Check 'settings: a click sent to the hidden Show decrypts nothing for display' (($reveals -gt 0) -and ((RevealCount) -eq $reveals))
    Check 'settings: a click sent to the hidden Show reveals nothing' (-not ((AllWindowText) -match $values))
    SetClip 'before'
    ClickRow $main 3 $S_COPY
    Check 'settings: Copy works in compact rows' (WaitFor { (Clip) -eq 'value-hidden-bare' })
    Type-Into $main $ID_SEARCH 'value-visible-bare'
    Check 'settings: search still finds a visible value' (WaitFor { ((VisibleRows $main) -join '|') -eq 'B visible bare' })
    Check 'settings: and the rows still hold no value' (-not ([W]::Text((RowCtl $main 0 $S_EMAIL)) -match $values))
    Type-Into $main $ID_SEARCH ''
    Start-Sleep -Milliseconds 300
    Shot $main 's02-secrets-compact'

    Click $main $ID_TAB_ACCOUNTS
    Start-Sleep -Milliseconds 300
    Check 'settings: compact accounts are 40 high' ((RowPitch $main) -eq (Scaled 40))
    $site = [array]::IndexOf((VisibleRows $main), 'Site 01')
    Check 'settings: an account is one line, with both icons' (OneLine $main $site @($S_EMAIL, $S_COPY_EMAIL, $S_SEP, $S_USER, $S_COPY_USER))
    Check 'settings: long values still fit with both icons' (OneLine $main 1 @($S_EMAIL, $S_COPY_EMAIL, $S_SEP, $S_USER, $S_COPY_USER))
    SetClip 'before'
    ClickRow $main $site $S_COPY_USER
    Check 'settings: compact copy icon works' (WaitFor { (Clip) -eq 'user1' })
    Check 'settings: the pool covers the taller count of rows' (PoolCovers $main 40)
    ScrollEnd $main
    Check 'settings: compact scrolls to the last entry' (WaitFor { (VisibleRows $main) -contains 'Site 22' })
    Shot $main 's03-accounts-compact-end'
    [void][W]::SendMessage((Ctl $main $ID_LIST), 0x0115, [IntPtr]6 <#SB_TOP#>, [IntPtr]::Zero)
    [void][W]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1, 1, 0x16)
    Start-Sleep -Milliseconds 400
    Check 'settings: compact fits the minimum window' (OneLine $main 1 @($S_EMAIL, $S_COPY_EMAIL, $S_SEP, $S_USER, $S_COPY_USER))
    Shot $main 's04-accounts-compact-min'

    ReopenPopup
    Check 'settings: compact rows in the popup' ((RowPitch $popup) -eq (Scaled 40))
    Check 'settings: both icons fit in the popup' (OneLine $popup 1 @($S_EMAIL, $S_COPY_EMAIL, $S_SEP, $S_USER, $S_COPY_USER))
    Check 'settings: the popup pool covers it' (PoolCovers $popup 40)
    Start-Sleep -Milliseconds 700
    Shot $popup 's05-popup-compact'
    ScrollEnd $popup
    Check 'settings: the compact popup scrolls to the last entry' (WaitFor { (VisibleRows $popup) -contains 'Site 22' })
    [void][W]::PostMessage($popup, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 400

    Write-Output 'New settings: layout at the minimum size'
    BringForward
    foreach ($look in @(@('light', $ID_THEME_LIGHT), @('dark', $ID_THEME_DARK))) {
        OpenSection $ID_NAV_APPEARANCE $ID_COMPACT
        Click $main $look[1]
        [void](WaitFor { (Brightness $main) -eq $look[0] })
        Check "settings: appearance fits ($($look[0]))" ((Inside $main $ID_COMPACT) -and (Inside $main ($ID_LABEL_BASE + 3)))
        Check "settings: no label covers the theme choice ($($look[0]))" (ClearOf $main $ID_LABEL_BASE $ID_THEME_SYSTEM)
        Shot $main "s06-appearance-$($look[0])"
        Click $main $ID_NAV_SECURITY
        [void](WaitFor { Has $main $ID_OS_LOCK })
        Start-Sleep -Milliseconds 300
        Check "settings: security fits ($($look[0]))" ((Inside $main $ID_OS_LOCK) -and (Inside $main $ID_CHANGE) -and (Inside $main ($ID_LABEL_BASE + 9)))
        $title = Rect (Ctl $main ($ID_LABEL_BASE + 8))
        # On one line, or wrapped onto two where that is too narrow.
        Check "settings: the lock title is whole ($($look[0]))" ((($title.R - $title.L) -ge (Scaled 245)) -or (($title.B - $title.T) -ge (Scaled 34)))
        Check "settings: no label covers a Security control ($($look[0]))" ((ClearOf $main $ID_LABEL_BASE $ID_AUTOLOCK) -and (ClearOf $main ($ID_LABEL_BASE + 2) $ID_CACHE) -and (ClearOf $main ($ID_LABEL_BASE + 4) $ID_CLIPCLEAR) -and (ClearOf $main ($ID_LABEL_BASE + 6) $ID_CHANGE))
        Shot $main "s07-security-$($look[0])"
        Click $main $ID_NAV_GENERAL
        [void](WaitFor { Has $main $ID_STARTUP })
        Start-Sleep -Milliseconds 300
        Check "settings: general fits ($($look[0]))" ((Inside $main $ID_STARTUP) -and (Inside $main $ID_QUIT))
        Check "settings: no label covers a General control ($($look[0]))" ((ClearOf $main $ID_LABEL_BASE $ID_CLOSE_TRAY) -and (ClearOf $main ($ID_LABEL_BASE + 2) $ID_IMPORT_CSV) -and (ClearOf $main ($ID_LABEL_BASE + 4) $ID_QUIT))
        Shot $main "s08-general-$($look[0])"
        Click $main $ID_BACK
        [void](WaitFor { Has $main $ID_SEARCH })
        Start-Sleep -Milliseconds 300
        Shot $main "s09-compact-$($look[0])"
    }
    OpenSection $ID_NAV_APPEARANCE $ID_COMPACT
    Click $main $ID_THEME_LIGHT

    Write-Output 'New settings: start with Windows'
    RegClear
    Click $main $ID_NAV_GENERAL
    [void](WaitFor { Has $main $ID_STARTUP })
    Check 'settings: startup is off without an entry' (-not (IsChecked $main $ID_STARTUP))
    Check 'settings: no link unless disabled in Windows' (-not [W]::IsWindowVisible((Ctl $main $ID_STARTUP_LINK)))
    Click $main $ID_STARTUP
    Check 'settings: startup turns on' (WaitFor { IsChecked $main $ID_STARTUP })
    $entry = RegRun
    $expected = "`"$Exe`" --tray --data-dir `"$DATA`""
    Check 'settings: the entry is the quoted exe, tray and data folder' ($entry -eq $expected)
    # It is started below: anything else could open the real profiles.
    if ($entry -ne $expected) { throw 'not going on with an unexpected startup entry' }
    Click $main $ID_STARTUP
    Check 'settings: turning off removes the entry' ((WaitFor { -not (IsChecked $main $ID_STARTUP) }) -and $null -eq (RegRun))
    Click $main $ID_STARTUP
    [void](WaitFor { IsChecked $main $ID_STARTUP })

    # As turning it off in Windows Settings does.
    $disabled = [byte[]](3, 0, 0, 0, 90, 91, 92, 93, 94, 95, 96, 97)
    RegSetApproved $disabled
    [void][W]::SendMessage($main, 0x0006 <#WM_ACTIVATE#>, [IntPtr]1, [IntPtr]::Zero)
    Check 'settings: disabled in Windows shows off' (WaitFor { -not (IsChecked $main $ID_STARTUP) })
    Check 'settings: with the note' ((Txt $main ($ID_LABEL_BASE + 7)) -eq 'Turned off in Windows Settings.')
    Check 'settings: and the link, inside the minimum window' ([W]::IsWindowVisible((Ctl $main $ID_STARTUP_LINK)) -and (Inside $main $ID_STARTUP_LINK) -and (Inside $main $ID_QUIT))
    Start-Sleep -Milliseconds 300
    Shot $main 's10-startup-disabled'
    PostClick $main (Ctl $main $ID_STARTUP_LINK)
    Start-Sleep -Milliseconds 1500
    Check 'settings: the link leaves the app running' (-not $proc.HasExited)
    Check 'settings: the link is logged' ((ReadShared $SLOG).Contains('pressed Open Windows Settings'))
    PostClick $main (Ctl $main $ID_STARTUP)
    Start-Sleep -Milliseconds 1500
    Check 'settings: the toggle does not enable what Windows disabled' (-not (IsChecked $main $ID_STARTUP))
    Check 'settings: StartupApproved is never written' (((RegApproved) -join ',') -eq ($disabled -join ','))
    Check 'settings: and the entry is left as it was' ((RegRun) -eq $entry)
    RegSetApproved ([byte[]](2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))
    [void][W]::SendMessage($main, 0x0006, [IntPtr]1, [IntPtr]::Zero)
    Check 'settings: enabled again in Windows shows on' ((WaitFor { IsChecked $main $ID_STARTUP }) -and -not [W]::IsWindowVisible((Ctl $main $ID_STARTUP_LINK)))
    # Off is not the default, so finding it after a restart shows it was saved.
    OpenSection $ID_NAV_SECURITY $ID_OS_LOCK
    Click $main $ID_OS_LOCK
    if (-not (WaitFor { -not (IsChecked $main $ID_OS_LOCK) })) { throw 'could not turn the lock setting off' }
    QuitApp
    $log = ReadShared $SLOG
    Check 'settings: both notifications are registered' ($log.Contains('sleep notifications: registered') -and $log.Contains('session lock notifications: registered'))
    Check 'settings: sleep notifications are released on exit' ($log.Contains('sleep notifications: released'))
    Check 'settings: session notifications are unregistered on exit' ($log.Contains('session lock notifications: release'))
    Check 'settings: Windows accepts unregistering them' ($log.Contains('session lock notifications: released'))
    Check 'settings: the log names the lock causes' ($log.Contains('session lock: locking') -and $log.Contains('suspend: locking') -and $log.Contains('resume: locking'))
    $never = @($SET_PW, $SET_PW2, $COPY_PW, 'filler-pass', 'half-typed', 'typed but not sent', 'a new one', 'value-visible', 'value-hidden', 'value-secret',
        'example.test', 'alpha-user', 'user12', 'KEY_A', 'KEY_C', 'A visible keyed', 'Site 0', 'Luna')
    $found = @($never | Where-Object { $log.Contains($_) })
    Check "settings: the log has no values, names or passwords (found: $($found -join ', '))" ($found.Count -eq 0)

    # What Windows runs at sign-in, as it was stored.
    $script:proc = Start-Process -FilePath $Exe -ArgumentList ($entry.Substring($Exe.Length + 3)) -PassThru
    [void](WaitFor { (Windows).Count -ge 2 } 10000)
    FindSurfaces
    Start-Sleep -Milliseconds 1200
    Check 'settings: the stored command starts hidden in the tray' (-not [W]::IsWindowVisible($main) -and -not $proc.HasExited)
    Check 'settings: on the right data' ((Picked $main) -eq 'Sol')
    QuitApp

    LaunchData
    if (-not (Unlock $main $SET_PW)) { throw 'unlock after restart failed' }
    Check 'settings: compact survives a restart' ((RowPitch $main) -eq (Scaled 40))
    OpenSection $ID_NAV_SECURITY $ID_OS_LOCK
    Check 'settings: the lock setting survives a restart' (-not (IsChecked $main $ID_OS_LOCK))
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    LockApp
    Pick $main 'Luna'
    if (-not (Unlock $main $SET_PW2)) { throw 'unlock Luna failed' }
    AddAccount 'Luna one' 'u' 'filler-pass'
    AddAccount 'Luna two' 'u' 'filler-pass'
    Check 'settings: another profile has normal rows' ((RowPitch $main) -eq (Scaled 56))
    LockApp
    Pick $main 'Sol'
    if (-not (Unlock $main $SET_PW)) { throw 'unlock Sol again failed' }
    Check 'settings: and unlocking the first brings compact back' ((RowPitch $main) -eq (Scaled 40))
    OpenSection $ID_NAV_APPEARANCE $ID_COMPACT
    Click $main $ID_COMPACT
    [void](WaitFor { -not (IsChecked $main $ID_COMPACT) })
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    Check 'settings: turning compact off gives 56 again' ((RowPitch $main) -eq (Scaled 56))
    Check 'settings: and in the popup' ((RowPitch $popup) -eq (Scaled 56))
    Click $main $ID_TAB_ACCOUNTS
    [void][W]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 760, 640, 0x16)
    Start-Sleep -Milliseconds 400
    Check 'settings: the normal pool covers the window' (PoolCovers $main 56)
    ScrollEnd $main
    Check 'settings: normal rows scroll to the last entry' (WaitFor { (VisibleRows $main) -contains 'Site 22' })
    ReopenPopup
    Check 'settings: the normal pool covers the popup' (PoolCovers $popup 56)
    ScrollEnd $popup
    Check 'settings: the normal popup scrolls to the last entry' (WaitFor { (VisibleRows $popup) -contains 'Site 22' })
    QuitApp

    Write-Output 'New settings: moved exe'
    $realExe = $Exe
    $movedDir = Join-Path $WORK 'moved app'
    New-Item -ItemType Directory -Force $movedDir | Out-Null
    $moved = Join-Path $movedDir 'apocra.exe'
    Copy-Item $realExe $moved
    RegSetRun $entry
    $otherData = Join-Path $WORK 'other data'
    StartAndQuit $moved "--data-dir `"$otherData`""
    Check 'settings: an entry whose exe exists is not taken over' ((RegRun) -eq $entry)
    $gone = "`"$WORK\gone\apocra.exe`" --tray --data-dir `"$DATA`""
    RegSetRun $gone
    StartAndQuit $moved "--vault `"$WORK\startup.db`""
    Check 'settings: --vault repairs nothing' ((RegRun) -eq $gone)
    RegSetApproved $disabled
    StartAndQuit $moved "--data-dir `"$otherData`""
    Check 'settings: an entry disabled in Windows is not repaired' ((RegRun) -eq $gone)
    RegSetApproved $null
    foreach ($unknown in @('%LOCALAPPDATA%\Apocra\apocra.exe', '\\nowhere.invalid\share\apocra.exe', 'Q:\unmounted\apocra.exe', 'apocra.exe')) {
        $theirs = "`"$unknown`" --tray"
        RegSetRun $theirs
        StartAndQuit $moved "--data-dir `"$otherData`""
        Check "settings: not repaired, as it may well exist: $unknown" ((RegRun) -eq $theirs)
    }
    RegSetRun $gone
    StartAndQuit $moved "--data-dir `"$otherData`""
    Check 'settings: a missing exe is repaired, keeping the stored data folder' ((RegRun) -eq "`"$moved`" --tray --data-dir `"$DATA`"")

    $longDir = Join-Path $WORK ('long-' + ('x' * 110))
    New-Item -ItemType Directory -Force $longDir | Out-Null
    $longExe = Join-Path $longDir 'apocra.exe'
    Copy-Item $realExe $longExe
    RegClear
    $script:Exe = $longExe
    LaunchData
    if (-not (Unlock $main $SET_PW)) { throw 'unlock from the long path failed' }
    OpenSection $ID_NAV_GENERAL $ID_STARTUP
    Click $main $ID_STARTUP
    Check 'settings: too long a command is refused with a message' ((WaitFor { (Txt $main $ID_ERR) -match 'too long' }) -and $null -eq (RegRun) -and -not (IsChecked $main $ID_STARTUP))
    QuitApp
    $script:Exe = $realExe

    Write-Output 'New settings: --vault'
    $VAULT = Join-Path $WORK 'settings-vault.db'
    Launch
    [void](WaitFor { Has $main $ID_CONFIRM })
    Type-Into $main $ID_MASTER $SET_PW; Type-Into $main $ID_CONFIRM $SET_PW; Click $main $ID_OK
    [void](WaitFor { Has $main $ID_SEARCH } 10000)
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_QUIT })
    Check 'settings: --vault has no startup row' (-not (Has $main $ID_STARTUP) -and -not (Has $main $ID_STARTUP_LINK))
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    [void](SendOs $OS_EVENTS[0])
    Check 'settings: --vault locks with Windows' (WaitFor { (Has $main $ID_MASTER) -and -not (Has $main $ID_SEARCH) })
    Type-Into $main $ID_MASTER 'typed but not sent'
    Check 'settings: a password is typed under --vault' ((FieldLength $main $ID_MASTER) -gt 0)
    [void](SendOs $OS_EVENTS[0])
    Check 'settings: --vault wipes a typed password too' ((FieldLength $main $ID_MASTER) -eq 0)
    QuitApp
    } # settings

    if (Part 'generator') {
    Write-Output 'Password generator'
    $DATA = Join-Path $WORK 'generator-data'
    New-Item -ItemType Directory -Force $DATA | Out-Null
    $GEN_PW = 'gen-master-pass-123'
    $OLD_PW = 'old-saved-pw-999'

    function FindGenPopup {
        [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq 'ApocraGeneratorPopup' -and [W]::IsWindowVisible($_) } | Select-Object -First 1
    }
    function HasExclusionFormats {
        $f = [W]::ClipboardFormatNames()
        ($f -contains 'CanIncludeInClipboardHistory') -and ($f -contains 'CanUploadToCloudClipboard') -and ($f -contains 'ExcludeClipboardContentFromMonitorProcessing')
    }
    function IsMasked([IntPtr]$parent, [int]$id) {
        [int][W]::SendMessage((Ctl $parent $id), 0x00D2 <#EM_GETPASSWORDCHAR#>, [IntPtr]::Zero, [IntPtr]::Zero) -ne 0
    }
    function WaitModal {
        if (-not (WaitFor { $null -ne (FindModal) } 5000)) { throw 'confirmation modal did not appear' }
        FindModal
    }
    function ConfirmModal([bool]$yes) {
        $m = WaitModal
        Click $m $(if ($yes) { 6 <#IDYES#> } else { 2 <#IDCANCEL#> })
        [void](WaitFor { $null -eq (FindModal) } 5000)
    }
    function SetGenLength([IntPtr]$gp, [string]$len) {
        $edit = Ctl $gp $ID_GEN_LEN
        [W]::SetText($edit, $len)
        [void][W]::SendMessage($gp, 0x0111 <#WM_COMMAND#>, [IntPtr]($ID_GEN_LEN -bor (0x0300 <#EN_CHANGE#> -shl 16)), $edit)
    }

    LaunchData
    [void](WaitFor { Has $main $ID_CONFIRM })
    NewProfile 'GenUser' $GEN_PW
    AddAccount 'AlphaSite' 'alpha' $OLD_PW 'a@example.test'
    AddAccount 'BetaSite' 'beta' 'beta-pw-111' 'b@example.test'
    # Use the 10s clipboard auto-clear preset for the clear check.
    OpenSection $ID_NAV_SECURITY $ID_CLIPCLEAR
    Select-Combo $main $ID_CLIPCLEAR 10
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    # PW-06: Generate stays masked; Show reveals it.
    Click $main $ID_ADD
    [void](WaitFor { Has $main $ID_GEN })
    Check 'gen: Generate button is present on Add page' (Has $main $ID_GEN)
    Check 'gen: password field starts masked' (IsMasked $main $ID_PASS)
    Click $main $ID_GEN
    [void](WaitFor { (FieldLength $main $ID_PASS) -gt 0 })
    Check 'gen: Generate fills field (default length 20)' ((FieldLength $main $ID_PASS) -eq 20)
    Check 'gen: generated password stays masked' (IsMasked $main $ID_PASS)
    Click $main $ID_SHOW
    Check 'gen: Show reveals the generated password' (WaitFor { -not (IsMasked $main $ID_PASS) })
    $shown = Txt $main $ID_PASS
    Check 'gen: revealed password has length 20' ($shown.Length -eq 20)
    Click $main $ID_SHOW
    Check 'gen: Hide masks the password again' (WaitFor { IsMasked $main $ID_PASS })
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    # PW-07, PW-08: Options overlay, close triggers, last set refusal, length validation.
    Click $main $ID_ADD
    [void](WaitFor { Has $main $ID_GEN_OPTS })
    Click $main $ID_GEN_OPTS
    $gp = FindGenPopup
    Check 'gen: Options opens the overlay popup' (WaitFor { $null -ne (FindGenPopup) })
    $gp = FindGenPopup
    Click $main $ID_GEN_OPTS
    Check 'gen: clicking Options closes the overlay' (WaitFor { $null -eq (FindGenPopup) })
    Click $main $ID_GEN_OPTS
    [void](WaitFor { $null -ne (FindGenPopup) })
    $gp = FindGenPopup
    PressKey (Ctl $gp $ID_GEN_LEN) 0x1B <#VK_ESCAPE#>
    Check 'gen: Esc closes the overlay' (WaitFor { $null -eq (FindGenPopup) })
    Click $main $ID_GEN_OPTS
    [void](WaitFor { $null -ne (FindGenPopup) })
    $gp = FindGenPopup
    # Deactivating the overlay (main activated) closes it.
    [void][W]::SendMessage($gp, 0x0006 <#WM_ACTIVATE#>, [IntPtr]0 <#WA_INACTIVE#>, $main)
    Check 'gen: outside activation closes the overlay' (WaitFor { $null -eq (FindGenPopup) })

    # Wait past REOPEN_GUARD_MS (250 ms) after inactive close before reopening.
    Start-Sleep -Milliseconds 300
    Click $main $ID_GEN_OPTS
    [void](WaitFor { $null -ne (FindGenPopup) })
    $gp = FindGenPopup
    # Uncheck three of four sets, leaving only digits.
    Click $gp $ID_GEN_LOWER
    Click $gp $ID_GEN_UPPER
    Click $gp $ID_GEN_SYMBOLS
    [void](WaitFor { (IsChecked $gp $ID_GEN_DIGITS) -and -not (IsChecked $gp $ID_GEN_LOWER) })
    Click $gp $ID_GEN_DIGITS
    Check 'gen: last selected set stays checked' (IsChecked $gp $ID_GEN_DIGITS)
    Check 'gen: clearing last set shows inline error' (WaitFor { (Txt $gp $ID_GEN_ERROR) -match 'at least one' })
    SetGenLength $gp '7'
    Check 'gen: length below 8 refused inline' (WaitFor { (Txt $gp $ID_GEN_ERROR) -match '8 to 64' })
    SetGenLength $gp '65'
    Check 'gen: length above 64 refused inline' (WaitFor { (Txt $gp $ID_GEN_ERROR) -match '8 to 64' })
    SetGenLength $gp '16'
    Check 'gen: valid length 16 clears error' (WaitFor { (Txt $gp $ID_GEN_ERROR) -eq '' })
    Click $gp $ID_GEN_LOWER
    Click $gp $ID_GEN_UPPER
    Click $gp $ID_GEN_SYMBOLS
    Click $gp $ID_GEN_LOOKALIKES
    Click $main $ID_GEN_OPTS
    [void](WaitFor { $null -eq (FindGenPopup) })
    Click $main $ID_GEN
    Check 'gen: Generate uses saved length 16' (WaitFor { (FieldLength $main $ID_PASS) -eq 16 })
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })

    # PW-09, PW-10: Confirm once on existing account (even after hand edit), Cancel keeps old password.
    $alphaRow = [array]::IndexOf((VisibleRows $main), 'AlphaSite')
    if ($alphaRow -lt 0) { throw 'AlphaSite row not found' }
    ClickRow $main $alphaRow $S_EDIT
    [void](WaitFor { Has $main $ID_COPY_CURRENT })
    Click $main $ID_GEN
    [void](WaitFor { (FieldLength $main $ID_PASS) -eq 16 })
    # Edit by hand after generating.
    $genEdited = (Txt $main $ID_PASS) + 'X'
    Type-Into $main $ID_PASS $genEdited
    PostClick $main (Ctl $main $ID_OK)
    $m = WaitModal
    Check 'gen: Save asks confirmation after Generate + hand edit' ($null -ne $m)
    Click $m 2 <#IDCANCEL#>
    [void](WaitFor { $null -eq (FindModal) })
    Check 'gen: cancelling confirmation stays on Edit' (Has $main $ID_PASS)
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    $alphaRow = [array]::IndexOf((VisibleRows $main), 'AlphaSite')
    ClickRow $main $alphaRow $S_COPY
    Check 'gen: Cancel kept old password' (WaitFor { (Clip) -eq $OLD_PW })

    # PW-11, PW-12: Copy current never displays password in any control; exclusions + clear.
    ClickRow $main $alphaRow $S_EDIT
    [void](WaitFor { Has $main $ID_COPY_CURRENT })
    Click $main $ID_COPY_CURRENT
    Check 'gen: Copy current puts old password on clipboard' (WaitFor { (Clip) -eq $OLD_PW })
    Check 'gen: Copy current sets clipboard exclusion formats' (HasExclusionFormats)
    Check 'gen: Copy current never displays password in any control' (-not (AllWindowText).Contains($OLD_PW))

    # PW-16: Cancel, Esc, and Open existing ask before discarding a copied new password.
    $NEW_PW = 'copied-new-pw-123456'
    Type-Into $main $ID_PASS $NEW_PW
    Click $main $ID_COPY_NEW
    Check 'gen: Copy new puts new password on clipboard' (WaitFor { (Clip) -eq $NEW_PW })
    Check 'gen: Copy new sets clipboard exclusion formats' (HasExclusionFormats)
    Check 'gen: clipboard clears after configured delay' (WaitFor { (Clip) -eq '' } 14000)

    PostClick $main (Ctl $main $ID_BACK)
    Check 'gen: Cancel asks before discarding copied password' (WaitFor { $null -ne (FindModal) })
    ConfirmModal $false
    Check 'gen: keeping stays on Edit after Cancel' (Has $main $ID_COPY_NEW)

    PressKey $main 0x1B <#VK_ESCAPE#>
    Check 'gen: Esc asks before discarding copied password' (WaitFor { $null -ne (FindModal) })
    ConfirmModal $false
    Check 'gen: keeping stays on Edit after Esc' (Has $main $ID_COPY_NEW)

    # Trigger duplicate to reveal Open existing, then click it.
    Type-Into $main $ID_PLATFORM 'BetaSite'
    Type-Into $main $ID_EMAIL 'b@example.test'
    PostClick $main (Ctl $main $ID_OK)
    [void](WaitFor { CanClick (Ctl $main $ID_OPEN_EXISTING) } 5000)
    PostClick $main (Ctl $main $ID_OPEN_EXISTING)
    Check 'gen: Open existing asks before discarding copied password' (WaitFor { $null -ne (FindModal) })
    ConfirmModal $false
    Check 'gen: keeping stays on Edit after Open existing' (Has $main $ID_COPY_NEW)
    # Restore platform/email for AlphaSite before Lock.
    Type-Into $main $ID_PLATFORM 'AlphaSite'
    Type-Into $main $ID_EMAIL 'a@example.test'

    # PW-14 & PW-18: Pending survives Lock, Quit, and killed process; popup unlock routes main to PendingPassword.
    # Lock via the tray popup because Page::Edit has no Lock button.
    ReopenPopup
    Click $popup $ID_LOCK
    [void](WaitFor { Has $main $ID_PROFILE_PICKER })
    Type-Into $main $ID_MASTER $GEN_PW; Click $main $ID_OK
    Check 'gen: pending survives Lock and opens Unsaved password page' (WaitFor { Has $main $ID_PENDING_SAVE } 10000)
    Check 'gen: Unsaved password page never displays the password' (-not (AllWindowText).Contains($NEW_PW))

    # PW-19: Repeated Enter on Unsaved password page does NOT trigger Save or Discard.
    PressKey $main 0x0D <#VK_RETURN#>
    PressKey $main 0x0D <#VK_RETURN#>
    PressKey $main 0x0D <#VK_RETURN#>
    Start-Sleep -Milliseconds 300
    Check 'gen: repeated Enter does not Save or Discard or open modal' ((Has $main $ID_PENDING_SAVE) -and ($null -eq (FindModal)))

    # Quit and relaunch: pending survives Quit.
    QuitApp
    LaunchData
    ReopenPopup
    Type-Into $popup $ID_MASTER $GEN_PW; Click $popup $ID_OK
    Check 'gen: unlocking from popup opens list in popup' (WaitFor { Has $popup $ID_SEARCH } 10000)
    Check 'gen: unlocking from popup routes main to Unsaved password' (WaitFor { Has $main $ID_PENDING_SAVE } 5000)

    # Kill process with Stop-Process -Force: pending survives crash.
    Stop-Process -Id $proc.Id -Force
    [void]$proc.WaitForExit(3000)
    LaunchData
    Type-Into $main $ID_MASTER $GEN_PW; Click $main $ID_OK
    Check 'gen: pending survives killed process' (WaitFor { Has $main $ID_PENDING_SAVE } 10000)

    # PW-17 (existing account): Save confirms and replaces only its password.
    PostClick $main (Ctl $main $ID_PENDING_SAVE)
    Check 'gen: pending Save on existing account confirms' (WaitFor { $null -ne (FindModal) })
    ConfirmModal $true
    Check 'gen: pending Save returns to List' (WaitFor { Has $main $ID_SEARCH })
    $alphaRow = [array]::IndexOf((VisibleRows $main), 'AlphaSite')
    ClickRow $main $alphaRow $S_COPY
    Check 'gen: pending Save replaced AlphaSite password' (WaitFor { (Clip) -eq $NEW_PW })

    # PW-17 (new account): Copy new on Add, lock, unlock, Save opens Edit with fields prefilled & password empty.
    $NEW_ACC_PW = 'new-account-pending-789'
    Click $main $ID_ADD
    [void](WaitFor { Has $main $ID_COPY_NEW })
    Type-Into $main $ID_PLATFORM 'GammaSite'
    Type-Into $main $ID_EMAIL 'g@example.test'
    Type-Into $main $ID_USER 'gamma'
    Type-Into $main $ID_PASS $NEW_ACC_PW
    Click $main $ID_COPY_NEW
    Check 'gen: Copy new on Add puts password on clipboard' (WaitFor { (Clip) -eq $NEW_ACC_PW })
    ReopenPopup
    Click $popup $ID_LOCK
    [void](WaitFor { Has $main $ID_PROFILE_PICKER })
    Type-Into $main $ID_MASTER $GEN_PW; Click $main $ID_OK
    Check 'gen: new-account pending opens Unsaved password' (WaitFor { Has $main $ID_PENDING_SAVE } 10000)
    Click $main $ID_PENDING_SAVE
    [void](WaitFor { Has $main $ID_PLATFORM })
    Check 'gen: new-account pending prefills platform/email/username' (((Txt $main $ID_PLATFORM) -eq 'GammaSite') -and ((Txt $main $ID_EMAIL) -eq 'g@example.test') -and ((Txt $main $ID_USER) -eq 'gamma'))
    Check 'gen: new-account pending leaves password field empty' ((FieldLength $main $ID_PASS) -eq 0)
    Click $main $ID_OK
    Check 'gen: saving prefilled Add commits pending account' (WaitFor { Has $main $ID_SEARCH })
    $gammaRow = [array]::IndexOf((VisibleRows $main), 'GammaSite')
    ClickRow $main $gammaRow $S_COPY
    Check 'gen: saved GammaSite uses pending password' (WaitFor { (Clip) -eq $NEW_ACC_PW })

    # PW-17 (Discard): Copy new, lock, unlock, Discard confirms and clears pending.
    Click $main $ID_ADD
    [void](WaitFor { Has $main $ID_COPY_NEW })
    Type-Into $main $ID_PLATFORM 'DiscardSite'
    Type-Into $main $ID_PASS 'discard-me-pw-000'
    Click $main $ID_COPY_NEW
    [void](WaitFor { (Clip) -eq 'discard-me-pw-000' })
    ReopenPopup
    Click $popup $ID_LOCK
    [void](WaitFor { Has $main $ID_PROFILE_PICKER })
    Type-Into $main $ID_MASTER $GEN_PW; Click $main $ID_OK
    Check 'gen: pending before Discard opens Unsaved password' (WaitFor { Has $main $ID_PENDING_SAVE } 10000)
    PostClick $main (Ctl $main $ID_PENDING_DISCARD)
    Check 'gen: Discard asks confirmation' (WaitFor { $null -ne (FindModal) })
    ConfirmModal $true
    Check 'gen: Discard returns to List' (WaitFor { Has $main $ID_SEARCH })
    QuitApp
    } # generator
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
    RegUndo $savedStartup
    Remove-Item -Recurse -Force $WORK -ErrorAction SilentlyContinue
}

Write-Output ""
Write-Output "$($script:pass) passed, $($script:fail) failed"
exit $(if ($script:fail -gt 0) { 1 } else { 0 })
