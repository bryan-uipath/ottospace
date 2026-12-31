//! Windows' UI Automation: the windows open, and one's controls in one call. It only reads: nothing is pressed,
//! raised, focused or moved.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationElement, TreeScope_Subtree, UIA_AutomationIdPropertyId,
    UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID, UIA_CheckBoxControlTypeId, UIA_ClassNamePropertyId,
    UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_CustomControlTypeId, UIA_DataGridControlTypeId,
    UIA_DataItemControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_GroupControlTypeId,
    UIA_HeaderControlTypeId, UIA_HeaderItemControlTypeId, UIA_HyperlinkControlTypeId, UIA_ImageControlTypeId,
    UIA_IsEnabledPropertyId, UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId, UIA_ListControlTypeId,
    UIA_ListItemControlTypeId, UIA_MenuBarControlTypeId, UIA_MenuControlTypeId, UIA_MenuItemControlTypeId,
    UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_PaneControlTypeId, UIA_RadioButtonControlTypeId,
    UIA_SplitButtonControlTypeId, UIA_StatusBarControlTypeId, UIA_TabControlTypeId, UIA_TabItemControlTypeId,
    UIA_TextControlTypeId, UIA_TitleBarControlTypeId, UIA_ToolBarControlTypeId, UIA_TreeControlTypeId,
    UIA_TreeItemControlTypeId, UIA_ValueIsReadOnlyPropertyId, UIA_ValueValuePropertyId, UIA_WindowControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

use crate::apps::{Control, Window};

/// How long an app may take to answer: a hung one holds the read no longer.
const WITHIN_MS: u32 = 8_000;
/// The most controls read, and how deep.
const MOST: usize = 5_000;
const DEEP: usize = 80;

/// The windows a person sees: visible, titled, not minimised, no tool window.
pub(crate) fn windows() -> Result<Vec<Window>, String> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the `Vec` below, alive while `EnumWindows` runs, on this thread.
        unsafe { (*(found.0 as *mut Vec<HWND>)).push(window) };
        true.into()
    }
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: as `each` says.
    unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) }.map_err(|e| format!("the windows: {e}"))?;
    Ok(found.into_iter().filter_map(window).collect())
}

fn window(window: HWND) -> Option<Window> {
    let mut title = [0u16; 512];
    // SAFETY: reads of a window by its handle: one gone since fails each.
    let (seen, len, style) = unsafe {
        let seen = IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool();
        (seen, GetWindowTextW(window, &mut title), GetWindowLongW(window, GWL_EXSTYLE) as u32)
    };
    if !seen || len <= 0 || style & WS_EX_TOOLWINDOW.0 != 0 {
        return None;
    }
    let title = String::from_utf16_lossy(&title[..len as usize]);
    Some(Window { id: window.0 as usize as u64, app: app(window)?, title })
}

/// The file name of the program `window` is of, lower case.
fn app(window: HWND) -> Option<String> {
    let (mut process, mut path, mut len) = (0u32, [0u16; 1024], 1024u32);
    // SAFETY: the buffers outlive the calls, their sizes theirs; the handle is closed once.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut process));
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let named = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len);
        let _ = CloseHandle(handle);
        named.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    Some(path.rsplit('\\').next()?.to_lowercase())
}

/// COM on this thread, while it lives.
struct Com;

impl Com {
    fn start() -> Result<Self, String> {
        // SAFETY: paired with `CoUninitialize` as this drops, on the same thread (`Com` is made and dropped in `read`).
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map_err(|e| format!("COM: {e}"))?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: as `start` says.
        unsafe { CoUninitialize() };
    }
}

/// Window `id`'s controls. On a thread of its own: COM is set up on it, and an app may be slow.
pub(crate) fn read(id: u64) -> Result<Control, String> {
    let reading = std::thread::spawn(move || {
        let _com = Com::start()?;
        tree(id).map_err(|e| format!("the window could not be read: {e}"))
    });
    reading.join().map_err(|_| "the window could not be read".to_string())?
}

fn tree(id: u64) -> windows::core::Result<Control> {
    // SAFETY: COM is up on this thread (`read`); a handle gone since fails the call.
    unsafe {
        let automation: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        automation.SetConnectionTimeout(WITHIN_MS)?;
        automation.SetTransactionTimeout(WITHIN_MS)?;
        let cache = automation.CreateCacheRequest()?;
        cache.SetTreeScope(TreeScope_Subtree)?;
        for property in [
            UIA_ControlTypePropertyId,
            UIA_NamePropertyId,
            UIA_AutomationIdPropertyId,
            UIA_ClassNamePropertyId,
            UIA_IsEnabledPropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_IsPasswordPropertyId,
            UIA_ValueValuePropertyId,
            UIA_ValueIsReadOnlyPropertyId,
            UIA_IsValuePatternAvailablePropertyId,
        ] {
            cache.AddProperty(property)?;
        }
        for (property, _) in ACTS {
            cache.AddProperty(property)?;
        }
        let root = automation.ElementFromHandleBuildCache(HWND(id as usize as *mut _), &cache)?;
        Ok(control(&root, 0, &mut 0))
    }
}

const ACTS: [(UIA_PROPERTY_ID, &str); 4] = [
    (UIA_IsInvokePatternAvailablePropertyId, "press"),
    (UIA_IsTogglePatternAvailablePropertyId, "toggle"),
    (UIA_IsSelectionItemPatternAvailablePropertyId, "select"),
    (UIA_IsExpandCollapsePatternAvailablePropertyId, "expand"),
];

/// `element` and what is in it, from its cache: no call to the app.
fn control(element: &IUIAutomationElement, deep: usize, count: &mut usize) -> Control {
    *count += 1;
    // SAFETY: reads of the cache `tree` asked for: one the app did not give fails or is empty.
    unsafe {
        let is = |property| element.GetCachedPropertyValue(property).is_ok_and(|v| bool::try_from(&v).unwrap_or(false));
        let mut can: Vec<&'static str> =
            ACTS.iter().filter(|(property, _)| is(*property)).map(|(_, can)| *can).collect();
        let valued = is(UIA_IsValuePatternAvailablePropertyId);
        if valued && !is(UIA_ValueIsReadOnlyPropertyId) {
            can.push("fill");
        }
        // A password's is never asked for by name, whatever the app gives.
        let value = match (valued, is(UIA_IsPasswordPropertyId)) {
            (false, _) => None,
            (true, true) => Some("(hidden)".to_string()),
            (true, false) => element.GetCachedPropertyValue(UIA_ValueValuePropertyId).ok().and_then(|v| text(&v)),
        };
        let mut children = Vec::new();
        if deep < DEEP
            && let Ok(cached) = element.GetCachedChildren()
        {
            for i in 0..cached.Length().unwrap_or(0) {
                if *count >= MOST {
                    break;
                }
                if let Ok(child) = cached.GetElement(i) {
                    children.push(control(&child, deep + 1, count));
                }
            }
        }
        Control {
            kind: kind(element.CachedControlType().unwrap_or_default()).into(),
            name: element.CachedName().unwrap_or_default().to_string(),
            id: element.CachedAutomationId().unwrap_or_default().to_string(),
            class: element.CachedClassName().unwrap_or_default().to_string(),
            value: value.filter(|value| !value.is_empty()),
            can,
            disabled: element.CachedIsEnabled().is_ok_and(|on| !on.as_bool()),
            offscreen: element.CachedIsOffscreen().is_ok_and(|off| off.as_bool()),
            children,
        }
    }
}

/// The text `value` holds, if it is one.
fn text(value: &VARIANT) -> Option<String> {
    // SAFETY: `bstrVal` is the field in use when `vt` says so; it is only read.
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_BSTR).then(|| inner.Anonymous.bstrVal.to_string())
    }
}

fn kind(of: UIA_CONTROLTYPE_ID) -> &'static str {
    let named = [
        (UIA_ButtonControlTypeId, "Button"),
        (UIA_CheckBoxControlTypeId, "CheckBox"),
        (UIA_ComboBoxControlTypeId, "ComboBox"),
        (UIA_CustomControlTypeId, "Custom"),
        (UIA_DataGridControlTypeId, "DataGrid"),
        (UIA_DataItemControlTypeId, "DataItem"),
        (UIA_DocumentControlTypeId, "Document"),
        (UIA_EditControlTypeId, "Edit"),
        (UIA_GroupControlTypeId, "Group"),
        (UIA_HeaderControlTypeId, "Header"),
        (UIA_HeaderItemControlTypeId, "HeaderItem"),
        (UIA_HyperlinkControlTypeId, "Link"),
        (UIA_ImageControlTypeId, "Image"),
        (UIA_ListControlTypeId, "List"),
        (UIA_ListItemControlTypeId, "ListItem"),
        (UIA_MenuBarControlTypeId, "MenuBar"),
        (UIA_MenuControlTypeId, "Menu"),
        (UIA_MenuItemControlTypeId, "MenuItem"),
        (UIA_PaneControlTypeId, "Pane"),
        (UIA_RadioButtonControlTypeId, "RadioButton"),
        (UIA_SplitButtonControlTypeId, "SplitButton"),
        (UIA_StatusBarControlTypeId, "StatusBar"),
        (UIA_TabControlTypeId, "Tabs"),
        (UIA_TabItemControlTypeId, "Tab"),
        (UIA_TextControlTypeId, "Text"),
        (UIA_TitleBarControlTypeId, "TitleBar"),
        (UIA_ToolBarControlTypeId, "ToolBar"),
        (UIA_TreeControlTypeId, "Tree"),
        (UIA_TreeItemControlTypeId, "TreeItem"),
        (UIA_WindowControlTypeId, "Window"),
    ];
    named.iter().find(|(id, _)| *id == of).map_or("Control", |(_, name)| name)
}
