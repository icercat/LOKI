// Local UI effects only. There is no command line, generic URI opener,
// persisted selection, message hook, or callback into Blood.
#define WIN32_LEAN_AND_MEAN
#define COBJMACROS
#include <windows.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <shellapi.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <wchar.h>

enum { PATH_CAP = 16384, FAILED_DIALOG = -1, NOT_LOCAL = -2, TOO_LARGE = -3, NO_OWNER = -4 };
static _Thread_local bool showing;

// Blood window keys are opaque, never HWNDs. Only use the currently active
// regular Blood window on the calling GUI thread, never the overlay or a
// window from another application.
static HWND owner(void) {
    HWND w = GetActiveWindow();
    DWORD pid = 0;
    WCHAR name[64];
    if (!w || GetWindowThreadProcessId(w, &pid) != GetCurrentThreadId() ||
        pid != GetCurrentProcessId() || !IsWindowVisible(w) ||
        (GetWindowLongPtrW(w, GWL_EXSTYLE) & WS_EX_NOACTIVATE) ||
        !GetClassNameW(w, name, ARRAYSIZE(name)) || wcscmp(name, L"BloodUiWindowClass"))
        return NULL;
    return w;
}

static bool component(const WCHAR *name, size_t size) {
    if (!size || size > 255 || name[size-1] == L'.' || name[size-1] == L' ') return false;
    for (size_t j = 0; j < size; ++j)
        if (name[j] < 32 || wcschr(L":/<>\"|?*", name[j])) return false;
    return true;
}

// Only existing drive-qualified filesystem objects. Check each component
// before traversing it. Pin the final object and verify the resolved name.
// The handle grants metadata access only, never permission to read contents.
static HANDLE local_object(WCHAR *path, bool file, int32_t *problem) {
    *problem = NOT_LOCAL;
    size_t len = wcsnlen(path, PATH_CAP + 1);
    if (len < 4 || len > PATH_CAP || path[1] != L':' || path[2] != L'\\' ||
        !((path[0] >= L'A' && path[0] <= L'Z') || (path[0] >= L'a' && path[0] <= L'z')))
        return INVALID_HANDLE_VALUE;
    WCHAR volume[] = {path[0], L':', L'\\', 0};
    UINT drive = GetDriveTypeW(volume);
    if (drive != DRIVE_FIXED && drive != DRIVE_REMOVABLE) return INVALID_HANDLE_VALUE;
    size_t start = 3;
    for (size_t i = 3; i <= len; ++i) {
        if (path[i] && path[i] != L'\\') continue;
        if (!component(path + start, i - start)) return INVALID_HANDLE_VALUE;
        WCHAR saved = path[i];
        path[i] = 0;
        DWORD attr = GetFileAttributesW(path);
        path[i] = saved;
        if (attr == INVALID_FILE_ATTRIBUTES ||
            (attr & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_OFFLINE)) ||
            (!(attr & FILE_ATTRIBUTE_DIRECTORY) != (file && i == len)))
            return INVALID_HANDLE_VALUE;
        start = i + 1;
    }
    HANDLE h = CreateFileW(path, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE,
                           NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (h == INVALID_HANDLE_VALUE) return h;
    BY_HANDLE_FILE_INFORMATION info;
    if (!GetFileInformationByHandle(h, &info) || GetFileType(h) != FILE_TYPE_DISK ||
        (info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_OFFLINE)) ||
        (!(info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != file) ||
        (file && info.nNumberOfLinks != 1)) goto refused;
    if (file && (info.nFileSizeHigh != 0 || info.nFileSizeLow > 1048576)) {
        *problem = TOO_LARGE;
        goto refused;
    }
    WCHAR final[PATH_CAP + 5];
    DWORD count = GetFinalPathNameByHandleW(h, final, ARRAYSIZE(final), FILE_NAME_NORMALIZED | VOLUME_NAME_DOS);
    if (count != len + 4 || wcsncmp(final, L"\\\\?\\", 4) ||
        CompareStringOrdinal(final + 4, -1, path, -1, TRUE) != CSTR_EQUAL) goto refused;
    return h;
refused:
    CloseHandle(h);
    return INVALID_HANDLE_VALUE;
}

static int32_t choose(bool file, uint8_t *out, size_t cap) {
    HWND parent = owner();
    if (!parent || showing) return NO_OWNER;
    if (!out || cap == 0 || cap > PATH_CAP) return FAILED_DIALOG;
    HRESULT init = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    if (FAILED(init)) return FAILED_DIALOG;
    showing = true;
    int32_t result = FAILED_DIALOG;
    IFileOpenDialog *dialog = NULL;
    IShellItem *item = NULL;
    PWSTR path = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER,
                                  &IID_IFileOpenDialog, (void **)&dialog);
    if (FAILED(hr)) goto done;
    FILEOPENDIALOGOPTIONS flags = 0;
    if (FAILED(IFileOpenDialog_GetOptions(dialog, &flags))) goto done;
    flags &= ~(FOS_ALLOWMULTISELECT | FOS_PICKFOLDERS | FOS_FILEMUSTEXIST | FOS_ALLNONSTORAGEITEMS);
    flags |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR |
             FOS_DONTADDTORECENT | FOS_NODEREFERENCELINKS | FOS_OKBUTTONNEEDSINTERACTION;
    flags |= file ? FOS_FILEMUSTEXIST : FOS_PICKFOLDERS;
    if (FAILED(IFileOpenDialog_SetOptions(dialog, flags))) goto done;
    if (file) {
        const COMDLG_FILTERSPEC types[] = {
            {L"記憶檔案 (*.txt; *.md; *.json)", L"*.txt;*.md;*.json"}
        };
        if (FAILED(IFileOpenDialog_SetFileTypes(dialog, ARRAYSIZE(types), types))) goto done;
    }
    if (FAILED(IFileOpenDialog_SetTitle(dialog, file ? L"選擇要匯入的記憶檔案" : L"選擇資料夾"))) goto done;
    hr = IFileOpenDialog_Show(dialog, parent);
    if (hr == HRESULT_FROM_WIN32(ERROR_CANCELLED)) { result = 0; goto done; }
    if (FAILED(hr) || FAILED(IFileOpenDialog_GetResult(dialog, &item))) goto done;
    SFGAOF attributes;
    if (FAILED(IShellItem_GetAttributes(item, SFGAO_FILESYSTEM | SFGAO_LINK, &attributes)) ||
        !(attributes & SFGAO_FILESYSTEM) || (attributes & SFGAO_LINK) ||
        FAILED(IShellItem_GetDisplayName(item, SIGDN_FILESYSPATH, &path))) {
        result = NOT_LOCAL;
        goto done;
    }
    HANDLE h = local_object(path, file, &result);
    if (h == INVALID_HANDLE_VALUE) goto done;
    CloseHandle(h);
    int n = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, path, (int)wcslen(path),
                                (char *)out, (int)cap, NULL, NULL);
    result = n > 0 ? n : FAILED_DIALOG;
done:
    if (path) CoTaskMemFree(path);
    if (item) IShellItem_Release(item);
    if (dialog) IFileOpenDialog_Release(dialog);
    CoUninitialize();
    showing = false;
    return result;
}

int32_t loki_dialog_folder(uint8_t *out, size_t cap) { return choose(false, out, cap); }
int32_t loki_dialog_memory(uint8_t *out, size_t cap) { return choose(true, out, cap); }

bool loki_dialog_profile(const uint8_t *input, size_t size) {
    HWND parent = owner();
    if (!parent || showing || !input || !size || size > PATH_CAP || memchr(input, 0, size)) return false;
    WCHAR path[PATH_CAP + 1];
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)input, (int)size,
                                path, PATH_CAP);
    if (n <= 0) return false;
    path[n] = 0;
    int32_t problem;
    HANDLE h = local_object(path, false, &problem);
    if (h == INVALID_HANDLE_VALUE) return false;
    bool opened = false;
    HRESULT init = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    if (SUCCEEDED(init)) {
        showing = true;
        PIDLIST_ABSOLUTE pidl = NULL;
        SFGAOF attr = 0;
        const SFGAOF required = SFGAO_FILESYSTEM | SFGAO_FOLDER;
        if (SUCCEEDED(SHParseDisplayName(path, NULL, &pidl, required | SFGAO_LINK, &attr)) &&
            (attr & required) == required && !(attr & SFGAO_LINK)) {
            SHELLEXECUTEINFOW open = {0};
            open.cbSize = sizeof(open);
            open.fMask = SEE_MASK_IDLIST | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC;
            open.hwnd = parent;
            open.lpVerb = L"open";
            open.lpIDList = (void *)pidl;
            open.nShow = SW_SHOWNORMAL;
            opened = ShellExecuteExW(&open) != FALSE;
        }
        if (pidl) CoTaskMemFree((void *)pidl);
        CoUninitialize();
        showing = false;
    }
    CloseHandle(h);
    return opened;
}
