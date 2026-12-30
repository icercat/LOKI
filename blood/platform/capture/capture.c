// Windows-only acquisition and in-memory JPEG encoding. The foreground
// path reads a window's own client DC. It never falls back to a screen DC.
#define WIN32_LEAN_AND_MEAN
#define COBJMACROS
#include <windows.h>
#include <dwmapi.h>
#include <wincodec.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>

bool loki_capture_scroll(void) {
    return (GetAsyncKeyState(VK_SCROLL) & 0x8000) != 0;
}

static bool clear_window(HWND hwnd) {
    DWORD affinity = 0;
    return GetWindowDisplayAffinity(hwnd, &affinity) && affinity == WDA_NONE;
}

static bool visible(HWND hwnd) {
    DWORD cloaked = 0;
    return IsWindowVisible(hwnd) && !IsIconic(hwnd) &&
           SUCCEEDED(DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &cloaked, sizeof(cloaked))) &&
           !cloaked;
}

bool loki_capture_foreground(uint64_t *window, uint32_t *pid, uint32_t *thread) {
    HWND hwnd = GetForegroundWindow();
    DWORD process = 0;
    if (!hwnd) return false;
    DWORD tid = GetWindowThreadProcessId(hwnd, &process);
    if (hwnd == GetDesktopWindow() || hwnd == GetShellWindow() ||
        !tid || !process || process == GetCurrentProcessId() ||
        GetAncestor(hwnd, GA_ROOT) != hwnd || !visible(hwnd) ||
        !clear_window(hwnd) || GetForegroundWindow() != hwnd) return false;
    *window = (uintptr_t)hwnd;
    *pid = process;
    *thread = tid;
    return true;
}

typedef struct {
    HWND target;
    RECT bounds;
    bool found;
} Check;

// EnumWindows walks front to back. Refuse overlays on the selected client
// area, and refuse an unverified or protected window on the desktop.
static BOOL CALLBACK inspect(HWND hwnd, LPARAM param) {
    Check *check = (Check *)param;
    if (hwnd == check->target) {
        check->found = true;
        return FALSE;
    }
    if (!IsWindowVisible(hwnd) || IsIconic(hwnd)) return TRUE;
    RECT bounds, intersection;
    if (!GetWindowRect(hwnd, &bounds)) return FALSE;
    if (!IntersectRect(&intersection, &bounds, &check->bounds)) return TRUE;
    DWORD cloaked = 0;
    if (FAILED(DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &cloaked, sizeof(cloaked)))) return FALSE;
    if (cloaked) return TRUE;
    return !check->target && clear_window(hwnd);
}

static bool permitted(HWND target, uint32_t pid, uint32_t thread, RECT *bounds) {
    BOOL composed = FALSE;
    if (FAILED(DwmIsCompositionEnabled(&composed)) || !composed) return false;
    if (target) {
        uint64_t id;
        uint32_t process, tid;
        if (!loki_capture_foreground(&id, &process, &tid) || (uintptr_t)target != id ||
            pid != process || thread != tid || !GetClientRect(target, bounds)) return false;
        POINT origin = {0, 0};
        if (!ClientToScreen(target, &origin) || !OffsetRect(bounds, origin.x, origin.y)) return false;
        MONITORINFO display = { .cbSize = sizeof(MONITORINFO) };
        HMONITOR monitor = MonitorFromWindow(target, MONITOR_DEFAULTTONULL);
        RECT intersection;
        if (!monitor || !GetMonitorInfoW(monitor, &display) ||
            !IntersectRect(&intersection, &display.rcMonitor, bounds) ||
            !EqualRect(&intersection, bounds)) return false;
    } else {
        if (pid || thread) return false;
        SetRect(bounds, 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    }
    Check check = { target, *bounds, false };
    BOOL all = EnumWindows(inspect, (LPARAM)&check);
    return target ? check.found && GetForegroundWindow() == target : all != FALSE;
}

// Scale once into a top-down private DIB. Do not request layered content,
// use PrintWindow, send messages, inspect other processes, or retain pixels.
bool loki_capture_read(bool game, uint64_t window, uint32_t pid, uint32_t thread,
                       uint8_t *pixels, size_t capacity, uint32_t *width, uint32_t *height) {
    HWND target = (HWND)(uintptr_t)window;
    RECT before, after;
    if (game != (target != NULL) || !pixels || !permitted(target, pid, thread, &before)) return false;
    int64_t sw = (int64_t)before.right - before.left;
    int64_t sh = (int64_t)before.bottom - before.top;
    if (sw < 32 || sh < 32 || sw > 32768 || sh > 32768) return false;
    int max_w = game ? 720 : 1440, max_h = game ? 480 : 1440;
    int w = (int)sw, h = (int)sh;
    if (w > max_w) { w = max_w; h = (int)(sh * w / sw); }
    if (h > max_h) { h = max_h; w = (int)(sw * h / sh); }
    size_t count = (size_t)w * h;
    if (w < 16 || h < 16 || count * 3 > capacity) return false;

    bool ok = false;
    HDC source = GetDC(target);
    if (!source) return false;
    HDC dest = CreateCompatibleDC(source);
    BITMAPINFO bmi = {0};
    bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    void *dib = NULL;
    HBITMAP bitmap = CreateDIBSection(source, &bmi, DIB_RGB_COLORS, &dib, NULL, 0);
    HGDIOBJ previous = NULL;
    if (!dest || !bitmap || !dib) goto done;
    memset(dib, 0, count * 4);
    previous = SelectObject(dest, bitmap);
    if (!previous || previous == HGDI_ERROR || !SetStretchBltMode(dest, HALFTONE) ||
        !SetBrushOrgEx(dest, 0, 0, NULL)) goto done;
    if (!permitted(target, pid, thread, &after) || !EqualRect(&before, &after)) goto done;
    if (!StretchBlt(dest, 0, 0, w, h, source, 0, 0, (int)sw, (int)sh, SRCCOPY) ||
        !GdiFlush() || !permitted(target, pid, thread, &after) || !EqualRect(&before, &after)) goto done;
    for (size_t i = 0; i < count; i++)
        memcpy(pixels + i * 3, (uint8_t *)dib + i * 4, 3);
    *width = (uint32_t)w;
    *height = (uint32_t)h;
    ok = true;
done:
    if (previous && previous != HGDI_ERROR) SelectObject(dest, previous);
    if (dib) SecureZeroMemory(dib, count * 4);
    if (bitmap) DeleteObject(bitmap);
    if (dest) DeleteDC(dest);
    ReleaseDC(target, source);
    return ok;
}

// WIC writes directly to the bounded memory supplied by Blood. Never start
// a file-backed encoder. A full stream is an error, not a truncated JPEG.
uint32_t loki_capture_jpeg(const uint8_t *pixels, size_t size, uint32_t w, uint32_t h,
                          uint32_t quality, uint8_t *out, size_t capacity) {
    if (!w || !h || w > 1440 || h > 1440 || size != (size_t)w * h * 3 ||
        !pixels || !out || !capacity || capacity > 780000 || quality > 100) return 0;
    HRESULT init = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(init) && init != RPC_E_CHANGED_MODE) return 0;
    IWICImagingFactory *factory = NULL;
    IWICStream *stream = NULL;
    IWICBitmapEncoder *encoder = NULL;
    IWICBitmapFrameEncode *frame = NULL;
    IPropertyBag2 *options = NULL;
    WICPixelFormatGUID format = GUID_WICPixelFormat24bppBGR;
    PROPBAG2 property = {0};
    VARIANT value = {0};
    LARGE_INTEGER offset = {0};
    ULARGE_INTEGER end = {0};
    uint32_t written = 0;
#define CHECK(call) do { if (FAILED(call)) goto done; } while (0)
    CHECK(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
                           &IID_IWICImagingFactory, (void **)&factory));
    CHECK(IWICImagingFactory_CreateStream(factory, &stream));
    CHECK(IWICStream_InitializeFromMemory(stream, out, (DWORD)capacity));
    CHECK(IWICImagingFactory_CreateEncoder(factory, &GUID_ContainerFormatJpeg, &GUID_VendorMicrosoft, &encoder));
    CHECK(IWICBitmapEncoder_Initialize(encoder, (IStream *)stream, WICBitmapEncoderNoCache));
    CHECK(IWICBitmapEncoder_CreateNewFrame(encoder, &frame, &options));
    if (!options) goto done;
    property.pstrName = L"ImageQuality";
    value.vt = VT_R4;
    value.fltVal = quality / 100.0f;
    CHECK(IPropertyBag2_Write(options, 1, &property, &value));
    CHECK(IWICBitmapFrameEncode_Initialize(frame, options));
    CHECK(IWICBitmapFrameEncode_SetSize(frame, w, h));
    CHECK(IWICBitmapFrameEncode_SetPixelFormat(frame, &format));
    if (!IsEqualGUID(&format, &GUID_WICPixelFormat24bppBGR)) goto done;
    CHECK(IWICBitmapFrameEncode_WritePixels(frame, h, w * 3, (UINT)size, (BYTE *)pixels));
    CHECK(IWICBitmapFrameEncode_Commit(frame));
    CHECK(IWICBitmapEncoder_Commit(encoder));
    CHECK(IWICStream_Seek(stream, offset, STREAM_SEEK_CUR, &end));
    if (end.QuadPart <= capacity) written = (uint32_t)end.QuadPart;
done:
    if (options) IPropertyBag2_Release(options);
    if (frame) IWICBitmapFrameEncode_Release(frame);
    if (encoder) IWICBitmapEncoder_Release(encoder);
    if (stream) IWICStream_Release(stream);
    if (factory) IWICImagingFactory_Release(factory);
    if (SUCCEEDED(init)) CoUninitialize();
    return written;
#undef CHECK
}
