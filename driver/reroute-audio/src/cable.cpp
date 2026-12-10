/*++
Re-Route virtual cable ring buffers. See cable.h.
--*/

#include "cable.h"
#include "cableformat.h"

#define CABLE_POOLTAG       'cRrR'
#define RING_BYTES          (1u << 17)                                          // 131072 B = ~0.68 s
#define BYTES_PER_MS        (CABLE_SAMPLE_RATE * CABLE_BYTES_PER_FRAME / 1000)  // 192
#define PREFILL_BYTES       (30 * BYTES_PER_MS)                                 // first read waits until 30 ms is queued (absorbs timer jitter)
#define REPRIME_BYTES       (12 * BYTES_PER_MS)                                 // after an underrun, resume once 12 ms is queued again
#define MAX_LATENCY_BYTES   (200 * BYTES_PER_MS)                                // if the reader falls this far behind...
#define TARGET_BYTES        (60 * BYTES_PER_MS)                                 // ...skip ahead to leave this much queued
#define FADE_FRAMES         48                                                  // 1 ms fades at every start/stop so a dropout is a soft dip, not a click
#define FRAME_BYTES         CABLE_BYTES_PER_FRAME

typedef struct _CABLE_RING
{
    KSPIN_LOCK  Lock;
    PUCHAR      Data;          // RING_BYTES, non-paged
    ULONGLONG   WritePos;      // total bytes ever written
    ULONGLONG   ReadPos;       // total bytes ever consumed
    BOOLEAN     Primed;        // reader has seen enough queued audio since the last underrun
    BOOLEAN     Started;       // reader has been primed at least once (later re-primes use the smaller threshold)
    UCHAR       Last[CABLE_BYTES_PER_FRAME];   // last frame handed to the reader, repeated (fading out) to cover a short underrun
    ULONG       FadeIn;        // frames still to fade in after resuming from an underrun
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
        g_Cables[i].Started = FALSE;
        RtlZeroMemory(g_Cables[i].Last, sizeof(g_Cables[i].Last));
        g_Cables[i].FadeIn = 0;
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

// Multiply `frames` interleaved 16-bit stereo frames by a linear gain going from g0 to g1 (Q15, 0..32768).
static VOID RampGain(UCHAR * buf, ULONG frames, LONG g0, LONG g1)
{
    SHORT * s = (SHORT *)buf;
    for (ULONG f = 0; f < frames; f++)
    {
        LONG g = g0 + (LONG)(((LONGLONG)(g1 - g0) * f) / (frames ? frames : 1));
        for (ULONG c = 0; c < CABLE_CHANNELS; c++) s[f * CABLE_CHANNELS + c] = (SHORT)(((LONG)s[f * CABLE_CHANNELS + c] * g) >> 15);
    }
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
        r->ReadPos = r->WritePos - TARGET_BYTES;       // reader fell far behind (or the writer burst): resync
        avail = TARGET_BYTES;
    }
    if (!r->Primed && avail >= (r->Started ? REPRIME_BYTES : PREFILL_BYTES))
    {
        r->Primed = TRUE;
        r->FadeIn = FADE_FRAMES;                       // start (or restart) with a short fade-in
    }

    if (r->Primed)
    {
        // Hand over whole frames. If the ring runs dry mid-read, cover the gap by repeating the last frame
        // (far less audible than a hard drop to zero) and go back to priming.
        ULONG take = (avail >= bytes) ? bytes : (ULONG)(avail & ~(ULONGLONG)(FRAME_BYTES - 1));
        if (take > 0)
        {
            RingCopyOut(r, out, take);
            r->ReadPos += take;
            RtlCopyMemory(r->Last, out + take - FRAME_BYTES, FRAME_BYTES);
            if (r->FadeIn > 0)
            {
                ULONG fr = min(take / FRAME_BYTES, r->FadeIn);
                LONG g0 = (LONG)(((FADE_FRAMES - r->FadeIn) * 32768) / FADE_FRAMES);
                LONG g1 = (LONG)(((FADE_FRAMES - r->FadeIn + fr) * 32768) / FADE_FRAMES);
                RampGain(out, fr, g0, g1);
                r->FadeIn -= fr;
            }
        }
        if (take < bytes)
        {
            // Cover the gap by holding the last frame, fading to silence over 1 ms.
            ULONG holdFrames = (bytes - take) / FRAME_BYTES;
            for (ULONG o = 0; o < holdFrames; o++) RtlCopyMemory(out + take + o * FRAME_BYTES, r->Last, FRAME_BYTES);
            RampGain(out + take, min(holdFrames, (ULONG)FADE_FRAMES), 32768, 0);
            if (holdFrames > FADE_FRAMES) RtlZeroMemory(out + take + FADE_FRAMES * FRAME_BYTES, (holdFrames - FADE_FRAMES) * FRAME_BYTES);
            for (ULONG o = take + holdFrames * FRAME_BYTES; o < bytes; o++) out[o] = 0;
            r->Primed = FALSE;
            r->Started = TRUE;
        }
    }
    else
    {
        RtlZeroMemory(out, bytes);                     // still priming: silence
    }

    KeReleaseSpinLock(&r->Lock, irql);
}
