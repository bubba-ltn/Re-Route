/*++
Re-Route virtual cable ring buffers.

A cable joins one playback (render) stream to one recording (capture) stream: whatever the playback
side writes, the recording side reads. Both sides use the one fixed cable format (48 kHz / stereo /
16-bit), so the ring is a plain byte queue. Each side advances on its own QPC clock, so over time
they run at the same rate; jitter is absorbed by a small prefill and short underruns are silence.
--*/

#ifndef _REROUTE_CABLE_H_
#define _REROUTE_CABLE_H_

#include <ntddk.h>

#define REROUTE_MAX_CABLES  16

NTSTATUS RerouteCablesInit();
VOID     RerouteCablesFree();

// Playback side: append `bytes` of audio to the cable's ring (drops the oldest data on overflow).
VOID RerouteCableWrite(_In_ ULONG cable, _In_reads_bytes_(bytes) const UCHAR * data, _In_ ULONG bytes);

// Recording side: fill `out` with the next `bytes` of audio (silence while empty or priming).
VOID RerouteCableRead(_In_ ULONG cable, _Out_writes_bytes_(bytes) UCHAR * out, _In_ ULONG bytes);

#endif
