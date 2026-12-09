//! OLE captures the mouse during a drag, so hover intent comes from drop target events.

use std::cell::Cell;

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;
use windows::core::*;

pub const WM_APP_SHELF_DRAG: u32 = crate::app::ids::message("shelf.drag");
const CF_HDROP: u16 = 15;

thread_local! {
    /// a file dragged out of the shelf shouldn't drop back in while crossing the island.
    static OUTGOING: Cell<bool> = const { Cell::new(false) };
}

pub fn register(hwnd: HWND) {
    // SAFETY: ole is initialized on the window thread before the drop target is registered for the island window.
    unsafe {
        if let Err(e) = OleInitialize(None) {
            notchee_win::report!("[Shelf] OLE failed to start, file shelf off: {e}");
            return;
        }
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let target: IDropTarget = Target { hwnd, helper, files: Cell::new(false) }.into();
        if let Err(e) = RegisterDragDrop(hwnd, &target) {
            notchee_win::report!("[Shelf] file drop failed to start: {e}");
        }
    }
}

pub fn unregister(hwnd: HWND) {
    // SAFETY: revokes the drop target registered for the island window.
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

/// Explorer moves same-drive files itself and still reports `NONE`, so a missing source also counts as dropped.
pub fn drag_out(hwnd: HWND, path: &str) -> bool {
    // SAFETY: the path string outlives the call.
    let data = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path), None)
            .and_then(|item| item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
    };
    let data = match data {
        Ok(d) => d,
        Err(e) => {
            notchee_win::report!("[Shelf] file drag failed: {e}");
            return false;
        }
    };
    OUTGOING.set(true);
    // SAFETY: data is a live data object and the drag runs modally on the window thread.
    let effect = unsafe { SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) };
    OUTGOING.set(false);
    matches!(effect, Ok(e) if e != DROPEFFECT_NONE) || !std::path::Path::new(path).exists()
}

/// virtual items such as zip entries carry no `CF_HDROP`.
fn files(data: &IDataObject) -> Vec<String> {
    let format = FORMATETC {
        cfFormat: CF_HDROP,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: the medium is released once after reading; each buffer is sized from the length DragQueryFileW reports.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else {
            return Vec::new();
        };
        let drop = HDROP(medium.u.hGlobal.0);
        let mut out = Vec::new();
        for i in 0..DragQueryFileW(drop, u32::MAX, None) {
            let mut buf = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
            let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            out.push(String::from_utf16_lossy(&buf[..n]));
        }
        ReleaseStgMedium(&mut medium);
        out
    }
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    helper: Option<IDropTargetHelper>,
    files: Cell<bool>,
}

impl Target {
    fn effect(&self, pt: &POINTL, effect: *mut DROPEFFECT) -> DROPEFFECT {
        let inside = self.files.get() && crate::app::shell::drop_over(POINT { x: pt.x, y: pt.y });
        // SAFETY: ole passes a valid effect pointer or null, which as_mut turns into none.
        let Some(effect) = (unsafe { effect.as_mut() }) else {
            return DROPEFFECT_NONE;
        };
        let allowed = *effect;
        *effect = if !inside {
            DROPEFFECT_NONE
        } else if allowed.contains(DROPEFFECT_COPY) {
            DROPEFFECT_COPY
        } else if allowed.contains(DROPEFFECT_LINK) {
            DROPEFFECT_LINK
        } else {
            DROPEFFECT_NONE
        };
        *effect
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let accept =
            !OUTGOING.get() && crate::app::shell::drop_allowed() && data.as_ref().is_some_and(|d| !files(d).is_empty());
        self.files.set(accept);
        if accept {
            crate::app::shell::drop_files(crate::app::shell::DropEvent::Enter);
        }
        let e = self.effect(pt, effect);
        if let (Some(helper), Some(data)) = (&self.helper, data.as_ref()) {
            // SAFETY: helper and data are live interfaces for the duration of the call.
            unsafe {
                let _ = helper.DragEnter(self.hwnd, data, &POINT { x: pt.x, y: pt.y }, e);
            }
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let e = self.effect(pt, effect);
        if let Some(helper) = &self.helper {
            // SAFETY: helper is a live interface and the point is a local.
            unsafe {
                let _ = helper.DragOver(&POINT { x: pt.x, y: pt.y }, e);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        if self.files.take() {
            crate::app::shell::drop_files(crate::app::shell::DropEvent::Leave);
        }
        if let Some(helper) = &self.helper {
            // SAFETY: helper is a live interface.
            unsafe {
                let _ = helper.DragLeave();
            }
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let e = self.effect(pt, effect);
        if self.files.take() {
            let paths = data.as_ref().map(files).unwrap_or_default();
            crate::app::shell::drop_files(if e != DROPEFFECT_NONE && !paths.is_empty() {
                crate::app::shell::DropEvent::Drop(paths)
            } else {
                crate::app::shell::DropEvent::Leave
            });
        }
        if let (Some(helper), Some(data)) = (&self.helper, data.as_ref()) {
            // SAFETY: helper and data are live interfaces for the duration of the call.
            unsafe {
                let _ = helper.Drop(data, &POINT { x: pt.x, y: pt.y }, e);
            }
        }
        Ok(())
    }
}

pub struct Shelf;

impl crate::app::feature::Feature for Shelf {
    fn start(&self, hwnd: HWND, _: &notchee_core::settings::Settings) {
        register(hwnd);
        crate::app::router::on(WM_APP_SHELF_DRAG, |hwnd, wparam, _| {
            if let Some(path) = crate::features::tools::state().shelf.items().get(wparam.0).map(|f| f.path.clone())
                && drag_out(hwnd, &path)
                && crate::features::tools::remove_file(&path)
            {
                crate::app::shell::with_scene(|s| s.tools_changed());
            }
            crate::app::shell::sync_pointer(hwnd);
            Some(windows::Win32::Foundation::LRESULT(0))
        });
    }

    fn stop(&self, hwnd: HWND) {
        unregister(hwnd);
    }
}
