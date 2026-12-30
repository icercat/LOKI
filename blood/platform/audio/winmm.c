// A single push-to-talk or playback stream. WinMM gets a stable private
// buffer and never a pointer into Blood. All exported operations serialize
// on gate. The worker never takes gate, so a cancel can join it immediately.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <mmsystem.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>

enum { MIC_BYTES = 16000 * 2 * 60, MAX_AUDIO = 16 * 1024 * 1024 };
static SRWLOCK gate = SRWLOCK_INIT;
static struct {
    HANDLE signal, worker;
    HWAVEIN input;
    HWAVEOUT output;
    WAVEHDR buffer;
    ULONGLONG deadline;
    bool recording;
    bool prepared;
    bool failed;
} stream;

static void CALLBACK input_done(HWAVEIN device, UINT msg, DWORD_PTR signal,
                                DWORD_PTR a, DWORD_PTR b) {
    if (msg == WIM_DATA) SetEvent((HANDLE)signal);
}

static void CALLBACK output_done(HWAVEOUT device, UINT msg, DWORD_PTR signal,
                                 DWORD_PTR a, DWORD_PTR b) {
    if (msg == WOM_DONE) SetEvent((HANDLE)signal);
}

static void wipe(void) {
    if (stream.buffer.lpData) {
        SecureZeroMemory(stream.buffer.lpData, stream.buffer.dwBufferLength);
        HeapFree(GetProcessHeap(), 0, stream.buffer.lpData);
        stream.buffer.lpData = NULL;
    }
}

// Run outside WinMM callbacks. On early release, stop returns the partially
// filled buffer. Reset also returns any still-queued buffer before unprepare.
static void release_device(void) {
    WAVEHDR *h = &stream.buffer;
    if (stream.input) {
        if (waveInStop(stream.input) != MMSYSERR_NOERROR) stream.failed = true;
        if (waveInReset(stream.input) != MMSYSERR_NOERROR) stream.failed = true;
        if (stream.prepared && !waveInUnprepareHeader(stream.input, h, sizeof(*h)))
            stream.prepared = false;
        if (!stream.prepared && !waveInClose(stream.input)) stream.input = NULL;
    }
    if (stream.output) {
        if (waveOutReset(stream.output) != MMSYSERR_NOERROR) stream.failed = true;
        if (stream.prepared && !waveOutUnprepareHeader(stream.output, h, sizeof(*h)))
            stream.prepared = false;
        if (!stream.prepared && !waveOutClose(stream.output)) stream.output = NULL;
    }
    if (stream.input || stream.output || stream.prepared) stream.failed = true;
    if (!stream.prepared && (!stream.recording || stream.failed)) wipe();
}

static DWORD WINAPI drain(void *unused) {
    ULONGLONG now = GetTickCount64();
    DWORD wait = stream.deadline > now ? (DWORD)(stream.deadline - now) : 0;
    if (WaitForSingleObject(stream.signal, wait) == WAIT_FAILED) stream.failed = true;
    release_device();
    return 0;
}

// Join before accessing fields the worker writes. A null dst always drops
// the capture. No byte becomes visible to Blood until an explicit finish.
static uint32_t end_stream(uint8_t *dst, size_t capacity) {
    if (!stream.signal) return 0;
    if (stream.worker) {
        SetEvent(stream.signal);
        if (WaitForSingleObject(stream.worker, INFINITE) != WAIT_OBJECT_0) return UINT32_MAX;
        CloseHandle(stream.worker);
        stream.worker = NULL;
    }
    if (stream.input || stream.output) release_device();
    // Never hand a driver-owned buffer back to the heap on a driver error.
    if (stream.prepared || stream.input || stream.output) return UINT32_MAX;
    uint32_t n = stream.buffer.dwBytesRecorded;
    if (stream.failed || n > stream.buffer.dwBufferLength || (dst && n > capacity))
        n = UINT32_MAX;
    else if (dst && n && stream.buffer.lpData)
        memcpy(dst, stream.buffer.lpData, n);
    wipe();
    CloseHandle(stream.signal);
    memset(&stream, 0, sizeof(stream));
    return n;
}

static uint32_t begin_stream(const uint8_t *src, size_t len, WAVEFORMATEX fmt) {
    if (stream.recording) return 1;
    end_stream(NULL, 0);
    if (stream.signal) return 1;
    stream.signal = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!stream.signal) return 1;
    stream.recording = src == NULL;
    WAVEHDR *h = &stream.buffer;
    h->dwBufferLength = (DWORD)len;
    h->lpData = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, len);
    if (!h->lpData) goto fail;
    if (src) {
        memcpy(h->lpData, src, len);
        if (waveOutOpen(&stream.output, WAVE_MAPPER, &fmt, (DWORD_PTR)output_done,
                        (DWORD_PTR)stream.signal, CALLBACK_FUNCTION)) goto fail;
        if (waveOutPrepareHeader(stream.output, h, sizeof(*h))) goto fail;
        stream.prepared = true;
        stream.deadline = GetTickCount64() + 5000 + len * 1000 / fmt.nAvgBytesPerSec;
        if (waveOutWrite(stream.output, h, sizeof(*h))) goto fail;
    } else {
        if (waveInOpen(&stream.input, WAVE_MAPPER, &fmt, (DWORD_PTR)input_done,
                       (DWORD_PTR)stream.signal, CALLBACK_FUNCTION)) goto fail;
        if (waveInPrepareHeader(stream.input, h, sizeof(*h))) goto fail;
        stream.prepared = true;
        if (waveInAddBuffer(stream.input, h, sizeof(*h))) goto fail;
        stream.deadline = GetTickCount64() + 60000;
        if (waveInStart(stream.input)) goto fail;
    }
    stream.worker = CreateThread(NULL, 0, drain, NULL, 0, NULL);
    if (stream.worker) return 0;
fail:
    end_stream(NULL, 0);
    return 1;
}

uint32_t loki_audio_play(const uint8_t *src, size_t len, uint32_t rate,
                         uint16_t channels, uint16_t bits, uint16_t encoding) {
    if (!src || !len || len > MAX_AUDIO || rate < 8000 || rate > 192000 ||
        !channels || channels > 2 || !bits || bits > 32 || bits % 8 ||
        !(encoding == WAVE_FORMAT_PCM || (encoding == 3 && bits == 32))) return 1;
    WORD align = (WORD)(channels * (bits / 8));
    if (len % align) return 1;
    WAVEFORMATEX fmt = { encoding, channels, rate, rate * align, align, bits, 0 };
    AcquireSRWLockExclusive(&gate);
    uint32_t rc = begin_stream(src, len, fmt);
    ReleaseSRWLockExclusive(&gate);
    return rc;
}

void loki_audio_stop(void) {
    AcquireSRWLockExclusive(&gate);
    if (!stream.recording) end_stream(NULL, 0);
    ReleaseSRWLockExclusive(&gate);
}

uint32_t loki_audio_start(void) {
    WAVEFORMATEX fmt = { WAVE_FORMAT_PCM, 1, 16000, 32000, 2, 16, 0 };
    AcquireSRWLockExclusive(&gate);
    uint32_t rc = begin_stream(NULL, MIC_BYTES, fmt);
    ReleaseSRWLockExclusive(&gate);
    return rc;
}

bool loki_audio_ready(void) {
    AcquireSRWLockExclusive(&gate);
    bool ready = stream.recording && stream.worker &&
                 WaitForSingleObject(stream.worker, 0) == WAIT_OBJECT_0;
    ReleaseSRWLockExclusive(&gate);
    return ready;
}

uint32_t loki_audio_finish(uint8_t *dst, size_t capacity) {
    AcquireSRWLockExclusive(&gate);
    uint32_t n = stream.recording ? end_stream(dst, capacity) : UINT32_MAX;
    ReleaseSRWLockExclusive(&gate);
    return n;
}

void loki_audio_discard(void) {
    AcquireSRWLockExclusive(&gate);
    if (stream.recording) end_stream(NULL, 0);
    ReleaseSRWLockExclusive(&gate);
}
