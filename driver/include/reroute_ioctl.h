// Shared between the kernel driver and reroute-driver-client (Rust). DRAFT v0.
#pragma once
#ifdef _KERNEL_MODE
#include <ntddk.h>
#else
#include <windows.h>
#endif
#include <winioctl.h>

#define REROUTE_PROTOCOL_VERSION 1
#define REROUTE_MAX_NAME 64
#define REROUTE_MAX_ENDPOINTS 32

// Control device: \.\ReRouteControl
#define FILE_DEVICE_REROUTE 0x8A00
#define IOCTL_REROUTE_GET_VERSION     CTL_CODE(FILE_DEVICE_REROUTE, 0x800, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define IOCTL_REROUTE_CREATE_ENDPOINT CTL_CODE(FILE_DEVICE_REROUTE, 0x801, METHOD_BUFFERED, FILE_WRITE_ACCESS)
#define IOCTL_REROUTE_REMOVE_ENDPOINT CTL_CODE(FILE_DEVICE_REROUTE, 0x802, METHOD_BUFFERED, FILE_WRITE_ACCESS)
#define IOCTL_REROUTE_MAP_RING        CTL_CODE(FILE_DEVICE_REROUTE, 0x803, METHOD_BUFFERED, FILE_ANY_ACCESS)

// One virtual device = a render endpoint (apps play into it) + a capture endpoint (apps record from it).
typedef struct _REROUTE_CREATE_ENDPOINT {
    WCHAR Name[REROUTE_MAX_NAME];
    ULONG SampleRate;   // e.g. 48000
    ULONG Channels;     // 2
} REROUTE_CREATE_ENDPOINT;

typedef struct _REROUTE_ENDPOINT_INFO { ULONG Id; } REROUTE_ENDPOINT_INFO;

// Ring buffer header placed at the start of each shared-memory section (float32 interleaved samples follow).
// Single producer / single consumer; indices are frame counts, monotonically increasing.
typedef struct _REROUTE_RING_HEADER {
    volatile LONG64 WriteFrame;
    volatile LONG64 ReadFrame;
    ULONG CapacityFrames;   // power of two
    ULONG Channels;
    ULONG SampleRate;
    ULONG Reserved;
} REROUTE_RING_HEADER;

typedef struct _REROUTE_MAP_RING_IN  { ULONG EndpointId; ULONG Capture; /* 0 = render side, 1 = capture side */ } REROUTE_MAP_RING_IN;
typedef struct _REROUTE_MAP_RING_OUT { ULONG64 SectionAddress; ULONG64 DataEventHandle; } REROUTE_MAP_RING_OUT;
