use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::{forget, transmute};
use std::path::Path;
use std::ptr::NonNull;

pub(super) type Next = unsafe extern "C" fn(*const c_char, *mut c_char, usize) -> i32;
pub(super) type Filter = unsafe extern "C" fn(*const c_char) -> *mut c_char;
#[derive(Clone, Copy)]
pub(super) enum Target {
    Library(Next),
    Filter(Filter),
}

type AbiVersion = unsafe extern "C" fn() -> u32;

pub(super) fn load(path: &Path, stem: &str) -> Option<Target> {
    #[cfg(target_os = "macos")]
    if !has_thread_key_capacity() {
        return None;
    }
    let library = Library::open(path)?;
    let abi = library.symbol(&CString::new(format!("{stem}_abi_version")).ok()?)?;
    let version = unsafe { transmute::<*mut c_void, AbiVersion>(abi.as_ptr()) };
    if unsafe { version() } != super::ABI_VERSION {
        return None;
    }
    let owned = library.symbol(&CString::new(format!("{stem}_text")).ok()?);
    let target = if let Some(symbol) = owned {
        Target::Filter(unsafe { transmute::<*mut c_void, Filter>(symbol.as_ptr()) })
    } else {
        let symbol = library.symbol(&CString::new(format!("{stem}_next")).ok()?)?;
        Target::Library(unsafe { transmute::<*mut c_void, Next>(symbol.as_ptr()) })
    };
    forget(library);
    Some(target)
}

pub(super) fn load_filter(path: &Path, name: &str) -> Option<Filter> {
    let library = Library::open(path)?;
    let symbol = library.symbol(&CString::new(name).ok()?)?;
    let filter = unsafe { transmute::<*mut c_void, Filter>(symbol.as_ptr()) };
    forget(library);
    Some(filter)
}

#[cfg(target_os = "macos")]
fn has_thread_key_capacity() -> bool {
    const MINIMUM_FREE_KEYS: usize = 17;
    let mut keys = [0; MINIMUM_FREE_KEYS];
    let mut count = 0;
    for key in &mut keys {
        if unsafe { libc::pthread_key_create(key, None) } != 0 {
            break;
        }
        count += 1;
    }
    for key in &keys[..count] {
        unsafe { libc::pthread_key_delete(*key) };
    }
    count == MINIMUM_FREE_KEYS
}

struct Library(NonNull<c_void>);

#[cfg(unix)]
impl Library {
    fn open(path: &Path) -> Option<Self> {
        use std::os::unix::ffi::OsStrExt;

        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        NonNull::new(handle).map(Self)
    }

    fn symbol(&self, name: &CStr) -> Option<NonNull<c_void>> {
        NonNull::new(unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) })
    }
}

#[cfg(unix)]
impl Drop for Library {
    fn drop(&mut self) {
        unsafe { libc::dlclose(self.0.as_ptr()) };
    }
}

#[cfg(windows)]
impl Library {
    fn open(path: &Path) -> Option<Self> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::LibraryLoader::{
            LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW,
        };

        let mut path: Vec<u16> = path.as_os_str().encode_wide().collect();
        if path.contains(&0) {
            return None;
        }
        path.push(0);
        let flags = LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR;
        let handle = unsafe { LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), flags) };
        NonNull::new(handle).map(Self)
    }

    fn symbol(&self, name: &CStr) -> Option<NonNull<c_void>> {
        use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

        let address = unsafe { GetProcAddress(self.0.as_ptr(), name.as_ptr().cast()) }?;
        NonNull::new(address as *mut c_void)
    }
}

#[cfg(windows)]
impl Drop for Library {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::FreeLibrary(self.0.as_ptr()) };
    }
}
