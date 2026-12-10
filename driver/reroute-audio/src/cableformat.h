// Re-Route: the one audio format used on both sides of every virtual cable.
#ifndef _REROUTE_CABLEFORMAT_H_
#define _REROUTE_CABLEFORMAT_H_

#define CABLE_CHANNELS                  2
#define CABLE_BITS_PER_SAMPLE           16
#define CABLE_SAMPLE_RATE               48000
#define CABLE_BYTES_PER_FRAME           (CABLE_CHANNELS * CABLE_BITS_PER_SAMPLE / 8)

#endif
