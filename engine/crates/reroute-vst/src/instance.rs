use crate::host::{ComponentHandler, HostApp, ParamChanges};
use crate::module::{self, PluginInfo};
use reroute_core::Effect;
use std::ffi::{c_char, c_void};
use std::sync::Arc;
use vst3::{ComPtr, ComWrapper, Interface, Steinberg::Vst::*, Steinberg::*};

const MAX_BLOCK: usize = 1024;
const STEREO: SpeakerArrangement = 3; // SpeakerArr::kStereo

/// A loaded VST3 effect on a stereo main bus.
pub struct VstEffect {
    pub name: String,
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    pub(crate) controller: ComPtr<IEditController>,
    /// True when the controller is a separate object we created (and must terminate).
    separate_controller: bool,
    connected: bool,
    _handler: ComWrapper<ComponentHandler>,
    _host: ComWrapper<HostApp>,
    _module: Arc<module::Module>,
    // audio-thread state
    changes: ComWrapper<ParamChanges>,
    edits: rtrb::Consumer<(u32, f64)>,
    bufs: [Vec<f32>; 4], // in L, in R, out L, out R
    n_in_buses: usize,
    n_out_buses: usize,
    active: bool,
}

// The processor side is only touched from the mixer thread, the controller side from the UI thread,
// which is the VST3 threading model.
unsafe impl Send for VstEffect {}

fn tuid(cid: &[u8; 16]) -> [c_char; 16] { cid.map(|b| b as c_char) }

/// What the editor window needs from a plugin (shares the controller; UI thread only).
pub struct EditorTarget { pub name: String, pub(crate) controller: ComPtr<IEditController> }

impl VstEffect {
    pub fn editor_target(&self) -> EditorTarget {
        EditorTarget { name: self.name.clone(), controller: self.controller.clone() }
    }

    /// Create and start a plugin. Call on the UI thread.
    pub fn load(info: &PluginInfo, sample_rate: f64) -> Result<VstEffect, String> {
        let module = module::load(&info.path)?;
        let factory = &module.factory;
        let host = ComWrapper::new(HostApp);
        let host_ctx = host.to_com_ptr::<FUnknown>().ok_or("host object")?;
        let (prod, cons) = rtrb::RingBuffer::new(256);
        let handler = ComWrapper::new(ComponentHandler { edits: std::sync::Mutex::new(prod) });

        unsafe {
            // 1. component
            let cid = tuid(&info.cid);
            let mut obj: *mut c_void = std::ptr::null_mut();
            let iid = IComponent::IID;
            if factory.createInstance(cid.as_ptr(), iid.as_ptr() as *const c_char, &mut obj) != kResultOk || obj.is_null() {
                return Err(format!("{}: couldn't create plugin instance", info.name));
            }
            let component = ComPtr::<IComponent>::from_raw(obj as *mut IComponent).ok_or("null component")?;
            if component.initialize(host_ctx.as_ptr()) != kResultOk { return Err(format!("{}: initialize failed", info.name)); }

            // 2. controller (single-component plugins implement both)
            let (controller, separate) = match component.cast::<IEditController>() {
                Some(c) => (c, false),
                None => {
                    let mut ccid: TUID = [0; 16];
                    if component.getControllerClassId(&mut ccid) != kResultOk { return Err(format!("{}: no controller", info.name)); }
                    let mut cobj: *mut c_void = std::ptr::null_mut();
                    let ciid = IEditController::IID;
                    if factory.createInstance(ccid.as_ptr(), ciid.as_ptr() as *const c_char, &mut cobj) != kResultOk || cobj.is_null() {
                        return Err(format!("{}: couldn't create controller", info.name));
                    }
                    let c = ComPtr::<IEditController>::from_raw(cobj as *mut IEditController).ok_or("null controller")?;
                    if c.initialize(host_ctx.as_ptr()) != kResultOk { return Err(format!("{}: controller initialize failed", info.name)); }
                    (c, true)
                }
            };
            let mut connected = false;
            if separate {
                if let (Some(a), Some(b)) = (component.cast::<IConnectionPoint>(), controller.cast::<IConnectionPoint>()) {
                    a.connect(b.as_ptr());
                    b.connect(a.as_ptr());
                    connected = true;
                }
            }
            let h = handler.to_com_ptr::<IComponentHandler>().ok_or("handler")?;
            controller.setComponentHandler(h.as_ptr());

            // 3. audio setup: stereo main bus; other buses (sidechain etc.) left inactive.
            let processor = component.cast::<IAudioProcessor>().ok_or_else(|| format!("{}: not an audio processor", info.name))?;
            let n_in = component.getBusCount(MediaTypes_::kAudio as MediaType, BusDirections_::kInput as BusDirection).max(0) as usize;
            let n_out = component.getBusCount(MediaTypes_::kAudio as MediaType, BusDirections_::kOutput as BusDirection).max(0) as usize;
            if n_in == 0 || n_out == 0 { return Err(format!("{}: not an effect (needs audio in and out)", info.name)); }
            let mut ins = vec![STEREO; n_in];
            let mut outs = vec![STEREO; n_out];
            // Plugins may reject a layout; the result is advisory, we query what we got below.
            processor.setBusArrangements(ins.as_mut_ptr(), n_in as i32, outs.as_mut_ptr(), n_out as i32);
            let mut main: SpeakerArrangement = 0;
            processor.getBusArrangement(BusDirections_::kInput as BusDirection, 0, &mut main);
            let mut mainout: SpeakerArrangement = 0;
            processor.getBusArrangement(BusDirections_::kOutput as BusDirection, 0, &mut mainout);
            if main != STEREO || mainout != STEREO {
                return Err(format!("{}: doesn't support a stereo main bus", info.name));
            }
            if processor.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as i32) != kResultOk {
                return Err(format!("{}: no 32-bit processing", info.name));
            }
            let mut setup = ProcessSetup {
                processMode: ProcessModes_::kRealtime as i32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
                maxSamplesPerBlock: MAX_BLOCK as i32,
                sampleRate: sample_rate,
            };
            if processor.setupProcessing(&mut setup) != kResultOk { return Err(format!("{}: setupProcessing failed", info.name)); }
            for i in 0..n_in { component.activateBus(MediaTypes_::kAudio as MediaType, BusDirections_::kInput as BusDirection, i as i32, (i == 0) as u8); }
            for i in 0..n_out { component.activateBus(MediaTypes_::kAudio as MediaType, BusDirections_::kOutput as BusDirection, i as i32, (i == 0) as u8); }
            if component.setActive(1) != kResultOk { return Err(format!("{}: activation failed", info.name)); }
            processor.setProcessing(1);

            Ok(VstEffect {
                name: info.name.clone(), component, processor, controller, separate_controller: separate, connected,
                _handler: handler, _host: host, _module: module,
                changes: ComWrapper::new(ParamChanges::new()),
                edits: cons,
                bufs: std::array::from_fn(|_| vec![0.0; MAX_BLOCK]),
                n_in_buses: n_in, n_out_buses: n_out,
                active: true,
            })
        }
    }
}

impl Effect for VstEffect {
    fn process(&mut self, buf: &mut [f32]) {
        let frames = buf.len() / 2;
        if frames == 0 || frames > MAX_BLOCK { return; }
        let [in_l, in_r, out_l, out_r] = &mut self.bufs;
        for i in 0..frames { in_l[i] = buf[2 * i]; in_r[i] = buf[2 * i + 1]; }

        let changes = self.changes.as_com_ref::<IParameterChanges>().unwrap();
        self.changes.clear();
        while let Ok((id, v)) = self.edits.pop() { self.changes.push(id, v); }

        let mut in_ptrs = [in_l.as_mut_ptr(), in_r.as_mut_ptr()];
        let mut out_ptrs = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
        // Inactive (side-chain) buses get an empty entry.
        let empty = || AudioBusBuffers { numChannels: 0, silenceFlags: 0, __field0: AudioBusBuffers__type0 { channelBuffers32: std::ptr::null_mut() } };
        let mut inputs: Vec<AudioBusBuffers> = Vec::with_capacity(self.n_in_buses);
        let mut outputs: Vec<AudioBusBuffers> = Vec::with_capacity(self.n_out_buses);
        // (Vec allocation here is tiny; a fixed array can replace it if profiling says so.)
        for i in 0..self.n_in_buses {
            inputs.push(if i == 0 { AudioBusBuffers { numChannels: 2, silenceFlags: 0, __field0: AudioBusBuffers__type0 { channelBuffers32: in_ptrs.as_mut_ptr() } } } else { empty() });
        }
        for i in 0..self.n_out_buses {
            outputs.push(if i == 0 { AudioBusBuffers { numChannels: 2, silenceFlags: 0, __field0: AudioBusBuffers__type0 { channelBuffers32: out_ptrs.as_mut_ptr() } } } else { empty() });
        }
        let mut ctx: ProcessContext = unsafe { std::mem::zeroed() };
        ctx.sampleRate = 48_000.0;
        ctx.tempo = 120.0;
        ctx.timeSigNumerator = 4;
        ctx.timeSigDenominator = 4;
        ctx.state = (ProcessContext_::StatesAndFlags_::kTempoValid | ProcessContext_::StatesAndFlags_::kTimeSigValid) as u32;

        let mut data = ProcessData {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: frames as i32,
            numInputs: inputs.len() as i32,
            numOutputs: outputs.len() as i32,
            inputs: inputs.as_mut_ptr(),
            outputs: outputs.as_mut_ptr(),
            inputParameterChanges: changes.as_ptr(),
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: std::ptr::null_mut(),
            outputEvents: std::ptr::null_mut(),
            processContext: &mut ctx,
        };
        let r = unsafe { self.processor.process(&mut data) };
        if r == kResultOk {
            for i in 0..frames { buf[2 * i] = out_l[i]; buf[2 * i + 1] = out_r[i]; }
        }
    }
}

impl Drop for VstEffect {
    fn drop(&mut self) {
        unsafe {
            if self.active {
                self.processor.setProcessing(0);
                self.component.setActive(0);
            }
            if self.connected {
                if let (Some(a), Some(b)) = (self.component.cast::<IConnectionPoint>(), self.controller.cast::<IConnectionPoint>()) {
                    a.disconnect(b.as_ptr());
                    b.disconnect(a.as_ptr());
                }
            }
            self.controller.setComponentHandler(std::ptr::null_mut());
            if self.separate_controller { self.controller.terminate(); }
            self.component.terminate();
        }
    }
}
