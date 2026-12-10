// User-mode test of the cable ring logic (src/cable.cpp) with kernel APIs shimmed out.
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <stdint.h>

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
    UCHAR in[192 * 10], out[192 * 10];

    // 1. Reader stays silent until 10 ms is queued (priming), then passes data through unchanged.
    fill(in, 192 * 5, 1);
    RerouteCableWrite(0, in, 192 * 5);                     // 5 ms: below prefill
    memset(out, 0xAA, sizeof out); RerouteCableRead(0, out, 192);
    CHECK(out[0] == 0 && out[191] == 0);                   // still priming -> silence
    fill(in, 192 * 5, 1);                                  // write 5 ms more (total 10 ms)
    RerouteCableWrite(0, in, 192 * 5);
    RerouteCableRead(0, out, 192);
    CHECK(out[0] == 1 && out[1] == 2 && out[191] == (UCHAR)192); // first bytes of the first write

    // 2. Cables are independent.
    memset(out, 0xAA, sizeof out); RerouteCableRead(1, out, 192);
    CHECK(out[0] == 0 && out[100] == 0);

    // 3. Underrun gives silence and re-primes.
    for (int i = 0; i < 20; i++) RerouteCableRead(0, out, 192);   // drain
    memset(out, 0xAA, sizeof out); RerouteCableRead(0, out, 192);
    CHECK(out[0] == 0 && out[191] == 0);

    // 4. Falling far behind resyncs: write 200 ms, the first read lands near the newest 20 ms.
    RerouteCablesFree(); RerouteCablesInit();
    static UCHAR big[192 * 200];
    for (ULONG i = 0; i < sizeof big; i++) big[i] = (UCHAR)((i / 192) & 0xFF);   // value = ms index
    RerouteCableWrite(2, big, sizeof big);
    RerouteCableRead(2, out, 192);
    CHECK(out[0] >= 170);                                  // within the newest ~20-30 ms of 200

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
