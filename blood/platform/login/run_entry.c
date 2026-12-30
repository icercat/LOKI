// Current user, single value only. No process creation, command parser,
// registry path input, environment expansion, or non-transactional fallback.
#define WIN32_LEAN_AND_MEAN
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <ktmw32.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <wchar.h>

static const WCHAR run_key[] = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
static const WCHAR value_name[] = L"Loki Blood";
static const WCHAR filename[] = L"Loki-Blood.exe";
enum { CAP = 261, OFF = 0, MAIN = 1, PET = 2, CLASSIC = 3 };
enum { APPLIED = 0, CHANGED = 1, FAILED = 2 };
#define READ_ERROR UINT32_MAX
#define FOREIGN (UINT32_MAX - 1u)

// Restrict registration to this running local executable. Reject device
// prefixes, mapped drives, redirected files and ambiguous path spellings.
static DWORD image_path(WCHAR *path) {
    DWORD n = GetModuleFileNameW(NULL, path, CAP);
    if (n < 4 || n > CAP - 3 || path[1] != L':' || path[2] != L'\\') return 0;
    if (!((path[0] >= L'A' && path[0] <= L'Z') ||
          (path[0] >= L'a' && path[0] <= L'z'))) return 0;
    WCHAR root[] = {path[0], L':', L'\\', 0};
    if (GetDriveTypeW(root) != DRIVE_FIXED) return 0;
    const WCHAR *base = wcsrchr(path, L'\\');
    if (!base || CompareStringOrdinal(base + 1, -1, filename, -1, TRUE) != CSTR_EQUAL) return 0;
    for (DWORD i = 3; i < n; i++) {
        WCHAR c = path[i];
        if (c < 32 || (c >= 127 && c <= 159) || wcschr(L"\"%/:*?<>|", c)) return 0;
        if (c == L'\\' && wcschr(L"\\. ", path[i - 1])) return 0;
    }
    HANDLE file = CreateFileW(path, FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING,
        FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (file == INVALID_HANDLE_VALUE) return 0;
    BY_HANDLE_FILE_INFORMATION info;
    WCHAR final[CAP + 4];
    bool ok = GetFileInformationByHandle(file, &info) &&
        !(info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)) &&
        GetFinalPathNameByHandleW(file, final, ARRAYSIZE(final), FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) == n + 4 &&
        !wcsncmp(final, L"\\\\?\\", 4) &&
        CompareStringOrdinal(path, (int)n, final + 4, (int)n, TRUE) == CSTR_EQUAL;
    CloseHandle(file);
    return ok ? n : 0;
}

uint32_t loki_login_location(uint16_t *dst, size_t cap) {
    return dst && cap >= CAP ? image_path((WCHAR *)dst) : 0;
}

// A missing value is distinct from an empty, ill-typed or unreadable one.
// The length is in UTF-16 code units, excluding exactly one terminal NUL.
static uint32_t read_value(HKEY key, WCHAR *out) {
    DWORD bytes = CAP * sizeof(WCHAR), type = 0;
    LSTATUS status = RegQueryValueExW(key, value_name, NULL, &type, (BYTE *)out, &bytes);
    if (status == ERROR_FILE_NOT_FOUND) return 0;
    if (status == ERROR_MORE_DATA) return FOREIGN;
    if (status != ERROR_SUCCESS) return READ_ERROR;
    if (type != REG_SZ || bytes % sizeof(WCHAR) || bytes < 2 * sizeof(WCHAR)) return FOREIGN;
    DWORD n = bytes / sizeof(WCHAR) - 1;
    if (n >= CAP || out[n] != 0 || wmemchr(out, 0, n)) return FOREIGN;
    return n;
}

uint32_t loki_login_current(uint16_t *dst, size_t cap) {
    if (!dst || cap < CAP) return READ_ERROR;
    HKEY key;
    LSTATUS status = RegOpenKeyExW(HKEY_CURRENT_USER, run_key, 0, KEY_QUERY_VALUE, &key);
    if (status == ERROR_FILE_NOT_FOUND) return 0;
    if (status != ERROR_SUCCESS) return READ_ERROR;
    uint32_t result = read_value(key, (WCHAR *)dst);
    RegCloseKey(key);
    return result;
}

// No argument or path comes from the caller. Only three fixed spellings
// are written, and the exact previous spelling is required even for delete.
static DWORD entry(WCHAR *out, const WCHAR *image, DWORD n, uint32_t mode) {
    if (mode == OFF) return 0;
    const WCHAR *tail = mode == MAIN ? L"\"" :
                        mode == PET ? L"\" --pet" : L"\" --pet --pet-classic";
    DWORD suffix = (DWORD)wcslen(tail);
    if (1 + n + suffix >= CAP) return READ_ERROR;
    out[0] = L'"';
    memcpy(out + 1, image, n * sizeof(WCHAR));
    memcpy(out + 1 + n, tail, (suffix + 1) * sizeof(WCHAR));
    return 1 + n + suffix;
}

uint32_t loki_login_compare(uint32_t expected, uint32_t next) {
    if (expected > CLASSIC || next > CLASSIC || expected == next) return FAILED;
    WCHAR path[CAP], before[CAP], after[CAP], observed[CAP];
    DWORD n = image_path(path);
    if (!n) return FAILED;
    DWORD old_len = entry(before, path, n, expected);
    DWORD new_len = entry(after, path, n, next);
    if (old_len >= CAP || new_len >= CAP) return FAILED;

    HANDLE tx = CreateTransaction(NULL, NULL, 0, 0, 0, 0, NULL);
    if (tx == INVALID_HANDLE_VALUE) return FAILED;
    HKEY key = NULL;
    uint32_t result = FAILED;
    REGSAM rights = KEY_QUERY_VALUE | KEY_SET_VALUE;
    LSTATUS status = RegOpenKeyTransactedW(HKEY_CURRENT_USER, run_key, 0, rights, &key, tx, NULL);
    if (status == ERROR_FILE_NOT_FOUND && expected == OFF && next != OFF)
        status = RegCreateKeyTransactedW(HKEY_CURRENT_USER, run_key, 0, NULL,
            REG_OPTION_NON_VOLATILE, rights, NULL, &key, NULL, tx, NULL);
    if (status == ERROR_FILE_NOT_FOUND) result = CHANGED;
    if (status == ERROR_SUCCESS) {
        uint32_t seen = read_value(key, observed);
        if (seen == READ_ERROR) {
            result = FAILED;
        } else if (seen != old_len || (old_len && memcmp(observed, before, old_len * sizeof(WCHAR)))) {
            result = CHANGED;
        } else {
            status = next == OFF ? RegDeleteValueW(key, value_name) :
                RegSetValueExW(key, value_name, 0, REG_SZ, (const BYTE *)after,
                               (new_len + 1) * sizeof(WCHAR));
            if (status == ERROR_SUCCESS && read_value(key, observed) == new_len &&
                (!new_len || !memcmp(observed, after, new_len * sizeof(WCHAR)))) result = APPLIED;
        }
        RegCloseKey(key);
    }
    if (result == APPLIED && !CommitTransaction(tx)) result = FAILED;
    if (result != APPLIED) RollbackTransaction(tx);
    CloseHandle(tx);
    return result;
}
