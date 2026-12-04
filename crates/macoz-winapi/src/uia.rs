//! A minimal UI Automation provider for Macoz's own custom-painted windows (`plan.md` Phase 6,
//! accessibility). A layered window made of drawn pixels is invisible to screen readers; this
//! gives it a flat list of named elements (tabs, switches, buttons, text boxes) that Narrator and
//! other UIA clients can read, with their positions, keyboard-focus state and role. It exposes no
//! control patterns, so state is carried in the element's name ("Dock icon size, 64").

use std::sync::{Arc, Mutex};

use windows::core::{implement, Error, IUnknown, Result, BSTR, GUID, HRESULT};
use windows::Win32::Foundation::{E_NOTIMPL, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderFragment_Impl,
    IRawElementProviderSimple, IRawElementProviderSimple_Impl, NavigateDirection,
    NavigateDirection_FirstChild, NavigateDirection_LastChild, NavigateDirection_NextSibling,
    NavigateDirection_Parent, NavigateDirection_PreviousSibling, ProviderOptions,
    ProviderOptions_ServerSideProvider, UiaHostProviderFromHwnd, UiaRect,
    UiaReturnRawElementProvider, UIA_PATTERN_ID, UIA_PROPERTY_ID,
};

/// What kind of thing an element is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Window,
    Button,
    CheckBox,
    ComboBox,
    Spinner,
    Edit,
    TabItem,
    Text,
}

impl Role {
    fn control_type(self) -> i32 {
        match self {
            Role::Button => 50000,
            Role::CheckBox => 50002,
            Role::ComboBox => 50003,
            Role::Edit => 50004,
            Role::TabItem => 50019,
            Role::Text => 50020,
            Role::Spinner => 50016,
            Role::Window => 50032,
        }
    }
}

/// One element, with its rectangle in screen pixels.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub role: Role,
    pub rect: (i32, i32, i32, i32),
    pub focused: bool,
    pub focusable: bool,
}

/// The window's elements, updated by its owner after every repaint.
#[derive(Default)]
pub struct Tree {
    pub title: String,
    pub nodes: Vec<Node>,
}

pub type SharedTree = Arc<Mutex<Tree>>;

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot
)]
struct Provider {
    tree: SharedTree,
    hwnd: isize,
    /// `None` is the window itself, `Some(i)` its i-th element.
    index: Option<usize>,
}

impl Provider {
    fn make(tree: &SharedTree, hwnd: isize, index: Option<usize>) -> IRawElementProviderFragment {
        let p: IRawElementProviderSimple = Provider {
            tree: tree.clone(),
            hwnd,
            index,
        }
        .into();
        windows::core::Interface::cast(&p).expect("a provider implements the fragment interface")
    }

    fn node(&self) -> Option<Node> {
        let t = self.tree.lock().ok()?;
        self.index.and_then(|i| t.nodes.get(i).cloned())
    }

    fn count(&self) -> usize {
        self.tree.lock().map_or(0, |t| t.nodes.len())
    }
}

#[allow(non_snake_case)]
impl IRawElementProviderSimple_Impl for Provider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, _id: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(Error::from(E_NOTIMPL))
    }

    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let (name, role, focused, focusable) = match self.index {
            None => (
                self.tree
                    .lock()
                    .map(|t| t.title.clone())
                    .unwrap_or_default(),
                Role::Window,
                false,
                false,
            ),
            Some(_) => match self.node() {
                Some(n) => (n.name, n.role, n.focused, n.focusable),
                None => return Ok(VARIANT::default()),
            },
        };
        Ok(match id.0 {
            30005 => VARIANT::from(BSTR::from(name)),     // Name
            30003 => VARIANT::from(role.control_type()),  // ControlType
            30008 => VARIANT::from(focused),              // HasKeyboardFocus
            30009 => VARIANT::from(focusable),            // IsKeyboardFocusable
            30010 | 30016 | 30017 => VARIANT::from(true), // IsEnabled, IsControl/ContentElement
            30011 => VARIANT::from(BSTR::from(match self.index {
                // AutomationId
                None => "macoz.window".to_string(),
                Some(i) => format!("macoz.item.{i}"),
            })),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if self.index.is_some() {
            return Err(Error::from(E_NOTIMPL));
        }
        // SAFETY: our own live window.
        unsafe { UiaHostProviderFromHwnd(HWND(self.hwnd as *mut _)) }
    }
}

#[allow(non_snake_case)]
impl IRawElementProviderFragment_Impl for Provider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let n = self.count();
        let pick = |i: usize| Ok(Provider::make(&self.tree, self.hwnd, Some(i)));
        // "No such element" is success with nothing; windows-rs spells that as an empty error.
        let none = || Err(Error::empty());
        match (self.index, direction) {
            (None, d) if d == NavigateDirection_FirstChild => {
                if n > 0 {
                    pick(0)
                } else {
                    none()
                }
            }
            (None, d) if d == NavigateDirection_LastChild => {
                if n > 0 {
                    pick(n - 1)
                } else {
                    none()
                }
            }
            (Some(_), d) if d == NavigateDirection_Parent => {
                Ok(Provider::make(&self.tree, self.hwnd, None))
            }
            (Some(i), d) if d == NavigateDirection_NextSibling => {
                if i + 1 < n {
                    pick(i + 1)
                } else {
                    none()
                }
            }
            (Some(i), d) if d == NavigateDirection_PreviousSibling => {
                if i > 0 {
                    pick(i - 1)
                } else {
                    none()
                }
            }
            _ => none(),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let ids = [
            0x2A,
            self.hwnd as i32,
            self.index.map_or(0, |i| i as i32 + 1),
        ];
        // SAFETY: a fresh one-dimensional array of three i32, filled before it is returned.
        unsafe {
            let sa = SafeArrayCreateVector(VT_I4, 0, ids.len() as u32);
            if sa.is_null() {
                return Err(Error::from(HRESULT(-2147024882))); // E_OUTOFMEMORY
            }
            for (i, v) in ids.iter().enumerate() {
                SafeArrayPutElement(sa, &(i as i32), v as *const i32 as *const _)?;
            }
            Ok(sa)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let (l, t, r, b) = match self.index {
            None => {
                // The whole window: union of nothing known, ask the OS.
                let mut rc = windows::Win32::Foundation::RECT::default();
                // SAFETY: our own window; `rc` is a local out-parameter.
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::GetWindowRect(
                        HWND(self.hwnd as *mut _),
                        &mut rc,
                    )?
                };
                (rc.left, rc.top, rc.right, rc.bottom)
            }
            Some(_) => self.node().map(|n| n.rect).unwrap_or_default(),
        };
        Ok(UiaRect {
            left: l as f64,
            top: t as f64,
            width: (r - l) as f64,
            height: (b - t) as f64,
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        let f = Provider::make(&self.tree, self.hwnd, None);
        windows::core::Interface::cast(&f)
    }
}

#[allow(non_snake_case)]
impl IRawElementProviderFragmentRoot_Impl for Provider_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let found = self.tree.lock().ok().and_then(|t| {
            t.nodes.iter().position(|n| {
                x >= f64::from(n.rect.0)
                    && x < f64::from(n.rect.2)
                    && y >= f64::from(n.rect.1)
                    && y < f64::from(n.rect.3)
            })
        });
        match found {
            Some(i) => Ok(Provider::make(&self.tree, self.hwnd, Some(i))),
            None => Err(Error::empty()),
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let at = self
            .tree
            .lock()
            .ok()
            .and_then(|t| t.nodes.iter().position(|n| n.focused));
        match at {
            Some(i) => Ok(Provider::make(&self.tree, self.hwnd, Some(i))),
            None => Err(Error::empty()),
        }
    }
}

/// Answer `WM_GETOBJECT` for `hwnd` when UIA asks for the root element. Returns the `LRESULT`
/// to hand back, or `None` when the request is not UIA's.
pub(crate) fn answer(
    tree: &SharedTree,
    hwnd: isize,
    wparam: usize,
    lparam: isize,
) -> Option<isize> {
    // UiaRootObjectId.
    if lparam as i32 != -25 {
        return None;
    }
    let root: IRawElementProviderSimple =
        windows::core::Interface::cast(&Provider::make(tree, hwnd, None)).ok()?;
    // SAFETY: the window is ours and the provider is a live COM object.
    let r = unsafe {
        UiaReturnRawElementProvider(HWND(hwnd as *mut _), WPARAM(wparam), LPARAM(lparam), &root)
    };
    Some(r.0)
}

#[allow(dead_code)]
fn _guid(_: GUID) {}
