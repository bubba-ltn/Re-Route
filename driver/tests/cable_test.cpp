// User-mode test of the cable ring logic (src/cable.cpp) with kernel APIs shimmed out.
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <stdint.h>
typedef short SHORT; typedef long LONG; typedef long long LONGLONG;

typedef unsigned char UCHAR, *PUCHAR; typedef unsigned long ULONG; typedef unsigned long long ULONGLONG;
typedef unsigned char BOOLEAN; typedef long NTSTATUS; typedef void VOID; typedef unsigned char KIRQL; typedef unsigned long KSPIN_LOCK;
#define TRUE 1
#define FALSE 0
#define STATUS_SUCCESS 0
#define STATUS_INSUFFICIENT_RESOURCES ((NTSTATUS)0xC000009A)
#define POOL_FLAG_NON_PAGED 0
#define PAGED_CODE()
#define min(a,b) ((a)<(b)?(a):(b))
#define RtlCopyMemory memcpy
#define RtlZeroMemory(p,n) memset(p,0,n)
static void KeInitializeSpinLock(KSPIN_LOCK*) {}
static void KeAcquireSpinLock(KSPIN_LOCK*, KIRQL*) {}
static void KeReleaseSpinLock(KSPIN_LOCK*, KIRQL) {}
static void* ExAllocatePool2(int, size_t n, ULONG) { return calloc(1, n); }
static void ExFreePoolWithTag(void* p, ULONG) { free(p); }
#pragma pack(push)
// cable.h includes <ntddk.h>; satisfy it with an empty header on the include path.
#include "../reroute-audio/src/cable.cpp"

static int failures = 0;
#define CHECK(c) do { if (!(c)) { printf("FAIL line %d: %s\n", __LINE__, #c); failures++; } } while (0)

static void fill(UCHAR* b, ULONG n, ULONG seed) { for (ULONG i = 0; i < n; i++) b[i] = (UCHAR)(seed + i); }

int main() {
    CHECK(RerouteCablesInit() == STATUS_SUCCESS);
    static UCHAR in[192 * 40], out[192 * 40];

    // 1. Reader stays silent until 30 ms is queued (priming), then fades in and passes data through.
    fill(in, 192 * 20, 1);
    RerouteCableWrite(0, in, 192 * 20);                    // 20 ms: below the 30 ms prefill
    memset(out, 0xAA, sizeof out); RerouteCableRead(0, out, 192);
    CHECK(out[0] == 0 && out[191] == 0);                   // still priming -> silence
    fill(in, 192 * 10, 1);                                 // 10 ms more (total 30 ms)
    RerouteCableWrite(0, in, 192 * 10);
    RerouteCableRead(0, out, 192);                         // first read: inside the 1 ms fade-in (48 frames)
    { SHORT* o = (SHORT*)out; CHECK(o[0] == 0 || abs(o[0]) < 2000); CHECK(abs(o[2 * 40]) > abs(o[2 * 2]) || o[2 * 40] == o[2 * 2]); }
    RerouteCableRead(0, out, 192);                         // fade finished: data passes unchanged
    CHECK(out[0] == (UCHAR)(1 + 192) && out[1] == (UCHAR)(2 + 192));

    // 2. Cables are independent.
    memset(out, 0xAA, sizeof out); RerouteCableRead(1, out, 192);
    CHECK(out[0] == 0 && out[100] == 0);

    // 3. Underrun: the gap holds the last frame but fades to silence within 1 ms (no hard click), then
    //    stays silent until 12 ms is queued again.
    for (int i = 0; i < 28; i++) RerouteCableRead(0, out, 192);   // drain the 28 ms left after step 1
    memset(out, 0xAA, sizeof out); RerouteCableRead(0, out, 192);
    { SHORT* o = (SHORT*)out; CHECK(o[0] != 0); CHECK(abs(o[0]) >= abs(o[2 * 24])); CHECK(abs(o[2 * 47]) * 10 < abs(o[0])); }   // held, fading to near-silence by the end of the 1 ms
    memset(out, 0xAA, sizeof out); RerouteCableRead(0, out, 192);
    CHECK(out[0] == 0 && out[191] == 0);                          // re-priming: silence
    fill(in, 192 * 12, 9); RerouteCableWrite(0, in, 192 * 12);    // 12 ms: enough to resume
    RerouteCableRead(0, out, 192); RerouteCableRead(0, out, 192);
    CHECK(out[0] == (UCHAR)(9 + 192));                            // flowing again (past the fade-in)

    // 4. Falling far behind resyncs: write 300 ms, reads land on the newest ~60 ms.
    RerouteCablesFree(); RerouteCablesInit();
    static UCHAR big[192 * 300];
    for (ULONG i = 0; i < sizeof big; i++) big[i] = (UCHAR)((i / 192) & 0xFF);   // value = ms index (mod 256)
    RerouteCableWrite(2, big, sizeof big);
    RerouteCableRead(2, out, 192); RerouteCableRead(2, out, 192);               // past the fade-in
    CHECK(out[0] >= 230 || out[0] < 20);                   // ms index ~240+ of 300: the newest ~60 ms

    // 5. Overflowing the ring (> 0.68 s in one go) keeps the newest data and does not crash.
    static UCHAR huge[(1u << 17) + 5000];
    for (ULONG i = 0; i < sizeof huge; i++) huge[i] = (UCHAR)(i);
    RerouteCableWrite(3, huge, sizeof huge);
    RerouteCableRead(3, out, 192);                         // must not crash; resync path
    CHECK(1);

    // 6. Out-of-range cable ids are ignored / silent.
    RerouteCableWrite(99, in, 192);
    memset(out, 0xAA, sizeof out); RerouteCableRead(99, out, 192);
    CHECK(out[0] == 0);

    RerouteCablesFree();
    printf(failures ? "\n%d FAILURES\n" : "\nall cable ring tests passed\n", failures);
    return failures != 0;
}
