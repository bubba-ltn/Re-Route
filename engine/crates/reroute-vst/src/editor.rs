use crate::instance::EditorTarget;
use std::ffi::c_void;
use std::sync::Once;
use vst3::{Class, ComPtr, ComWrapper, Steinberg::*};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

static REGISTER: Once = Once::new();

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => { let _ = ShowWindow(hwnd, SW_HIDE); LRESULT(0) } // keep the plugin UI alive; reopen is instant
        WM_SIZE => {
            let view = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut IPlugView;
            if !view.is_null() {
                let mut rc = RECT::default();
                if GetClientRect(hwnd, &mut rc).is_ok() {
                    let mut r = ViewRect { left: 0, top: 0, right: rc.right, bottom: rc.bottom };
                    if let Some(v) = vst3::ComRef::from_raw(view) { v.onSize(&mut r); }
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// IPlugFrame: lets the plugin ask us to resize the window around its view.
struct Frame { hwnd: isize, resizable: bool }
impl Class for Frame { type Interfaces = (IPlugFrame,); }
impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        let r = &*new_size;
        let (w, h) = outer_size(self.resizable, r.right - r.left, r.bottom - r.top);
        let _ = SetWindowPos(HWND(self.hwnd as *mut c_void), None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        if let Some(v) = vst3::ComRef::from_raw(view) { let mut rr = *r; v.onSize(&mut rr); }
        kResultOk
    }
}

fn style(resizable: bool) -> WINDOW_STYLE {
    if resizable { WS_OVERLAPPEDWINDOW } else { WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX }
}

fn outer_size(resizable: bool, w: i32, h: i32) -> (i32, i32) {
    let mut rc = RECT { left: 0, top: 0, right: w, bottom: h };
    unsafe { let _ = AdjustWindowRectEx(&mut rc, style(resizable), false, WINDOW_EX_STYLE(0)); }
    (rc.right - rc.left, rc.bottom - rc.top)
}

/// A native window hosting a plugin's own editor. UI thread only.
pub struct Editor {
    hwnd: HWND,
    view: ComPtr<IPlugView>,
    _frame: ComWrapper<Frame>,
}

impl Editor {
    /// Open the editor for `fx`, or `Err` if the plugin has none.
    pub fn open(fx: &EditorTarget) -> Result<Editor, String> {
        unsafe {
            use vst3::Steinberg::Vst::IEditControllerTrait;
            let hinst = GetModuleHandleW(PCWSTR::null()).map_err(|e| e.to_string())?;
            REGISTER.call_once(|| {
                let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: w!("ReRoutePluginWindow"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
                RegisterClassW(&wc);
            });
            let raw = fx.controller.createView(c"editor".as_ptr());
            let view = ComPtr::<IPlugView>::from_raw(raw).ok_or_else(|| format!("{} has no editor", fx.name))?;
            if view.isPlatformTypeSupported(kPlatformTypeHWND) != kResultTrue { return Err(format!("{}: editor doesn't support Windows", fx.name)); }
            let mut size = ViewRect { left: 0, top: 0, right: 600, bottom: 400 };
            view.getSize(&mut size);
            let resizable = view.canResize() == kResultTrue;
            let (w, h) = outer_size(resizable, size.right - size.left, size.bottom - size.top);
            let title: Vec<u16> = format!("{} — Re-Route", fx.name).encode_utf16().chain(Some(0)).collect();
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("ReRoutePluginWindow"), PCWSTR(title.as_ptr()), style(resizable),
                CW_USEDEFAULT, CW_USEDEFAULT, w, h, None, None, hinst, None).map_err(|e| e.to_string())?;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, view.as_ptr() as isize);
            let frame = ComWrapper::new(Frame { hwnd: hwnd.0 as isize, resizable });
            view.setFrame(frame.as_com_ref::<IPlugFrame>().unwrap().as_ptr());
            if view.attached(hwnd.0, kPlatformTypeHWND) != kResultOk {
                let _ = DestroyWindow(hwnd);
                return Err(format!("{}: couldn't attach editor", fx.name));
            }
            let _ = ShowWindow(hwnd, SW_SHOW);
            Ok(Editor { hwnd, view, _frame: frame })
        }
    }

    /// Bring the window back (after the user closed it) and focus it.
    pub fn show(&self) {
        unsafe { let _ = ShowWindow(self.hwnd, SW_SHOW); let _ = SetForegroundWindow(self.hwnd); }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            self.view.removed();
            self.view.setFrame(std::ptr::null_mut());
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
