/*++
Re-Route virtual cable ring buffers. See cable.h.
--*/

#include "cable.h"
#include "cableformat.h"

#define CABLE_POOLTAG       'cRrR'
#define RING_BYTES          (1u << 17)                                          // 131072 B = ~0.68 s
#define BYTES_PER_MS        (CABLE_SAMPLE_RATE * CABLE_BYTES_PER_FRAME / 1000)  // 192
#define PREFILL_BYTES       (10 * BYTES_PER_MS)                                 // start reading once 10 ms is queued
#define MAX_LATENCY_BYTES   (80 * BYTES_PER_MS)                                 // if the reader falls this far behind...
#define TARGET_BYTES        (20 * BYTES_PER_MS)                                 // ...skip ahead to leave this much queued

typedef struct _CABLE_RING
{
    KSPIN_LOCK  Lock;
    PUCHAR      Data;          // RING_BYTES, non-paged
    ULONGLONG   WritePos;      // total bytes ever written
    ULONGLONG   ReadPos;       // total bytes ever consumed
    BOOLEAN     Primed;        // reader has seen at least PREFILL_BYTES since the last underrun
} CABLE_RING;

static CABLE_RING g_Cables[REROUTE_MAX_CABLES];
static BOOLEAN    g_CablesReady = FALSE;

#pragma code_seg("PAGE")
NTSTATUS RerouteCablesInit()
{
    PAGED_CODE();
    for (ULONG i = 0; i < REROUTE_MAX_CABLES; i++)
    {
        KeInitializeSpinLock(&g_Cables[i].Lock);
        g_Cables[i].Data = (PUCHAR)ExAllocatePool2(POOL_FLAG_NON_PAGED, RING_BYTES, CABLE_POOLTAG);
        if (g_Cables[i].Data == NULL)
        {
            RerouteCablesFree();
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        g_Cables[i].WritePos = g_Cables[i].ReadPos = 0;
        g_Cables[i].Primed = FALSE;
    }
    g_CablesReady = TRUE;
    return STATUS_SUCCESS;
}

VOID RerouteCablesFree()
{
    PAGED_CODE();
    g_CablesReady = FALSE;
    for (ULONG i = 0; i < REROUTE_MAX_CABLES; i++)
    {
        if (g_Cables[i].Data != NULL)
        {
            ExFreePoolWithTag(g_Cables[i].Data, CABLE_POOLTAG);
            g_Cables[i].Data = NULL;
        }
    }
}

#pragma code_seg()
static VOID RingCopyIn(CABLE_RING * r, const UCHAR * src, ULONG bytes)
{
    ULONG off = (ULONG)(r->WritePos & (RING_BYTES - 1));
    ULONG first = min(bytes, RING_BYTES - off);
    RtlCopyMemory(r->Data + off, src, first);
    if (bytes > first) RtlCopyMemory(r->Data, src + first, bytes - first);
}

static VOID RingCopyOut(CABLE_RING * r, UCHAR * dst, ULONG bytes)
{
    ULONG off = (ULONG)(r->ReadPos & (RING_BYTES - 1));
    ULONG first = min(bytes, RING_BYTES - off);
    RtlCopyMemory(dst, r->Data + off, first);
    if (bytes > first) RtlCopyMemory(dst + first, r->Data, bytes - first);
}

VOID RerouteCableWrite(ULONG cable, const UCHAR * data, ULONG bytes)
{
    if (!g_CablesReady || cable >= REROUTE_MAX_CABLES || bytes == 0) return;
    CABLE_RING * r = &g_Cables[cable];
    // A single write larger than the ring keeps only its newest RING_BYTES.
    if (bytes > RING_BYTES) { data += bytes - RING_BYTES; bytes = RING_BYTES; }

    KIRQL irql;
    KeAcquireSpinLock(&r->Lock, &irql);
    RingCopyIn(r, data, bytes);
    r->WritePos += bytes;
    if (r->WritePos - r->ReadPos > RING_BYTES)
    {
        r->ReadPos = r->WritePos - RING_BYTES;   // overflow: drop the oldest audio
    }
    KeReleaseSpinLock(&r->Lock, irql);
}

VOID RerouteCableRead(ULONG cable, UCHAR * out, ULONG bytes)
{
    if (bytes == 0) return;
    if (!g_CablesReady || cable >= REROUTE_MAX_CABLES) { RtlZeroMemory(out, bytes); return; }
    CABLE_RING * r = &g_Cables[cable];

    KIRQL irql;
    KeAcquireSpinLock(&r->Lock, &irql);

    ULONGLONG avail = r->WritePos - r->ReadPos;
    if (avail > MAX_LATENCY_BYTES)
    {
        r->ReadPos = r->WritePos - TARGET_BYTES;       // reader fell behind (or writer burst): resync
        avail = TARGET_BYTES;
    }
    if (!r->Primed && avail >= PREFILL_BYTES) r->Primed = TRUE;

    if (r->Primed && avail >= bytes)
    {
        RingCopyOut(r, out, bytes);
        r->ReadPos += bytes;
    }
    else
    {
        if (r->Primed) r->Primed = FALSE;              // underrun: re-prime before resuming
        RtlZeroMemory(out, bytes);
    }

    KeReleaseSpinLock(&r->Lock, irql);
}
