// Only the main UI thread uses this adapter. Blood's existing Windows
// message pump dispatches WM_HOTKEY to this message-only window.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdbool.h>
#include <stdint.h>

typedef struct {
    HWND window;
    uint64_t ticket;
    int id;
    UINT modifiers;
    UINT key;
    bool pending;
} Slot;

// One current registration, plus one candidate while editing it.
static _Thread_local Slot slots[2];
static volatile LONG64 serial;
static const wchar_t class_name[] = L"LokiBloodQuickShortcut";

static Slot *lookup(uint64_t ticket) {
    if (!ticket) return NULL;
    for (int i = 0; i < 2; ++i)
        if (slots[i].ticket == ticket) return &slots[i];
    return NULL;
}

static LRESULT CALLBACK receive(HWND hwnd, UINT message, WPARAM w, LPARAM l) {
    if (message == WM_HOTKEY) {
        for (int i = 0; i < 2; ++i) {
            Slot *s = &slots[i];
            if (s->window == hwnd && w == (WPARAM)s->id &&
                HIWORD(l) == s->key && (LOWORD(l) & ~MOD_NOREPEAT) == s->modifiers) {
                s->pending = true;
                break;
            }
        }
        return 0;
    }
    if (message == WM_CLOSE) return 0;
    return DefWindowProcW(hwnd, message, w, l);
}

static void retire_class(HINSTANCE app) {
    if (!slots[0].window && !slots[1].window) UnregisterClassW(class_name, app);
}

uint64_t loki_shortcut_bind(uint32_t modifiers, uint32_t key) {
    // The full allowlist and reserved-combination rules live in Blood.
    if (!(modifiers & (MOD_CONTROL | MOD_ALT)) ||
        (modifiers & ~(MOD_CONTROL | MOD_ALT | MOD_SHIFT)) ||
        !key || key > 0xfe || key == VK_F12 || key == VK_DELETE ||
        key == VK_TAB || key == VK_ESCAPE || key == VK_F4) return 0;
    Slot *slot = !slots[0].window ? &slots[0] : !slots[1].window ? &slots[1] : NULL;
    if (!slot) return 0;

    HINSTANCE app = GetModuleHandleW(NULL);
    WNDCLASSW wc = {0};
    wc.hInstance = app;
    wc.lpszClassName = class_name;
    wc.lpfnWndProc = receive;
    if (!RegisterClassW(&wc)) {
        WNDCLASSW existing = {0};
        if (!GetClassInfoW(app, class_name, &existing) || existing.lpfnWndProc != receive)
            return 0;
    }
    HWND window = CreateWindowExW(0, class_name, L"", 0, 0, 0, 0, 0, HWND_MESSAGE,
                                  NULL, app, NULL);
    if (!window) {
        retire_class(app);
        return 0;
    }
    uint64_t ticket = (uint64_t)InterlockedIncrement64(&serial);
    int id = (int)(ticket % 0xbfff) + 1;
    if (!ticket || !RegisterHotKey(window, id, modifiers | MOD_NOREPEAT, key)) {
        DestroyWindow(window);
        retire_class(app);
        return 0;
    }
    *slot = (Slot){window, ticket, id, modifiers, key, false};
    return ticket;
}

bool loki_shortcut_take(uint64_t ticket) {
    Slot *s = lookup(ticket);
    if (!s || !s->pending) return false;
    s->pending = false;
    return true;
}

bool loki_shortcut_release(uint64_t ticket) {
    Slot *s = lookup(ticket);
    if (!s) return false;
    if (!UnregisterHotKey(s->window, s->id) && GetLastError() != ERROR_HOTKEY_NOT_REGISTERED)
        return false;
    HWND window = s->window;
    *s = (Slot){0};
    DestroyWindow(window);
    retire_class(GetModuleHandleW(NULL));
    return true;
}
