# End-to-end test of the real Windows app. See tests/e2e/run.sh.
#
# Drives the app with window messages, not synthetic input, so it cannot type
# into or click on whatever else is on the desktop. Uses a throwaway vault and
# captures only the app's own windows. It must use the real clipboard: text on
# it is saved first and put back afterwards.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$OutDir)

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
    [DllImport("user32")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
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

# Control ids, from src/ui/pages.rs and src/ui/list.rs. Prefixed because
# PowerShell variable names ignore case.
$ID_OK = 1; $ID_BACK = 2; $ID_ERR = 12; $ID_STATUS = 13; $ID_TITLE = 10
$ID_MASTER = 20; $ID_CONFIRM = 21; $ID_CURRENT = 22
$ID_SEARCH = 30; $ID_ADD = 31; $ID_SETTINGS = 32; $ID_LOCK = 33; $ID_OPEN = 34; $ID_QUIT = 35; $ID_CHANGE = 36
$ID_NAME = 40; $ID_USER = 41; $ID_PASS = 42; $ID_SHOW = 43
$ID_CACHE = 50; $ID_AUTOLOCK = 51; $ID_CLIPCLEAR = 52; $ID_LIST = 60
$ROW_BASE = 1000; $S_NAME = 0; $S_USER = 1; $S_COPY = 2; $S_EDIT = 3; $S_DELETE = 4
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

$WORK = Join-Path $env:TEMP ("latchkey-e2e\run-" + [guid]::NewGuid())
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
function Windows { @([W]::TopLevel([uint32]$script:proc.Id) | Where-Object { [W]::Cls($_) -eq 'LatchkeyWindow' }) }
function Ctl([IntPtr]$parent, [int]$id) { [W]::GetDlgItem($parent, $id) }
# A synchronous WM_NULL returns only once the UI thread has finished its current
# message, so a page being built is never observed half made.
function Sync([IntPtr]$hwnd) { [void][W]::SendMessage($hwnd, 0, [IntPtr]::Zero, [IntPtr]::Zero) }
function Has([IntPtr]$parent, [int]$id) { Sync $parent; (Ctl $parent $id) -ne [IntPtr]::Zero }
function Txt([IntPtr]$parent, [int]$id) { [W]::Text((Ctl $parent $id)) }
function Type-Into([IntPtr]$parent, [int]$id, [string]$s) { [W]::SetText((Ctl $parent $id), $s) }
function Click([IntPtr]$parent, [int]$id) { [void][W]::SendMessage((Ctl $parent $id), 0x00F5 <#BM_CLICK#>, [IntPtr]::Zero, [IntPtr]::Zero) }
function RowCtl([IntPtr]$surface, [int]$row, [int]$slot) { Ctl (Ctl $surface $ID_LIST) ($ROW_BASE + $row * 10 + $slot) }
function ClickRow([IntPtr]$surface, [int]$row, [int]$slot) { [void][W]::SendMessage((RowCtl $surface $row $slot), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) }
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
function Shot([IntPtr]$hwnd, [string]$name) {
    # Renders the window itself: never captures anything else on screen.
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($hwnd, [ref]$r)
    $bmp = New-Object Drawing.Bitmap ([Math]::Max(1, $r.R - $r.L)), ([Math]::Max(1, $r.B - $r.T))
    $g = [Drawing.Graphics]::FromImage($bmp)
    $dc = $g.GetHdc()
    [void][W]::PrintWindow($hwnd, $dc, 2)
    $g.ReleaseHdc($dc); $g.Dispose()
    $bmp.Save((Join-Path $OutDir "$name.png"), [Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}
function Clip { try { [Windows.Forms.Clipboard]::GetText() } catch { '<busy>' } }
function SetClip([string]$s) {
    for ($i = 0; $i -lt 20; $i++) {
        try { [Windows.Forms.Clipboard]::SetText($s); return } catch { Start-Sleep -Milliseconds 50 }
    }
}
function AddAccount([string]$name, [string]$user, [string]$password) {
    Click $main $ID_ADD
    if (-not (WaitFor { Has $main $ID_PASS })) { throw 'add page did not open' }
    Type-Into $main $ID_NAME $name
    Type-Into $main $ID_USER $user
    Type-Into $main $ID_PASS $password
    Click $main $ID_OK
    if (-not (WaitFor { Has $main $ID_SEARCH })) { throw "saving $name failed: $(Txt $main $ID_ERR)" }
}
function VisibleRows([IntPtr]$surface) {
    $out = @()
    for ($i = 0; $i -lt 40; $i++) {
        $c = RowCtl $surface $i $S_NAME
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

$savedClipboard = $null
$hadText = $false
try { $hadText = [Windows.Forms.Clipboard]::ContainsText(); if ($hadText) { $savedClipboard = [Windows.Forms.Clipboard]::GetText() } } catch {}

$MASTER_PW = 'correct horse battery staple'
$PW1 = 'Sw0rdf1sh!-e2e-only'
# Latin, CJK and an emoji outside the BMP. Built from code points because
# PowerShell 5.1 reads scripts without a BOM as ANSI.
$PW2 = "p@ss w$([char]0xF6)rd-$([char]0x65E5)$([char]0x672C)$([char]0x8A9E)-" + [char]::ConvertFromUtf32(0x1F511)

try {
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
    Type-Into $main $ID_NAME 'NoPassword'; Click $main $ID_OK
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
    Check 'edit page opens with details' (WaitFor { (Has $main $ID_PASS) -and (Txt $main $ID_NAME) -eq 'GitHub' })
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
    [void][W]::PostMessage($btn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
    $dialog = $null
    [void](WaitFor { $script:dialog = [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq '#32770' } | Select-Object -First 1; $null -ne $script:dialog })
    Check 'delete asks for confirmation' ($null -ne $script:dialog)
    [void][W]::PostMessage((Ctl $script:dialog 7), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)  # No
    [void](WaitFor { -not [W]::IsWindow($script:dialog) })
    Check 'answering No keeps it' ((VisibleRows $main) -contains 'to-delete')
    [void][W]::PostMessage($btn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
    $script:dialog = $null
    [void](WaitFor { $script:dialog = [W]::TopLevel([uint32]$proc.Id) | Where-Object { [W]::Cls($_) -eq '#32770' } | Select-Object -First 1; $null -ne $script:dialog })
    [void][W]::PostMessage((Ctl $script:dialog 6), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)  # Yes
    Check 'answering Yes removes it' (WaitFor { -not ((VisibleRows $main) -contains 'to-delete') })

    Write-Output 'Settings'
    Click $main $ID_SETTINGS
    Check 'settings page opens' (WaitFor { Has $main $ID_AUTOLOCK })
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
    [void](WaitFor { (Clip) -ceq $PW1 })
    Click $main $ID_LOCK
    Check 'lock shows the unlock page' (WaitFor { (Has $main $ID_MASTER) -and -not (Has $main $ID_SEARCH) })
    $cleared = WaitFor { (Clip) -eq '' } 2000
    $state = if ($cleared) { 'empty' } elseif ((Clip) -ceq $PW1) { 'STILL THE PASSWORD' } else { 'other content: did something else copy during the test?' }
    Check "lock clears the clipboard ($state)" $cleared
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
    Check 'Enter in the field unlocks' (WaitFor { Has $main $ID_SEARCH } 8000)
    Check 'accounts return' ((VisibleRows $main).Count -eq 3)

    Write-Output 'Tray popup'
    Check 'popup starts hidden' (-not [W]::IsWindowVisible($popup))
    [void][W]::PostMessage($main, 0x0112 <#WM_SYSCOMMAND#>, [IntPtr]0xF020 <#SC_MINIMIZE#>, [IntPtr]::Zero)
    Check 'minimise goes to the tray' (WaitFor { -not [W]::IsWindowVisible($main) })
    Check 'process keeps running' (-not $proc.HasExited)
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
    Check 'popup search filters' (WaitFor { ((VisibleRows $popup) -join '|') -eq 'alpha' })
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
    # Two statics per row, plus the empty-list message. Rows never exceed what the
    # window can show, however many accounts exist. Row height is 54 at 96 DPI.
    $rowsNow = ((([W]::Children($list) | Where-Object { [W]::Cls($_) -eq 'Static' }).Count) - 1) / 2
    $lr = New-Object W+RECT; [void][W]::GetClientRect($list, [ref]$lr)
    $fits = [int][math]::Floor($lr.B * 96 / [W]::GetDpiForWindow($list) / 54) + 1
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

    Write-Output 'Change master password'
    Click $main $ID_SETTINGS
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
    [void](WaitFor { Has $main $ID_AUTOLOCK })
    Select-Combo $main $ID_AUTOLOCK 60
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    ClickRow $main 0 $S_COPY
    Start-Sleep -Milliseconds 200
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_QUIT })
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
    # A hidden window ignores BM_CLICK, so open it as a user would.
    Click $popup $ID_OPEN
    [void](WaitFor { [W]::IsWindowVisible($main) })
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_AUTOLOCK })
    $kept = "$(ComboValue $main $ID_AUTOLOCK)/$(ComboValue $main $ID_CACHE)/$(ComboValue $main $ID_CLIPCLEAR)"
    Check "settings survive restart (auto-lock/cache/clipboard = $kept)" ($kept -eq '60/2/10')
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
    Check 'settings reachable for the activity check' (WaitFor { Has $main $ID_AUTOLOCK })
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
    $sw.Restart()
    Start-Sleep -Seconds 50
    Check 'activity postponed the lock' (Has $main $ID_SEARCH)
    $locked = WaitFor { (Has $main $ID_MASTER) -and -not (Has $main $ID_SEARCH) } 15000
    Check "auto-locks after inactivity (at $([int]$sw.Elapsed.TotalSeconds) s)" $locked
    Check 'auto-lock wiped the screen' (-not ((AllWindowText).Contains('GitHub')))

    Click $main $ID_MASTER
    Type-Into $main $ID_MASTER $NEW_MASTER
    Click $main $ID_OK
    [void](WaitFor { Has $main $ID_SEARCH } 8000)
    Click $main $ID_SETTINGS
    [void](WaitFor { Has $main $ID_AUTOLOCK })
    Select-Combo $main $ID_AUTOLOCK 0
    Click $main $ID_BACK
    [void](WaitFor { Has $main $ID_SEARCH })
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
