//! The host-side COM objects plugins talk to.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::Mutex;
use vst3::{Class, ComWrapper, Steinberg::Vst::*, Steinberg::*};

pub(crate) fn write_wstring(src: &str, dst: &mut [TChar]) {
    let mut n = 0;
    for (s, d) in src.encode_utf16().zip(dst.iter_mut()) { *d = s as TChar; n += 1; }
    if n < dst.len() { dst[n] = 0; } else if let Some(l) = dst.last_mut() { *l = 0; }
}

/// IHostApplication: names the host. (IMessage/IAttributeList creation is not offered.)
pub(crate) struct HostApp;
impl Class for HostApp { type Interfaces = (IHostApplication,); }
impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        write_wstring("Re-Route", &mut *name);
        kResultOk
    }
    unsafe fn createInstance(&self, _cid: *mut TUID, _iid: *mut TUID, obj: *mut *mut c_void) -> tresult {
        *obj = std::ptr::null_mut();
        kNoInterface
    }
}

/// IComponentHandler: the plugin's editor reports knob moves here; we queue them for the audio thread.
pub(crate) struct ComponentHandler { pub edits: Mutex<rtrb::Producer<(u32, f64)>> }
impl Class for ComponentHandler { type Interfaces = (IComponentHandler,); }
impl IComponentHandlerTrait for ComponentHandler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult { kResultOk }
    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        if let Ok(mut p) = self.edits.lock() { let _ = p.push((id, value)); }
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult { kResultOk }
    unsafe fn restartComponent(&self, _flags: int32) -> tresult { kResultOk }
}

/// One parameter change with a single point at sample 0.
pub(crate) struct ParamQueue { id: Cell<u32>, value: Cell<f64> }
impl Class for ParamQueue { type Interfaces = (IParamValueQueue,); }
impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID { self.id.get() }
    unsafe fn getPointCount(&self) -> int32 { 1 }
    unsafe fn getPoint(&self, index: int32, sample_offset: *mut int32, value: *mut ParamValue) -> tresult {
        if index != 0 { return kResultFalse; }
        *sample_offset = 0;
        *value = self.value.get();
        kResultOk
    }
    unsafe fn addPoint(&self, _o: int32, _v: ParamValue, _i: *mut int32) -> tresult { kResultFalse }
}

pub(crate) const MAX_CHANGES: usize = 64;

/// IParameterChanges with preallocated queues so filling it never allocates on the audio thread.
pub(crate) struct ParamChanges {
    queues: Vec<ComWrapper<ParamQueue>>,
    ptrs: Vec<*mut IParamValueQueue>,
    count: Cell<usize>,
}
impl ParamChanges {
    pub fn new() -> ParamChanges {
        let queues: Vec<_> = (0..MAX_CHANGES).map(|_| ComWrapper::new(ParamQueue { id: Cell::new(0), value: Cell::new(0.0) })).collect();
        let ptrs = queues.iter().map(|q| q.as_com_ref::<IParamValueQueue>().unwrap().as_ptr()).collect();
        ParamChanges { queues, ptrs, count: Cell::new(0) }
    }
    pub fn clear(&self) { self.count.set(0); }
    pub fn push(&self, id: u32, value: f64) {
        let n = self.count.get();
        if n < MAX_CHANGES { self.queues[n].id.set(id); self.queues[n].value.set(value); self.count.set(n + 1); }
    }
}
impl Class for ParamChanges { type Interfaces = (IParameterChanges,); }
impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> int32 { self.count.get() as int32 }
    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        if (index as usize) < self.count.get() { self.ptrs[index as usize] } else { std::ptr::null_mut() }
    }
    unsafe fn addParameterData(&self, _id: *const ParamID, _index: *mut int32) -> *mut IParamValueQueue { std::ptr::null_mut() }
}
