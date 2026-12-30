// Shell_NotifyIcon adapter. The existing Blood UI loop dispatches messages on
// this same thread. No worker, subclassing, native-to-Blood callback, or WM_QUIT.
#define WIN32_LEAN_AND_MEAN
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <windowsx.h>
#include <shellapi.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

enum { CALLBACK_MSG = WM_APP + 17, ICON_ID = 1, CAPACITY = 32 };
enum { OPEN_MAIN = 1, OPEN_QUICK, TOGGLE_PET, TOGGLE_PRIVACY, EXIT_APP };
enum { PET_VISIBLE = 1, PAUSED = 2 };
static const WCHAR class_name[] = L"Loki.Blood.NotifyIcon.v1";

typedef struct Tray {
    struct Tray *next;
    uint64_t owner; // opaque ui.Window key, never dereferenced
    HWND window;
    HICON fallback, custom;
    UINT taskbar_created, flags;
    bool in_menu, lost;
    ULONGLONG retry_at;
    UINT head, count, queue[CAPACITY];
} Tray;

// Only windows created on this thread are addressable. A ticket is never
// cast to a pointer or passed through to user32 by a caller.
static _Thread_local Tray *attached;

static Tray *lookup(uint64_t ticket) {
    for (Tray *t = attached; t; t = t->next)
        if ((uint64_t)(uintptr_t)t->window == ticket) return t;
    return NULL;
}

static NOTIFYICONDATAW identity(const Tray *t) {
    NOTIFYICONDATAW n = {0};
    n.cbSize = sizeof(n);
    n.hWnd = t->window;
    n.uID = ICON_ID;
    return n;
}

static bool publish(Tray *t, DWORD operation, HICON custom, UINT flags) {
    NOTIFYICONDATAW n = identity(t);
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    n.uCallbackMessage = CALLBACK_MSG;
    n.hIcon = custom ? custom : t->fallback;
    lstrcpynW(n.szTip, (flags & PAUSED) ? L"Loki · 隱私暫停中" : L"Loki", ARRAYSIZE(n.szTip));
    if (!Shell_NotifyIconW(operation, &n)) return false;
    if (operation == NIM_ADD) {
        n.uVersion = NOTIFYICON_VERSION_4;
        if (!Shell_NotifyIconW(NIM_SETVERSION, &n)) {
            Shell_NotifyIconW(NIM_DELETE, &n);
            return false;
        }
    }
    return true;
}

static void popup(Tray *t, WPARAM pos) {
    if (t->in_menu || t->count == CAPACITY) return;
    HMENU menu = CreatePopupMenu();
    if (!menu) return;
    UINT check = (t->flags & PAUSED) ? MF_CHECKED : MF_UNCHECKED;
    BOOL ready =
        AppendMenuW(menu, MF_STRING, OPEN_MAIN, L"開啟 Loki") &&
        AppendMenuW(menu, MF_STRING, OPEN_QUICK, L"快速對話") &&
        AppendMenuW(menu, MF_SEPARATOR, 0, NULL) &&
        AppendMenuW(menu, MF_STRING | check, TOGGLE_PRIVACY, L"隱私暫停") &&
        AppendMenuW(menu, MF_STRING, TOGGLE_PET,
                    (t->flags & PET_VISIBLE) ? L"隱藏桌面角色" : L"顯示桌面角色") &&
        AppendMenuW(menu, MF_SEPARATOR, 0, NULL) &&
        AppendMenuW(menu, MF_STRING, EXIT_APP, L"結束 Loki");
    if (ready) {
        t->in_menu = true;
        POINT p = {GET_X_LPARAM(pos), GET_Y_LPARAM(pos)};
        if (p.x == -1 && p.y == -1) GetCursorPos(&p);
        SetMenuDefaultItem(menu, OPEN_MAIN, FALSE);
        SetForegroundWindow(t->window);
        UINT cmd = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON |
                                    TPM_WORKAREA, p.x, p.y, t->window, NULL);
        PostMessageW(t->window, WM_NULL, 0, 0);
        NOTIFYICONDATAW n = identity(t);
        Shell_NotifyIconW(NIM_SETFOCUS, &n);
        if (cmd >= OPEN_MAIN && cmd <= EXIT_APP) {
            t->queue[(t->head + t->count) % CAPACITY] = cmd;
            t->count++;
        }
        t->in_menu = false;
    }
    DestroyMenu(menu);
}

static LRESULT CALLBACK receive(HWND window, UINT msg, WPARAM w, LPARAM l) {
    Tray *t = lookup((uint64_t)(uintptr_t)window);
    if (t) {
        if (msg == CALLBACK_MSG && HIWORD(l) == ICON_ID) {
            UINT event = LOWORD(l);
            if (event == NIN_SELECT || event == NIN_KEYSELECT || event == WM_CONTEXTMENU)
                popup(t, w);
            return 0;
        }
        if (msg == t->taskbar_created) {
            t->lost = true;
            t->retry_at = 0;
            return 0;
        }
        if (msg == WM_CLOSE) return 0;
    }
    return DefWindowProcW(window, msg, w, l);
}

static void dispose(Tray *t) {
    if (t->window) {
        NOTIFYICONDATAW n = identity(t);
        Shell_NotifyIconW(NIM_DELETE, &n);
        DestroyWindow(t->window);
    }
    if (t->custom) DestroyIcon(t->custom);
    // LoadIconW returns a shared handle. Only our CreateIconIndirect results are owned.
    HeapFree(GetProcessHeap(), 0, t);
    if (!attached) UnregisterClassW(class_name, GetModuleHandleW(NULL));
}

uint64_t loki_tray_attach(uint64_t owner, uint32_t flags) {
    if (!owner) return 0;
    for (Tray *it = attached; it; it = it->next)
        if (it->owner == owner) return 0;

    Tray *t = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof(*t));
    if (!t) return 0;
    HINSTANCE app = GetModuleHandleW(NULL);
    t->owner = owner;
    t->flags = flags;
    t->taskbar_created = RegisterWindowMessageW(L"TaskbarCreated");
    t->fallback = LoadIconW(app, MAKEINTRESOURCEW(1));
    if (!t->fallback) t->fallback = LoadIconW(NULL, MAKEINTRESOURCEW(32512)); // IDI_APPLICATION
    WNDCLASSW wc = {0};
    wc.hInstance = app;
    wc.lpszClassName = class_name;
    wc.lpfnWndProc = receive;
    if (!RegisterClassW(&wc)) {
        WNDCLASSW existing = {0};
        if (!GetClassInfoW(app, class_name, &existing) || existing.lpfnWndProc != receive) {
            HeapFree(GetProcessHeap(), 0, t);
            return 0;
        }
    }
    // An unshown top-level tool window receives Explorer's TaskbarCreated
    // broadcast, unlike HWND_MESSAGE. The UI's existing PeekMessage loop pumps it.
    if (t->taskbar_created && t->fallback)
        t->window = CreateWindowExW(WS_EX_TOOLWINDOW, class_name, L"", WS_POPUP,
                                    0, 0, 0, 0, NULL, NULL, app, NULL);
    if (!t->window || !publish(t, NIM_ADD, NULL, flags)) {
        dispose(t);
        return 0;
    }
    t->next = attached;
    attached = t;
    return (uint64_t)(uintptr_t)t->window;
}

bool loki_tray_update(uint64_t ticket, uint32_t flags) {
    Tray *t = lookup(ticket);
    if (!t || t->lost || !publish(t, NIM_MODIFY, t->custom, flags)) return false;
    t->flags = flags;
    return true;
}

static HICON make_icon(uint32_t side, const uint8_t *bgra, size_t len) {
    if (!bgra || !side || side > 256 || len != (size_t)side * side * 4) return NULL;
    BITMAPINFO info = {0};
    info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth = (LONG)side;
    info.bmiHeader.biHeight = -(LONG)side;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    void *bits = NULL;
    HBITMAP pixels = CreateDIBSection(NULL, &info, DIB_RGB_COLORS, &bits, NULL, 0);
    if (!pixels) return NULL;
    memcpy(bits, bgra, len);
    static const BYTE clear_mask[256 * 256 / 8] = {0};
    HBITMAP mask = CreateBitmap((int)side, (int)side, 1, 1, clear_mask);
    HICON icon = NULL;
    if (mask) {
        ICONINFO ii = {0};
        ii.fIcon = TRUE;
        ii.hbmMask = mask;
        ii.hbmColor = pixels;
        icon = CreateIconIndirect(&ii);
        DeleteObject(mask);
    }
    DeleteObject(pixels);
    return icon;
}

bool loki_tray_icon(uint64_t ticket, uint32_t side, const uint8_t *bgra, size_t len) {
    Tray *t = lookup(ticket);
    if (!t || t->lost || (!side && len)) return false;
    HICON icon = side ? make_icon(side, bgra, len) : NULL;
    if (side && !icon) return false;
    if (!publish(t, NIM_MODIFY, icon, t->flags)) {
        if (icon) DestroyIcon(icon);
        return false;
    }
    if (t->custom) DestroyIcon(t->custom);
    t->custom = icon;
    return true;
}

uint32_t loki_tray_next(uint64_t ticket) {
    Tray *t = lookup(ticket);
    if (!t) return 0;
    if (t->lost && GetTickCount64() >= t->retry_at) {
        // A taskbar refresh can also keep the original icon registered.
        t->lost = !publish(t, NIM_MODIFY, t->custom, t->flags) &&
                  !publish(t, NIM_ADD, t->custom, t->flags);
        t->retry_at = GetTickCount64() + 1000;
    }
    if (!t->count) return 0;
    UINT result = t->queue[t->head];
    t->head = (t->head + 1) % CAPACITY;
    t->count--;
    return result;
}

void loki_tray_detach(uint64_t ticket) {
    Tray **link = &attached;
    while (*link && (uint64_t)(uintptr_t)(*link)->window != ticket)
        link = &(*link)->next;
    if (!*link) return;
    Tray *t = *link;
    *link = t->next;
    dispose(t);
}
