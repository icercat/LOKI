// ui.Window.host_handle() is an opaque Blood key, not an HWND. Never cast it
// or take an HWND from input. Only a single local UI window is eligible.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdint.h>
#include <stdbool.h>
#include <wchar.h>

static _Thread_local struct {
    HWND window;
    HICON icon, old_big, old_small;
} owned;

typedef struct { HWND window; unsigned count; } Candidates;

static BOOL CALLBACK candidate(HWND hwnd, LPARAM arg) {
    DWORD pid;
    WCHAR name[64];
    if (GetWindowThreadProcessId(hwnd, &pid) == GetCurrentThreadId() &&
        pid == GetCurrentProcessId() &&
        (HINSTANCE)GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) == GetModuleHandleW(NULL) &&
        GetClassNameW(hwnd, name, ARRAYSIZE(name)) && !wcscmp(name, L"BloodUiWindowClass")) {
        Candidates *c = (Candidates *)arg;
        c->count++;
        c->window = hwnd;
    }
    return TRUE;
}

static HICON make_icon(uint32_t side, const uint8_t *rgba) {
    BITMAPINFO info = {0};
    info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth = (LONG)side;
    info.bmiHeader.biHeight = -(LONG)side;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    void *bits = NULL;
    HBITMAP color = CreateDIBSection(NULL, &info, DIB_RGB_COLORS, &bits, NULL, 0);
    if (!color) return NULL;
    // Win32 expects premultiplied BGRA in the DIB.
    BYTE *out = bits;
    for (uint32_t i = 0; i < side * side; i++, rgba += 4, out += 4) {
        out[0] = (BYTE)((rgba[2] * rgba[3] + 127) / 255);
        out[1] = (BYTE)((rgba[1] * rgba[3] + 127) / 255);
        out[2] = (BYTE)((rgba[0] * rgba[3] + 127) / 255);
        out[3] = rgba[3];
    }
    static const BYTE zeros[256 * 256 / 8] = {0};
    HBITMAP mask = CreateBitmap((int)side, (int)side, 1, 1, zeros);
    HICON icon = NULL;
    if (mask) {
        ICONINFO ii = {0};
        ii.fIcon = TRUE;
        ii.hbmMask = mask;
        ii.hbmColor = color;
        icon = CreateIconIndirect(&ii);
        DeleteObject(mask);
    }
    DeleteObject(color);
    return icon;
}

static HICON current(HWND window, WPARAM size) {
    return (HICON)SendMessageW(window, WM_GETICON, size, 0);
}

void loki_window_icon_clear(void) {
    if (!owned.icon) return;
    Candidates check = {0};
    candidate(owned.window, (LPARAM)&check);
    if (check.count) {
        if (current(owned.window, ICON_BIG) == owned.icon)
            SendMessageW(owned.window, WM_SETICON, ICON_BIG, (LPARAM)owned.old_big);
        if (current(owned.window, ICON_SMALL) == owned.icon)
            SendMessageW(owned.window, WM_SETICON, ICON_SMALL, (LPARAM)owned.old_small);
    }
    DestroyIcon(owned.icon);
    ZeroMemory(&owned, sizeof(owned));
}

bool loki_window_icon_apply(uint32_t side, const uint8_t *rgba, size_t len) {
    if (!rgba || side < 8 || side > 256 || len != (size_t)side * side * 4) return false;
    Candidates c = {0};
    if (!EnumThreadWindows(GetCurrentThreadId(), candidate, (LPARAM)&c) || c.count != 1) return false;
    if (owned.icon && (c.window != owned.window || current(c.window, ICON_BIG) != owned.icon ||
                      current(c.window, ICON_SMALL) != owned.icon)) return false;

    HICON fresh = make_icon(side, rgba);
    if (!fresh) return false;
    HICON big = (HICON)SendMessageW(c.window, WM_SETICON, ICON_BIG, (LPARAM)fresh);
    HICON small = (HICON)SendMessageW(c.window, WM_SETICON, ICON_SMALL, (LPARAM)fresh);
    if (current(c.window, ICON_BIG) != fresh || current(c.window, ICON_SMALL) != fresh) {
        if (current(c.window, ICON_BIG) == fresh)
            SendMessageW(c.window, WM_SETICON, ICON_BIG, (LPARAM)big);
        if (current(c.window, ICON_SMALL) == fresh)
            SendMessageW(c.window, WM_SETICON, ICON_SMALL, (LPARAM)small);
        DestroyIcon(fresh);
        return false;
    }
    if (owned.icon) {
        DestroyIcon(owned.icon);
    } else {
        owned.old_big = big;
        owned.old_small = small;
    }
    owned.window = c.window;
    owned.icon = fresh;
    return true;
}
