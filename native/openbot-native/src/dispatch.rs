use crate::library::{self, Filter, Next, Target};
use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::path::{Path, PathBuf, absolute};
use std::ptr;
use std::sync::RwLock;

pub(crate) mod browser;
mod messaging;
mod operation;
mod projection;
mod protocol;
mod tools;

const FIRST_BYTES: usize = 64 * 1024;
const LARGEST_BYTES: usize = 1024 * 1024 * 1024;
const GROWTH: usize = 16;
const GROW: i32 = 2;

enum Encoding {
    Ascii,
    Utf8,
    Slack,
    Telegram,
}

impl Encoding {
    fn accepts(&self, input: &CStr) -> bool {
        if input.to_bytes().is_ascii() {
            return true;
        }
        let Ok(text) = input.to_str() else {
            return false;
        };
        match self {
            Self::Ascii => false,
            Self::Utf8 => true,
            Self::Slack => text.chars().all(|c| c.is_ascii() || c == '\u{e001}'),
            Self::Telegram => text
                .chars()
                .all(|c| c.is_ascii() || matches!(c, '\u{e000}' | '\u{2060}')),
        }
    }
}

struct Binding {
    path: PathBuf,
    stem: String,
    target: Target,
}

static BINDINGS: RwLock<Vec<Binding>> = RwLock::new(Vec::new());

fn bind(
    path: PathBuf,
    stem: &str,
    load: impl FnOnce(&Path, &str) -> Option<Target>,
) -> Option<u32> {
    let path = absolute(path).ok()?;
    if !path.is_file() {
        return None;
    }
    let mut bindings = BINDINGS.write().ok()?;
    if let Some(index) = bindings
        .iter()
        .position(|entry| entry.path == path && entry.stem == stem)
    {
        return u32::try_from(index + 1).ok();
    }
    let id = u32::try_from(bindings.len() + 1).ok()?;
    let target = load(&path, stem)?;
    bindings.push(Binding {
        path,
        stem: stem.to_owned(),
        target,
    });
    Some(id)
}

fn resolve(stem: &str, configured: &str, directories: [&str; 3]) -> Option<u32> {
    if !stem.starts_with("openbot_")
        || !stem
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return None;
    }
    let name = format!("{DLL_PREFIX}{stem}{DLL_SUFFIX}");
    let override_path = (!configured.is_empty()).then(|| PathBuf::from(configured));
    let defaults = directories
        .into_iter()
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join(&name));
    override_path
        .into_iter()
        .chain(defaults)
        .find_map(|path| bind(path, stem, |path, stem| library::load(path, stem)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_bind_ascii_v1(
    stem: *const c_char,
    configured: *const c_char,
    packaged: *const c_char,
    development: *const c_char,
    working: *const c_char,
) -> u32 {
    catch_unwind(|| {
        if [stem, configured, packaged, development, working].contains(&ptr::null()) {
            return None;
        }
        let [stem, configured, packaged, development, working] =
            [stem, configured, packaged, development, working]
                .map(|p| unsafe { CStr::from_ptr(p) }.to_str().ok());
        resolve(stem?, configured?, [packaged?, development?, working?])
    })
    .ok()
    .flatten()
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_bind_filter_v1(
    path: *const c_char,
    name: *const c_char,
) -> u32 {
    if path.is_null() || name.is_null() {
        return 0;
    }
    catch_unwind(|| {
        let path = PathBuf::from(unsafe { CStr::from_ptr(path) }.to_str().ok()?);
        let name = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
        bind(path, name, |path, name| {
            library::load_filter(path, name).map(Target::Filter)
        })
    })
    .ok()
    .flatten()
    .unwrap_or(0)
}

fn owned_reply(filter: Filter, input: &CStr) -> Option<CString> {
    let output = unsafe { filter(input.as_ptr()) };
    (!output.is_null()).then(|| unsafe { CString::from_raw(output) })
}

fn copied_reply(next: Next, input: &CStr) -> Option<CString> {
    let mut size = input
        .count_bytes()
        .saturating_mul(2)
        .clamp(FIRST_BYTES, LARGEST_BYTES);
    loop {
        let mut out = Vec::<u8>::new();
        out.try_reserve_exact(size + 1).ok()?;
        let start = out.as_mut_ptr();
        unsafe {
            start.write(0);
            start.add(size).write(0);
        }
        match unsafe { next(input.as_ptr(), start.cast(), size) } {
            0 => return Some(unsafe { CStr::from_ptr(start.cast()) }.to_owned()),
            GROW if size < LARGEST_BYTES => size = (size * GROWTH).min(LARGEST_BYTES),
            _ => return None,
        }
    }
}

fn request(id: u32, input: &CStr, encoding: Encoding) -> Option<CString> {
    let index = id.checked_sub(1)? as usize;
    let target = BINDINGS.read().ok()?.get(index)?.target;
    match target {
        Target::Filter(filter) => owned_reply(filter, input),
        Target::Library(next) if encoding.accepts(input) => copied_reply(next, input),
        Target::Library(_) => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_release_v1(output: *mut c_char) {
    if !output.is_null() {
        drop(unsafe { CString::from_raw(output) });
    }
}
