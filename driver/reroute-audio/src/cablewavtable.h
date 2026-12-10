/*++
Re-Route virtual cable: wave miniport tables.

One fixed format on both sides of every cable (48 kHz, stereo, 16-bit PCM) so the in-driver
ring buffer can pass bytes straight from the playback stream to the recording stream.

Derived from the Microsoft SysVAD sample (MS-PL): HDMI render tables (simple, non-offload, with
a loopback pin) and the microphone-in tables.
--*/

#ifndef _REROUTE_CABLEWAVTABLE_H_
#define _REROUTE_CABLEWAVTABLE_H_

#include "cableformat.h"

#define CABLE_RENDER_MAX_INPUT_STREAMS      4
#define CABLE_CAPTURE_MAX_INPUT_STREAMS     5

// ---------------------------------------------------------------------------------------------
// The one supported format.
// ---------------------------------------------------------------------------------------------
static
KSDATAFORMAT_WAVEFORMATEXTENSIBLE CablePinSupportedDeviceFormats[] =
{
    {
        {
            sizeof(KSDATAFORMAT_WAVEFORMATEXTENSIBLE),
            0,
            0,
            0,
            STATICGUIDOF(KSDATAFORMAT_TYPE_AUDIO),
            STATICGUIDOF(KSDATAFORMAT_SUBTYPE_PCM),
            STATICGUIDOF(KSDATAFORMAT_SPECIFIER_WAVEFORMATEX)
        },
        {
            {
                WAVE_FORMAT_EXTENSIBLE,
                CABLE_CHANNELS,
                CABLE_SAMPLE_RATE,
                CABLE_SAMPLE_RATE * CABLE_BYTES_PER_FRAME,
                CABLE_BYTES_PER_FRAME,
                CABLE_BITS_PER_SAMPLE,
                sizeof(WAVEFORMATEXTENSIBLE) - sizeof(WAVEFORMATEX)
            },
            CABLE_BITS_PER_SAMPLE,
            KSAUDIO_SPEAKER_STEREO,
            STATICGUIDOF(KSDATAFORMAT_SUBTYPE_PCM)
        }
    }
};

// Capture has a default format per mode; render has none (the single format is the only choice).
static
MODE_AND_DEFAULT_FORMAT CableCaptureModes[] =
{
    { STATIC_AUDIO_SIGNALPROCESSINGMODE_RAW,     &CablePinSupportedDeviceFormats[0].DataFormat },
    { STATIC_AUDIO_SIGNALPROCESSINGMODE_DEFAULT, &CablePinSupportedDeviceFormats[0].DataFormat },
};

static
MODE_AND_DEFAULT_FORMAT CableRenderModes[] =
{
    { STATIC_AUDIO_SIGNALPROCESSINGMODE_RAW, NULL },
};

// ---------------------------------------------------------------------------------------------
// Data ranges.
// ---------------------------------------------------------------------------------------------
static
KSDATARANGE_AUDIO CablePinDataRangesStream[] =
{
    { // 0 - host (with attribute list)
        {
            sizeof(KSDATARANGE_AUDIO),
            KSDATARANGE_ATTRIBUTES,
            0,
            0,
            STATICGUIDOF(KSDATAFORMAT_TYPE_AUDIO),
            STATICGUIDOF(KSDATAFORMAT_SUBTYPE_PCM),
            STATICGUIDOF(KSDATAFORMAT_SPECIFIER_WAVEFORMATEX)
        },
        CABLE_CHANNELS, CABLE_BITS_PER_SAMPLE, CABLE_BITS_PER_SAMPLE, CABLE_SAMPLE_RATE, CABLE_SAMPLE_RATE
    },
};

static
PKSDATARANGE CablePinDataRangePointersStream[] =
{
    PKSDATARANGE(&CablePinDataRangesStream[0]),
    PKSDATARANGE(&PinDataRangeAttributeList),
};

static
KSDATARANGE CablePinDataRangesBridge[] =
{
    {
        sizeof(KSDATARANGE),
        0,
        0,
        0,
        STATICGUIDOF(KSDATAFORMAT_TYPE_AUDIO),
        STATICGUIDOF(KSDATAFORMAT_SUBTYPE_ANALOG),
        STATICGUIDOF(KSDATAFORMAT_SPECIFIER_NONE)
    }
};

static
PKSDATARANGE CablePinDataRangePointersBridge[] =
{
    &CablePinDataRangesBridge[0]
};

// =============================================================================================
// RENDER filter: apps play into the cable.
// =============================================================================================

// Order must match the pin descriptor array below.
static
PIN_DEVICE_FORMATS_AND_MODES CableRenderPinDeviceFormatsAndModes[] =
{
    { SystemRenderPin,   CablePinSupportedDeviceFormats, SIZEOF_ARRAY(CablePinSupportedDeviceFormats), CableRenderModes, SIZEOF_ARRAY(CableRenderModes) },
    { BridgePin,         NULL, 0, NULL, 0 },
};

static
PCPIN_DESCRIPTOR CableRenderWaveMiniportPins[] =
{
    // KSPIN_WAVE_RENDER3_SINK_SYSTEM
    {
        CABLE_RENDER_MAX_INPUT_STREAMS, CABLE_RENDER_MAX_INPUT_STREAMS, 0, NULL,
        {
            0, NULL, 0, NULL,
            SIZEOF_ARRAY(CablePinDataRangePointersStream), CablePinDataRangePointersStream,
            KSPIN_DATAFLOW_IN, KSPIN_COMMUNICATION_SINK, &KSCATEGORY_AUDIO, NULL, 0
        }
    },
    // KSPIN_WAVE_RENDER3_SOURCE (bridge)
    {
        0, 0, 0, NULL,
        {
            0, NULL, 0, NULL,
            SIZEOF_ARRAY(CablePinDataRangePointersBridge), CablePinDataRangePointersBridge,
            KSPIN_DATAFLOW_OUT, KSPIN_COMMUNICATION_NONE, &KSCATEGORY_AUDIO, NULL, 0
        }
    },
};

static
PCPROPERTY_ITEM CableRenderPropertiesVolume[] =
{
    { &KSPROPSETID_Audio, KSPROPERTY_AUDIO_VOLUMELEVEL, KSPROPERTY_TYPE_GET | KSPROPERTY_TYPE_SET | KSPROPERTY_TYPE_BASICSUPPORT, PropertyHandler_WaveFilter }
};
DEFINE_PCAUTOMATION_TABLE_PROP(AutomationCableRenderVolume, CableRenderPropertiesVolume);

static
PCPROPERTY_ITEM CableRenderPropertiesMute[] =
{
    { &KSPROPSETID_Audio, KSPROPERTY_AUDIO_MUTE, KSPROPERTY_TYPE_GET | KSPROPERTY_TYPE_SET | KSPROPERTY_TYPE_BASICSUPPORT, PropertyHandler_WaveFilter }
};
DEFINE_PCAUTOMATION_TABLE_PROP(AutomationCableRenderMute, CableRenderPropertiesMute);

static
PCPROPERTY_ITEM CableRenderPropertiesPeakMeter[] =
{
    { &KSPROPSETID_Audio, KSPROPERTY_AUDIO_PEAKMETER2,    KSPROPERTY_TYPE_GET | KSPROPERTY_TYPE_BASICSUPPORT, PropertyHandler_WaveFilter },
    { &KSPROPSETID_Audio, KSPROPERTY_AUDIO_CPU_RESOURCES, KSPROPERTY_TYPE_GET | KSPROPERTY_TYPE_BASICSUPPORT, PropertyHandler_WaveFilter }
};
DEFINE_PCAUTOMATION_TABLE_PROP(AutomationCableRenderPeakMeter, CableRenderPropertiesPeakMeter);

static
PCNODE_DESCRIPTOR CableRenderWaveMiniportNodes[] =
{
    { 0, NULL,                             &KSNODETYPE_SUM,       NULL },                      // KSNODE_WAVE_SUM
    { 0, &AutomationCableRenderVolume,     &KSNODETYPE_VOLUME,    &KSAUDFNAME_WAVE_VOLUME },   // KSNODE_WAVE_VOLUME
    { 0, &AutomationCableRenderMute,       &KSNODETYPE_MUTE,      &KSAUDFNAME_WAVE_MUTE },     // KSNODE_WAVE_MUTE
    { 0, &AutomationCableRenderPeakMeter,  &KSNODETYPE_PEAKMETER, &KSAUDFNAME_PEAKMETER },     // KSNODE_WAVE_PEAKMETER
};
C_ASSERT( KSNODE_WAVE_SUM == 0 );
C_ASSERT( KSNODE_WAVE_VOLUME  == 1 );
C_ASSERT( KSNODE_WAVE_MUTE    == 2 );
C_ASSERT( KSNODE_WAVE_PEAKMETER == 3 );

static
PCCONNECTION_DESCRIPTOR CableRenderWaveMiniportConnections[] =
{
    { PCFILTER_NODE,            KSPIN_WAVE_RENDER3_SINK_SYSTEM, KSNODE_WAVE_SUM,       1 },
    { KSNODE_WAVE_SUM,          0,                              KSNODE_WAVE_VOLUME,    1 },
    { KSNODE_WAVE_VOLUME,       0,                              KSNODE_WAVE_MUTE,      1 },
    { KSNODE_WAVE_MUTE,         0,                              KSNODE_WAVE_PEAKMETER, 1 },
    { KSNODE_WAVE_PEAKMETER,    0,                              PCFILTER_NODE,         KSPIN_WAVE_RENDER3_SOURCE },
};

static
PCPROPERTY_ITEM CableRenderWaveFilterProperties[] =
{
    { &KSPROPSETID_Pin, KSPROPERTY_PIN_PROPOSEDATAFORMAT, KSPROPERTY_TYPE_SET | KSPROPERTY_TYPE_BASICSUPPORT, PropertyHandler_WaveFilter },
};
DEFINE_PCAUTOMATION_TABLE_PROP(AutomationCableRenderWaveFilter, CableRenderWaveFilterProperties);

static
PCFILTER_DESCRIPTOR CableRenderWaveMiniportFilterDescriptor =
{
    0,
    &AutomationCableRenderWaveFilter,
    sizeof(PCPIN_DESCRIPTOR),
    SIZEOF_ARRAY(CableRenderWaveMiniportPins),
    CableRenderWaveMiniportPins,
    sizeof(PCNODE_DESCRIPTOR),
    SIZEOF_ARRAY(CableRenderWaveMiniportNodes),
    CableRenderWaveMiniportNodes,
    SIZEOF_ARRAY(CableRenderWaveMiniportConnections),
    CableRenderWaveMiniportConnections,
    0,
    NULL
};

// =============================================================================================
// CAPTURE filter: apps record from the cable.
// =============================================================================================

static
PIN_DEVICE_FORMATS_AND_MODES CableCapturePinDeviceFormatsAndModes[] =
{
    { BridgePin,        NULL, 0, NULL, 0 },
    { SystemCapturePin, CablePinSupportedDeviceFormats, SIZEOF_ARRAY(CablePinSupportedDeviceFormats), CableCaptureModes, SIZEOF_ARRAY(CableCaptureModes) },
};

static
PCPIN_DESCRIPTOR CableCaptureWaveMiniportPins[] =
{
    // KSPIN_WAVE_BRIDGE (from topology)
    {
        0, 0, 0, NULL,
        {
            0, NULL, 0, NULL,
            SIZEOF_ARRAY(CablePinDataRangePointersBridge), CablePinDataRangePointersBridge,
            KSPIN_DATAFLOW_IN, KSPIN_COMMUNICATION_NONE, &KSCATEGORY_AUDIO, NULL, 0
        }
    },
    // KSPIN_WAVEIN_HOST
    {
        CABLE_CAPTURE_MAX_INPUT_STREAMS, CABLE_CAPTURE_MAX_INPUT_STREAMS, 0, NULL,
        {
            0, NULL, 0, NULL,
            SIZEOF_ARRAY(CablePinDataRangePointersStream), CablePinDataRangePointersStream,
            KSPIN_DATAFLOW_OUT, KSPIN_COMMUNICATION_SINK, &KSCATEGORY_AUDIO, &KSAUDFNAME_RECORDING_CONTROL, 0
        }
    }
};

static
PCNODE_DESCRIPTOR CableCaptureWaveMiniportNodes[] =
{
    { 0, NULL, &KSNODETYPE_ADC, NULL }   // KSNODE_WAVE_ADC
};

static
PCCONNECTION_DESCRIPTOR CableCaptureWaveMiniportConnections[] =
{
    { PCFILTER_NODE,   KSPIN_WAVE_BRIDGE, KSNODE_WAVE_ADC, 1 },
    { KSNODE_WAVE_ADC, 0,                 PCFILTER_NODE,   KSPIN_WAVEIN_HOST },
};

static
PCPROPERTY_ITEM CableCaptureWaveFilterProperties[] =
{
    { &KSPROPSETID_General, KSPROPERTY_GENERAL_COMPONENTID,     KSPROPERTY_TYPE_GET | KSPROPERTY_TYPE_BASICSUPPORT, PropertyHandler_WaveFilter },
    { &KSPROPSETID_Pin,     KSPROPERTY_PIN_PROPOSEDATAFORMAT,   KSPROPERTY_TYPE_SET | KSPROPERTY_TYPE_BASICSUPPORT, PropertyHandler_WaveFilter },
    { &KSPROPSETID_Pin,     KSPROPERTY_PIN_PROPOSEDATAFORMAT2,  KSPROPERTY_TYPE_GET | KSPROPERTY_TYPE_BASICSUPPORT, PropertyHandler_WaveFilter }
};
DEFINE_PCAUTOMATION_TABLE_PROP(AutomationCableCaptureWaveFilter, CableCaptureWaveFilterProperties);

static
PCFILTER_DESCRIPTOR CableCaptureWaveMiniportFilterDescriptor =
{
    0,
    &AutomationCableCaptureWaveFilter,
    sizeof(PCPIN_DESCRIPTOR),
    SIZEOF_ARRAY(CableCaptureWaveMiniportPins),
    CableCaptureWaveMiniportPins,
    sizeof(PCNODE_DESCRIPTOR),
    SIZEOF_ARRAY(CableCaptureWaveMiniportNodes),
    CableCaptureWaveMiniportNodes,
    SIZEOF_ARRAY(CableCaptureWaveMiniportConnections),
    CableCaptureWaveMiniportConnections,
    0,
    NULL
};

#endif // _REROUTE_CABLEWAVTABLE_H_
