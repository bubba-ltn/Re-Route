use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use vst3::{ComPtr, Steinberg::*};
use windows::core::{s, PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub name: String,
    pub vendor: String,
    pub path: PathBuf,
    pub cid: [u8; 16],
    /// Subcategories, e.g. "Fx|Dynamics".
    pub category: String,
    pub is_effect: bool,
}

pub(crate) struct Module { pub factory: ComPtr<IPluginFactory> }
// VST3 factories are required to be thread-safe.
unsafe impl Send for Module {}
unsafe impl Sync for Module {}

fn cstr(a: &[c_char]) -> String {
    let bytes: Vec<u8> = a.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A `.vst3` is either a DLL file or a bundle folder containing Contents/x86_64-win/<name>.vst3.
fn binary_path(p: &Path) -> Option<PathBuf> {
    if p.is_file() { return Some(p.to_path_buf()); }
    let stem = p.file_name()?;
    let b = p.join("Contents").join("x86_64-win").join(stem);
    b.is_file().then_some(b)
}

static MODULES: OnceLock<Mutex<HashMap<PathBuf, std::sync::Arc<Module>>>> = OnceLock::new();

/// Load (once per process; never unloaded, since many plugins crash on FreeLibrary).
pub(crate) fn load(path: &Path) -> Result<std::sync::Arc<Module>, String> {
    let mut cache = MODULES.get_or_init(Default::default).lock().unwrap();
    if let Some(m) = cache.get(path) { return Ok(m.clone()); }
    let bin = binary_path(path).ok_or_else(|| format!("{} has no x64 Windows binary", path.display()))?;
    unsafe {
        let wide: Vec<u16> = bin.to_string_lossy().encode_utf16().chain(Some(0)).collect();
        let lib = LoadLibraryW(PCWSTR(wide.as_ptr())).map_err(|e| format!("couldn't load {}: {e}", bin.display()))?;
        if let Some(init) = GetProcAddress(lib, s!("InitDll")) {
            let init: extern "system" fn() -> bool = std::mem::transmute(init);
            if !init() { return Err("plugin InitDll failed".into()); }
        }
        let get = GetProcAddress(lib, s!("GetPluginFactory")).ok_or("not a VST3 module (no GetPluginFactory)")?;
        let get: extern "system" fn() -> *mut IPluginFactory = std::mem::transmute(get);
        let factory = ComPtr::from_raw(get()).ok_or("plugin returned no factory")?;
        let m = std::sync::Arc::new(Module { factory });
        cache.insert(path.to_path_buf(), m.clone());
        Ok(m)
    }
}

/// Audio-effect classes in one `.vst3`.
fn classes(path: &Path) -> Result<Vec<PluginInfo>, String> {
    let m = load(path)?;
    let f = &m.factory;
    let f2 = f.cast::<IPluginFactory2>();
    let mut vendor_default = String::new();
    unsafe {
        let mut fi: PFactoryInfo = std::mem::zeroed();
        if f.getFactoryInfo(&mut fi) == kResultOk { vendor_default = cstr(&fi.vendor); }
        let mut out = Vec::new();
        for i in 0..f.countClasses() {
            let (cid, category_main, name, vendor, subcats);
            if let Some(f2) = &f2 {
                let mut ci: PClassInfo2 = std::mem::zeroed();
                if f2.getClassInfo2(i, &mut ci) != kResultOk { continue; }
                cid = ci.cid; category_main = cstr(&ci.category); name = cstr(&ci.name);
                vendor = if cstr(&ci.vendor).is_empty() { vendor_default.clone() } else { cstr(&ci.vendor) };
                subcats = cstr(&ci.subCategories);
            } else {
                let mut ci: PClassInfo = std::mem::zeroed();
                if f.getClassInfo(i, &mut ci) != kResultOk { continue; }
                cid = ci.cid; category_main = cstr(&ci.category); name = cstr(&ci.name);
                vendor = vendor_default.clone(); subcats = String::new();
            }
            if category_main != "Audio Module Class" { continue; }
            let is_effect = subcats.split('|').any(|c| c == "Fx") && !subcats.split('|').any(|c| c == "Instrument");
            out.push(PluginInfo { name, vendor, path: path.to_path_buf(), cid: cid.map(|c| c as u8), category: subcats, is_effect });
        }
        Ok(out)
    }
}

fn search_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("CommonProgramFiles") { v.push(PathBuf::from(p).join("VST3")); }
    if let Ok(p) = std::env::var("LOCALAPPDATA") { v.push(PathBuf::from(p).join("Programs").join("Common").join("VST3")); }
    // Extra folders (semicolon-separated), e.g. for testing without installing system-wide.
    if let Ok(extra) = std::env::var("REROUTE_VST3_PATH") { v.extend(extra.split(';').filter(|s| !s.is_empty()).map(PathBuf::from)); }
    v
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vst3")) { out.push(p); }
        else if p.is_dir() && depth < 3 { walk(&p, out, depth + 1); }
    }
}

/// Find installed VST3 audio effects. Loads each plugin DLL to read its factory, so call off the UI thread.
pub fn scan() -> Vec<PluginInfo> {
    let mut all = scan_all();
    all.retain(|p| p.is_effect);
    all
}

/// Every audio-module class found (effects and instruments), for diagnostics.
pub fn scan_all() -> Vec<PluginInfo> {
    let mut files = Vec::new();
    for d in search_dirs() { walk(&d, &mut files, 0); }
    files.sort();
    files.dedup();
    let mut all = Vec::new();
    for f in files {
        // A plugin that fails to load is simply skipped.
        if let Ok(mut c) = classes(&f) { all.append(&mut c); }
    }
    all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    all
}

#[allow(dead_code)]
fn _u(_: *mut c_void, _: PCSTR) {}
