/* Delivers one message into the middle of a copy, for each kind that matters.
 *
 * EmptyClipboard waits for the previous owner to handle WM_DESTROYCLIPBOARD, and
 * the waiting thread handles sent messages meanwhile. So this program owns the
 * clipboard, clicks Copy, and sends from that handler: the app receives the
 * message while its controller is borrowed. It must not crash, and must not
 * leave a password on the clipboard after a lock, quit or session end, and
 * after a lock it must really be locked.
 *
 * usage: message_storm.exe <apocra.exe> <result.txt>
 */
#ifndef UNICODE
#define UNICODE
#endif
#include <windows.h>
#include <stdio.h>

enum {
    ID_OK = 1,
    ID_MASTER = 20,
    ID_CONFIRM = 21,
    ID_SEARCH = 30,
    ID_ADD = 31,
    ID_SETTINGS = 32,
    ID_LOCK = 33,
    ID_PLATFORM = 40,
    ID_PASS = 42,
    ID_LIST = 60,
    ID_NAV_SECURITY = 161,
    ID_OS_LOCK = 176,
    ID_BACK = 2,
    ID_COPY_FIRST_ROW = 1002,
};

#define APP_TRAY (WM_APP + 1)
#define APP_QUIT (WM_APP + 4)
#define TRAY_SELECT 0x400

static const WCHAR MASTER[] = L"storm master password";
static const WCHAR PASSWORD[] = L"storm-pass-9";

/* What must be true afterwards. */
typedef enum {
    COPIES,   /* still running, and the copy worked */
    LOCKS,    /* still running, on the lock screen, and nothing on the clipboard */
    EXITS,    /* exited cleanly, and nothing on the clipboard */
} Expect;

typedef struct {
    const char *name;
    void (*send)(void);
    Expect expect;
    BOOL setting_off; /* "Lock when Windows locks or sleeps" */
} Case;

static HWND helper, main_window, popup_window;
static PROCESS_INFORMATION app;
static const Case *current;
static BOOL armed, fired;

static void deliver(HWND to, UINT msg, WPARAM w, LPARAM l) {
    DWORD_PTR result;
    SendMessageTimeoutW(to, msg, w, l, SMTO_NORMAL, 3000, &result);
}

/* A control on the visible page of a top-level window. */
static HWND control(HWND top, int id) {
    for (HWND child = GetWindow(top, GW_CHILD); child; child = GetWindow(child, GW_HWNDNEXT)) {
        WCHAR name[64];
        GetClassNameW(child, name, 64);
        if (lstrcmpW(name, L"ApocraPage") == 0 && (GetWindowLongW(child, GWL_STYLE) & WS_VISIBLE)) {
            HWND found = GetDlgItem(child, id);
            if (found) return found;
        }
    }
    return NULL;
}

static HWND list(void) { return control(main_window, ID_LIST); }

static void send_theme(void) { deliver(main_window, WM_SETTINGCHANGE, 0, (LPARAM)L"ImmersiveColorSet"); }
static void send_other_setting(void) { deliver(main_window, WM_SETTINGCHANGE, 0, (LPARAM)L"Environment"); }
static void send_session_end(void) { deliver(main_window, WM_ENDSESSION, 1, 0); }
static void send_deactivate(void) { deliver(main_window, WM_ACTIVATE, WA_INACTIVE, 0); }
static void send_activate(void) { deliver(main_window, WM_ACTIVATE, WA_ACTIVE, 0); }
static void send_click_activate(void) { deliver(main_window, WM_ACTIVATE, WA_CLICKACTIVE, 0); }
static void send_popup_deactivate(void) { deliver(popup_window, WM_ACTIVATE, WA_INACTIVE, 0); }
static void send_size(void) { deliver(main_window, WM_SIZE, 0, MAKELPARAM(760, 640)); }
static void send_close(void) { deliver(main_window, WM_CLOSE, 0, 0); }
static void send_focus(void) { deliver(main_window, WM_SETFOCUS, 0, 0); }
static void send_command(void) { deliver(main_window, WM_COMMAND, ID_SETTINGS, (LPARAM)control(main_window, ID_SETTINGS)); }
static void send_lock(void) { deliver(main_window, WM_COMMAND, ID_LOCK, (LPARAM)control(main_window, ID_LOCK)); }
static void send_search(void) { deliver(control(main_window, ID_SEARCH), WM_SETTEXT, 0, (LPARAM)L"Git"); }
static void send_scroll(void) { deliver(list(), WM_VSCROLL, SB_LINEDOWN, 0); }
static void send_wheel(void) { deliver(list(), WM_MOUSEWHEEL, MAKEWPARAM(0, (WORD)-120), 0); }
static void send_list_size(void) { deliver(list(), WM_SIZE, 0, MAKELPARAM(700, 400)); }
static void send_timer(void) { deliver(main_window, WM_TIMER, 1, 0); }
static void send_tray(void) { deliver(main_window, APP_TRAY, 0, TRAY_SELECT); }
static void send_taskbar(void) { deliver(main_window, RegisterWindowMessageW(L"TaskbarCreated"), 0, 0); }
static void send_session_lock(void) { deliver(main_window, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, 1); }
static void send_session_unlock(void) { deliver(main_window, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK, 1); }
static void send_suspend(void) { deliver(main_window, WM_POWERBROADCAST, PBT_APMSUSPEND, 0); }
static void send_resume(void) { deliver(main_window, WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC, 0); }
static void send_power_status(void) { deliver(main_window, WM_POWERBROADCAST, PBT_APMPOWERSTATUSCHANGE, 0); }
static void send_quit(void) { deliver(main_window, APP_QUIT, 0, 0); }

static const Case CASES[] = {
    {"theme change", send_theme, COPIES, FALSE},
    {"other setting change", send_other_setting, COPIES, FALSE},
    {"deactivate", send_deactivate, COPIES, FALSE},
    {"activate", send_activate, COPIES, FALSE},
    {"click activate", send_click_activate, COPIES, FALSE},
    {"popup deactivate", send_popup_deactivate, COPIES, FALSE},
    {"size", send_size, COPIES, FALSE},
    {"close to tray", send_close, COPIES, FALSE},
    {"focus", send_focus, COPIES, FALSE},
    {"button", send_command, COPIES, FALSE},
    {"search text", send_search, COPIES, FALSE},
    {"list scroll", send_scroll, COPIES, FALSE},
    {"list wheel", send_wheel, COPIES, FALSE},
    {"list size", send_list_size, COPIES, FALSE},
    {"timer", send_timer, COPIES, FALSE},
    {"tray click", send_tray, COPIES, FALSE},
    {"taskbar created", send_taskbar, COPIES, FALSE},
    {"session unlock", send_session_unlock, COPIES, FALSE},
    {"power status", send_power_status, COPIES, FALSE},
    {"lock", send_lock, LOCKS, FALSE},
    {"session lock", send_session_lock, LOCKS, FALSE},
    {"suspend", send_suspend, LOCKS, FALSE},
    {"resume", send_resume, LOCKS, FALSE},
    {"session lock, setting off", send_session_lock, COPIES, TRUE},
    {"suspend, setting off", send_suspend, COPIES, TRUE},
    {"resume, setting off", send_resume, COPIES, TRUE},
    {"lock, setting off", send_lock, LOCKS, TRUE},
    {"quit", send_quit, EXITS, FALSE},
    {"session end", send_session_end, EXITS, FALSE},
};

static LRESULT CALLBACK helper_proc(HWND hwnd, UINT msg, WPARAM w, LPARAM l) {
    if (msg == WM_DESTROYCLIPBOARD) {
        if (armed) {
            armed = FALSE;
            fired = TRUE;
            current->send();
        }
        return 0;
    }
    return DefWindowProcW(hwnd, msg, w, l);
}

static void pump(int ms) {
    DWORD start = GetTickCount();
    MSG msg;
    do {
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) DispatchMessageW(&msg);
        Sleep(5);
    } while (GetTickCount() - start < (DWORD)ms);
}

static BOOL CALLBACK find_windows(HWND hwnd, LPARAM unused) {
    DWORD process;
    WCHAR name[64];
    (void)unused;
    GetWindowThreadProcessId(hwnd, &process);
    GetClassNameW(hwnd, name, 64);
    if (process == app.dwProcessId && lstrcmpW(name, L"ApocraWindow") == 0) {
        if (GetWindowLongW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW) popup_window = hwnd;
        else main_window = hwnd;
    }
    return TRUE;
}

static HWND wait_for(int id) {
    for (int i = 0; i < 500; i++) {
        HWND found = control(main_window, id);
        if (found && IsWindowVisible(main_window)) return found;
        pump(20);
    }
    return NULL;
}

static void type_into(int id, const WCHAR *text) {
    deliver(wait_for(id), WM_SETTEXT, 0, (LPARAM)text);
}

static void click(int id) {
    PostMessageW(main_window, WM_COMMAND, id, (LPARAM)wait_for(id));
}

static BOOL open_clipboard(void) {
    for (int i = 0; i < 50; i++) {
        if (OpenClipboard(helper)) return TRUE;
        Sleep(10);
    }
    return FALSE;
}

static void own_clipboard(void) {
    if (!open_clipboard()) return;
    EmptyClipboard();
    HGLOBAL memory = GlobalAlloc(GMEM_MOVEABLE, 16);
    lstrcpyW(GlobalLock(memory), L"before");
    GlobalUnlock(memory);
    SetClipboardData(CF_UNICODETEXT, memory);
    CloseClipboard();
}

/* 1 if the password is there, 0 if not, -1 if the clipboard can't be read. */
static int password_on_clipboard(void) {
    int found = 0;
    if (!open_clipboard()) return -1;
    HANDLE data = GetClipboardData(CF_UNICODETEXT);
    if (data) {
        found = lstrcmpW(GlobalLock(data), PASSWORD) == 0;
        GlobalUnlock(data);
    }
    CloseClipboard();
    return found;
}

static BOOL launch(const WCHAR *exe, int index) {
    WCHAR command[1024], vault[128];
    STARTUPINFOW startup = {sizeof startup};
    wsprintfW(vault, L"C:\\storm\\case%d.db", index);
    DeleteFileW(vault);
    wsprintfW(command, L"\"%s\" --vault %s", exe, vault);
    main_window = popup_window = NULL;
    if (!CreateProcessW(NULL, command, NULL, NULL, FALSE, 0, NULL, NULL, &startup, &app)) return FALSE;
    for (int i = 0; i < 300 && !(main_window && popup_window); i++) {
        pump(30);
        EnumWindows(find_windows, 0);
    }
    return main_window && popup_window;
}

/* Returns whether the case passed. */
static BOOL run_case(const WCHAR *exe, int index, FILE *out) {
    current = &CASES[index];
    armed = fired = FALSE;
    if (!launch(exe, index)) {
        fprintf(out, "FAIL %-22s the app did not start\n", current->name);
        return FALSE;
    }
    type_into(ID_MASTER, MASTER);
    type_into(ID_CONFIRM, MASTER);
    click(ID_OK);
    wait_for(ID_ADD);
    click(ID_ADD);
    type_into(ID_PLATFORM, L"GitHub");
    type_into(ID_PASS, PASSWORD);
    click(ID_OK);
    wait_for(ID_SEARCH);
    pump(700);
    if (current->setting_off) {
        click(ID_SETTINGS);
        click(ID_NAV_SECURITY);
        click(ID_OS_LOCK);
        pump(500);
        if (SendMessageW(wait_for(ID_OS_LOCK), BM_GETCHECK, 0, 0) != BST_UNCHECKED) {
            fprintf(out, "FAIL %-26s the setting did not turn off\n", current->name);
            TerminateProcess(app.hProcess, 0);
            return FALSE;
        }
        click(ID_BACK);
        wait_for(ID_SEARCH);
        pump(700);
    }

    own_clipboard();
    armed = TRUE;
    PostMessageW(main_window, WM_COMMAND, ID_COPY_FIRST_ROW, (LPARAM)GetDlgItem(list(), ID_COPY_FIRST_ROW));
    pump(3000);

    DWORD code;
    GetExitCodeProcess(app.hProcess, &code);
    BOOL running = code == STILL_ACTIVE;
    int clip = password_on_clipboard();
    BOOL locked = running && control(main_window, ID_MASTER) && !control(main_window, ID_SEARCH);
    BOOL ok = fired && clip >= 0;
    switch (current->expect) {
        case COPIES: ok = ok && running && !locked && clip == 1; break;
        case LOCKS: ok = ok && running && locked && clip == 0; break;
        case EXITS: ok = ok && !running && code == 0 && clip == 0; break;
    }
    fprintf(out, "%s %-26s sent=%d running=%d exit=%lx locked=%d password_on_clipboard=%d\n",
            ok ? "ok  " : "FAIL", current->name, fired, running, running ? 0 : code, locked, clip);
    fflush(out);
    TerminateProcess(app.hProcess, 0);
    WaitForSingleObject(app.hProcess, 3000);
    CloseHandle(app.hProcess);
    CloseHandle(app.hThread);
    return ok;
}

int wmain(int argc, WCHAR **argv) {
    if (argc != 3) return 2;
    FILE *out = _wfopen(argv[2], L"w");
    if (!out) return 2;

    WNDCLASSW window_class = {0};
    window_class.lpfnWndProc = helper_proc;
    window_class.lpszClassName = L"ApocraMessageStorm";
    RegisterClassW(&window_class);
    helper = CreateWindowW(L"ApocraMessageStorm", L"storm", 0, 0, 0, 1, 1, NULL, NULL, NULL, NULL);

    int count = sizeof CASES / sizeof CASES[0], bad = 0;
    for (int i = 0; i < count; i++) {
        if (!run_case(argv[1], i, out)) bad++;
    }
    fprintf(out, "%d of %d failed\n", bad, count);
    fclose(out);
    return bad ? 1 : 0;
}
