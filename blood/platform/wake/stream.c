// Client-only standby microphone. The controller calls open solely from an
// explicit local button press and closes it before foreground dictation.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <mmsystem.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>

enum { BLOCK_BYTES = 320 * 2, QUEUE = 24 };
typedef struct {
    WAVEHDR header;
    unsigned char bytes[BLOCK_BYTES];
    DWORD stamp;
    volatile LONG done;
    bool prepared;
} Block;

static SRWLOCK lock = SRWLOCK_INIT;
static HWAVEIN input;
static Block blocks[QUEUE];
static unsigned head;
static DWORD last_block;
static bool running;

// WinMM owns these static buffers until reset/unprepare. This callback never
// calls Blood, allocates, takes the controller lock or calls waveIn functions.
static void CALLBACK returned(HWAVEIN device, UINT message, DWORD_PTR instance,
                              DWORD_PTR first, DWORD_PTR second) {
    (void)device; (void)instance; (void)second;
    if (message != WIM_DATA || !first) return;
    WAVEHDR *header = (WAVEHDR *)first;
    Block *block = (Block *)header->dwUser;
    block->stamp = timeGetTime();
    InterlockedExchange(&block->done, 1);
}

static bool close_locked(void) {
    running = false;
    if (!input) return true;
    waveInStop(input);
    waveInReset(input);
    bool taken = false;
    for (unsigned i = 0; i < QUEUE; ++i) {
        Block *b = &blocks[i];
        if (b->prepared) {
            if (waveInUnprepareHeader(input, &b->header, sizeof(WAVEHDR))) {
                taken = true;
                continue;
            }
            b->prepared = false;
        }
        SecureZeroMemory(b->bytes, BLOCK_BYTES);
    }
    // Never release or reuse a buffer still held by a failing driver.
    if (taken || waveInClose(input) != MMSYSERR_NOERROR) return false;
    input = NULL;
    SecureZeroMemory(blocks, sizeof(blocks));
    head = 0;
    last_block = 0;
    return true;
}

bool loki_wake_close(void) {
    AcquireSRWLockExclusive(&lock);
    bool ok = close_locked();
    ReleaseSRWLockExclusive(&lock);
    return ok;
}

static bool queue_block(Block *b) {
    b->header.dwBytesRecorded = 0;
    InterlockedExchange(&b->done, 0);
    return waveInAddBuffer(input, &b->header, sizeof(WAVEHDR)) == MMSYSERR_NOERROR;
}

bool loki_wake_open(void) {
    WAVEFORMATEX format = { WAVE_FORMAT_PCM, 1, 16000, 32000, 2, 16, 0 };
    bool ok = false;
    AcquireSRWLockExclusive(&lock);
    if (input) goto end;
    HWAVEIN opened = NULL;
    if (waveInOpen(&opened, WAVE_MAPPER, &format, (DWORD_PTR)returned, 0,
                   CALLBACK_FUNCTION) != MMSYSERR_NOERROR) goto end;
    input = opened;
    for (unsigned i = 0; i < QUEUE; ++i) {
        Block *b = &blocks[i];
        b->header.lpData = (LPSTR)b->bytes;
        b->header.dwBufferLength = BLOCK_BYTES;
        b->header.dwUser = (DWORD_PTR)b;
        if (waveInPrepareHeader(input, &b->header, sizeof(WAVEHDR))) goto fail;
        b->prepared = true;
        if (!queue_block(b)) goto fail;
    }
    if (waveInStart(input) != MMSYSERR_NOERROR) goto fail;
    last_block = timeGetTime();
    running = true;
    ok = true;
    goto end;
fail:
    close_locked();
end:
    ReleaseSRWLockExclusive(&lock);
    return ok;
}

uint32_t loki_wake_read(uint8_t *pcm, size_t capacity) {
    if (!pcm || capacity != BLOCK_BYTES) return UINT32_MAX;
    AcquireSRWLockExclusive(&lock);
    uint32_t result = UINT32_MAX;
    if (!running || !input) goto end;
    Block *b = &blocks[head];
    if (!InterlockedCompareExchange(&b->done, 0, 0)) {
        if (timeGetTime() - last_block <= 1500) result = 0;
        goto end;
    }
    // A full queue means the UI was stalled. Do not stitch old audio to a
    // new phrase. Unsigned time differences also cover the 32-bit clock wrap.
    Block *tail = &blocks[(head + QUEUE - 1) % QUEUE];
    DWORD age = timeGetTime() - b->stamp;
    if (age > 600 || InterlockedCompareExchange(&tail->done, 0, 0) ||
        b->header.dwBytesRecorded != BLOCK_BYTES) goto end;
    last_block = b->stamp;
    memcpy(pcm, b->bytes, BLOCK_BYTES);
    SecureZeroMemory(b->bytes, BLOCK_BYTES);
    if (!queue_block(b)) {
        SecureZeroMemory(pcm, BLOCK_BYTES);
        goto end;
    }
    head = (head + 1) % QUEUE;
    result = age + 1;
end:
    ReleaseSRWLockExclusive(&lock);
    return result;
}

// Lexical resolution only, with no file open. Reject UNC, device paths and
// mapped drives before Blood inspects any directory or opens its fixed file.
uint32_t loki_wake_folder(const uint8_t *root, size_t len, uint8_t *dst, size_t cap) {
    if (!root || !len || len > 2048 || !dst || !cap || cap > 8192 ||
        memchr(root, 0, len) || root[0] == '/' || root[0] == '\\') return 0;
    WCHAR path[2049], absolute[4096];
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)root,
                                (int)len, path, 2048);
    if (n <= 0) return 0;
    path[n] = 0;
    DWORD size = GetFullPathNameW(path, 4096, absolute, NULL);
    if (size < 4 || size >= 4096 || absolute[1] != L':' || absolute[2] != L'\\' ||
        !((absolute[0] >= L'A' && absolute[0] <= L'Z') ||
          (absolute[0] >= L'a' && absolute[0] <= L'z'))) return 0;
    WCHAR drive[] = {absolute[0], L':', L'\\', 0};
    if (GetDriveTypeW(drive) != DRIVE_FIXED) return 0;
    int bytes = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, absolute, (int)size,
                                    (char *)dst, (int)cap, NULL, NULL);
    return bytes > 0 ? (uint32_t)bytes : 0;
}
